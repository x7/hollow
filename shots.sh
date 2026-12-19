#!/bin/bash
set -e
cd "$(dirname "$0")"
cargo build --release --features demo --target-dir target/demo
raw=$(mktemp -d)
mkdir -p screenshots
HOLLOW_SHOTS=$raw LIBGL_ALWAYS_SOFTWARE=1 target/demo/release/hollow
python3 -I - "$raw" screenshots <<'PY'
import glob, os, re, sys
from PIL import Image
for path in glob.glob(sys.argv[1] + '/*.rgba'):
    name, width, height = re.match(r'(.*)\.(\d+)x(\d+)\.rgba', os.path.basename(path)).groups()
    Image.frombytes('RGBA', (int(width), int(height)), open(path, 'rb').read()).convert('RGB').save(f'{sys.argv[2]}/{name}.png')
PY
rm -r "$raw"
