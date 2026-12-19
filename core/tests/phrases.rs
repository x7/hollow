use curve25519_dalek::Scalar;
use hollow_core::Network;
use hollow_core::keys::Mnemonic;
use monero_wallet_util::seed::{Seed, SeedType, original, polyseed};
use rand_core::OsRng;
use unicode_normalization::UnicodeNormalization;

const CLASSIC: [original::Language; 13] = [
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
const POLY: [polyseed::Language; 10] = [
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

fn spend(seed: &Seed) -> String {
    hex::encode(Scalar::from_bytes_mod_order(*seed.key()).to_bytes())
}

fn outcome(phrase: &str, want: &str) -> &'static str {
    match Mnemonic::restore(phrase) {
        Ok(m) if m.keys(Network::Mainnet).spend_hex().unwrap().as_str() == want => "ok",
        Ok(_) => "WRONG",
        Err(_) => "refused",
    }
}

fn kinds() -> Vec<SeedType> {
    CLASSIC.iter().map(|l| SeedType::Original(*l)).chain(POLY.iter().map(|l| SeedType::Polyseed(*l))).collect()
}

fn letters(kind: SeedType) -> Option<usize> {
    use {original::Language as Classic, polyseed::Language as Poly};
    match kind {
        SeedType::Original(Classic::DeprecatedEnglish) => None,
        SeedType::Original(Classic::English | Classic::Japanese) => Some(3),
        SeedType::Original(Classic::Chinese) => Some(1),
        SeedType::Polyseed(Poly::Japanese | Poly::Korean | Poly::ChineseSimplified | Poly::ChineseTraditional) => None,
        _ => Some(4),
    }
}

fn shorten(words: &str, len: usize) -> String {
    words.split(' ').map(|w| w.nfc().take(len).collect::<String>()).collect::<Vec<_>>().join(" ")
}

fn plain_letters(words: &str, len: usize) -> String {
    words.split(' ').map(|w| w.nfd().filter(char::is_ascii).take(len).collect::<String>()).collect::<Vec<_>>().join(" ")
}

#[test]
fn every_language_restores() {
    for kind in kinds() {
        for _ in 0..25 {
            let seed = Seed::new(&mut OsRng, kind);
            let (words, want) = (seed.to_string().to_string(), spend(&seed));
            let wide = words.replace(' ', "\u{3000}");
            for text in [words.clone(), words.to_lowercase(), words.nfc().collect(), words.nfd().collect(), format!("  {wide}\n")] {
                assert_eq!(outcome(&text, &want), "ok", "{kind:?}");
            }
        }
    }
}

#[test]
fn short_words_never_open_the_wrong_wallet() {
    let mut refused = 0;
    let mut total = 0;
    for kind in kinds() {
        let Some(len) = letters(kind) else { continue };
        for _ in 0..200 {
            let seed = Seed::new(&mut OsRng, kind);
            let words = seed.to_string();
            let accents = matches!(kind, SeedType::Polyseed(polyseed::Language::Spanish | polyseed::Language::French));
            let text = match accents {
                true => plain_letters(&words, len),
                false => shorten(&words, len),
            };
            let got = outcome(&text, &spend(&seed));
            assert_ne!(got, "WRONG", "{kind:?}");
            total += 1;
            refused += (got == "refused") as u32;
        }
    }

    println!("{refused} of {total} shortened phrases refused");
    assert!(refused * 50 < total);
}

#[test]
fn broken_phrases_are_refused() {
    for kind in kinds().into_iter().filter(|k| *k != SeedType::Original(original::Language::DeprecatedEnglish)) {
        let seed = Seed::new(&mut OsRng, kind);
        let words = seed.to_string();
        let list: Vec<&str> = words.split(' ').collect();
        let cut = list[1..].join(" ");
        assert!(list.len() == 25 || Mnemonic::restore(&cut).is_err());
        assert!(Mnemonic::restore(&format!("{} {} extra", words.as_str(), list[0])).is_err());
        assert!(Mnemonic::restore(&words.replacen(list[2], "qqqqqq", 1)).is_err());
    }

    assert!(Mnemonic::restore("include domain claim resemble urban hire lunch bird crucial fire best wife ring warm ignore model").is_err());
}
