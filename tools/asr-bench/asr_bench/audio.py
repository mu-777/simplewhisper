"""16 kHz mono float32 audio: loading, saving, and finding quiet places to cut."""

from __future__ import annotations

from pathlib import Path

import numpy as np
import soundfile as sf
import soxr

RATE = 16_000


def load(path: Path) -> np.ndarray:
    data, rate = sf.read(str(path), dtype="float32", always_2d=True)
    mono = data.mean(axis=1)
    if rate != RATE:
        mono = soxr.resample(mono, rate, RATE)
    return np.ascontiguousarray(mono, dtype=np.float32)


def save(path: Path, audio: np.ndarray) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    sf.write(str(path), np.clip(audio, -1, 1), RATE, subtype="PCM_16")


def seconds(audio: np.ndarray) -> float:
    return len(audio) / RATE


def _energy(audio: np.ndarray, win: int, hop: int) -> np.ndarray:
    """Mean square over windows of `win` samples every `hop` samples."""
    if len(audio) < win:
        return np.array([float(np.mean(audio**2))]) if len(audio) else np.zeros(1)
    sq = np.concatenate([[0.0], np.cumsum(audio.astype(np.float64) ** 2)])
    starts = np.arange(0, len(audio) - win + 1, hop)
    return (sq[starts + win] - sq[starts]) / win


def quietest_point(audio: np.ndarray, lo: int, hi: int) -> int:
    """Sample index in [lo, hi] at the centre of the quietest 100 ms, to cut between words."""
    lo, hi = max(0, lo), min(len(audio), hi)
    win, hop = RATE // 10, RATE // 50
    if hi - lo <= win:
        return hi
    e = _energy(audio[lo:hi], win, hop)
    return lo + int(np.argmin(e)) * hop + win // 2


def split_long(audio: np.ndarray, max_seconds: float) -> list[tuple[int, int]]:
    """Cuts audio into pieces no longer than max_seconds, at quiet points."""
    max_len = int(max_seconds * RATE) if np.isfinite(max_seconds) else len(audio)
    pieces, start = [], 0
    while len(audio) - start > max_len:
        cut = quietest_point(audio, start + int(max_len * 0.6), start + max_len)
        pieces.append((start, cut))
        start = cut
    pieces.append((start, len(audio)))
    return pieces


def voiced_seconds(audio: np.ndarray, threshold_db: float = -50.0) -> float:
    """Time above the threshold, as the app judges silence (default -50 dB, 20 ms frames)."""
    win = RATE // 50
    e = _energy(audio, win, win)
    db = 10 * np.log10(np.maximum(e, 1e-12))
    return float(np.sum(db > threshold_db)) * win / RATE
