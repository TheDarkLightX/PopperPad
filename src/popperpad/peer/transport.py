"""Bounded one-request TLS connections. The public key in the link is the trust anchor."""
from __future__ import annotations

import ipaddress
import re
import socket
import socketserver
import ssl
import threading
import time
from dataclasses import dataclass
from pathlib import Path

from cryptography import x509
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey

from ..core.codec import canonical_json_bytes
from ..core.peer_codec import MAX_FRAME, decode, principal_id, uint


@dataclass(frozen=True, slots=True)
class Address:
    key: str
    host: str
    port: int

    def __post_init__(self):
        principal_id(self.key)
        uint(self.port, 65535, 1)
        ip = ipaddress.ip_address(self.host)
        if (ip.is_multicast or ip.is_unspecified or "%" in self.host or str(ip) != self.host
                or getattr(ip, "ipv4_mapped", None)):
            raise ValueError("expected a single canonical IP address")

    def __str__(self):
        host = f"[{self.host}]" if ":" in self.host else self.host
        return f"pp://{self.key}@{host}:{self.port}"

    @classmethod
    def parse(cls, link: str) -> Address:
        if type(link) is not str or len(link) > 160:
            raise ValueError("invalid peer link")
        match = re.fullmatch(r"pp://([a-f0-9]{64})@([0-9.]+|\[[0-9a-f:]+\]):([0-9]{1,5})", link)
        if not match:
            raise ValueError("expected pp://KEY@IP:PORT")
        key, host, port = match.groups()
        result = cls(key, host.strip("[]"), int(port))
        if str(result) != link:
            raise ValueError("noncanonical peer link")
        return result


def _left(deadline: float) -> float:
    remaining = deadline - time.monotonic()
    if remaining <= 0:
        raise TimeoutError("peer deadline")
    return remaining


def _read(stream, count: int, deadline: float) -> bytes:
    data = bytearray()
    while len(data) < count:
        stream.settimeout(_left(deadline))
        chunk = stream.recv(count - len(data))
        if not chunk:
            raise ValueError("short peer frame")
        data.extend(chunk)
    return bytes(data)


def receive(stream, limit: int, deadline: float) -> bytes:
    length = int.from_bytes(_read(stream, 4, deadline), "big")
    if not 0 < length <= min(MAX_FRAME, limit):
        raise ValueError("invalid peer frame size")
    return _read(stream, length, deadline)


def send(stream, raw: bytes, deadline: float) -> None:
    if not 0 < len(raw) <= MAX_FRAME:
        raise ValueError("frame exceeds limit")
    stream.settimeout(_left(deadline))
    stream.sendall(len(raw).to_bytes(4, "big") + raw)


class Wire:
    """Also implements the BoundedWire port used by MeteredExchange."""

    def __init__(self, address: Address, timeout: float = 10):
        self.address = address
        self.timeout = timeout
        ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_CLIENT)
        ctx.minimum_version = ssl.TLSVersion.TLSv1_3
        # Self-issued certificates use the out-of-band raw Ed25519 pin below.
        ctx.check_hostname = False
        ctx.verify_mode = ssl.CERT_NONE
        self.context = ctx

    def __call__(self, peer: str, request: bytes, *, receive_at_most: int) -> bytes:
        if peer != self.address.key:
            raise PermissionError("different peer")
        deadline = time.monotonic() + self.timeout
        target = self.address.host, self.address.port
        with socket.create_connection(target, timeout=_left(deadline)) as raw:
            raw.settimeout(_left(deadline))
            with self.context.wrap_socket(raw) as conn:
                certificate = x509.load_der_x509_certificate(conn.getpeercert(binary_form=True))
                key = certificate.public_key()
                if not isinstance(key, Ed25519PublicKey) or key.public_bytes_raw().hex() != peer:
                    raise PermissionError("TLS identity differs from pinned peer")
                send(conn, request, deadline)
                answer = receive(conn, receive_at_most, deadline)
                decode(answer)  # Enforce depth, integer and canonical form before generic metering.
                return answer


class _Request(socketserver.BaseRequestHandler):
    def handle(self):
        deadline = time.monotonic() + self.server.timeout_seconds
        try:
            self.request.settimeout(_left(deadline))
            with self.server.context.wrap_socket(self.request, server_side=True) as conn:
                packet = decode(receive(conn, MAX_FRAME, deadline))
                response = self.server.endpoint.handle(packet)
                send(conn, canonical_json_bytes(response), deadline)
        except (OSError, ValueError, TypeError, OverflowError):
            # An incomplete stream has no attributable request to acknowledge.
            return


class Server(socketserver.ThreadingMixIn, socketserver.TCPServer):
    """Limit TLS handshakes and request handlers together. No per-job listener."""
    request_queue_size = 16
    allow_reuse_address = True
    timeout_seconds = 10

    def __init__(self, home: Path, host: str, port: int, endpoint):
        self.endpoint = endpoint
        self.address_family = socket.AF_INET6 if ipaddress.ip_address(host).version == 6 else socket.AF_INET
        Address(endpoint.key_id, host, port or 1)
        self.context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        self.context.minimum_version = ssl.TLSVersion.TLSv1_3
        self.context.load_cert_chain(home / "peer.pem", home / "service-key.pem")
        self._slots = threading.BoundedSemaphore(8)
        super().__init__((host, port), _Request)
        self.link = Address(endpoint.key_id, host, self.server_address[1])

    def process_request(self, request, client_address):
        if not self._slots.acquire(blocking=False):
            self.shutdown_request(request)
            return
        try:
            super().process_request(request, client_address)
        except BaseException:
            self._slots.release()
            raise

    def process_request_thread(self, request, client_address):
        try:
            super().process_request_thread(request, client_address)
        finally:
            self._slots.release()
