use std::time::{SystemTime, UNIX_EPOCH};

use curve25519_dalek::constants::ED25519_BASEPOINT_TABLE;
use monero_wallet::address::{MoneroAddress, Network, SubaddressIndex};
use monero_wallet::ed25519::{Point, Scalar};
use monero_wallet::ViewPair;
use monero_wallet_util::seed::{original, polyseed, Seed, SeedType};
use rand_core::OsRng;
use unicode_normalization::UnicodeNormalization;
use zeroize::Zeroizing;

#[derive(Debug, thiserror::Error)]
pub enum KeyError {
    #[error("That recovery phrase isn't valid. Check the words and their order.")]
    BadSeed,
    #[error("Recovery phrases are 16 words (Polyseed) or 25 words.")]
    WordCount,
    #[error("These shortened words fit more than one language. Type every word in full.")]
    Ambiguous,
    #[error("That key isn't valid hex.")]
    BadHex,
    #[error("The keys don't belong together.")]
    Mismatch,
    #[error("That address isn't valid for this network.")]
    BadAddress,
}

pub struct Keys {
    pub network: Network,
    spend: Option<Zeroizing<Scalar>>,
    view: Zeroizing<Scalar>,
    spend_pub: Point,
}

impl Keys {
    pub fn from_spend(network: Network, spend: Zeroizing<Scalar>) -> Keys {
        let spend_bytes = Zeroizing::new(<[u8; 32]>::from(*spend));
        let view = Zeroizing::new(Scalar::hash(spend_bytes.as_slice()));
        let spend_pub = Point::from(&(*spend).into() * ED25519_BASEPOINT_TABLE);

        Keys { network, spend: Some(spend), view, spend_pub }
    }

    pub fn view_only(network: Network, spend_pub: Point, view: Zeroizing<Scalar>) -> Result<Keys, KeyError> {
        ViewPair::new(spend_pub, view.clone()).map_err(|_| KeyError::Mismatch)?;

        Ok(Keys { network, spend: None, view, spend_pub })
    }

    pub fn from_hex(network: Network, spend: Option<&str>, view: &str, spend_pub: &str) -> Result<Keys, KeyError> {
        let view = scalar_hex(view)?;
        let public = point_hex(spend_pub)?;
        let spend_key = match spend {
            Some(text) => scalar_hex(text)?,
            None => return Keys::view_only(network, public, view),
        };

        let keys = Keys::from_spend(network, spend_key);
        if keys.spend_pub.compress() != public.compress() {
            return Err(KeyError::Mismatch);
        }

        Ok(Keys { view, ..keys })
    }

    pub fn from_address_and_view(network: Network, address: &str, view: &str, spend: Option<&str>) -> Result<Keys, KeyError> {
        let parsed = MoneroAddress::from_str(network, address.trim()).map_err(|_| KeyError::BadAddress)?;
        if parsed.is_subaddress() {
            return Err(KeyError::BadAddress);
        }

        let spend_pub = hex::encode(parsed.spend().compress().to_bytes());
        let keys = Keys::from_hex(network, spend, view, &spend_pub)?;
        if keys.view_pub().compress() != parsed.view().compress() {
            return Err(KeyError::Mismatch);
        }

        Ok(keys)
    }

    pub fn can_spend(&self) -> bool {
        self.spend.is_some()
    }

    pub fn spend_key(&self) -> Option<&Zeroizing<Scalar>> {
        self.spend.as_ref()
    }

    pub fn view_pair(&self) -> ViewPair {
        ViewPair::new(self.spend_pub, self.view.clone()).expect("keys checked on load")
    }

    pub fn view_pub(&self) -> Point {
        self.view_pair().view()
    }

    pub fn spend_pub(&self) -> Point {
        self.spend_pub
    }

    pub fn address(&self, account: u32, index: u32) -> MoneroAddress {
        let pair = self.view_pair();
        match SubaddressIndex::new(account, index) {
            Some(sub) => pair.subaddress(self.network, sub).expect("subaddress derivation"),
            None => pair.legacy_address(self.network),
        }
    }

    pub fn key_image(&self, output_key: Point, key_offset: Scalar) -> Option<[u8; 32]> {
        let spend = self.spend.as_ref()?;
        let secret = Zeroizing::new((**spend).into() + key_offset.into());
        let hashed = Point::biased_hash(output_key.compress().to_bytes()).into();

        Some((*secret * hashed).compress().to_bytes())
    }

    pub fn spend_hex(&self) -> Option<Zeroizing<String>> {
        self.spend.as_ref().map(|key| Zeroizing::new(hex::encode(<[u8; 32]>::from(**key))))
    }

