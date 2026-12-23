"""Kanaria v1.0 inference on the CPU, taking samples instead of a file.

Adapted from examples/v1_0/python/kanaria.py of https://huggingface.co/Parakeet-Inc/kanaria
(revision v1.0), distributed by Parakeet Inc. under the Apache License, Version 2.0.
Changes: takes 16 kHz float32 samples (no file reading or resampling, so no scipy), threads
are set per session instead of through a process-wide pool, greedy search only.
"""

from functools import cache
from pathlib import Path

import kaldi_native_fbank as knf
import numpy as np
import onnx
import onnxruntime as ort
from onnx import TensorProto as T
from onnx import helper as h

RATE = 16000
PAD = 5120  # 320 ms on each side
FADE = 160  # 10 ms on the original signal
INITIAL = (-1, 0)  # zero-padded history, then blank


def build_graphs(model_dir: Path) -> tuple[bytes, bytes]:
    decoder = onnx.load(model_dir / "decoder.onnx")
    graph = decoder.graph
    # v1.0 uses -1 only as a zero embedding. Gather supports negative
    # indices, so append a zero row and remove the mask calculation.
    if [n.op_type for n in graph.node[:6]] != ["Clip", "Gather", "GreaterOrEqual", "Unsqueeze", "Cast", "Mul"]:
        raise ValueError("Expected the Kanaria v1.0 predictor.")
    weight = next(t for t in graph.initializer if t.name == graph.node[1].input[0])
    table = np.pad(onnx.numpy_helper.to_array(weight), ((0, 1), (0, 0)))
    weight.CopyFrom(onnx.numpy_helper.from_array(table, weight.name))
    lookup = h.make_node("Gather", [weight.name, "y"], [graph.node[5].output[0]], axis=0)
    del graph.node[:6]
    graph.node.insert(0, lookup)
    used = {name for node in graph.node for name in node.input}
    for tensor in list(graph.initializer):
        if tensor.name not in used:
            graph.initializer.remove(tensor)
    del graph.value_info[:]
    for io in [graph.input[0], graph.output[0]]:
        io.type.tensor_type.shape.dim[0].dim_value = 1

    joiner = onnx.load(model_dir / "joiner.onnx")
    jg = joiner.graph
    enc, dec = jg.input
    if (enc.name, dec.name, jg.output[0].name) != ("encoder_out", "decoder_out", "logit"):
        raise ValueError("Expected the Kanaria v1.0 joiner.")
    del jg.output[:]
    del jg.value_info[:]
    enc.type.tensor_type.shape.dim[0].dim_value = 1
    dec.type.tensor_type.shape.dim[0].dim_value = 1
    jg.node.append(h.make_node("ArgMax", ["logit"], ["token"], axis=1, keepdims=0))
    jg.output.append(h.make_tensor_value_info("token", T.INT64, [1]))
    return decoder.SerializeToString(), joiner.SerializeToString()


def prepare_audio(samples: np.ndarray) -> np.ndarray:
    padded = np.pad(samples.astype(np.float32), PAD)
    source = padded[PAD:-PAD]
    source[:FADE] *= np.arange(FADE, dtype=np.float32) / FADE
    source[-FADE:] *= np.arange(FADE, 0, -1, dtype=np.float32) / FADE
    peak = np.abs(source).max()
    if peak > np.finfo(np.float32).eps:
        source *= np.float32(0.95) / peak
    return padded


def fbank(samples: np.ndarray) -> np.ndarray:
    options = knf.FbankOptions()
    options.frame_opts.samp_freq = RATE
    options.frame_opts.frame_length_ms = 25
    options.frame_opts.frame_shift_ms = 10
    options.frame_opts.dither = 0
    options.frame_opts.snip_edges = False
    options.frame_opts.window_type = "povey"
    options.frame_opts.preemph_coeff = 0.97
    options.mel_opts.num_bins = 80
    options.mel_opts.low_freq = 20
    options.mel_opts.high_freq = 7600
    bank = knf.OnlineFbank(options)
    bank.accept_waveform(RATE, samples.tolist())
    bank.input_finished()
    return np.asarray([bank.get_frame(i) for i in range(bank.num_frames_ready)], dtype=np.float32)


def session(model: Path | bytes, threads: int) -> ort.InferenceSession:
    options = ort.SessionOptions()
    options.intra_op_num_threads = threads
    source = str(model) if isinstance(model, Path) else model
    return ort.InferenceSession(source, options, providers=["CPUExecutionProvider"])


class Kanaria:
    def __init__(self, model_dir: Path, threads: int = 4):
        lines = (model_dir / "tokens.txt").read_text(encoding="utf-8").splitlines()
        self.tokens = {int(i): token for token, i in (line.rsplit(" ", 1) for line in lines)}
        decoder, joiner = build_graphs(model_dir)
        self.encoder = session(model_dir / "encoder.q8.onnx", threads)
        self.decoder = session(decoder, 1)
        self.joiner = session(joiner, 1)

    def transcribe(self, samples: np.ndarray) -> str:
        """One utterance of about 0.09 to 60 seconds."""
        if len(samples) < RATE // 10 or not samples.any():
            return ""
        features = fbank(prepare_audio(samples))
        frames, lengths = self.encoder.run(
            ["encoder_out", "encoder_out_lens"],
            {"x": features[None], "x_lens": np.array([len(features)], dtype=np.int64)},
        )
        return self._text(self._greedy(frames[0, : int(lengths[0])]))

    def _greedy(self, frames: np.ndarray) -> list[int]:
        @cache
        def predict(context):
            return self.decoder.run(["decoder_out"], {"y": np.asarray([context], dtype=np.int64)})[0]

        context = INITIAL
        output = predict(context)
        tokens = []
        for frame in frames:
            token = int(self.joiner.run(["token"], {"encoder_out": frame[None], "decoder_out": output})[0][0])
            if token != 0:
                tokens.append(token)
                context = (context[1], token)
                output = predict(context)
        return tokens

    def _text(self, ids: list[int]) -> str:
        return "".join(self.tokens[i] for i in ids).replace("▁", " ").strip()
