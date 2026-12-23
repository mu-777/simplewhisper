"""Where the bench keeps its data, and where the app keeps its own (read-only for us)."""

import os
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
REPO = ROOT.parent.parent
STATIC = ROOT / "static"

DATA = ROOT / "data"
MODELS = DATA / "models"
CLIPS = DATA / "clips"
RESULTS = DATA / "results"

APP_ID = "com.simplewhisper.desktop"


def app_data_dir() -> Path:
    if sys.platform == "win32":
        return Path(os.environ.get("APPDATA", Path.home() / "AppData" / "Roaming")) / APP_ID
    if sys.platform == "darwin":
        return Path.home() / "Library" / "Application Support" / APP_ID
    return Path(os.environ.get("XDG_DATA_HOME", Path.home() / ".local" / "share")) / APP_ID


APP_MODELS = app_data_dir() / "models"
APP_HISTORY = app_data_dir() / "history"


def ensure_dirs() -> None:
    for d in (MODELS, CLIPS, RESULTS):
        d.mkdir(parents=True, exist_ok=True)