    pub fn view_hex(&self) -> Zeroizing<String> {
        Zeroizing::new(hex::encode(<[u8; 32]>::from(*self.view)))
    }

    pub fn spend_pub_hex(&self) -> String {
        hex::encode(self.spend_pub.compress().to_bytes())
    }

    pub fn view_pub_hex(&self) -> String {
        hex::encode(self.view_pub().compress().to_bytes())
    }
}

fn scalar_hex(text: &str) -> Result<Zeroizing<Scalar>, KeyError> {
    let mut bytes = Zeroizing::new([0u8; 32]);
    hex::decode_to_slice(text.trim(), bytes.as_mut()).map_err(|_| KeyError::BadHex)?;
    let scalar = Scalar::read(&mut bytes.as_slice()).map_err(|_| KeyError::BadHex)?;

    Ok(Zeroizing::new(scalar))
}

fn point_hex(text: &str) -> Result<Point, KeyError> {
    let mut bytes = [0u8; 32];
    hex::decode_to_slice(text.trim(), &mut bytes).map_err(|_| KeyError::BadHex)?;
    let compressed = monero_wallet::ed25519::CompressedPoint::from(bytes);

    compressed.decompress().ok_or(KeyError::BadHex)
}

pub struct Mnemonic {
    pub words: Zeroizing<String>,
    pub polyseed: bool,
    pub birthday: u64,
    spend: Zeroizing<Scalar>,
}

impl Mnemonic {
    pub fn generate() -> Mnemonic {
        let seed = Seed::new(&mut OsRng, SeedType::Polyseed(polyseed::Language::English));

        Mnemonic::from_seed(seed)
    }

    pub fn restore(phrase: &str) -> Result<Mnemonic, KeyError> {
        let words: Vec<&str> = phrase.split_whitespace().collect();
        let types = match words.len() {
            16 => POLY_LANGS.iter().map(|lang| SeedType::Polyseed(*lang)).collect::<Vec<_>>(),
            24 | 25 => ORIGINAL_LANGS.iter().map(|lang| SeedType::Original(*lang)).collect::<Vec<_>>(),
            _ => return Err(KeyError::WordCount),
        };

        let plain = composed(phrase);
        let forms = [plain.clone(), Zeroizing::new(plain.nfd().collect()), german(&plain)];
        let tries = types.iter().flat_map(|kind| forms.iter().map(|form| (*kind, form.clone())));
        let mut found: Vec<Seed> = tries.filter_map(|(kind, form)| Seed::from_string(kind, form).ok()).collect();
        if let Some(exact) = found.iter().position(|seed| composed(&seed.to_string()) == plain) {
            return Ok(Mnemonic::from_seed(found.swap_remove(exact)));
        }

        let first = found.pop().ok_or(KeyError::BadSeed)?;
        if found.iter().any(|seed| seed.key() != first.key()) {
            return Err(KeyError::Ambiguous);
        }

        Ok(Mnemonic::from_seed(first))
    }

    fn from_seed(seed: Seed) -> Mnemonic {
        let key = seed.key();
        let spend = Zeroizing::new(Scalar::from(curve25519_dalek::Scalar::from_bytes_mod_order(*key)));
        let polyseed = matches!(seed, Seed::Polyseed(_));

        Mnemonic { words: seed.to_string(), polyseed, birthday: seed.birthday(), spend }
    }

    pub fn keys(&self, network: Network) -> Keys {
        Keys::from_spend(network, self.spend.clone())
    }
}

fn composed(phrase: &str) -> Zeroizing<String> {
    let mut out = Zeroizing::new(String::with_capacity(phrase.len() * 2));
    for word in phrase.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }

        out.extend(word.nfc().flat_map(char::to_lowercase));
    }

    out
}

fn german(phrase: &str) -> Zeroizing<String> {
    let list = include_str!("../words/classic-de.txt");
    let start = |word: &str| word.chars().flat_map(char::to_lowercase).take(GERMAN_PREFIX).collect::<String>();
    let mut out = Zeroizing::new(String::with_capacity(phrase.len() * 2));
    for word in phrase.split(' ') {
        if !out.is_empty() {
            out.push(' ');
        }

        let wanted = Zeroizing::new(start(word));
        out.push_str(list.lines().find(|entry| start(entry) == *wanted).unwrap_or(word));
    }

    out
}

const GERMAN_PREFIX: usize = 4;

const POLY_LANGS: [polyseed::Language; 10] = [
    polyseed::Language::English,
    polyseed::Language::Spanish,
    polyseed::Language::French,
    polyseed::Language::Italian,
    polyseed::Language::Japanese,
    polyseed::Language::Korean,
    polyseed::Language::Czech,
    polyseed::Language::Portuguese,
    polyseed::Language::ChineseSimplified,
    polyseed::Language::ChineseTraditional,
];

