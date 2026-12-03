"""Real SQLite site calls. f=1 is the first topology with a minority."""
import pytest
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

from test_round2_science import (
    SCOPE, proof_spec, proof_statement, rank_offer, signed_rank, team,
)

FIRST_FAILURE_TOLERANCE = 1
# Increasing logical times distinguish review, commit, reveal and expiration.
REVIEW, REVEAL, EXPIRES, ORIGINAL_DUE = range(1, 5)
INITIAL_CREDITS = 5


@pytest.fixture
def cluster(tmp_path, team):
    from popperpad.authority import Authority, Site

    science, _ = team
    f = FIRST_FAILURE_TOLERANCE
    sites = {f"site-{i}": Site.initialize(tmp_path / f"{i}.db", SCOPE, f"site-{i}")
             for i in range(2 * f + 1)}
    authority = Authority(sites, f=f, scope=SCOPE, science=science, credits={"sponsor": INITIAL_CREDITS})
    return authority, sites


def change(authority, writer, intent, kind, **data):
    return authority.change(writer, authority.state()["head"], intent, kind, **data)


def ready(team, cluster):
    authority, sites = cluster
    ref = signed_rank(team)
    writer = authority.takeover("primary")
    change(authority, writer, "admit", "admit", manifest=ref, due=ORIGINAL_DUE)
    grant = change(authority, writer, "grant", "grant", manifest=ref).value
    return authority, sites, ref, writer, grant


def test_old_writer_every_effect(team, cluster):
    from popperpad.science import signed_commitment

    authority, _, ref, old, _ = ready(team, cluster)
    science, owner = team
    next_job = signed_rank(team, target=3)
    proof_ref = science.manifest(proof_spec(), owner)
    change(authority, old, "proof-job", "admit", manifest=proof_ref, due=ORIGINAL_DUE,
           sponsor="sponsor", rewards={"proof": 1}, review_until=REVIEW, reveal_at=REVEAL, expires=EXPIRES)
    ticket = change(authority, old, "out", "provider", manifest=ref, request="capacity").value
    replacement = authority.takeover("replacement")
    attempt = change(authority, replacement, "live", "grant", manifest=ref).value
    salt = os_random_salt()
    commitment = signed_commitment(owner, proof_ref, None, "rfl", salt)
    stages = (
        (("admit", {"manifest": next_job, "due": ORIGINAL_DUE}),
         ("grant", {"manifest": ref}),
         ("checkpoint", {"manifest": ref, "attempt": attempt, "offer": rank_offer(ref, checked_stop=2)}),
         ("complete", {"manifest": ref, "attempt": attempt, "offer": rank_offer(ref)}),
         ("provider", {"manifest": ref, "request": "new-capacity"}),
         ("delivered", {"outbox": ticket}),
         ("fund", {"manifest": proof_ref, "now": REVIEW})),
        (("commit", {"manifest": proof_ref, "submission": commitment, "now": REVIEW}),),
        (("reveal", {"manifest": proof_ref, "submission": commitment, "proof": "rfl",
                     "salt": salt, "now": REVEAL}),
         ("expire", {"manifest": proof_ref, "now": EXPIRES})),
    )
    for stage in stages:
        before = authority.state()
        for effect, data in stage:
            with pytest.raises(ValueError, match="stale writer"):
                change(authority, old, f"stale-{effect}", effect, **data)
        assert authority.state() == before
        for effect, data in stage:
            if effect in {"fund", "commit"}:
                change(authority, replacement, f"new-{effect}", effect, **data)


def test_stale_head(team, cluster):
    authority, _, ref, writer, _ = ready(team, cluster)
    old = authority.state()["head"]
    change(authority, writer, "provider", "provider", manifest=ref, request="capacity")
    assert old != authority.state()["head"]
    with pytest.raises(ValueError, match="stale head"):
        authority.change(writer, old, "other", "provider", manifest=ref, request="other")


