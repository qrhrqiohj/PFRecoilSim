"""The game versions' data files (the live game and the test place) and which one Settings picked."""
from __future__ import annotations

import gzip
import json
from pathlib import Path

DATA_DIR = Path(__file__).resolve().parent.parent / "data"

# Game versions: the live game (UpdateProd.bat) and the test place (UpdateTest.bat)
SOURCES = {"prod": DATA_DIR, "test": DATA_DIR / "test"}
SOURCE_FILE = DATA_DIR / "source.json"


def source_paths(source):
    """(game data, models) files of a game version."""
    d = SOURCES.get(source, DATA_DIR)
    return d / "game_data.json.gz", d / "models.json.gz"


def read_source():
    """The game version picked in Settings (default: the live game)."""
    try:
        s = json.loads(SOURCE_FILE.read_text(encoding="utf-8")).get("source")
    except (OSError, ValueError, AttributeError):
        s = None
    return s if s in SOURCES else "prod"


def write_source(source):
    try:
        SOURCE_FILE.write_text(json.dumps({"source": source}), encoding="utf-8")
    except OSError:
        pass


def source_info(source):
    """When a game version's data was exported, and from which place."""
    path = source_paths(source)[0]
    if not path.exists():
        return {"available": False}
    info = {"available": True}
    try:
        # the header fields come first in the file: read just the start
        with gzip.open(path, "rt", encoding="utf-8") as f:
            head = f.read(600)
        for k in ("exportedAt", "source"):
            i = head.find(f'"{k}":"')
            if i >= 0:
                j = head.find('"', i + len(k) + 4)
                info[k] = head[i + len(k) + 4:j]
    except OSError:
        pass
    return info
