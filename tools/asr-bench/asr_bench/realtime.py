"""Realtime mode: audio arrives over time (a clip played at 1x, or the browser's microphone) and a
strategy decides what to transcribe when. Text is shown as committed (final) + tentative.

To add a strategy: subclass Strategy, give it `id`, `label`, `roles` and `params`, and add it to
STRATEGIES. Each role gets its own model (and its own process), so the cost of running two
models at once shows up in the measurements.
"""

from __future__ import annotations

import asyncio
import datetime as dt
import time
from collections.abc import Awaitable, Callable
from dataclasses import dataclass

import numpy as np

from . import audio as A
from . import clips, metrics, results
from .catalog import BY_ID
from .host import Call, Host, TreeSampler, join_texts

RATE = A.RATE
# Like the app (session.rs MIN_VOICED_MS): do not transcribe near-silence, Whisper invents
# stock phrases from it.
MIN_VOICED_S = 0.3


@dataclass
class Param:
    id: str
    label: str
    default: float | bool
    min: float = 0
    max: float = 60
    step: float = 0.5
    unit: str = "秒"
    help: str = ""


# --- audio arriving over time --------------------------------------------------------------


class Source:
    def __init__(self) -> None:
        self.audio = np.zeros(0, dtype=np.float32)
        self.avail = 0  # samples that have "arrived"
        self.finished = False
        self.t0 = 0.0

    def start(self) -> None:
        self.t0 = time.perf_counter()

    def update(self) -> None:
        pass

    def now_s(self) -> float:
        return time.perf_counter() - self.t0


class ClipSource(Source):
    """A recording replayed at real speed."""

    def __init__(self, samples: np.ndarray) -> None:
        super().__init__()
        self.audio = samples

    def update(self) -> None:
        self.avail = min(len(self.audio), int(self.now_s() * RATE))
        self.finished = self.avail >= len(self.audio)


class MicSource(Source):
    """Float32 16 kHz chunks pushed from the browser."""

    def __init__(self) -> None:
        super().__init__()
        self._chunks: list[np.ndarray] = []

    def push(self, chunk: np.ndarray) -> None:
        self._chunks.append(chunk)

    def update(self) -> None:
        if self._chunks:
            self.audio = np.concatenate([self.audio, *self._chunks])
            self._chunks.clear()
        self.avail = len(self.audio)


# --- one model doing calls -----------------------------------------------------------------


class Runner:
    """One role's model. At most one call in flight: a tick that finds it busy is counted as skipped."""

    def __init__(self, role: str, host: Host, session: Session) -> None:
        self.role = role
        self.host = host
        self.session = session
        self.busy = False
        self.calls: list[dict] = []
        self.skipped_busy = 0
        self.skipped_silent = 0
        self._task: asyncio.Task | None = None

    def submit(self, start: int, end: int, on_result: Callable[[Call, int, int], None], prompt: str | None = None) -> bool:
        if self.busy:
            self.skipped_busy += 1
            return False
        chunk = self.session.source.audio[start:end]
        if A.voiced_seconds(chunk) < MIN_VOICED_S:
            self.skipped_silent += 1
            on_result(Call([], 0.0, 0.0, len(chunk) / RATE), start, end)
            return True
        self.busy = True
        self._task = asyncio.create_task(self._run(chunk, start, end, on_result, prompt))
        return True

    async def _run(self, chunk, start, end, on_result, prompt) -> None:
        submitted = self.session.source.now_s()
        try:
            call = await asyncio.to_thread(self.host.transcribe, chunk, prompt)
        except Exception as e:
            self.busy = False
            await self.session.send({"type": "error", "message": f"{self.role}: {e}"})
            return
        src = self.session.source
        src.update()
        record = {
            "role": self.role,
            "submitted_s": round(submitted, 3),
            "done_s": round(src.now_s(), 3),
            "start_s": start / RATE,
            "end_s": end / RATE,
            "wall_s": call.wall_s,
            "cpu_s": call.cpu_s,
            # How far behind the newest audio this text is when it appears (audio arrives in real
            # time, so the clock since the start is also the audio position).
            "lag_s": max(0.0, src.now_s() - end / RATE),
            "text": call.text,
        }
        self.calls.append(record)
        self.busy = False
        on_result(call, start, end)
        await self.session.send({"type": "call", **record})
        await self.session.publish()

    async def idle(self) -> None:
        while self.busy:
            await asyncio.sleep(0.02)

    def summary(self) -> dict:
        walls = [c["wall_s"] for c in self.calls]
        lags = [c["lag_s"] for c in self.calls]
        audio_s = sum(c["end_s"] - c["start_s"] for c in self.calls)
        return {
            "model": self.host.model.id,
            "label": self.host.model.label,
            "load_s": self.host.load_s,
            "calls": len(self.calls),
            "skipped_busy": self.skipped_busy,
            "skipped_silent": self.skipped_silent,
            "wall_avg_s": float(np.mean(walls)) if walls else None,
            "wall_max_s": float(np.max(walls)) if walls else None,
            "lag_avg_s": float(np.mean(lags)) if lags else None,
            "lag_max_s": float(np.max(lags)) if lags else None,
            "cpu_s": sum(c["cpu_s"] for c in self.calls),
            "audio_processed_s": audio_s,
            "peak_mem": self.host.peak_mem,
        }