def test_lost_reply_restore_regrant(team, cluster):
    from popperpad.authority import Site

    authority, sites, ref, writer, attempt = ready(team, cluster)
    # Drop the caller response after the real storage commit returns.
    def lost_reply():
        change(authority, writer, "finish", "complete", manifest=ref, attempt=attempt, offer=rank_offer(ref))
        raise TimeoutError("reply lost")

    with pytest.raises(TimeoutError, match="reply lost"):
        lost_reply()
    acknowledged_head = authority.state()["head"]
    for name, site in sites.items():
        authority.sites[name] = Site.open(site.path, SCOPE, name)
    replacement = authority.takeover("replacement", expected_tail=acknowledged_head)
    result = change(authority, replacement, "finish", "complete", manifest=ref, attempt=attempt, offer=rank_offer(ref))
    state = authority.state()
    assert result.head == acknowledged_head
    assert len(state["jobs"][ref]["coverage"]) == 1
    assert len(state["outbox"]) == 1
    with pytest.raises(ValueError, match="already covered"):
        change(authority, replacement, "same-work-new-intent", "grant", manifest=ref)


def test_partial_acknowledged_tail(team, cluster):
    from popperpad.authority import Authority, Site

    authority, sites, ref, writer, _ = ready(team, cluster)
    snapshot = {name: site.path.read_bytes() for name, site in sites.items()}
    receipt = change(authority, writer, "acknowledged", "provider", manifest=ref, request="retain-this")
    for name, site in sites.items():
        # Inject rollback of every persisted suffix while retaining disk identity.
        site.path.write_bytes(snapshot[name])
    restored = Authority({name: Site.open(site.path, SCOPE, name) for name, site in sites.items()},
                         f=FIRST_FAILURE_TOLERANCE, scope=SCOPE, science=team[0],
                         credits={"sponsor": INITIAL_CREDITS}, membership=authority.membership)
    with pytest.raises(ValueError, match="acknowledged tail"):
        restored.takeover("replacement", expected_tail=receipt.head)


def test_due_and_regranted_suffix(team, cluster):
    authority, _, ref, writer, attempt = ready(team, cluster)
    change(authority, writer, "part", "checkpoint", manifest=ref, attempt=attempt, offer=rank_offer(ref, checked_stop=2))
    replacement = authority.takeover("replacement")
    grant = change(authority, replacement, "regrant", "grant", manifest=ref).value
    assert grant["due"] == ORIGINAL_DUE
    assert grant["start"] == 2
    with pytest.raises(ValueError, match="attempt"):
        change(authority, replacement, "stale-attempt", "complete", manifest=ref, attempt=attempt,
               offer=rank_offer(ref, start=2))
    change(authority, replacement, "finish", "complete", manifest=ref, attempt=grant, offer=rank_offer(ref, start=2))
    assert authority.state()["jobs"][ref]["result"] == {"witness": None}


def test_provider_retry_after_quorum_loss(team, cluster):
    from popperpad.authority import Unavailable

    authority, sites, ref, writer, _ = ready(team, cluster)
    issued = change(authority, writer, "reserve", "provider", manifest=ref, request="capacity")
    names = tuple(sites)
    authority.sites[names[0]] = None
    replacement = authority.takeover("replacement", expected_tail=issued.head)
    repeated = change(authority, replacement, "reserve", "provider", manifest=ref, request="capacity")
    assert repeated == issued
    authority.sites[names[1]] = None
    with pytest.raises(Unavailable):
        authority.takeover("minority")
    authority.sites[names[0]] = sites[names[0]]
    resumed = authority.takeover("resumed", expected_tail=issued.head)
    alias = change(authority, resumed, "alias", "provider", manifest=ref, request="capacity")
    assert alias.value == issued.value
    assert len(authority.state()["outbox"]) == 1


