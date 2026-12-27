"""Rebuild a Studio export that was printed to Studio's log instead of sent to update.py.

    python tools/export_from_log.py <Studio log> prod|test <raw.json>
    python tools/update.py prod|test --raw <raw.json>

Studio can refuse a script's requests to this computer, so the exporter's JSON is printed in
numbered pieces (zstd, then base64), which Studio also writes to %LOCALAPPDATA%\\Roblox\\logs:

    RSX|<target>|begin|<pieces>|<base64 length>|<JSON length>|
    RSX|<target>|<piece number>|<base64>|

Needs the zstandard package. Nothing is written unless every piece arrived.
"""
from __future__ import annotations

import base64
import re
import sys
from pathlib import Path

import zstandard


def rebuild(log: str, target: str) -> bytes:
    """Return the JSON of the last export of `target` in the log's text."""
    starts = list(re.finditer(rf"RSX\|{target}\|begin\|(\d+)\|(\d+)\|(\d+)\|", log))
    if not starts:
        raise SystemExit(f"No {target} export in that log.")
    total, packed_size, size = map(int, starts[-1].groups())
    found = re.findall(rf"RSX\|{target}\|(\d+)\|([A-Za-z0-9+/=]+)\|", log[starts[-1].end():])
    pieces = {int(number): text for number, text in found}
    packed = "".join(pieces.get(i, "") for i in range(1, total + 1))
    if len(packed) != packed_size:
        raise SystemExit(f"The export is incomplete: {len(pieces)} of {total} pieces.")
    raw = zstandard.ZstdDecompressor().decompress(base64.b64decode(packed), max_output_size=size)
    if len(raw) != size:
        raise SystemExit(f"The export is damaged: {len(raw)} bytes, not {size}.")
    return raw


if __name__ == "__main__":
    if len(sys.argv) != 4 or sys.argv[2] not in {"prod", "test"}:
        raise SystemExit(__doc__)
    log_file, wanted, out_file = sys.argv[1:]
    Path(out_file).write_bytes(rebuild(Path(log_file).read_text(encoding="utf-8", errors="replace"), wanted))