# --- strategies ----------------------------------------------------------------------------


class Strategy:
    id = ""
    label = ""
    description = ""
    roles: list[tuple[str, str]] = []  # (role id, label)
    params: list[Param] = []

    def __init__(self, session: Session, params: dict, runners: dict[str, Runner]) -> None:
        self.s = session
        self.p = {**{p.id: p.default for p in self.params}, **params}
        self.r = runners
        self.committed_text = ""
        self.tentative = ""

    def tick(self) -> None:
        """Called every 50 ms while audio arrives."""

    async def finish(self) -> None:
        """Audio ended: commit everything."""

    @classmethod
    def describe(cls) -> dict:
        return {
            "id": cls.id,
            "label": cls.label,
            "description": cls.description,
            "roles": [{"id": r, "label": label} for r, label in cls.roles],
            "params": [p.__dict__ for p in cls.params],
        }


class Interval(Strategy):
    id = "interval"
    label = "一定間隔で認識し直す(今のアプリのライブ方式)"
    description = (
        "数秒ごとに、まだ確定していない音声をまるごと認識し直して表示する。たまってきたら最後の区間を残して確定する。"
        "1 つのモデルで動く。src-tauri/src/session.rs の spawn_live と同じ動き"
    )
    roles = [("model", "認識")]
    params = [
        Param("interval_s", "認識の間隔", 2.0, 0.5, 10, 0.5, help="結果が出てから次の認識を始めるまで"),
        Param("commit_after_s", "確定する長さ", 20.0, 5, 60, 1, help="未確定の音声がこれより長くなったら、最後の区間を残して確定"),
    ]

    def __init__(self, *a) -> None:
        super().__init__(*a)
        self.committed = 0
        self.next_at = 0.0

    def tick(self) -> None:
        src, runner = self.s.source, self.r["model"]
        if runner.busy or src.now_s() < self.next_at or src.avail - self.committed < RATE:
            return
        runner.submit(self.committed, src.avail, self._on_result)

    def _on_result(self, call: Call, start: int, end: int) -> None:
        segs = call.segments
        window_s = (end - start) / RATE
        tentative_from = 0
        if window_s > self.p["commit_after_s"] and len(segs) >= 2:
            keep = len(segs) - 1
            self.committed_text = join_texts([self.committed_text, *(s["text"] for s in segs[:keep])])
            self.committed = start + segs[keep - 1]["end_ms"] * RATE // 1000
            tentative_from = keep
        elif window_s > self.p["commit_after_s"] * 1.5:
            # The model gave no segment boundaries (one segment): commit it whole.
            self.committed_text = join_texts([self.committed_text, call.text])
            self.committed = end
            tentative_from = len(segs)
        self.tentative = join_texts(s["text"] for s in segs[tentative_from:])
        self.next_at = self.s.source.now_s() + self.p["interval_s"]

    async def finish(self) -> None:
        runner = self.r["model"]
        await runner.idle()
        total = len(self.s.source.audio)
        if total - self.committed > RATE // 10:
            done = asyncio.Event()

            def on_final(call: Call, start: int, end: int) -> None:
                self.committed_text = join_texts([self.committed_text, call.text])
                self.committed = end
                self.tentative = ""
                done.set()

            runner.submit(self.committed, total, on_final)
            await done.wait()
        self.tentative = ""