def test_math_commit_review_and_refund(team, cluster):
    from popperpad.science import signed_commitment, principal

    authority, _ = cluster
    science, owner = team
    if not science.lean.binary.is_file():
        pytest.skip("Lean fixture requires the pinned toolchain")
    first = Ed25519PrivateKey.generate()
    second = Ed25519PrivateKey.generate()
    salt = os_random_salt()
    claim = signed_commitment(first, science.manifest(proof_spec(), owner), None, "rfl", salt)
    ref = claim["manifest"]
    writer = authority.takeover("primary")
    change(authority, writer, "admit", "admit", manifest=ref, due=ORIGINAL_DUE,
           sponsor="sponsor", rewards={"proof": 2}, review_until=REVIEW, reveal_at=REVEAL, expires=EXPIRES)
    with pytest.raises(ValueError, match="review"):
        change(authority, writer, "premature", "fund", manifest=ref, now=0)
    change(authority, writer, "fund", "fund", manifest=ref, now=REVIEW)
    change(authority, writer, "commit", "commit", manifest=ref, submission=claim, now=REVIEW)
    stolen = signed_commitment(second, ref, None, "rfl", salt)
    with pytest.raises(ValueError, match="commit"):
        change(authority, writer, "steal", "reveal", manifest=ref, submission=stolen,
               proof="rfl", salt=salt, now=REVEAL)
    with pytest.raises(ValueError, match="commit"):
        change(authority, writer, "last-moment", "commit", manifest=ref, submission=stolen, now=REVEAL)
    change(authority, writer, "accept", "reveal", manifest=ref, submission=claim, proof="rfl", salt=salt, now=REVEAL)
    assert authority.state()["credits"][principal(first)] == 2
    graph = {"kind": "lemma-graph", "question": "Two linked lemmas",
             "lemmas": {"a": {"statement": proof_statement(), "requires": []},
                        "b": {"statement": proof_statement(), "requires": ["a"]}}}
    other = science.manifest(graph, owner)
    # Stage an independent bounty at admission before its later funding window.
    later_review = EXPIRES
    change(authority, writer, "admit-graph", "admit", manifest=other, due=ORIGINAL_DUE,
           sponsor="sponsor", rewards={"a": 1, "b": 1}, review_until=later_review,
           reveal_at=later_review + 1, expires=later_review + 2)
    change(authority, writer, "fund-graph", "fund", manifest=other, now=later_review)
    claims = {lemma: signed_commitment(first, other, lemma, "rfl", salt) for lemma in ("a", "b")}
    for lemma, submission in claims.items():
        change(authority, writer, f"commit-{lemma}", "commit", manifest=other,
               submission=submission, now=later_review)
    with pytest.raises(ValueError, match="prerequisite"):
        change(authority, writer, "out-of-order", "reveal", manifest=other,
               submission=claims["b"], proof="rfl", salt=salt, now=later_review + 1)
    change(authority, writer, "accept-a", "reveal", manifest=other, submission=claims["a"],
           proof="rfl", salt=salt, now=later_review + 1)
    change(authority, writer, "expire", "expire", manifest=other, now=later_review + 2)
    credits = authority.state()["credits"]
    assert credits["sponsor"] == INITIAL_CREDITS - 3
    assert credits[principal(first)] == 3


def os_random_salt():
    import secrets
    from popperpad.science import SALT_BYTES

    return secrets.token_hex(SALT_BYTES)


def test_counterexample_funding_and_exact_credit(team, cluster):
    authority, _ = cluster
    ref = signed_rank(team, kind="counterexample", target=3)
    writer = authority.takeover("primary")
    change(authority, writer, "admit-bounty", "admit", manifest=ref, due=ORIGINAL_DUE,
           sponsor="sponsor", credit_per_rank=1, review_until=REVIEW, expires=EXPIRES)
    with pytest.raises(ValueError, match="funded"):
        change(authority, writer, "unfunded", "grant", manifest=ref, worker="solver")
    change(authority, writer, "fund", "fund", manifest=ref, now=REVIEW)
    grant = change(authority, writer, "first", "grant", manifest=ref, worker="solver", stop=2).value
    change(authority, writer, "first-result", "complete", manifest=ref, attempt=grant, offer=rank_offer(ref, stop=2))
    state = authority.state()
    assert state["credits"]["solver"] == 2
    assert "result" not in state["jobs"][ref]
    grant = change(authority, writer, "second", "grant", manifest=ref, worker="solver").value
    with pytest.raises(ValueError, match="replay"):
        change(authority, writer, "wrong", "complete", manifest=ref, attempt=grant, offer=rank_offer(ref, start=2))
    change(authority, writer, "second-result", "complete", manifest=ref, attempt=grant,
           offer=rank_offer(ref, start=2, witness=3))
    state = authority.state()
    assert state["credits"] == {"sponsor": INITIAL_CREDITS - 4, "solver": 4}
    assert state["jobs"][ref]["result"] == {"witness": 3}
    assert len(state["outbox"]) == 2


