"""Runs one engine in its own process, so each model's CPU time and memory can be measured apart
(and two models of a two-pass strategy really run side by side, as two apps would).

Calls are blocking; use them from a thread (asyncio.to_thread) in the server.
"""

from __future__ import annotations

import contextlib
import multiprocessing as mp
import threading
import time
import traceback
from dataclasses import dataclass

import numpy as np
import psutil

from . import audio as A
from .catalog import BY_ID, Model


def _child(conn, model_id: str, options: dict) -> None:
    from . import engines

    try:
        engine = engines.create(BY_ID[model_id], options)
        t = time.perf_counter()
        engine.load()
        # The first inference is slower (allocations, GPU kernels); keep it out of the timings.
        engine.transcribe(np.zeros(A.RATE * 2, dtype=np.float32))
        conn.send(("ok", {"load_s": time.perf_counter() - t, "child_pids": engine.child_pids()}))
    except Exception:
        conn.send(("error", traceback.format_exc()))
        return
    while True:
        try:
            msg = conn.recv()
        except EOFError:
            break
        if msg is None:
            break
        audio, prompt = msg
        try:
            t = time.perf_counter()
            segs = engine.transcribe(audio, prompt)
            conn.send(("ok", {"segments": segs, "wall_s": time.perf_counter() - t}))
        except Exception:
            conn.send(("error", traceback.format_exc()))
    engine.close()


@dataclass
class Call:
    segments: list[dict]
    wall_s: float
    cpu_s: float  # CPU time of the host and its children (all cores summed)
    audio_s: float

    @property
    def text(self) -> str:
        return join_texts(s["text"] for s in self.segments)


def join_texts(parts) -> str:
    """Like the app's join_segments: a space only between two Latin words."""
    out = ""
    for p in parts:
        p = p.strip()
        if not p:
            continue
        if out and (out[-1].isascii() and out[-1].isalnum()) and p[0].isascii() and p[0].isalnum():
            out += " "
        out += p
    return out


class Host:
    def __init__(self, model: Model, options: dict):
        self.model = model
        self.options = dict(options)
        if model.engine == "whisper_cpp" and not self.options.get("worker_exe"):
            from .engines.whisper_cpp import default_worker

            self.options["worker_exe"] = default_worker()
        self.lock = threading.Lock()
        self.proc: mp.Process | None = None
        self.load_s = 0.0
        self.peak_mem = 0  # bytes, host process tree
        self.base_mem = 0  # after loading

    def start(self) -> None:
        ctx = mp.get_context("spawn")
        self.conn, child = ctx.Pipe()
        self.proc = ctx.Process(target=_child, args=(child, self.model.id, self.options), daemon=True)
        self.proc.start()
        self._tree = [psutil.Process(self.proc.pid)]
        status, info = self.conn.recv()
        if status != "ok":
            self.close()
            raise RuntimeError(f"{self.model.label} を読み込めません:\n{info}")
        self.load_s = info["load_s"]
        for pid in info["child_pids"]:
            try:
                self._tree.append(psutil.Process(pid))
            except psutil.Error:
                pass
        self.base_mem = self.memory()
        self.peak_mem = max(self.peak_mem, self.peak_memory(), self.base_mem)

    def transcribe(self, audio: np.ndarray, prompt: str | None = None) -> Call:
        """One call; audio longer than the model takes is cut at quiet points and joined."""
        with self.lock:
            cpu0 = self.cpu_time()
            segs, wall = [], 0.0
            for lo, hi in A.split_long(audio, self.options.get("max_seconds") or self.model.max_seconds):
                self.conn.send((audio[lo:hi], prompt))
                status, info = self.conn.recv()
                if status != "ok":
                    raise RuntimeError(info)
                off = lo * 1000 // A.RATE
                segs += [{**s, "start_ms": s["start_ms"] + off, "end_ms": s["end_ms"] + off} for s in info["segments"]]
                wall += info["wall_s"]
            self.peak_mem = max(self.peak_mem, self.peak_memory())
            return Call(segs, wall, self.cpu_time() - cpu0, len(audio) / A.RATE)

    # --- measurements (whole process tree: the host and, for whisper.cpp, the app's worker) ---

    def cpu_time(self) -> float:
        total = 0.0
        for p in self._tree:
            try:
                t = p.cpu_times()
                total += t.user + t.system
            except psutil.Error:
                pass
        return total

    def memory(self) -> int:
        total = 0
        for p in self._tree:
            try:
                total += p.memory_info().rss
            except psutil.Error:
                pass
        return total

    def peak_memory(self) -> int:
        """Peak working set where the OS keeps it (Windows); else the current size."""
        total = 0
        for p in self._tree:
            try:
                m = p.memory_info()
                total += getattr(m, "peak_wset", m.rss)
            except psutil.Error:
                pass
        return total

    def pids(self) -> list[int]:
        return [p.pid for p in self._tree]

    def close(self) -> None:
        if self.proc and self.proc.is_alive():
            with contextlib.suppress(OSError, EOFError):  # the child may already be gone
                self.conn.send(None)
                self.proc.join(timeout=10)
            if self.proc.is_alive():
                self.proc.kill()
        self.proc = None


class TreeSampler:
    """Samples CPU use (% of one core, summed) and memory of a set of hosts while it runs."""

    def __init__(self, hosts: list[Host], interval: float = 0.5):
        self.hosts = hosts
        self.interval = interval
        self.samples: list[tuple[float, float, int]] = []  # (t, cpu %, bytes)
        self._stop = threading.Event()
        self._thread = threading.Thread(target=self._run, daemon=True)

    def start(self) -> None:
        self._thread.start()

    def _run(self) -> None:
        t0 = time.perf_counter()
        last_t, last_cpu = t0, sum(h.cpu_time() for h in self.hosts)
        while not self._stop.wait(self.interval):
            now = time.perf_counter()
            cpu = sum(h.cpu_time() for h in self.hosts)
            mem = sum(h.memory() for h in self.hosts)
            self.samples.append((now - t0, 100 * (cpu - last_cpu) / (now - last_t), mem))
            last_t, last_cpu = now, cpu

    def latest(self) -> tuple[float, int]:
        return (self.samples[-1][1], self.samples[-1][2]) if self.samples else (0.0, 0)

    def stop(self) -> dict:
        self._stop.set()
        self._thread.join(timeout=2)
        cpus = [s[1] for s in self.samples]
        mems = [s[2] for s in self.samples]
        return {
            "cpu_avg_pct": float(np.mean(cpus)) if cpus else 0.0,
            "cpu_max_pct": float(np.max(cpus)) if cpus else 0.0,
            "mem_max": int(max(mems)) if mems else 0,
            "cores": psutil.cpu_count() or 1,
        }
