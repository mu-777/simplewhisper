"""Models the bench can compare, and how to fetch them.

Add a model by adding an entry here (and, for a new runtime, an engine in engines/).
`engine` picks the runtime; `config` is handed to that engine as-is.
"""

from __future__ import annotations

import shutil
import tarfile
import threading
import time
import urllib.request
from dataclasses import dataclass, field
from pathlib import Path

from . import paths

WHISPER_CPP_HF = "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/"
SHERPA_RELEASE = "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/"
KANARIA_HF = "https://huggingface.co/Parakeet-Inc/kanaria/resolve/v1.0/"


@dataclass(frozen=True)
class Model:
    id: str
    label: str
    engine: str  # whisper_cpp | sherpa | kanaria
    size_mb: int
    note: str
    # whisper_cpp: {"file": ggml file name, "url": ...}
    # sherpa: {"archive": URL of a .tar.bz2, "dir": folder inside it, "kind": ..., files...}
    # kanaria: {"files": {name: url}}
    config: dict = field(default_factory=dict)
    # Longest audio one call takes well. Longer audio is cut at quiet points (as a VAD would cut
    # it in an app); some models drop whole sentences when given more.
    max_seconds: float = 30.0
    languages: str = "日本語"

    @property
    def dir(self) -> Path:
        return paths.MODELS / self.engine / self.id


def _whisper(id: str, label: str, file: str, size_mb: int, note: str, url: str | None = None, max_seconds: float = float("inf")) -> Model:
    return Model(
        id=id,
        label=label,
        engine="whisper_cpp",
        size_mb=size_mb,
        note=note,
        config={"file": file, "url": url or WHISPER_CPP_HF + file},
        # whisper.cpp windows long audio itself (30 s at a time, carrying no context; see the app).
        max_seconds=max_seconds,
        languages="多言語",
    )


def _sherpa(id: str, label: str, archive: str, size_mb: int, note: str, kind: str, **config) -> Model:
    max_seconds = config.pop("max_seconds", 30.0)
    languages = config.pop("languages", "日本語")
    return Model(
        id=id,
        label=label,
        engine="sherpa",
        size_mb=size_mb,
        note=note,
        config={"archive": SHERPA_RELEASE + archive + ".tar.bz2", "dir": archive, "kind": kind, **config},
        max_seconds=max_seconds,
        languages=languages,
    )