class TwoPass(Strategy):
    id = "two_pass"
    label = "2 段(速いモデルで仮表示 → 精度の高いモデルで確定)"
    description = (
        "速報役のモデルが短い間隔で未確定部分を認識して仮表示し、確定役のモデルが数秒ごとに静かな所で区切って認識し直し、"
        "仮表示を置き換えて確定する。2 つのモデルが別プロセスで同時に動く"
    )
    roles = [("fast", "速報(仮表示)"), ("accurate", "確定")]
    params = [
        Param("fast_interval_s", "速報の間隔", 1.0, 0.3, 10, 0.1),
        Param("accurate_interval_s", "確定の間隔", 5.0, 1, 30, 0.5, help="未確定の音声がこれだけたまったら確定役に回す"),
        Param(
            "cut_search_s",
            "区切りを探す幅",
            2.5,
            0,
            10,
            0.25,
            help="手前この範囲で一番静かな所(息継ぎ)で切る。狭いと単語の途中で切れて、前後で同じ語が重なる",
        ),
        Param("fast_max_window_s", "速報が見る最大の長さ", 30.0, 5, 60, 1, help="確定が遅れても速報が重くなりすぎないように"),
        Param("context_prompt", "確定済みの文をヒントに渡す(Whisper のみ)", False, unit="", step=0),
    ]

    def __init__(self, *a) -> None:
        super().__init__(*a)
        self.committed = 0  # end of committed audio
        self.cursor = 0  # end of audio handed to the accurate model
        self.fast_next = 0.0

    def tick(self) -> None:
        src = self.s.source
        fast, acc = self.r["fast"], self.r["accurate"]
        now = src.now_s()
        if not acc.busy and src.avail - self.cursor >= self.p["accurate_interval_s"] * RATE:
            cut = A.quietest_point(src.audio[: src.avail], src.avail - int(self.p["cut_search_s"] * RATE), src.avail)
            prompt = self.committed_text[-100:] if self.p["context_prompt"] else None
            if acc.submit(self.cursor, cut, self._on_accurate, prompt):
                self.cursor = cut
        if now >= self.fast_next and src.avail - self.committed >= RATE // 2:
            start = max(self.committed, src.avail - int(self.p["fast_max_window_s"] * RATE))
            fast.submit(start, src.avail, self._on_fast)  # counted as skipped when still busy
            self.fast_next = now + self.p["fast_interval_s"]

    def _on_fast(self, call: Call, start: int, end: int) -> None:
        if start < self.committed:
            return  # the accurate model committed part of this meanwhile; the next call redoes it
        self.tentative = call.text

    def _on_accurate(self, call: Call, start: int, end: int) -> None:
        self.committed_text = join_texts([self.committed_text, call.text])
        self.committed = end
        self.tentative = ""  # it covered the audio just committed; the next fast call refills it

    async def finish(self) -> None:
        fast, acc = self.r["fast"], self.r["accurate"]
        await fast.idle()
        await acc.idle()
        total = len(self.s.source.audio)
        if total - self.cursor > RATE // 10:
            done = asyncio.Event()

            def on_final(call: Call, start: int, end: int) -> None:
                self._on_accurate(call, start, end)
                done.set()

            acc.submit(self.cursor, total, on_final)
            self.cursor = total
            await done.wait()
        self.tentative = ""


STRATEGIES: dict[str, type[Strategy]] = {s.id: s for s in (Interval, TwoPass)}


# --- a run ---------------------------------------------------------------------------------


