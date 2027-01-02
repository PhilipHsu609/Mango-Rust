#!/usr/bin/env bash
# Starts Mango on port 9096 with a small library, for the iPhone tests.
# Expects `cargo build` to have run. Log in as reader / password1.
# `stop` stops it; `start` starts it again with what is there.
set -euo pipefail
cd "$(dirname "$0")/.."
work=$PWD/ios/test-server

start() {
  nohup target/debug/mango-rust --config "$work/config.yml" >> "$work/log" 2>&1 &
  for _ in $(seq 60); do
    curl -sf -o /dev/null http://127.0.0.1:9096/login && exit 0
    sleep 0.5
  done
  cat "$work/log"
  exit 1
}
if [ "${1-}" = stop ]; then
  pkill -f "$work/config.yml"
  exit
fi
[ "${1-}" = start ] && start

rm -rf "$work"
mkdir -p "$work"
python3 - "$work/library" <<'PY'
import os, struct, sys, zipfile, zlib

def png(width, height, page, hue):
    """A gradient with as many bars as the page number."""
    rows = bytearray()
    for y in range(height):
        shade = 255 - y * 150 // height
        back = bytes(shade * part // 255 for part in hue)
        bar = 60 <= y % 80 < 80 and y // 80 < page
        rows += b"\0" + (b"\x18\x18\x25" * (width // 2) + back * (width - width // 2) if bar else back * width)
    chunk = lambda kind, data: struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    header = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"IDAT", zlib.compress(bytes(rows))) + chunk(b"IEND", b"")

def book(title, name, pages, hue):
    folder = os.path.join(sys.argv[1], title)
    os.makedirs(folder, exist_ok=True)
    with zipfile.ZipFile(os.path.join(folder, name + ".zip"), "w") as file:
        for page in range(1, pages + 1):
            width = 1600 if page == 4 else 800  # page 4 is a double page
            file.writestr(f"{page:03}.png", png(width, 1160, page, hue))

book("Blue Kettle", "[Blue Kettle] Letters Never Sent [English]", 12, (150, 190, 250))
book("Blue Kettle", "[Blue Kettle] Midnight Laundry [English]", 4, (240, 180, 210))
book("Tanuki Post", "Snowed In", 3, (180, 230, 190))
book("Velvet Museum", "[Night Club (Moss Garden)] Lost Book", 2, (200, 200, 120))
for number, name in enumerate(["Copper Radio", "Harbor Train", "Moss Garden", "Paper Rabbit", "Velvet Museum"]):
    for volume in range(1, number + 2):
        book(name, f"Vol. {volume}", 2, (250 - 30 * number, 160 + 15 * number, 120 + 25 * number))
open(os.path.join(sys.argv[1], "Copper Radio", "Broken.zip"), "wb").write(b"no archive")
PY
cat > "$work/config.yml" <<CONFIG
host: 127.0.0.1
port: 9096
library_path: $work/library
db_path: $work/mango.db
library_cache_path: $work/library.cache
upload_path: $work/uploads
session_secret: test
thumbnail_generation_interval_hours: 0
CONFIG
target/debug/mango-rust --config "$work/config.yml" admin user add -u reader -p password1 -a
start