CATALOG: list[Model] = [
    # --- whisper.cpp (the app's own runtime, through its worker process) ---
    _whisper("whisper-tiny", "Whisper Tiny", "ggml-tiny.bin", 75, "アプリと同じ。最速・低精度"),
    _whisper("whisper-base", "Whisper Base", "ggml-base.bin", 142, "アプリと同じ。ライブ表示の既定"),
    _whisper("whisper-small", "Whisper Small", "ggml-small.bin", 466, "アプリの既定"),
    _whisper("whisper-medium-q5", "Whisper Medium (Q5)", "ggml-medium-q5_0.bin", 514, "アプリと同じ"),
    _whisper("whisper-large-v3-turbo-q5", "Whisper Large v3 Turbo (Q5)", "ggml-large-v3-turbo-q5_0.bin", 547, "アプリと同じ。GPU 推奨"),
    _whisper(
        "kotoba-whisper-v2.0-q5",
        "kotoba-whisper v2.0 (Q5)",
        "ggml-kotoba-whisper-v2.0-q5_0.bin",
        538,
        "Large v3 を日本語向けに蒸留(デコーダ 2 層)。whisper.cpp でそのまま動く",
        url="https://huggingface.co/kotoba-tech/kotoba-whisper-v2.0-ggml/resolve/main/ggml-kotoba-whisper-v2.0-q5_0.bin",
        # whisper.cpp's own 30 s windowing stops after the first window with this model (48% CER on
        # a 50 s clip); its model card recommends chunked decoding.
        max_seconds=20.0,
    ),
    # --- sherpa-onnx (ONNX Runtime, CPU) ---
    _sherpa(
        "sensevoice-small-int8",
        "SenseVoice Small (int8)",
        "sherpa-onnx-sense-voice-zh-en-ja-ko-yue-int8-2024-07-17",
        155,
        "非自己回帰で非常に速い。中英日韓粤。句読点あり(ITN)",
        "sense_voice",
        languages="中英日韓粤",
    ),
    _sherpa(
        "reazonspeech-k2-v2",
        "ReazonSpeech k2 v2 (int8)",
        "sherpa-onnx-zipformer-ja-reazonspeech-2024-08-01",
        680,
        "日本語 3.5 万時間で学習した Zipformer。約 1.6 億パラメータ。句読点なし",
        "transducer",
        max_seconds=8.0,  # longer input drops whole sentences (75% CER at 30 s, 5% at 8 s)
    ),
    _sherpa(
        "parakeet-tdt-ctc-0.6b-ja",
        "Parakeet TDT-CTC 0.6B ja (int8)",
        "sherpa-onnx-nemo-parakeet-tdt_ctc-0.6b-ja-35000-int8",
        467,
        "NVIDIA の日本語モデル(CTC 版)。句読点あり",
        "nemo_ctc",
        max_seconds=8.0,  # same: 29% CER at 30 s, 5.5% at 8 s
    ),
    _sherpa(
        "haas-ja-v1.0",
        "Haas-ja v1.0 (int8)",
        "sherpa-onnx-nemo-haas-ja-v1.0-int8",
        516,
        "2026 年。Parakeet-TDT ベースの日本語モデル(Apache-2.0)",
        "nemo_transducer",
    ),
    _sherpa(
        "moonshine-tiny-ja",
        "Moonshine Tiny ja",
        "sherpa-onnx-moonshine-tiny-ja-quantized-2026-02-27",
        46,
        "エッジ向けの超軽量モデル(日本語版)",
        "moonshine_v2",
        max_seconds=8.0,  # made for short utterances: 30% CER at 30 s, 12% at 8 s
    ),
    _sherpa(
        "moonshine-base-ja",
        "Moonshine Base ja",
        "sherpa-onnx-moonshine-base-ja-quantized-2026-02-27",
        99,
        "エッジ向けの軽量モデル(日本語版)",
        "moonshine_v2",
        max_seconds=8.0,
    ),
    _sherpa(
        "qwen3-asr-0.6b",
        "Qwen3-ASR 0.6B (int8)",
        "sherpa-onnx-qwen3-asr-0.6B-int8-2026-03-25",
        838,
        "LLM 型の多言語モデル。CPU では重め",
        "qwen3_asr",
        languages="多言語",
        max_seconds=20.0,
    ),
    # --- Kanaria (ONNX Runtime; the model card's own decoder, vendored) ---
    Model(
        id="kanaria-v1.0",
        label="Kanaria v1.0 (q8)",
        engine="kanaria",
        size_mb=275,
        note="2026 年 12 月。CPU 向けの日本語 RNN-T(約 2.6 億パラメータ、Apache-2.0)",
        config={
            "files": {name: KANARIA_HF + "onnx/v1_0/" + name for name in ("encoder.q8.onnx", "decoder.onnx", "joiner.onnx", "tokens.txt")}
        },
        max_seconds=30.0,
    ),
]

BY_ID = {m.id: m for m in CATALOG}

