#!/bin/bash
set -e
set -o pipefail
cd "$(dirname "$0")/.."
rig=${HOLLOW_RIG:-$HOME/.cache/hollow-regtest}
bin=$PWD/target/release
step() { printf '\n== %s\n' "$1"; }

step "toolchain"
case "$(rustc -V)" in
    *nightly* | *beta* | *dev*)
        echo "release builds need a stable compiler, see docs/security-advisories.md"
        exit 1 ;;
esac
step "unit and save tests"
cargo test --release --quiet
step "screen tests"
cargo test --release --quiet --features demo --target-dir target/demo -p hollow
step "build"
cargo build --release --quiet
cargo build --release --quiet -p hollow-core --examples
step "phrases against the official wallet and the Polyseed reference"
unshare -rn bash -c 'ip link set lo up; exec python3 -I tests/phrases.py "$@"' _ "$rig" "$bin/examples/phrases"
step "basic wallet flow on a private chain"
tests/chain.sh "$bin/examples/regtest" "$rig/core-wallets/basic" | grep -vE 'SPEND|RESTORE'
step "reliability on a private chain"
tests/chain.sh "$bin/examples/reliability" run "$rig/core-wallets/reliability"
if [ -x "$rig/compat/target/release/examples/regtest" ]; then
    step "wallets made by the previous version"
    tests/chain.sh tests/compat.sh "$rig/compat/target/release/examples/regtest" "$bin/examples/reliability" "$rig/core-wallets/compat"
fi

if command -v wine > /dev/null && rustup target list --installed | grep -q x86_64-pc-windows-gnu; then
    step "Windows build under Wine"
    export WINEPREFIX=$rig/wine/prefix WINEDEBUG=-all WINEDLLOVERRIDES="mscoree,mshtml="
    export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUNNER=wine
    unshare -rn cargo test --release --quiet --target x86_64-pc-windows-gnu -p hollow-core
    unshare -rn cargo test --release --quiet --target x86_64-pc-windows-gnu --features demo --target-dir target/demo -p hollow
    cargo build --release --quiet --target x86_64-pc-windows-gnu -p hollow
    cargo build --release --quiet --target x86_64-pc-windows-gnu -p hollow-core --example regtest
    tests/chain.sh wine target/x86_64-pc-windows-gnu/release/examples/regtest.exe "Z:$(echo "$rig/core-wallets/windows" | tr / '\\')" | grep -vE 'SPEND|RESTORE'
fi

step "crash while unlocked"
unshare -rn tests/crash.sh "$rig" "$bin/hollow" "$bin/examples/reliability" "$rig/core-wallets/reliability/wallets/alice.hollow"
printf '\nEVERYTHING PASSED\n'
