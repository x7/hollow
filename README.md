# Hollow

A quiet, native Monero wallet for Linux, Windows and macOS, written in Rust. Your keys stay in one encrypted file on your computer. There is no account, no server of ours and no telemetry. The interface is a native egui window, not Electron or a web page.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="screenshots/08-overview.png">
  <img alt="Hollow showing the Everyday wallet: 12.7837 XMR available, recent payments, two payments still unlocking and the next receive address" src="screenshots/20-light.png">
</picture>

## Features

**Wallets**
- Create a wallet with a 16-word Polyseed phrase, which carries its own creation date, so restoring starts scanning at the right block
- Restore from 16 words, 25 words (Electrum style) or private keys, with word suggestions as you type and phrases in the languages Monero supports, including Chinese, Japanese and Korean
- View-only wallets from an address and view key
- Several wallets open at once in tabs, each with its own icon
- Accounts and subaddresses, with your own labels

**Sending**
- A review step that shows the full address in groups, the amount the recipient gets, the network fee and the total that leaves your account
- Send everything available, with the fee taken from the amount
- Nothing is sent until you type the wallet password and confirm
- Shows whether you've paid that address before

**Receiving**
- A fresh subaddress every time, with a QR code and a `monero:` payment link
- Every address shows whether it has been used, so you don't reuse one by accident

**Privacy**
- Hide balances everywhere with Ctrl+H. Hold Space to peek.
- Wallets lock themselves after 5, 10 or 30 minutes, or an hour
- Connect directly, through Tor or through your own SOCKS proxy
- Pick your own node, and test it before you switch

**The window**
- Light and dark themes, or follow your system
- Works from a 680 × 440 window up to full screen
- Full keyboard navigation and screen reader support

## Install

Download the [latest build](https://github.com/x7/hollow/releases/latest). Each download has a `SHA256SUMS` file next to it, so you can check it.

- **Windows:** run `hollow-windows.exe`.
- **macOS:** unpack `hollow-macos-arm.zip` (Apple silicon) or `hollow-macos-intel.zip` and move `Hollow.app` to Applications. The app isn't notarized, so macOS will ask you to allow it in Privacy & Security the first time.
- **Linux (x86-64):** unpack `hollow-linux.tar.gz` and run `hollow`.

### From source

Hollow builds with the stable Rust toolchain pinned in `rust-toolchain.toml` (rustup picks it up on its own).

```sh
git clone https://github.com/x7/hollow
cd hollow
cargo build --release
./target/release/hollow
```

On Linux, `packaging/linux/install.sh` adds Hollow to your app menu.

## Using it

| Key | Action |
| --- | --- |
| Ctrl+T | Wallet list, to open another wallet |
| Ctrl+W | Close the current wallet tab |
| Ctrl+Tab | Next wallet tab |
| Ctrl+L | Lock every open wallet |
| Ctrl+H | Hide or show balances |
| Space (held) | Peek at hidden balances |

On macOS, use Cmd in place of Ctrl.

Wallet files and settings live in `~/.local/share/hollow` on Linux, `%AppData%\Hollow` on Windows and `~/Library/Application Support/Hollow` on macOS. Set `HOLLOW_HOME` to use another folder. Each wallet is a single `.hollow` file, encrypted with Argon2id and XChaCha20-Poly1305. Back up your recovery phrase, not just the file: without the phrase or keys, a lost password can't be recovered.

## How it's built

The workspace has two crates:

- `core/` is the wallet, with no UI code: keys and phrases, the encrypted vault, scanning, building and signing transactions, and talking to nodes. The Monero cryptography comes from [monero-oxide](https://github.com/monero-oxide/monero-oxide).
- `app/` is the egui interface on top of it.

## Tests

```sh
cargo test --workspace
cargo test --features demo --target-dir target/demo -p hollow
```

The second command runs the screen tests. They drive the real interface with made-up wallets, at three window sizes, and check things like:

- hidden balances never leaking through text, tooltips, errors or the screen reader
- every control being reachable with Tab
- long names and huge amounts fitting on screen

`tests/run.sh` runs everything against a local test setup (`monerod` in regtest mode and a few reference tools), including sending real transactions between wallets on a private regtest chain. It also checks compatibility with wallets from older versions and with the official Monero wallet's phrase handling.

`cargo run --features demo` opens a demo with made-up wallets that works offline (password `fictional`). `shots.sh` uses it to regenerate the screenshots.

## Security

Known issues in dependencies, and what they mean for Hollow, are listed in [docs/security-advisories.md](docs/security-advisories.md). Release builds always use a stable compiler.

Hollow hasn't had an independent security audit. Try it with small amounts first.