# For the pickers: one line on what each model is like, and whether it writes punctuation.
# Speed and memory depend on the PC, so the UI shows them from the latest batch result instead.
TRAITS: dict[str, tuple[str, bool]] = {
    "whisper-tiny": ("いちばん小さい。誤りが多い", True),
    "whisper-base": ("小さい。誤りはやや多い", True),
    "whisper-small": ("精度と重さのバランス(アプリの既定)", True),
    "whisper-medium-q5": ("精度寄り。重い", True),
    "whisper-large-v3-turbo-q5": ("高精度。重い(GPU 前提)", True),
    "kotoba-whisper-v2.0-q5": ("日本語向けの Large。重い(GPU 前提)", True),
    "sensevoice-small-int8": ("とても速くて小さい。多言語", True),
    "reazonspeech-k2-v2": ("日本語専用。速いが、短く区切って渡す必要がある", False),
    "parakeet-tdt-ctc-0.6b-ja": ("日本語専用。短く区切って渡す必要がある", True),
    "haas-ja-v1.0": ("日本語専用。高精度。メモリはやや多い", True),
    "moonshine-tiny-ja": ("エッジ向けの最小クラス。誤りは多め", True),
    "moonshine-base-ja": ("エッジ向け。小さくてそこそこ正確", True),
    "qwen3-asr-0.6b": ("LLM 型。遅く、メモリも多い", True),
    "kanaria-v1.0": ("日本語専用。速くて高精度。CPU 向け", False),
}


def whisper_file(model: Model) -> Path | None:
    """The ggml file: ours, else the app's own download (so nothing is fetched twice)."""
    for d in (model.dir, paths.APP_MODELS):
        p = d / model.config["file"]
        if p.exists():
            return p
    return None


def installed(model: Model) -> bool:
    if model.engine == "whisper_cpp":
        return whisper_file(model) is not None
    return (model.dir / ".complete").exists()


# --- downloads ---------------------------------------------------------------------------


@dataclass
class Progress:
    done: int = 0
    total: int = 0
    stage: str = "downloading"  # downloading | extracting | done | error
    error: str | None = None


PROGRESS: dict[str, Progress] = {}
_lock = threading.Lock()


def start_download(model: Model) -> None:
    with _lock:
        p = PROGRESS.get(model.id)
        if p and p.stage in ("downloading", "extracting"):
            return
        PROGRESS[model.id] = Progress()
    threading.Thread(target=_download, args=(model,), daemon=True).start()


def _fetch(url: str, dest: Path, progress: Progress) -> None:
    dest.parent.mkdir(parents=True, exist_ok=True)
    tmp = dest.with_name(dest.name + ".part")
    req = urllib.request.Request(url, headers={"User-Agent": "asr-bench"})
    with urllib.request.urlopen(req, timeout=60) as r, open(tmp, "wb") as f:
        progress.total += int(r.headers.get("Content-Length") or 0)
        while chunk := r.read(1 << 20):
            f.write(chunk)
            progress.done += len(chunk)
    tmp.replace(dest)


def _download(model: Model) -> None:
    progress = PROGRESS[model.id]
    try:
        target = model.dir
        if model.engine == "whisper_cpp":
            _fetch(model.config["url"], target / model.config["file"], progress)
        elif model.engine == "kanaria":
            for name, url in model.config["files"].items():
                _fetch(url, target / name, progress)
            (target / ".complete").touch()
        elif model.engine == "sherpa":
            archive = paths.MODELS / "_archives" / (model.config["dir"] + ".tar.bz2")
            if not archive.exists():
                _fetch(model.config["archive"], archive, progress)
            progress.stage = "extracting"
            if target.exists():
                shutil.rmtree(target)
            staging = target.with_name(target.name + ".extracting")
            if staging.exists():
                shutil.rmtree(staging)
            with tarfile.open(archive, "r:bz2") as tar:
                tar.extractall(staging, filter="data")
            inner = staging / model.config["dir"]
            (inner if inner.exists() else staging).rename(target)
            if staging.exists():
                shutil.rmtree(staging)
            archive.unlink()
            (target / ".complete").touch()
        progress.stage = "done"
    except Exception as e:
        progress.stage = "error"
        progress.error = f"{type(e).__name__}: {e}"


def wait(model_id: str, poll: float = 1.0) -> Progress:
    """Blocks until a download ends (for scripts)."""
    while (p := PROGRESS[model_id]).stage in ("downloading", "extracting"):
        time.sleep(poll)
    return p
