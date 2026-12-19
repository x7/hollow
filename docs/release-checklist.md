# Hollow 0.1.0 release checklist

Checked on 17 December 2026 on Debian 13, x86_64, with Rust 1.100.1. All money in these tests was fake: a private Monero chain with no network access.

Run every check again with `tests/run.sh`. It takes about 15 minutes, including the Windows build under Wine.

## Done

- [x] Send All with 9 confirmed payments over several addresses. A locked payment and a second account stay untouched.
- [x] Send All with 60 coins. The node accepts it.
- [x] Sync survives 40 cancellations, 12 lost connections and 15 killed processes, with the same balance, coins and history.
- [x] The wallet file opens after 60 kills during saving.
- [x] A crash while sending keeps the payment on record, whether or not the node received it.
- [x] A failed disk write stops the payment before anything is sent.
- [x] A node a few blocks behind, and a reorganised chain, give the same balance as a full rescan.
- [x] Phrases restore in 13 classic and 10 Polyseed languages. 48 from the official Monero wallet and 40 from the reference Polyseed library give the same keys.
- [x] Hidden amounts stay hidden in 14 wallet states, 11 payment errors, 11 dialogs, 5 connection states and all tooltips.
- [x] Wallet removal can be cancelled at both stages by button and Escape. The file is unchanged.
- [x] Every word of all 23 phrase lists draws with Hollow's own fonts, including Chinese, Japanese and Korean (`every_recovery_word_draws_with_bundled_fonts`). Screenshots 31 to 34.
- [x] Wallets made by the previous version open with the same balances and payment details, match a full rescan, and can send and receive (`tests/compat.sh`).
- [x] The core changes were reviewed again. One problem was found and fixed: when the connection dropped while sending, the payment record was deleted even though the payment might have gone out. The record is now kept, and the coins are released, so a retry reuses them and the node can't accept both payments.
- [x] Windows: core tests, screen tests and the private-chain wallet test pass under Wine 10.
- [x] macOS: the app type-checks for Apple Silicon.
- [x] No output, no crash dump, and no password, phrase, key or address in plain form in the files Hollow writes.

## Must be settled before a public release

- [ ] Choose a licence for Hollow and add it. Remove the unused fonts (Geist, DM Sans, Cantarell).
- [ ] Make the first commit. Git is set up and all files are staged, nothing committed.
- [ ] Decide how builds are published and signed. `.github/workflows/build.yml` builds all three systems with checksums, but nothing is signed or notarised, and nothing publishes a release.
- [ ] Test on real stagenet nodes with a long sync. The private chain had only a few hundred blocks.
- [ ] Test on a real desktop: Wayland, a real graphics card, several monitors. Testing used a virtual X11 screen with software drawing.
- [ ] Get an outside review of the key and payment code. The second review was done by the same assistant that wrote the changes, so it isn't independent.
- [ ] Run Hollow on a real Windows PC and a real Mac. Wine is not Windows, and the Mac build has never been linked or run.
- [ ] Update monero-oxide once its issues #215 and #219 are fixed. See `docs/security-advisories.md` for what's affected and why no secret key is exposed.

Licences of all 382 crates and bundled files are in `docs/dependencies.md`. None is copyleft-only.

## Platform limits

| Platform | State |
|---|---|
| Linux x86_64 | Tested. A local build needs glibc 2.39; the CI build on Ubuntu 22.04 should run on older systems, untested |
| Linux on ARM | Never built |
| Windows 10 and 11, x86_64 | Builds. Tested under Wine only. Data in `%APPDATA%\Hollow` |
| macOS 11 or newer | Type-checks only. Linking needs Apple's SDK, which CI has. Data in `~/Library/Application Support/Hollow` |

- Needs OpenGL.
- No screen reader support.
- The Chinese, Japanese and Korean fonts add 2.3 MB. They only cover the recovery words, so other text in those languages shows boxes. Rebuild them with `tests/fonts.py` if the word lists change.
- Crash dumps are blocked on Linux and macOS. On Windows, Windows Error Reporting can still save a dump if the PC is set up to keep them.
- On Windows, wallet files rely on the user profile's normal permissions, and a save may fail if antivirus is scanning the file at that moment. The save then reports an error and nothing is sent.
- The Mac build is not signed with a developer certificate, so Gatekeeper will warn on first open.

## Wallet limits

- Send All takes at most 60 coins at a time. With more, send a smaller amount first.
- If the connection drops while sending, Hollow can't tell whether the node got the payment. It says so and keeps the payment in History as pending. A retry reuses the same coins, so the node can't accept both payments.
- A payment the node never received after a crash stays pending for about 20 minutes, then its money is released.
- Rescan forgets recipients and transaction keys of past payments. The dialog says so.
- Opening one wallet in two copies of Hollow is not prevented. The last copy to save wins, which can lose labels and payment details. Funds are not affected.
- Incoming payments show up after their first confirmation, not before.
- No phrase passphrases (seed offset), encrypted Polyseed, hardware wallets, multisig, or nodes with digest login.
- Node logins are stored in plain form in `settings.json`, which only your user can read.
- Typed passwords are not wiped from memory right away, memory can reach swap, and copied text stays in the clipboard.
- German phrases typed in capitals fail if they contain Floß, Fußbad, Maßanzug, Maßkrug or Weißbier, because capitals turn ß into SS. Normal and lowercase typing works.
- A Monero network upgrade can stop sending until the library and Hollow are updated.

## Test environment

Kept in `~/.cache/hollow-regtest` (set `HOLLOW_RIG` to use another folder):

- `monero/`: official Monero 0.18.5.5, checksum and signature verified
- `polyseed-ref/`: reference Polyseed library, commit 77fb6ba
- `core-wallets/`: throwaway wallets, recreated on each run
- `audit/`: `cargo-audit`, run with `audit/bin/cargo-audit audit`
- `compat/`: the previous version, built from a copy of the backup, for `tests/compat.sh`. To rebuild it, copy `Cargo.toml`, `Cargo.lock`, `core` and `app` from the backup to `compat/old-src` and run `cargo build --release -p hollow-core --example regtest --target-dir ../target` there
- `wine/`: the Wine prefix for Windows tests
- `fonts/`: the full Noto Sans CJK fonts the subsets come from (version 2.004)

`tests/chain.sh <command>` runs any command next to a fresh private chain. Nothing inside it can reach the internet.
