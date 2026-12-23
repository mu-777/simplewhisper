"""Test recordings ("clips"): 16 kHz mono WAV plus a name and the correct text (reference).

data/clips/<id>/audio.wav and meta.json. Reference text is what CER is measured against.
"""

from __future__ import annotations

import datetime as dt
import json
import shutil
import subprocess
import tempfile
from pathlib import Path

import numpy as np

from . import audio as A
from . import paths


def _new_id() -> str:
    return dt.datetime.now().strftime("%Y%m%d-%H%M%S-%f")[:-3]


def _dir(clip_id: str) -> Path:
    d = (paths.CLIPS / clip_id).resolve()
    if d.parent != paths.CLIPS.resolve():
        raise ValueError("bad clip id")
    return d


def audio_path(clip_id: str) -> Path:
    return _dir(clip_id) / "audio.wav"


def get(clip_id: str) -> dict:
    return json.loads((_dir(clip_id) / "meta.json").read_text(encoding="utf-8"))


def load_audio(clip_id: str) -> np.ndarray:
    return A.load(audio_path(clip_id))


def list_all() -> list[dict]:
    out = []
    for meta in sorted(paths.CLIPS.glob("*/meta.json")):
        try:
            out.append(json.loads(meta.read_text(encoding="utf-8")))
        except (OSError, json.JSONDecodeError):
            continue
    return out


def _write_meta(meta: dict) -> dict:
    (_dir(meta["id"]) / "meta.json").write_text(json.dumps(meta, ensure_ascii=False, indent=2), encoding="utf-8")
    return meta


def create(samples: np.ndarray, name: str, reference: str = "", source: str = "") -> dict:
    clip_id = _new_id()
    A.save(audio_path(clip_id), samples)
    return _write_meta(
        {
            "id": clip_id,
            "name": name or clip_id,
            "reference": reference,
            "seconds": round(A.seconds(samples), 2),
            "source": source,
            "created": dt.datetime.now().isoformat(timespec="seconds"),
        }
    )


def create_from_file(data: bytes, filename: str, name: str, reference: str = "") -> dict:
    """Any format libsndfile reads; others (m4a, mp4...) through ffmpeg when it is installed."""
    suffix = Path(filename).suffix or ".bin"
    with tempfile.TemporaryDirectory() as tmp:
        src = Path(tmp) / ("input" + suffix)
        src.write_bytes(data)
        try:
            samples = A.load(src)
        except Exception:
            if not shutil.which("ffmpeg"):
                raise ValueError("この形式は読めません(ffmpeg を入れると読めます)") from None
            wav = Path(tmp) / "converted.wav"
            subprocess.run(
                ["ffmpeg", "-nostdin", "-loglevel", "error", "-i", str(src), "-ac", "1", "-ar", "16000", str(wav)],
                check=True,
            )
            samples = A.load(wav)
    return create(samples, name or Path(filename).stem, reference, source=f"file:{filename}")


def update(clip_id: str, name: str | None = None, reference: str | None = None) -> dict:
    meta = get(clip_id)
    if name is not None:
        meta["name"] = name
    if reference is not None:
        meta["reference"] = reference
    return _write_meta(meta)


def delete(clip_id: str) -> None:
    shutil.rmtree(_dir(clip_id))


# --- the app's own recordings (history) ---------------------------------------------------


def app_history() -> list[dict]:
    """Recordings the app saved, newest first, with the app's own text (a starting point for the
    reference; it has the app's mistakes, so fix it by hand)."""
    out = []
    if not paths.APP_HISTORY.exists():
        return out
    imported = {c.get("source") for c in list_all()}
    for entry in sorted(paths.APP_HISTORY.glob("*/entry.json"), reverse=True):
        if not (entry.parent / "audio.wav").exists():
            continue
        try:
            e = json.loads(entry.read_text(encoding="utf-8"))
        except (OSError, json.JSONDecodeError):
            continue
        out.append(
            {
                "id": e.get("id", entry.parent.name),
                "created_at": e.get("created_at", ""),
                "seconds": round(e.get("duration_ms", 0) / 1000, 1),
                "device": e.get("device_name", ""),
                "model": e.get("model", ""),
                "text": e.get("text", ""),
                "imported": f"app:{entry.parent.name}" in imported,
            }
        )
    return out


def import_app(entry_id: str) -> dict:
    d = (paths.APP_HISTORY / entry_id).resolve()
    if d.parent != paths.APP_HISTORY.resolve():
        raise ValueError("bad history id")
    e = json.loads((d / "entry.json").read_text(encoding="utf-8"))
    samples = A.load(d / "audio.wav")
    return create(samples, f"アプリ {entry_id}", e.get("text", ""), source=f"app:{entry_id}")
