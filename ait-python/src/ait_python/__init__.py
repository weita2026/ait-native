"""In-process Python bindings for the Rust-owned AIT runtime."""

from .contract import LANGUAGE_BINDING_CONTRACT
from .errors import NativeBridgeError, NativeProtocolError, NativeResolutionError
from .runtime import NativeRuntime

__all__ = [
    "LANGUAGE_BINDING_CONTRACT",
    "NativeBridgeError",
    "NativeProtocolError",
    "NativeResolutionError",
    "NativeRuntime",
]

__version__ = "1.2.0"