const ORIGINAL_LANGS: [original::Language; 13] = [
    original::Language::English,
    original::Language::Spanish,
    original::Language::French,
    original::Language::German,
    original::Language::Italian,
    original::Language::Portuguese,
    original::Language::Dutch,
    original::Language::Russian,
    original::Language::Japanese,
    original::Language::Chinese,
    original::Language::Esperanto,
    original::Language::Lojban,
    original::Language::DeprecatedEnglish,
];

pub fn network_name(network: Network) -> &'static str {
    match network {
        Network::Mainnet => "mainnet",
        Network::Stagenet => "stagenet",
        Network::Testnet => "testnet",
    }
}

pub fn network_from(name: &str) -> Network {
    match name {
        "stagenet" => Network::Stagenet,
        "testnet" => Network::Testnet,
        _ => Network::Mainnet,
    }
}

const ANCHORS: [(Network, u64, u64); 3] = [
    (Network::Mainnet, 3_827_927, 1_797_273_997),
    (Network::Stagenet, 2_271_993, 1_797_273_622),
    (Network::Testnet, 2_900_000, 1_797_273_600),
];

pub fn height_at(network: Network, timestamp: u64) -> u64 {
    let (_, anchor_height, anchor_time) = ANCHORS.iter().find(|(net, _, _)| *net == network).copied().unwrap_or(ANCHORS[0]);
    let estimate = match timestamp >= anchor_time {
        true => anchor_height + (timestamp - anchor_time) / 120,
        false if network == Network::Mainnet && timestamp < MAINNET_V2.1 => MAINNET_V2.0.saturating_sub((MAINNET_V2.1 - timestamp) / 60),
        false => anchor_height.saturating_sub((anchor_time - timestamp) / 120),
    };

    estimate.saturating_sub(BIRTHDAY_MARGIN).max(1)
}

const BIRTHDAY_MARGIN: u64 = 720 * 3;

// Mainnet blocks came every 60 seconds until the v2 fork in March 2016.
const MAINNET_V2: (u64, u64) = (1_009_820, 1_458_748_291);

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

pub fn parse_address(network: Network, text: &str) -> Result<MoneroAddress, KeyError> {
    MoneroAddress::from_str(network, text.trim()).map_err(|_| KeyError::BadAddress)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_legacy_seed() {
        let phrase = "washing thirsty occur lectures tuesday fainted toxic adapt abnormal memoir nylon mostly building shrugged online ember northern ruby woes dauntless boil family illness inroads northern";
        let seed = Mnemonic::restore(phrase).expect("valid seed");
        let keys = seed.keys(Network::Mainnet);
        assert!(!seed.polyseed);
        assert_eq!(keys.spend_hex().unwrap().as_str(), "c0af65c0dd837e666b9d0dfed62745f4df35aed7ea619b2798a709f0fe545403");
        assert_eq!(keys.view_hex().as_str(), "513ba91c538a5a9069e0094de90e927c0cd147fa10428ce3ac1afd49f63e3b01");
    }

    #[test]
    fn polyseed_round_trip() {
        let seed = Mnemonic::generate();
        assert_eq!(seed.words.split_whitespace().count(), 16);
        let again = Mnemonic::restore(&seed.words).expect("restores");
        assert!(again.polyseed);
        assert_eq!(seed.keys(Network::Mainnet).address(0, 0).to_string(), again.keys(Network::Mainnet).address(0, 0).to_string());
        assert!(seed.birthday > 1_700_000_000);
    }

    #[test]
    fn early_dates_start_before_their_blocks() {
        for (height, time) in [(500_000, 1_427_785_048), (1_009_751, 1_458_744_179), (1_009_820, 1_458_748_291)] {
            let start = height_at(Network::Mainnet, time);
            assert!(start <= height && height - start < 10_000, "block {height} estimated at {start}");
        }

        assert_eq!(height_at(Network::Mainnet, 1_397_818_193), 1);
    }

    #[test]
    fn view_only_matches() {
        let seed = Mnemonic::generate();
        let full = seed.keys(Network::Stagenet);
        let addr = full.address(0, 0).to_string();
        let watch = Keys::from_address_and_view(Network::Stagenet, &addr, &full.view_hex(), None).expect("view only");
        assert!(!watch.can_spend());
        assert_eq!(watch.address(0, 3).to_string(), full.address(0, 3).to_string());
        assert!(Keys::from_address_and_view(Network::Mainnet, &addr, &full.view_hex(), None).is_err());
    }
}
