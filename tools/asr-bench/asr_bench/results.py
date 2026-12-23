"""Saved runs (data/results/<id>.json), so comparisons can be reopened later."""

from __future__ import annotations

import datetime as dt
import json
from pathlib import Path

from . import paths


def new_id(kind: str) -> str:
    return f"{dt.datetime.now().strftime('%Y%m%d-%H%M%S')}-{kind}"


def _path(result_id: str) -> Path:
    p = (paths.RESULTS / f"{result_id}.json").resolve()
    if p.parent != paths.RESULTS.resolve():
        raise ValueError("bad result id")
    return p


def save(result: dict) -> None:
    _path(result["id"]).write_text(json.dumps(result, ensure_ascii=False, indent=1), encoding="utf-8")


def get(result_id: str) -> dict:
    return json.loads(_path(result_id).read_text(encoding="utf-8"))


def delete(result_id: str) -> None:
    _path(result_id).unlink(missing_ok=True)


def latest_model_stats() -> dict[str, dict]:
    """Per model, the numbers of the newest batch run that measured it (speed and memory on this PC)."""
    out: dict[str, dict] = {}
    for p in sorted(paths.RESULTS.glob("*-batch.json"), reverse=True):
        try:
            r = json.loads(p.read_text(encoding="utf-8"))
        except (OSError, json.JSONDecodeError):
            continue
        for m in r.get("models", []):
            s = m.get("summary")
            if m["id"] in out or not s or not s.get("rtf"):
                continue
            out[m["id"]] = {
                "rtf": s["rtf"],
                "cer": s.get("cer"),
                "peak_mem": m.get("peak_mem"),
                "load_s": m.get("load_s"),
                "created": r.get("created"),
                "use_gpu": bool(r.get("options", {}).get("use_gpu")) and m.get("engine") == "whisper_cpp",
                "threads": r.get("options", {}).get("threads"),
            }
    return out


def list_all() -> list[dict]:
    out = []
    for p in sorted(paths.RESULTS.glob("*.json"), reverse=True):
        try:
            r = json.loads(p.read_text(encoding="utf-8"))
        except (OSError, json.JSONDecodeError):
            continue
        if r.get("kind") == "batch":
            title = f"{len(r.get('models', []))} モデル × {len(r.get('clips', []))} 音声"
        else:
            title = f"{r.get('strategy_label', r.get('strategy', ''))}: {r.get('source_name', '')}"
        out.append({"id": r["id"], "kind": r.get("kind"), "created": r.get("created"), "title": title})
    return out
