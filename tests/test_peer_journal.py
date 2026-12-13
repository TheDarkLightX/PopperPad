"""Recovery uses real original-disk acceptors. No simulated payment side table."""
from concurrent.futures import ThreadPoolExecutor
from dataclasses import asdict

import pytest
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

from popperpad.authority import Site, Unavailable
from popperpad.cas import ContentAddressedStore
from popperpad.core.codec import canonical_json_bytes, sha256_bytes
from popperpad.core.peer_codec import decode
from popperpad.core.peer_exchange import COMMAND, Caps, offered
from popperpad.core.peer_reader import result_for
from popperpad.peer.client import Client, science
from popperpad.peer.identity import sign
from popperpad.peer.journal import PeerJournal
from popperpad.peer.transport import Address
from popperpad.science import Science, principal

PRICE = 6
SUPPLY = 10
CAPS = Caps(64, 1, 64 << 20, 10)


class Team:
    def __init__(self, folder):
        self.now = 100
        self.owner, self.a, self.b = (Ed25519PrivateKey.generate() for _ in range(3))
        self.issuer = principal(Ed25519PrivateKey.generate())
        self.client = Client(Address(self.issuer, "127.0.0.1", 1), clock=lambda: self.now)
        self.sites = {i: Site.initialize(folder / (i + ".db"), self.issuer, i) for i in "abc"}
        self.science = Science(ContentAddressedStore(root=folder / "cas"), self.issuer, (principal(self.owner),))
        self.book = self.connect()
        self.writer = self.book.takeover("first")

    def connect(self, down=()):
        sites = {i: None if i in down else Site.open(s.path, s.scope, s.name) for i, s in self.sites.items()}
        return PeerJournal(sites, f=1, scope=self.issuer, owner=principal(self.owner),
                           credits={principal(self.owner): SUPPLY},
                           science=self.science, clock=lambda: self.now,
                           membership={i: s.incarnation for i, s in self.sites.items()})

    def send(self, key, action, **args):
        return self.book.submit(self.writer, self.client.prepare(key, action, args)).value

    def member(self, key, role="worker"):
        self.send(self.owner, "role", person=principal(key), role=role)

    def balance(self, key):
        return self.send(key, "account", other=self.issuer)["credit"]

    def post(self):
        problem = {"kind": "two-squares", "question": "a² + b² = 65", "n": 65}
        return self.send(self.owner, "post", record=science(self.owner, self.issuer, problem),
                         mode="credit", amount=PRICE, worker=None, topic="math")["job"]

    def claim(self, job, key):
        grant = self.send(key, "claim", job=job, mode="credit", amount=PRICE, limit=0, caps=asdict(CAPS))
        return {"job": job, "attempt": grant["attempt"]}

    def answer(self, ref, key):
        problem = self.book.read_order(ref["job"]).terms.problem
        return self.client.prepare(key, "finish", {**ref, "answer": result_for(problem, [1, 8])})


@pytest.fixture
def team(tmp_path):
    return Team(tmp_path)


def test_batched_offers_recheck_only_requested_jobs_at_the_current_head(team, monkeypatch):
    t = team
    t.member(t.a, "requester")
    t.member(t.b)
    record = science(t.a, t.issuer, {"kind": "two-squares", "question": "sum", "n": 65})
    jobs = [t.send(t.a, "post", record=record, mode="gift", amount=0,
                   worker=None, topic=topic)["job"] for topic in ["math"] * 7 + ["other"]]
    seen = []

    def observed(deal, buyer, epoch, now):
        seen.append(deal.terms.order.job)
        return offered(deal, buyer, epoch, now)

    monkeypatch.setattr("popperpad.peer.journal.offered", observed)
    selected = [jobs[4], jobs[0]]
    result = t.book.offers("math", selected)
    assert seen == selected
    assert [sha256_bytes(canonical_json_bytes(item)) for item in result] == selected
    for missing in (jobs[-1], sha256_bytes(b"unknown offer")):
        with pytest.raises(ValueError, match="offers changed"):
            t.book.offers("math", [jobs[0], missing])
    with pytest.raises(ValueError, match="duplicate job"):
        t.book.offers("math", [jobs[0], jobs[0]])

    t.send(t.b, "claim", job=jobs[4], mode="gift", amount=0, limit=0, caps=asdict(CAPS))
    with pytest.raises(ValueError, match="offers changed"):
        t.book.offers("math", selected)
    t.now = t.book.read_order(jobs[4]).lease.expires
    assert t.book.offers("math", selected) == result
    t.member(t.a, "none")
    t.member(t.a, "requester")
    with pytest.raises(ValueError, match="offers changed"):
        t.book.offers("math", selected)


