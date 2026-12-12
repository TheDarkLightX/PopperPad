"""Local identity management. Never accept a credential path over the wire."""
from __future__ import annotations

import datetime as dt
import os
import stat
from contextlib import contextmanager
from pathlib import Path

from cryptography import x509
from cryptography.hazmat.primitives import serialization
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

from ..authority import Site
from ..cas import ContentAddressedStore
from ..core.codec import canonical_json_bytes
from ..core.peer_codec import decode, principal_id, uint
from ..core.rank import _keys, _signed
from ..science import Science, principal
from .journal import PeerJournal


def sign(key: Ed25519PrivateKey, domain: str, body: dict) -> dict:
    return {**body, "signature": key.sign(_signed(domain, body)).hex()}


def create(path: Path, data: bytes) -> None:
    with os.fdopen(os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600), "wb") as target:
        target.write(data)
        target.flush()
        os.fsync(target.fileno())


def private(path: Path, *, directory: bool = False) -> None:
    if os.name != 'posix':
        raise OSError('peer state requires POSIX file permissions')
    info = path.lstat()
    expected = stat.S_ISDIR if directory else stat.S_ISREG
    if not expected(info.st_mode) or info.st_uid != os.getuid() or info.st_mode & 0o077:
        raise PermissionError("peer state requires owner-only permissions")


@contextmanager
def exclusive(home: Path, name: str):
    """One local server and one worker per private home, held for their lifetimes."""
    private(home, directory=True)
    if name not in ("worker", "server"):
        raise ValueError("unknown local lock")
    import fcntl

    fd = os.open(home / (name + ".lock"), os.O_WRONLY | os.O_CREAT | os.O_NOFOLLOW, 0o600)
    try:
        try:
            fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError as error:
            raise ValueError(f"{name} already active in this peer directory") from error
        yield
    finally:
        os.close(fd)


def _new_key(path: Path) -> Ed25519PrivateKey:
    key = Ed25519PrivateKey.generate()
    create(path, key.private_bytes(serialization.Encoding.PEM,
           serialization.PrivateFormat.PKCS8, serialization.NoEncryption()))
    private(path)
    return key


def _service(home: Path) -> tuple[str, str]:
    service = _new_key(home / "service-key.pem")
    who = principal(service)
    name = x509.Name([x509.NameAttribute(x509.NameOID.COMMON_NAME, who)])
    now = dt.datetime.now(dt.timezone.utc)
    cert = (x509.CertificateBuilder().subject_name(name).issuer_name(name)
            .public_key(service.public_key()).serial_number(x509.random_serial_number())
            .not_valid_before(now - dt.timedelta(minutes=1))
            .not_valid_after(now + dt.timedelta(days=365))
            .sign(service, None))
    create(home / "peer.pem", cert.public_bytes(serialization.Encoding.PEM))
    return who, Site.initialize(home / "journal.db", who, "local").incarnation


def initialize(home: Path, credits: int = 0, *, owner: str | None = None, client_only: bool = False) -> str:
    """Separate issuer and command keys. A service-only home has no owner secret."""
    uint(credits)
    if client_only and (owner is not None or credits):
        raise ValueError("a client has no local ledger or external owner")
    if owner is not None:
        principal_id(owner)
    if os.name != "posix":
        raise OSError("peer state requires POSIX file permissions")
    home.mkdir(mode=0o700, parents=True, exist_ok=False)
    private(home, directory=True)
    profile = "client" if client_only else ("service" if owner else "combined")
    if owner is None:
        owner = principal(_new_key(home / "key.pem"))
    who, incarnation = (None, None) if client_only else _service(home)
    if owner == who:
        raise ValueError("a service key cannot administer the team")
    config = {"profile": profile, "owner": owner, "issuer": who,
              "incarnation": incarnation, "credits": credits}
    create(home / "identity.json", canonical_json_bytes(config))
    if who is not None:
        # Bind the original voter to the selected owner and supply before disclosing the link.
        journal(home, lambda: 0).state()
    return owner


def identity(home: Path) -> dict:
    private(home, directory=True)
    path = home / "identity.json"
    private(path)
    config = decode(path.read_bytes(), limit=1024)
    _keys(config, {"profile", "owner", "issuer", "incarnation", "credits"}, "identity")
    principal_id(config["owner"])
    uint(config["credits"])
    if config["profile"] == "client":
        if config["issuer"] is not None or config["incarnation"] is not None or config["credits"]:
            raise ValueError("client profile has no ledger")
    elif config["profile"] in ("combined", "service"):
        if principal_id(config["issuer"]) == config["owner"] or not config["incarnation"]:
            raise ValueError("invalid service identity")
        if config["profile"] == "service" and os.path.lexists(home / "key.pem"):
            raise ValueError("owner credentials are forbidden in a service-only home")
    else:
        raise ValueError("unknown peer profile")
    return config


def _read_key(path: Path, expected: str) -> Ed25519PrivateKey:
    private(path)
    key = serialization.load_pem_private_key(path.read_bytes(), password=None)
    if not isinstance(key, Ed25519PrivateKey):
        raise TypeError("not a peer signing key")
    if principal(key) != expected:
        raise ValueError("inconsistent local identity")
    return key


def load_key(home: Path) -> Ed25519PrivateKey:
    config = identity(home)
    if config["profile"] == "service":
        raise ValueError("this service has no command key")
    return _read_key(home / "key.pem", config["owner"])


def service_key(home: Path) -> Ed25519PrivateKey:
    config = identity(home)
    if config["profile"] == "client":
        raise ValueError("a client cannot serve or announce")
    return _read_key(home / "service-key.pem", config["issuer"])


def journal(home: Path, clock) -> PeerJournal:
    config = identity(home)
    owner, who = config["owner"], config["issuer"]
    if who is None:
        raise ValueError("a client cannot open a voting site")
    private(home / "journal.db")
    site = Site.open(home / "journal.db", who, "local")
    if site.incarnation != config["incarnation"]:
        raise ValueError("wrong journal disk")
    science = Science(ContentAddressedStore(root=home / "cas"), who, (owner,))
    return PeerJournal({"local": site}, f=0, scope=who, science=science, owner=owner,
                       credits={owner: config["credits"]}, clock=clock)
