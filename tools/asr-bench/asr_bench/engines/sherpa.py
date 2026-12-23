"""Offline (non-streaming) recognizers of sherpa-onnx. Files are found by name in the model folder."""

from __future__ import annotations

import re
from pathlib import Path

import numpy as np
import sherpa_onnx

from .base import Engine, Segment, one_segment

# A pause between tokens this long starts a new segment (so live strategies can commit by segment).
SEGMENT_GAP_S = 0.8
# Some models (SenseVoice) put spaces between Japanese words ("午後 3 時"); keep spaces only
# between two Latin characters.
_CJK_SPACE = re.compile(r"(?<=[^\x00-\x7f])\s+|\s+(?=[^\x00-\x7f])")


def tidy(text: str) -> str:
    return _CJK_SPACE.sub("", text).strip()


def _find(d: Path, *patterns: str) -> str:
    """First match, trying patterns in order (put int8 variants first)."""
    for pattern in patterns:
        hits = sorted(d.glob(pattern))
        if hits:
            return str(hits[0])
    raise FileNotFoundError(f"{d}: {patterns}")


class Sherpa(Engine):
    def load(self) -> None:
        d = self.model.dir
        kind = self.model.config["kind"]
        threads = int(self.options.get("threads", 4))
        R = sherpa_onnx.OfflineRecognizer
        if kind == "sense_voice":
            self.rec = R.from_sense_voice(
                model=_find(d, "model.int8.onnx", "model.onnx"),
                tokens=_find(d, "tokens.txt"),
                num_threads=threads,
                language=self.options.get("language", "ja"),
                use_itn=True,
            )
        elif kind in ("transducer", "nemo_transducer"):
            self.rec = R.from_transducer(
                encoder=_find(d, "encoder*.int8.onnx", "encoder*.onnx"),
                decoder=_find(d, "decoder*.int8.onnx", "decoder*.onnx"),
                joiner=_find(d, "joiner*.int8.onnx", "joiner*.onnx"),
                tokens=_find(d, "tokens.txt"),
                num_threads=threads,
                model_type="nemo_transducer" if kind == "nemo_transducer" else "transducer",
            )
        elif kind == "nemo_ctc":
            self.rec = R.from_nemo_ctc(
                model=_find(d, "model.int8.onnx", "model.onnx"),
                tokens=_find(d, "tokens.txt"),
                num_threads=threads,
            )
        elif kind == "moonshine_v2":
            self.rec = R.from_moonshine_v2(
                encoder=_find(d, "encoder*.ort", "encoder*.onnx"),
                decoder=_find(d, "decoder*.ort", "decoder*.onnx"),
                tokens=_find(d, "tokens.txt"),
                num_threads=threads,
            )
        elif kind == "qwen3_asr":
            self.rec = R.from_qwen3_asr(
                conv_frontend=_find(d, "conv_frontend*.onnx", "conv*.onnx"),
                encoder=_find(d, "encoder*.int8.onnx", "encoder*.onnx"),
                decoder=_find(d, "decoder*.int8.onnx", "decoder*.onnx"),
                tokenizer=_find(d, "tokenizer*"),
                num_threads=threads,
            )
        else:
            raise ValueError(f"unknown sherpa kind: {kind}")

    def transcribe(self, audio: np.ndarray, prompt: str | None = None) -> list[Segment]:
        stream = self.rec.create_stream()
        stream.accept_waveform(16000, np.ascontiguousarray(audio, dtype=np.float32))
        self.rec.decode_stream(stream)
        r = stream.result
        try:
            tokens, times = list(r.tokens or []), list(r.timestamps or [])
        except UnicodeDecodeError:  # byte-level tokens (Moonshine) are not valid UTF-8 one by one
            tokens, times = [], []
        if not tokens or len(tokens) != len(times):
            return one_segment(audio, tidy(r.text))
        segs = _split_at_pauses(tokens, times, len(audio)) or one_segment(audio, r.text)
        return [{**s, "text": tidy(s["text"])} for s in segs]


def _split_at_pauses(tokens: list[str], times: list[float], n_samples: int) -> list[Segment]:
    segs: list[Segment] = []
    start, text = times[0], ""
    for i, (tok, t) in enumerate(zip(tokens, times)):
        if i and t - times[i - 1] > SEGMENT_GAP_S and text.strip():
            segs.append({"start_ms": int(start * 1000), "end_ms": int(times[i - 1] * 1000) + 200, "text": text.strip()})
            start, text = t, ""
        text += tok.replace("▁", " ")
    if text.strip():
        segs.append({"start_ms": int(start * 1000), "end_ms": n_samples * 1000 // 16000, "text": text.strip()})
    return segs
