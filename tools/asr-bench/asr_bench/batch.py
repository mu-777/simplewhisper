"""Batch mode: every chosen model transcribes every chosen clip in one go (as the app does after
the user stops recording). Models run one at a time, each in a fresh process."""

from __future__ import annotations

import datetime as dt
import threading
import traceback

from . import clips, metrics, results
from .catalog import BY_ID
from .host import Host


class Job:
    def __init__(self, clip_ids: list[str], model_ids: list[str], options: dict):
        self.clip_ids = clip_ids
        self.model_ids = model_ids
        self.options = options
        self.total = len(clip_ids) * len(model_ids)
        self.done = 0
        self.stage = ""
        self.status = "running"  # running | done | cancelled | error
        self.error: str | None = None
        self.cancelled = threading.Event()
        self.result: dict = {}
        self.host: Host | None = None

    def snapshot(self) -> dict:
        return {
            "status": self.status,
            "done": self.done,
            "total": self.total,
            "stage": self.stage,
            "error": self.error,
            "result": self.result,
        }

    def cancel(self) -> None:
        self.cancelled.set()

    def run(self) -> None:
        try:
            self._run()
            self.status = "cancelled" if self.cancelled.is_set() else "done"
        except Exception:
            self.status = "error"
            self.error = traceback.format_exc()
        finally:
            if self.result.get("models"):
                results.save(self.result)

    def _run(self) -> None:
        clip_meta = [clips.get(c) for c in self.clip_ids]
        audios = {c["id"]: clips.load_audio(c["id"]) for c in clip_meta}
        self.result = {
            "id": results.new_id("batch"),
            "kind": "batch",
            "created": dt.datetime.now().isoformat(timespec="seconds"),
            "options": self.options,
            "clips": [{k: c[k] for k in ("id", "name", "seconds", "reference")} for c in clip_meta],
            "models": [],
        }
        for model_id in self.model_ids:
            if self.cancelled.is_set():
                return
            model = BY_ID[model_id]
            entry: dict = {"id": model.id, "label": model.label, "engine": model.engine, "runs": []}
            self.result["models"].append(entry)
            self.stage = f"{model.label} を読み込み中"
            host = Host(model, self.options)
            try:
                host.start()
            except Exception as e:
                entry["error"] = str(e)
                self.done += len(clip_meta)
                continue
            entry["load_s"] = host.load_s
            try:
                for clip in clip_meta:
                    if self.cancelled.is_set():
                        return
                    self.stage = f"{model.label}: {clip['name']}"
                    run: dict = {"clip_id": clip["id"]}
                    try:
                        call = host.transcribe(audios[clip["id"]])
                        run.update(
                            text=call.text,
                            segments=call.segments,
                            wall_s=call.wall_s,
                            cpu_s=call.cpu_s,
                            rtf=call.wall_s / call.audio_s if call.audio_s else None,
                        )
                        if clip["reference"].strip():
                            run["score"] = metrics.cer(clip["reference"], call.text)
                    except Exception as e:
                        run["error"] = str(e)
                    entry["runs"].append(run)
                    self.done += 1
            finally:
                entry["base_mem"] = host.base_mem
                entry["peak_mem"] = host.peak_mem
                host.close()
            entry["summary"] = summarize(entry["runs"], {c["id"]: c["seconds"] for c in clip_meta})


def summarize(runs: list[dict], seconds: dict[str, float]) -> dict:
    ok = [r for r in runs if "wall_s" in r]
    audio = sum(seconds[r["clip_id"]] for r in ok)
    wall = sum(r["wall_s"] for r in ok)
    scored = [r["score"] for r in ok if "score" in r]
    chars = sum(s["ref_chars"] for s in scored)
    return {
        "audio_s": audio,
        "wall_s": wall,
        "cpu_s": sum(r["cpu_s"] for r in ok),
        "rtf": wall / audio if audio else None,
        # Character-weighted over all clips, so long clips count for more.
        "cer": sum(s["errors"] for s in scored) / chars if chars else None,
        "errors": len(runs) - len(ok),
    }