def test_one_claim_concurrent_revocation_and_retry_after_expiry(team):
    t = team
    for key in (t.a, t.b):
        t.member(key)
    job = t.post()
    assert t.book.lookup("math") == (job,)

    def attempt(key):
        try:
            return t.claim(job, key)
        except ValueError as error:
            assert str(error) == "lease_live"
            return None

    with ThreadPoolExecutor(max_workers=2) as pool:
        refs = list(pool.map(attempt, (t.a, t.b)))
    assert refs.count(None) == 1
    winner, loser = (t.b, t.a) if refs[0] is None else (t.a, t.b)
    ref = refs[0] or refs[1]
    assert not t.book.lookup("math")
    t.send(winner, "start", **ref)
    assert t.book.current(**ref)
    t.member(winner, "none")
    assert not t.book.current(**ref)
    t.member(winner)
    assert not t.book.current(**ref)
    with pytest.raises(ValueError, match="stale_grant"):
        t.book.submit(t.writer, t.answer(ref, winner))
    with pytest.raises(ValueError, match="lease_live"):
        t.send(t.owner, "cancel", job=job)
    t.now += CAPS.wall_seconds
    assert t.book.lookup("math") == (job,)
    other = t.claim(job, loser)
    assert other != ref
    t.send(loser, "start", **other)
    t.book.submit(t.writer, t.answer(other, loser))
    assert [t.balance(k) for k in (t.owner, winner, loser)] == [SUPPLY - PRICE, 0, PRICE]


@pytest.mark.parametrize("after_write", [False, True])
def test_boundary_of_durable_accept_and_lost_reply(team, monkeypatch, after_write):
    t = team
    t.member(t.a)
    ref = t.claim(t.post(), t.a)
    t.send(t.a, "start", **ref)
    raw = t.answer(ref, t.a)
    store = t.book._store

    def interrupt(ballot, entry):
        if after_write:
            store(ballot, entry)
        raise OSError("interrupted write")

    with monkeypatch.context() as m:
        m.setattr(t.book, "_store", interrupt)
        with pytest.raises(OSError, match="interrupted"):
            t.book.submit(t.writer, raw)
    assert t.balance(t.a) == (PRICE if after_write else 0)
    assert t.book.current(**ref) is (not after_write)
    receipt = t.book.submit(t.writer, raw)
    assert receipt.value["answer"] == sha256_bytes(canonical_json_bytes(decode(raw)["body"]["answer"]))
    receipt.value["amount"] = 999
    # The replay memo is immutable to its callers, even in the current process.
    assert t.book.submit(t.writer, raw).value["amount"] == PRICE
    first_writer, first = t.writer, t.book
    t.book = t.connect(down="a")
    t.writer = t.book.takeover("new", expected_tail=receipt.head)
    t.now += 1000
    again = t.book.submit(t.writer, raw)
    assert again.head == receipt.head and again.value["amount"] == PRICE
    assert t.balance(t.a) == PRICE
    with pytest.raises(ValueError, match="stale writer"):
        first.submit(first_writer, raw)
    with pytest.raises(Unavailable):
        t.connect(down="bc").takeover("minority")
    with pytest.raises(ValueError, match="tail"):
        t.connect().takeover("unknown-tail", expected_tail=sha256_bytes(b"never-acknowledged"))


