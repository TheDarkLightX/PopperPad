"""Ed25519 signing keys kept in files."""
from __future__ import annotations

import os
from pathlib import Path

from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
from cryptography.hazmat.primitives.serialization import (
    Encoding,
    NoEncryption,
    PrivateFormat,
    PublicFormat,
    load_pem_private_key,
)

from .core.verifier import ed25519_verifier_ref
from .refs import ValidationError


class SigningKey:
    """A private key. The account it controls is named by a hash of its public half."""

    def __init__(self, private: Ed25519PrivateKey):
        self._private = private
        self.public_bytes = private.public_key().public_bytes(Encoding.Raw, PublicFormat.Raw)
        self.ref = ed25519_verifier_ref(self.public_bytes)

    @classmethod
    def create(cls, path: Path) -> SigningKey:
        """Write a new key that only its owner can read. An existing file is never replaced."""

        private = Ed25519PrivateKey.generate()
        pem = private.private_bytes(Encoding.PEM, PrivateFormat.PKCS8, NoEncryption())
        descriptor = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
        with os.fdopen(descriptor, "wb") as handle:
            handle.write(pem)
        return cls(private)

    @classmethod
    def load(cls, path: Path) -> SigningKey:
        try:
            private = load_pem_private_key(path.read_bytes(), password=None)
        except (TypeError, ValueError) as exc:
            raise ValidationError(f"{path} is not an unencrypted PEM private key") from exc
        if not isinstance(private, Ed25519PrivateKey):
            raise ValidationError(f"{path} does not hold an Ed25519 key")
        return cls(private)

    def sign(self, message: bytes) -> bytes:
        return self._private.sign(message)
