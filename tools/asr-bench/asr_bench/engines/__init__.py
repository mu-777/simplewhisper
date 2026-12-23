"""Runtimes. To add one: write an Engine subclass and register it here, then add models in catalog.py."""

from __future__ import annotations

from ..catalog import Model
from .base import Engine, Options


def create(model: Model, options: Options) -> Engine:
    # Imported lazily so a host process only loads the runtime it needs.
    if model.engine == "whisper_cpp":
        from .whisper_cpp import WhisperCpp

        return WhisperCpp(model, options)
    if model.engine == "sherpa":
        from .sherpa import Sherpa

        return Sherpa(model, options)
    if model.engine == "kanaria":
        from .kanaria import Kanaria

        return Kanaria(model, options)
    raise ValueError(f"unknown engine: {model.engine}")