def test_takeover_reissues_only_after_fresh_consent_and_old_finish_cannot_pay(team):
    t = team
    t.member(t.a)
    t.member(t.b)
    job = t.post()
    prior = t.claim(job, t.a)
    t.send(t.a, "start", **prior)
    stale = t.answer(prior, t.a)
    t.book = t.connect(down="b")
    t.writer = t.book.takeover("recovered")
    assert not t.book.current(**prior)
    assert t.book.lookup("math") == (job,)
    with pytest.raises(ValueError, match="stale_grant"):
        t.book.submit(t.writer, stale)
    ref = t.claim(job, t.b)
    assert ref["attempt"] != prior["attempt"]
    t.send(t.b, "start", **ref)
    with pytest.raises(ValueError, match="stale_grant"):
        t.book.submit(t.writer, stale)
    t.book.submit(t.writer, t.answer(ref, t.b))
    assert [t.balance(k) for k in (t.owner, t.a, t.b)] == [SUPPLY - PRICE, 0, PRICE]


def test_expiry_closes_on_boundary_and_never_mints_credit(team):
    t = team
    t.member(t.a)
    job = t.post()
    with pytest.raises(ValueError, match="not_expired"):
        t.send(t.b, "expire", job=job)
    with pytest.raises(ValueError, match="not_participant"):
        t.send(t.b, "cancel", job=job)
    t.now += 119
    ref = t.claim(job, t.a)
    t.send(t.a, "start", **ref)
    t.now += 1
    assert not t.book.current(**ref)
    assert not t.book.lookup("math")
    with pytest.raises(ValueError, match="offer_inactive"):
        t.book.submit(t.writer, t.answer(ref, t.a))
    t.send(t.b, "expire", job=job)
    with pytest.raises(ValueError, match="unknown_or_closed"):
        t.send(t.owner, "cancel", job=job)
    assert (t.balance(t.owner), t.balance(t.a)) == (SUPPLY, 0)
    t.now -= 1
    with pytest.raises(ValueError, match="regressed"):
        t.balance(t.owner)


def test_same_actor_nonce_cannot_change_membership_or_be_repurposed(team):
    t = team
    raw = t.client.prepare(t.owner, "role", {"person": principal(t.a), "role": "worker"})
    accepted = t.book.submit(t.writer, raw)
    record = decode(raw)
    record.pop("signature")
    record["body"]["role"] = "both"
    with pytest.raises(ValueError, match="reused"):
        t.book.submit(t.writer, canonical_json_bytes(sign(t.owner, COMMAND, record)))
    assert accepted == t.book.submit(t.writer, raw)
    with pytest.raises(ValueError, match="owner_required"):
        t.send(t.a, "role", person=principal(t.b), role="both")


def test_warm_reads_and_commands_only_project_newly_acquired_slots(team, monkeypatch):
    t = team
    t.member(t.a)
    replay = t.book._replay
    visits = []

    def count(book, entry):
        visits.append(entry["kind"])
        return replay(book, entry)

    monkeypatch.setattr(t.book, "_replay", count)
    for _ in range(4):
        job = t.post()
        assert t.book.lookup("math") == (job,)
        t.send(t.owner, "cancel", job=job)
        assert t.balance(t.owner) == SUPPLY
    assert visits == []
    # Force an independent reconstruction on a quorum and a fence on the old coordinator.
    cold = t.connect(down="c")
    fresh = cold.takeover("replacement")
    assert not t.book.lookup("math")
    assert visits == ["fence"]
    assert cold.read_order(job) == t.book.read_order(job)
    assert cold.submit(fresh, t.client.prepare(t.owner, "account", {"other": t.issuer})).value["credit"] == SUPPLY


def test_team_allocation_respects_role_supply_escrow_and_retry(team):
    t = team
    recipient = principal(t.a)
    t.member(t.a)
    with pytest.raises(ValueError, match="requester_required"):
        t.send(t.owner, "allocate", person=recipient, amount=4)
    t.member(t.a, "both")
    with pytest.raises(ValueError, match="owner_required"):
        t.send(t.b, "allocate", person=recipient, amount=4)
    for recipient_id in (t.issuer, principal(t.owner)):
        with pytest.raises(ValueError, match="requester_required"):
            t.send(t.owner, "allocate", person=recipient_id, amount=4)
    for value in (0, -1, True):
        with pytest.raises(ValueError):
            t.send(t.owner, "allocate", person=recipient, amount=value)
    job = t.post()
    with pytest.raises(ValueError, match="insufficient_credit"):
        t.send(t.owner, "allocate", person=recipient, amount=SUPPLY)
    request = t.client.prepare(t.owner, "allocate", {"person": recipient, "amount": SUPPLY - PRICE})
    receipt = t.book.submit(t.writer, request)
    assert receipt.value == {"person": recipient, "amount": SUPPLY - PRICE}
    assert (t.balance(t.owner), t.balance(t.a)) == (0, SUPPLY - PRICE)
    t.book = t.connect(down="c")
    t.writer = t.book.takeover("new", expected_tail=receipt.head)
    assert t.book.submit(t.writer, request) == receipt
    t.send(t.owner, "cancel", job=job)
    assert (t.balance(t.owner), t.balance(t.a)) == (PRICE, SUPPLY - PRICE)