class Session:
    def __init__(self, send: Callable[[dict], Awaitable[None]], config: dict) -> None:
        self.send = send
        self.config = config
        self.strategy_cls = STRATEGIES[config["strategy"]]
        src = config["source"]
        self.clip = clips.get(src["clip_id"]) if src["kind"] == "clip" else None
        self.source: Source = ClipSource(clips.load_audio(self.clip["id"])) if self.clip else MicSource()
        self.hosts: dict[str, Host] = {}
        self.stop_requested = asyncio.Event()
        self.last_published: tuple[str, str] | None = None
        self.updates: list[dict] = []

    async def publish(self) -> None:
        st = self.strategy
        state = (st.committed_text, st.tentative)
        if state == self.last_published:
            return
        self.last_published = state
        update = {"t": round(self.source.now_s(), 2), "committed": st.committed_text, "tentative": st.tentative}
        self.updates.append(update)
        await self.send({"type": "text", **update})

    def push_audio(self, chunk: np.ndarray) -> None:
        if isinstance(self.source, MicSource):
            self.source.push(chunk)

    async def run(self) -> dict | None:
        try:
            return await self._run()
        finally:
            for h in self.hosts.values():
                await asyncio.to_thread(h.close)

    async def _run(self) -> dict | None:
        options = self.config.get("options", {})
        for role, label in self.strategy_cls.roles:
            model = BY_ID[self.config["models"][role]]
            await self.send({"type": "status", "message": f"{label}: {model.label} を読み込み中…"})
            host = Host(model, options)
            await asyncio.to_thread(host.start)
            self.hosts[role] = host
        runners = {role: Runner(role, h, self) for role, h in self.hosts.items()}
        self.strategy = self.strategy_cls(self, self.config.get("params", {}), runners)
        sampler = TreeSampler(list(self.hosts.values()))
        sampler.start()
        self.source.start()
        await self.send(
            {
                "type": "started",
                "seconds": A.seconds(self.source.audio) if self.clip else None,
                "load": {r: h.load_s for r, h in self.hosts.items()},
            }
        )
        next_stats = 0.0
        while True:
            self.source.update()
            if self.stop_requested.is_set():
                self.source.finished = True
            if self.source.finished:
                break
            self.strategy.tick()
            if self.source.now_s() >= next_stats:
                next_stats = self.source.now_s() + 0.5
                cpu, mem = sampler.latest()
                await self.send(
                    {
                        "type": "stats",
                        "t": round(self.source.now_s(), 2),
                        "audio_s": self.source.avail / RATE,
                        "cpu_pct": cpu,
                        "mem": mem,
                        "roles": {r: {"calls": len(x.calls), "busy": x.busy, "skipped_busy": x.skipped_busy} for r, x in runners.items()},
                    }
                )
            await asyncio.sleep(0.05)
        if isinstance(self.source, ClipSource) and self.stop_requested.is_set():
            # Stopped early: score against what was heard so far only (no reference then).
            self.source.audio = self.source.audio[: self.source.avail]
        await self.send({"type": "status", "message": "最後の部分を確定中…"})
        await self.strategy.finish()
        await self.publish()
        finished_s = self.source.now_s()
        resource = sampler.stop()
        return self._result(runners, resource, finished_s)

    def _result(self, runners: dict[str, Runner], resource: dict, finished_s: float) -> dict:
        audio_s = A.seconds(self.source.audio)
        src_cfg = self.config["source"]
        clip = self.clip
        if not clip and src_cfg.get("save") and audio_s > 0.5:
            clip = clips.create(self.source.audio, src_cfg.get("name") or "マイク録音", "", source="mic")
        result = {
            "id": results.new_id("realtime"),
            "kind": "realtime",
            "created": dt.datetime.now().isoformat(timespec="seconds"),
            "strategy": self.strategy_cls.id,
            "strategy_label": self.strategy_cls.label,
            "params": self.strategy.p,
            "options": self.config.get("options", {}),
            "source": src_cfg["kind"],
            "source_name": clip["name"] if clip else "マイク",
            "clip_id": clip["id"] if clip else None,
            "audio_s": audio_s,
            # Time from the end of the audio until the last text was committed.
            "finish_delay_s": max(0.0, finished_s - audio_s),
            "final_text": self.strategy.committed_text,
            "roles": {r: x.summary() for r, x in runners.items()},
            "resource": resource,
            "calls": [c for x in runners.values() for c in x.calls],
            "updates": self.updates,
        }
        if self.clip and self.clip["reference"].strip() and not self.stop_requested.is_set():
            result["score"] = metrics.cer(self.clip["reference"], result["final_text"])
        results.save(result)
        return result
