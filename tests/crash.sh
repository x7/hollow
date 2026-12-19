#!/bin/bash
set -e
rig=$1 app=$2 tool=$3 wallet=$4
work=$(mktemp -d "$rig/crash.XXXX")
mkdir -p "$work/home/wallets" "$work/cwd"
cp "$wallet" "$work/home/wallets/alice.hollow"
echo '{"nodes":{"mainnet":"http://127.0.0.1:9"}}' > "$work/home/settings.json"
"$tool" secrets "$wallet" > "$work/secrets"

xvfb=$(command -v Xvfb || echo "$HOME/sdk/gio-deps/root/usr/bin/Xvfb")
export DISPLAY=:78 LIBGL_ALWAYS_SOFTWARE=1 __EGL_VENDOR_LIBRARY_FILENAMES=/usr/share/glvnd/egl_vendor.d/50_mesa.json
unset WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS
LD_LIBRARY_PATH=$HOME/sdk/gio-deps/root/usr/lib/x86_64-linux-gnu "$xvfb" $DISPLAY -screen 0 1400x900x24 > /dev/null 2>&1 &
screen=$!
trap 'kill $screen' EXIT
sleep 2

cd "$work/cwd"
ulimit -c unlimited
RUST_LOG=trace RUST_BACKTRACE=full HOLLOW_HOME=$work/home "$app" > "$work/output.txt" 2>&1 &
pid=$!
sleep 5
xdotool windowfocus "$(xdotool search --name '^Hollow$' | tail -1)"
sleep 0.5
xdotool mousemove 560 234 click 1 sleep 0.5 type --delay 45 "$(head -1 "$work/secrets")"
xdotool key Return
sleep 5
[ -s "$work/home/recent.json" ] || { echo "crash check: the wallet did not unlock"; exit 1; }
kill -ABRT $pid
wait $pid 2> /dev/null || true
sleep 1

python3 -I - "$work" <<'P'
import pathlib, sys

work = pathlib.Path(sys.argv[1])
password, seed, spend, view, address = (work / 'secrets').read_text().split('\n')[:5]
known = [password, seed, spend, view, address]
needles = [k.encode() for k in known] + [bytes.fromhex(spend), bytes.fromhex(view)]
dumps = list((work / 'cwd').iterdir())
files = [p for p in work.rglob('*') if p.is_file() and p.name != 'secrets']
leaks = [p.name for p in files if any(n in p.read_bytes() for n in needles)]
output = (work / 'output.txt').stat().st_size
print(f'crash while unlocked: {len(files)} files searched, {len(dumps)} dumps, {output} bytes of output, leaks: {leaks or "none"}')
sys.exit(bool(dumps or leaks))
P