def test_disk_loss_cannot_replace_voter(team, cluster):
    from popperpad.authority import Authority, Site, Unavailable

    authority, sites, ref, writer, _ = ready(team, cluster)
    ack = change(authority, writer, "work", "provider", manifest=ref, request="rank")
    names = tuple(sites)
    membership = authority.membership
    sites[names[0]].path.unlink()
    with pytest.raises(Unavailable):
        Site.open(sites[names[0]].path, SCOPE, names[0])
    fresh = Site.initialize(sites[names[0]].path, SCOPE, names[0])
    restarted = Authority(
        {names[0]: fresh, names[1]: sites[names[1]], names[2]: None},
        f=FIRST_FAILURE_TOLERANCE, scope=SCOPE, science=team[0], credits={"sponsor": INITIAL_CREDITS},
        membership=membership,
    )
    with pytest.raises(Unavailable):
        restarted.takeover("blank-voter", expected_tail=ack.head)
    restarted.sites[names[2]] = sites[names[2]]
    restarted.takeover("real-voter", expected_tail=ack.head)
    assert len(restarted.state()["outbox"]) == 1


@pytest.mark.parametrize("lost_index", range(2 * FIRST_FAILURE_TOLERANCE + 1))
def test_loss_of_any_single_site(team, cluster, lost_index):
    authority, sites, ref, writer, _ = ready(team, cluster)
    receipt = change(authority, writer, "before", "provider", manifest=ref, request="before")
    lost = tuple(sites)[lost_index]
    authority.sites[lost] = None
    replacement = authority.takeover("replacement", expected_tail=receipt.head)
    change(authority, replacement, "during", "provider", manifest=ref, request="during")
    for name in sites:
        authority.sites[name] = None
    from popperpad.authority import Unavailable
    with pytest.raises(Unavailable):
        authority.state()
    for name, site in sites.items():
        if name != lost:
            authority.sites[name] = site
    authority.takeover("resumed")
    assert len(authority.state()["outbox"]) == 2


def test_reordered_ballots_and_duplicates(tmp_path):
    from popperpad.authority import Site

    site = Site.initialize(tmp_path / "site.db", SCOPE, "site")
    first, second = (1, "first"), (2, "second")
    # Call the actual acceptor with delayed and duplicate requests.
    site.promise("configuration", 0, first)
    site.promise("configuration", 0, second)
    assert not site.accept("configuration", 0, first, b"old")
    assert site.accept("configuration", 0, second, b"new")
    reopened = Site.open(site.path, SCOPE, "site")
    assert reopened.accept("configuration", 0, second, b"new")
    assert not reopened.accept("configuration", 0, second, b"different")
    assert reopened.promise("configuration", 0, first).value == b"new"