def test_signed_expiry_batches_include_only_elapsed_active_orders(team):
    t = team
    first = t.post()
    assert not t.book.expired(16)
    t.now += 120
    assert t.book.expired(16) == (first,)
    t.send(t.a, "expire", job=first)
    second = t.post()
    assert t.book.expired(16) == ()
    t.now += 120
    assert t.book.expired(1) == (second,)
    t.send(t.a, "expire", job=second)
    assert not t.book.expired(16)
    assert t.balance(t.owner) == SUPPLY
    for value in (0, 513, True):
        with pytest.raises(ValueError):
            t.book.expired(value)


def test_directed_barter_can_be_declined_without_debt(team):
    t = team
    t.member(t.a, "both")
    spec = {"kind": "two-squares", "question": "a² + b² = 65", "n": 65}
    job = t.send(t.owner, "post", record=science(t.owner, t.issuer, spec),
                 mode="barter", amount=4, worker=principal(t.a), topic="math")["job"]
    with pytest.raises(ValueError, match="not_participant"):
        t.send(t.b, "cancel", job=job)
    t.send(t.a, "cancel", job=job)
    assert t.send(t.owner, "account", other=principal(t.a))["owe"] == 0
    reverse = t.send(t.a, "post", record=science(t.a, t.issuer, spec),
                     mode="barter", amount=4, worker=principal(t.owner), topic="math")
    assert reverse["phase"] == "open"


def test_replay_rechecks_write_set_even_when_visible_receipt_is_unchanged(team):
    t = team
    t.member(t.a)
    t.post()
    entries = t.book._chosen
    for field, expected in (("transition", "transition disagrees"), ("receipt", "receipt disagrees")):
        cold = t.book._origin()
        for raw in entries[:-1]:
            t.book._replay(cold, t.book._checked_entry(cold, raw))
        entry = decode(entries[-1])
        if field == "receipt":
            entry["payload"][field]["phase"] = "cancelled"
        else:
            entry["payload"][field] = sha256_bytes(b"different write set")
        with pytest.raises(ValueError, match=expected):
            t.book._replay(cold, t.book._checked_entry(cold, canonical_json_bytes(entry)))


def test_repeating_identical_role_keeps_the_running_grant_current(team):
    t = team
    t.member(t.a)
    ref = t.claim(t.post(), t.a)
    t.send(t.a, "start", **ref)
    t.member(t.a)
    assert t.book.current(**ref)


def test_receipt_only_prefix_replays_old_role_generations_without_downgrade(team):
    t = team
    t.member(t.a)
    t.member(t.a)
    t.post()
    entries = list(map(decode, t.book._chosen))
    book = t.book._origin()

    def replay(entry):
        entry["previous"] = book.head
        t.book._replay(book, t.book._checked_entry(book, canonical_json_bytes(entry)))

    replay(entries[0])
    for entry in entries[1:3]:
        entry["kind"] = "peer"
        del entry["payload"]["transition"]
        replay(entry)
    assert book.member(principal(t.a)).generation == 2
    assert not book.upgraded
    from popperpad.core.peer_exchange import authenticate, step, transition_ref

    post = entries[3]
    cmd = authenticate(canonical_json_bytes(post["payload"]["command"]), t.issuer)
    view = book.project(cmd, t.now)
    post["payload"]["transition"] = transition_ref(view, cmd, step(view, cmd))
    replay(post)
    assert book.upgraded
    with pytest.raises(ValueError, match="different journal profile"):
        replay(entries[1])
