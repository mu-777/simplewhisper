"""whisper.cpp through the app's own worker process (`simplewhisper --transcribe-worker`).

The worker is the app's executable, so results and speed match the app exactly (same
whisper.cpp, same parameters, same GPU backend). Protocol: src-tauri/src/transcribe/worker.rs.
"""

from __future__ import annotations

import functools
import json
import subprocess
import sys
from pathlib import Path

import numpy as np

from .. import catalog, paths
from .base import Engine, Segment

PREFIX = "@@simplewhisper-worker "
EXE = "simplewhisper.exe" if sys.platform == "win32" else "simplewhisper"


def candidate_exes() -> list[Path]:
    """Built apps, newest build kinds first. The Vulkan build lives in a short target dir (README)."""
    dirs = [Path("C:/swvkn/release"), Path("C:/swvkn/debug")] if sys.platform == "win32" else []
    dirs += [paths.REPO / "src-tauri" / "target" / "release", paths.REPO / "src-tauri" / "target" / "debug"]
    return [d / EXE for d in dirs if (d / EXE).exists()]


def _spawn(exe: str) -> subprocess.Popen:
    flags = subprocess.CREATE_NO_WINDOW if sys.platform == "win32" else 0
    return subprocess.Popen(
        [exe, "--transcribe-worker"],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL,
        creationflags=flags,
    )


def _read_response(proc: subprocess.Popen) -> dict:
    assert proc.stdout
    while True:
        line = proc.stdout.readline()
        if not line:
            raise RuntimeError("worker exited")
        text = line.decode("utf-8", "replace")
        if text.startswith(PREFIX):
            return json.loads(text[len(PREFIX) :])


@functools.cache
def backend_info(exe: str) -> dict | None:
    """GPU backends of a built app, or None if it is not a worker-capable build."""
    # A build from before the worker existed ignores the argument and opens the app window
    # instead, so give up after a while (and close it).
    proc = _spawn(exe)
    try:
        out, _ = proc.communicate(b'{"kind":"backend_info"}\n', timeout=30)
    except subprocess.TimeoutExpired:
        proc.kill()
        proc.communicate()
        return None
    for line in out.decode("utf-8", "replace").splitlines():
        if line.startswith(PREFIX):
            return json.loads(line[len(PREFIX) :]).get("backend_info")
    return None


PROBE_CACHE = paths.DATA / "workers.json"


def _probe(exe: Path) -> dict | None:
    """backend_info, remembered per build (path + mtime) so old builds do not cost 30 s each time."""
    try:
        cache = json.loads(PROBE_CACHE.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError):
        cache = {}
    key = f"{exe}|{exe.stat().st_mtime_ns}"
    if key not in cache:
        cache = {k: v for k, v in cache.items() if not k.startswith(f"{exe}|")}
        cache[key] = backend_info(str(exe))
        PROBE_CACHE.parent.mkdir(parents=True, exist_ok=True)
        PROBE_CACHE.write_text(json.dumps(cache, ensure_ascii=False, indent=1), encoding="utf-8")
    return cache[key]


@functools.cache
def workers() -> list[dict]:
    out = []
    for exe in candidate_exes():
        info = _probe(exe)
        if info is not None:
            out.append({"exe": str(exe), "gpu_backends": info.get("gpu_backends", []), "gpu_devices": info.get("gpu_devices", [])})
    return out


def default_worker() -> str | None:
    ws = workers()
    with_gpu = [w for w in ws if w["gpu_backends"]]
    return (with_gpu or ws or [{"exe": None}])[0]["exe"]


class WhisperCpp(Engine):
    proc: subprocess.Popen | None = None

    def load(self) -> None:
        exe = self.options.get("worker_exe") or default_worker()
        if not exe:
            raise RuntimeError("アプリのビルドが見つかりません(pnpm tauri dev / build で作る)")
        path = catalog.whisper_file(self.model)
        if path is None:
            raise RuntimeError("モデルがダウンロードされていません")
        self.model_path = str(path)
        self.proc = _spawn(exe)

    def transcribe(self, audio: np.ndarray, prompt: str | None = None) -> list[Segment]:
        assert self.proc and self.proc.stdin
        request = {
            "kind": "transcribe",
            "model_path": self.model_path,
            "use_gpu": bool(self.options.get("use_gpu", True)),
            "language": self.options.get("language", "ja"),
            "initial_prompt": prompt or None,
            "n_threads": int(self.options.get("threads", 4)),
            "samples": len(audio),
        }
        self.proc.stdin.write(json.dumps(request).encode() + b"\n")
        self.proc.stdin.write(np.asarray(audio, dtype="<f4").tobytes())
        self.proc.stdin.flush()
        resp = _read_response(self.proc)
        if "error" in resp:
            raise RuntimeError(resp["error"])
        return [{"start_ms": s["start_ms"], "end_ms": s["end_ms"], "text": s["text"]} for s in resp["transcript"]["segments"]]

    def close(self) -> None:
        if self.proc:
            try:
                self.proc.stdin.close()  # type: ignore[union-attr]
                self.proc.wait(timeout=10)
            except Exception:
                self.proc.kill()
            self.proc = None

    def child_pids(self) -> list[int]:
        return [self.proc.pid] if self.proc else []