@pytest.mark.parametrize("chosen", [False, True], ids=["before-majority", "after-majority"])
def test_process_crash_at_durable_cut(team, cluster, chosen):
    import json
    import multiprocessing
    import os

    from popperpad.authority import Site

    authority, sites, ref, writer, _ = ready(team, cluster)
    cut = FIRST_FAILURE_TOLERANCE + int(chosen)
    head = authority.state()["head"]

    def child_process():
        real_accept = Site.accept
        completed = 0

        def crash_after_commit(site, config, slot, ballot, payload):
            nonlocal completed
            ok = real_accept(site, config, slot, ballot, payload)
            if ok and json.loads(payload)["intent"] == "crash-intent":
                completed += 1
                if completed == cut:
                    os._exit(0)
            return ok

        Site.accept = crash_after_commit
        authority.change(writer, head, "crash-intent", "provider", manifest=ref, request="crash")
        os._exit(1)

    if "fork" not in multiprocessing.get_all_start_methods():
        pytest.skip("crash qualification uses fork")
    process = multiprocessing.get_context("fork").Process(target=child_process)
    process.start()
    # Bound a failed fixture even on slow disks using the existing cold-start deadline.
    from test_round2_science import LEAN_SECONDS
    process.join(LEAN_SECONDS)
    if process.is_alive():
        process.kill()
        process.join()
        pytest.fail("crash qualification child timed out")
    assert process.exitcode == 0
    authority.sites[next(iter(sites))] = None
    next_writer = authority.takeover("reopened", expected_tail=head)
    assert len(authority.state()["outbox"]) == int(chosen)
    change(authority, next_writer, "crash-intent", "provider", manifest=ref, request="crash")
    assert len(authority.state()["outbox"]) == 1


def test_materialize_exact_provenance_after_cas_loss(team, cluster):
    authority, _, ref, writer, attempt = ready(team, cluster)
    change(authority, writer, "finish", "complete", manifest=ref, attempt=attempt, offer=rank_offer(ref))
    science, _ = team
    stores = authority.materialize(ref)
    assert stores["manifest"] == ref
    artifact, = stores["pieces"]
    assert science.cas.get_json(artifact)["offer"] == rank_offer(ref)
    for address in (ref, artifact):
        science.cas._path_for_ref(address).unlink()
    assert authority.materialize(ref) == stores
    assert science.load(ref)["scope"] == SCOPE


@pytest.mark.parametrize("f", [0, FIRST_FAILURE_TOLERANCE + 1])
def test_caller_sets_membership(tmp_path, team, f):
    from popperpad.authority import Authority, Site, Unavailable

    science, _ = team
    roster = {f"site-{i}": Site.initialize(tmp_path / f"site-{i}.db", SCOPE, f"site-{i}")
              for i in range(2 * f + 1)}
    authority = Authority(roster, f=f, scope=SCOPE, science=science, credits={})
    writer = authority.takeover("primary")
    ref = signed_rank(team)
    created = change(authority, writer, "job", "admit", manifest=ref, due=ORIGINAL_DUE)
    names = tuple(roster)
    for name in names[:f]:
        authority.sites[name] = None
    replacement = authority.takeover("replacement", expected_tail=created.head)
    change(authority, replacement, "intent", "provider", manifest=ref, request="under-f")
    authority.sites[names[f]] = None
    with pytest.raises(Unavailable):
        authority.state()


def test_concurrent_coordinators_compare_one_head(team, cluster, monkeypatch):
    from concurrent.futures import ThreadPoolExecutor
    from threading import Event

    from popperpad.authority import Authority, Unavailable
    from test_round2_science import LEAN_SECONDS

    authority, sites, ref, writer, _ = ready(team, cluster)
    second = Authority(sites, f=FIRST_FAILURE_TOLERANCE, scope=SCOPE, science=team[0],
                       credits={"sponsor": INITIAL_CREDITS}, membership=authority.membership)
    head = authority.state()["head"]
    first_prepared, release_first = Event(), Event()
    store = authority._store

    def hold_first(ballot, entry):
        if entry["intent"] == "first":
            first_prepared.set()
            assert release_first.wait(LEAN_SECONDS)
        store(ballot, entry)

    monkeypatch.setattr(authority, "_store", hold_first)
    # Delay the first coordinator after its compare, letting the second commit at the same head.
    with ThreadPoolExecutor(max_workers=1) as worker:
        first = worker.submit(authority.change, writer, head, "first", "provider", manifest=ref, request="first")
        try:
            assert first_prepared.wait(LEAN_SECONDS)
            second.change(writer, head, "other", "provider", manifest=ref, request="other")
        finally:
            release_first.set()
        with pytest.raises(Unavailable, match="acknowledge"):
            first.result()
    authority.takeover("replay")
    ticket, = authority.state()["outbox"].values()
    assert ticket["data"]["request"] == "other"
