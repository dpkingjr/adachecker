#!/usr/bin/env bash
# Build assets/windows/adachecker.ico (the Windows .exe icon) from the same artwork as the
# macOS icon. Run on macOS (uses sips); the .ico is committed, so Windows builds don't need it.
set -euo pipefail
cd "$(dirname "$0")/.."
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
python3 -I macos/make_icon.py "$WORK/icon_1024.png"
SIZES="16 24 32 48 64 128 256"
for s in $SIZES; do
    sips -z "$s" "$s" "$WORK/icon_1024.png" --out "$WORK/icon_$s.png" >/dev/null
done
python3 -I - "$WORK" assets/windows/adachecker.ico $SIZES <<'PY'
# An .ico holding PNG images (supported since Windows Vista).
import struct, sys
work, out, sizes = sys.argv[1], sys.argv[2], [int(s) for s in sys.argv[3:]]
images = [open(f"{work}/icon_{s}.png", "rb").read() for s in sizes]
header = struct.pack("<HHH", 0, 1, len(images))
offset = 6 + 16 * len(images)
entries = b""
for s, data in zip(sizes, images):
    dim = 0 if s >= 256 else s  # 0 means 256
    entries += struct.pack("<BBBBHHII", dim, dim, 0, 0, 1, 32, len(data), offset)
    offset += len(data)
with open(out, "wb") as f:
    f.write(header + entries + b"".join(images))
PY
echo "Wrote assets/windows/adachecker.ico"
