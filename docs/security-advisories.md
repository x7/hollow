# Known advisories in dependencies

Checked on 17 December 2026 with `cargo-audit` against monero-oxide commit `3c0222e` (8 December 2026), the version Hollow uses.

## RUSTSEC-2026-0387: timing leaks in `crypto-bigint`

- **Advisory:** https://rustsec.org/advisories/RUSTSEC-2026-0387.html (published 23 October 2026)
- **Affected:** `crypto-bigint` before 0.7.6. Hollow uses 0.5.5. Use 0.7.9 or newer, because 0.7.6 to 0.7.8 were withdrawn.
- **Problem:** subtraction, zero counting, division, Montgomery multiplication and inversion could take a different amount of time depending on the numbers involved. Someone who can measure that closely may learn something about those numbers.
- **How Hollow gets it:** `monero-oxide` → `monero-ed25519` 0.1.0 (`crypto-bigint = "0.5.1"`). Hollow can't move to 0.7 alone, because 0.5 and 0.7 aren't compatible.
- **Where Hollow uses it:** only in `Point::biased_hash` (`monero-oxide/ed25519/src/point.rs`), which turns a public key into a curve point. Hollow uses it to compute key images while scanning, and the library uses it while signing (CLSAG) and in Bulletproofs+ setup.
- **Effect on Hollow:** no secret key or amount goes through `crypto-bigint`. Everything it handles is public and is on the blockchain. The remaining risk is privacy: a program on the same computer that can time Hollow very precisely might tell which coins are yours, or which ring member is the real one when you sign. Nobody across the network can measure this.
- **Upstream:**
  - monero-oxide issue #215, "Upgrading to `crypto-bigint 0.7`": https://github.com/monero-oxide/monero-oxide/issues/215. Open. The maintainer plans to release the Serai crypto crates first, then update monero-oxide. Blockers: Rust 1.87 is required, and `crypto-bigint` 0.5 also comes in through the Serai crates.
  - monero-oxide issue #210, timing analysis results for `crypto-bigint` 0.5.5: https://github.com/monero-oxide/monero-oxide/issues/210. Open.
- **Action:** update monero-oxide once #215 is fixed, then run `tests/run.sh`.

## RUSTSEC-2026-0620: wrong results in `curve25519-dalek`'s AVX-512 code

- **Advisory:** https://rustsec.org/advisories/RUSTSEC-2026-0620.html (published 29 November 2026)
- **Affected:** `curve25519-dalek` 1.1.0 to 5.0.0, only when its AVX-512 code is used. In 4.1.3, which Hollow uses, that code only exists in nightly Rust builds, and is only picked when the processor has AVX-512 IFMA.
- **Effect on Hollow:** none for builds from stable Rust. `rust-toolchain.toml` sets the stable channel, and `tests/run.sh` checks it is in use.
- **Upstream:** monero-oxide issue #219: https://github.com/monero-oxide/monero-oxide/issues/219 (open). A 4.1.4 backport was requested at https://github.com/dalek-cryptography/curve25519-dalek/issues/937.
- **Action:** never build releases with a nightly compiler. Update once #219 is fixed.

## RUSTSEC-2026-0543: `chrono` is unmaintained

No known vulnerability. Hollow uses it only to format dates.
