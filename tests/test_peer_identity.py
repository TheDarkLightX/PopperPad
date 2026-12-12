"""Independent actor and service homes, without a private command credential on the server."""
import pytest
from test_peer_retry import local
from test_peer_roundtrip import now, order, serving, submit

from popperpad.authority import Site, Unavailable
from popperpad.core.codec import canonical_json_bytes
from popperpad.peer.client import Refused
from popperpad.peer.endpoint import Endpoint
from popperpad.peer.identity import identity, initialize, load_key, service_key


def test_actor_only_team_and_service_only_voter(tmp_path):
    actor, service, other = (tmp_path / x for x in ("owner", "service", "friend"))
    owner = initialize(actor, client_only=True)
    friend = initialize(other, client_only=True)
    assert initialize(service, credits=8, owner=owner) == owner
    assert identity(actor)["issuer"] is None
    assert not any((actor / name).exists() for name in ("journal.db", "service-key.pem", "peer.pem"))
    assert not (service / "key.pem").exists()
    with pytest.raises(ValueError, match="cannot serve"):
        Endpoint(actor)
    with pytest.raises(ValueError, match="no command key"):
        load_key(service)
    with serving(service) as peer:
        assert peer.address.key != owner
        author = load_key(actor)
        assert submit(peer, author, "account", other=friend)["credit"] == 8
        with pytest.raises(ValueError, match="service keys"):
            peer.prepare(service_key(service), "role", {"person": friend, "role": "worker"})
        for person in (owner, peer.address.key):
            with pytest.raises(Refused, match="owner_required"):
                submit(peer, author, "role", person=person, role="both")
        with pytest.raises(Refused, match="owner_required"):
            submit(peer, load_key(other), "role", person=friend, role="both")
        submit(peer, author, "role", person=friend, role="both")
        job = order(peer, author, friend, "credit", 4)
        assert submit(peer, author, "account", other=friend)["credit"] == 4
    assert not (service / "key.pem").exists()
    cold = local(Endpoint(service, clock=now))
    assert cold.order(job).terms.order.actor == owner
    submit(cold, author, "cancel", job=job)
    assert submit(cold, author, "account", other=friend)["credit"] == 8


def test_disk_pins_owner_supply_and_disallows_service_key_reuse(tmp_path):
    owner = initialize(tmp_path / "actor", client_only=True)
    service = tmp_path / "service"
    initialize(service, 3, owner=owner)
    path = service / "identity.json"
    config = identity(service)
    with pytest.raises(ValueError, match="invalid service"):
        path.write_bytes(canonical_json_bytes({**config, "owner": config["issuer"]}))
        Endpoint(service)
    for delta in ({"owner": "ab" * 32}, {"credits": 4}):
        path.write_bytes(canonical_json_bytes({**config, **delta}))
        with pytest.raises(Unavailable):
            Endpoint(service, clock=now)
    path.write_bytes(canonical_json_bytes(config))
    assert Endpoint(service, clock=now).key_id == config["issuer"]
    (service / "key.pem").touch(mode=0o600)
    with pytest.raises(ValueError, match="owner credentials"):
        Endpoint(service, clock=now)


def test_invalid_local_configuration_fails_before_creating_state(tmp_path):
    unused = tmp_path / "unchanged"
    for options in ({"owner": "unassigned"}, {"credits": -1}, {"credits": 1, "client_only": True},
                    {"owner": "df" * 32, "client_only": True}):
        with pytest.raises(ValueError):
            initialize(unused, **options)
        assert not unused.exists()


def test_voter_path_is_literal_and_missing_voter_is_never_recreated(tmp_path):
    path = tmp_path / "voter #1 ?mode=ro.db"
    with pytest.raises(Unavailable):
        Site.open(path, "team", "one")
    assert not path.exists()
    site = Site.initialize(path, "team", "one")
    assert path.is_file()
    assert Site.open(path, "team", "one") == site
