"""What every runtime provides. An engine lives inside its own host process (see host.py)."""

from __future__ import annotations

from typing import TypedDict

import numpy as np

from ..catalog import Model


class Segment(TypedDict):
    start_ms: int
    end_ms: int
    text: str


class Options(TypedDict, total=False):
    threads: int
    use_gpu: bool  # whisper.cpp only
    language: str  # "ja"
    worker_exe: str  # whisper.cpp only: the app executable serving --transcribe-worker
    max_seconds: float  # cut audio into pieces this long at most (0: the model's own limit)


class Engine:
    def __init__(self, model: Model, options: Options):
        self.model = model
        self.options = options

    def load(self) -> None:
        """Loads the model. The host then runs one warm-up call before timing anything."""

    def transcribe(self, audio: np.ndarray, prompt: str | None = None) -> list[Segment]:
        """16 kHz mono float32, no longer than model.max_seconds. `prompt` is a hint some take."""
        raise NotImplementedError

    def close(self) -> None:
        pass

    def child_pids(self) -> list[int]:
        """Processes the engine started (counted in its CPU time and memory)."""
        return []


def one_segment(audio: np.ndarray, text: str) -> list[Segment]:
    text = text.strip()
    return [{"start_ms": 0, "end_ms": len(audio) * 1000 // 16000, "text": text}] if text else []
