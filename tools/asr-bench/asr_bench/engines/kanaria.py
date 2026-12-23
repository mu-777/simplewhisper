"""Kanaria v1.0 (ONNX Runtime) with the model card's decoder, vendored in vendor/kanaria_v1.py."""

from __future__ import annotations

import numpy as np

from .base import Engine, Segment, one_segment
from .vendor.kanaria_v1 import Kanaria as _Kanaria


class Kanaria(Engine):
    def load(self) -> None:
        self.asr = _Kanaria(self.model.dir, threads=int(self.options.get("threads", 4)))

    def transcribe(self, audio: np.ndarray, prompt: str | None = None) -> list[Segment]:
        return one_segment(audio, self.asr.transcribe(audio))
