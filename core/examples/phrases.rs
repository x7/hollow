use hollow_core::Network;
use hollow_core::keys::Mnemonic;
use std::io::BufRead;

fn main() {
    for line in std::io::stdin().lock().lines() {
        let line = line.expect("line");
        let (id, phrase) = line.split_once('\t').expect("id and phrase");
        let Ok(seed) = Mnemonic::restore(phrase) else {
            println!("{id}\trefused");
            continue;
        };

        let keys = seed.keys(Network::Mainnet);
        let spend = keys.spend_hex().expect("full keys");
        println!("{id}\t{}\t{}\t{}", spend.as_str(), keys.address(0, 0), seed.birthday);
    }
}
