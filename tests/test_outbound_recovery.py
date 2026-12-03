"""Funded leases keep their scope, checked prefix and original due across recovery."""
import pytest
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

from popperpad.authority import Authority
from popperpad.science import principal

from test_round2_authority import INITIAL_CREDITS, change, cluster
from test_round2_science import RUNTIME, SCOPE, rank_offer, rank_spec, signed_rank, team

# Consecutive authority ticks distinguish review, a live lease, its expiry
# and later enrollment and funding deadlines without imposing wall-time limits.
REVIEW, FIRST_EXPIRY, ENROLLMENT_END, FUNDING_END, OLD_DUE, NEW_DUE = range(1, 7)
# Minimum positive grant and proper checkpoint for the fixture's four ranks.
RANK_PRICE, CHECKED_PREFIX = range(1, 3)


def funded(authority, writer, ref, sponsor="sponsor", due=OLD_DUE, *, fund=True):
    change(authority, writer, f"admit:{ref}", "admit", manifest=ref, sponsor=sponsor,
           credit_per_rank=RANK_PRICE, review_until=REVIEW + authority.state()["time"],
           expires=NEW_DUE + authority.state()["time"], due=due)
    if fund:
        return change(authority, writer, f"fund:{ref}", "fund", manifest=ref,
                      now=authority.state()["time"] + REVIEW)


def outbound(authority, writer, key, client_key, refs, clock, *, enrolled=True, lease=REVIEW):
    from popperpad.outbound import Capability, WorkClient, WorkEndpoint

    capability = Capability(principal(client_key), frozenset(refs), RUNTIME, clock[0] + ENROLLMENT_END,
                            lease)
    endpoint = WorkEndpoint(authority, writer, key, {"approved": capability} if enrolled else {},
                            lambda: clock[0])
    client = WorkClient(SCOPE, client_key, "approved", principal(key), endpoint.handle)
    return endpoint, client


def test_expired_lease_recovers_exact_suffix(team, cluster):
    from popperpad.outbound import WorkClient

    authority, sites = cluster
    writer = authority.takeover("primary")
    ref = signed_rank(team, kind="counterexample")
    funded(authority, writer, ref)
    clock = [REVIEW]
    key, worker, reserve, stranger = (Ed25519PrivateKey.generate() for _ in
                                      ("authority", "worker", "reserved worker", "unenrolled worker"))
    endpoint, client = outbound(authority, writer, key, worker, {ref}, clock)
    foreign = WorkClient(SCOPE, stranger, "approved", principal(key), endpoint.handle)
    with pytest.raises(PermissionError, match="capability"):
        foreign.ask("pull", "foreign", manifest=ref)
    with pytest.raises(PermissionError, match="capability"):
        client.ask("pull", "other-manifest", manifest=signed_rank(team, target=0))
    first = client.ask("pull", "pull-first", manifest=ref)
    assert first == client.ask("pull", "pull-first", manifest=ref)
    with pytest.raises(ValueError, match="lease"):
        client.ask("pull", "overlapping-pull", manifest=ref)
    with pytest.raises(ValueError, match="request id"):
        client.ask("complete", "pull-first", manifest=ref, attempt=first.value["attempt"], offer=rank_offer(ref))
    with pytest.raises(ValueError, match="replay"):
        client.ask("complete", "forged", manifest=ref,
                   attempt=first.value["attempt"], offer=rank_offer(ref, witness=0))
    with pytest.raises(ValueError, match="completion"):
        client.ask("complete", "incomplete", manifest=ref, attempt=first.value["attempt"],
                   offer=rank_offer(ref, checked_stop=CHECKED_PREFIX))
    prefix = client.ask("checkpoint", "checked-prefix", manifest=ref, attempt=first.value["attempt"],
                        offer=rank_offer(ref, checked_stop=CHECKED_PREFIX))
    old_suffix = client.ask("pull", "pull-suffix", manifest=ref)
    clock[0] = FIRST_EXPIRY
    with pytest.raises(ValueError, match="expired lease"):
        client.ask("complete", "too-late", manifest=ref, attempt=old_suffix.value["attempt"],
                   offer=rank_offer(ref, start=CHECKED_PREFIX))
    authority_options = dict(f=(len(sites) - 1) // 2, scope=SCOPE, science=team[0],
                             credits={"sponsor": INITIAL_CREDITS}, membership=authority.membership)
    new_authority = Authority(sites, **authority_options)
    successor = new_authority.takeover("reserved", expected_tail=prefix.head)
    with pytest.raises(ValueError, match="stale writer"):
        client.ask("pull", "old-endpoint", manifest=ref)
    reserved_endpoint, reserved = outbound(new_authority, successor, key, reserve, {ref}, clock)
    suffix = reserved.ask("pull", "recover", manifest=ref).value["attempt"]
    assert (suffix["start"], suffix["due"], suffix["epoch"]) == (CHECKED_PREFIX, OLD_DUE, successor.epoch)
    with pytest.raises(ValueError, match="stale attempt"):
        reserved.ask("complete", "stale", manifest=ref, attempt=old_suffix.value["attempt"],
                     offer=rank_offer(ref, start=CHECKED_PREFIX))
    def lose_reply(endpoint_pin, request):
        reserved_endpoint.handle(endpoint_pin, request)
        raise TimeoutError("worker response lost after commit")

    disconnected = WorkClient(SCOPE, reserve, "approved", principal(key), lose_reply)
    with pytest.raises(TimeoutError, match="response lost"):
        disconnected.ask("complete", "complete", manifest=ref, attempt=suffix,
                         offer=rank_offer(ref, start=CHECKED_PREFIX))
    # A fresh authority has to reconstruct the committed result and receipt.
    recovered = Authority(sites, **authority_options)
    _, reserved = outbound(recovered, successor, key, reserve, {ref}, clock)
    completed = reserved.ask("receipt", "reopen-receipt", for_id="complete")
    assert completed is not None
    assert reserved.ask("receipt", "query-result", for_id="complete") == completed
    assert reserved.ask("complete", "complete", manifest=ref, attempt=suffix,
                        offer=rank_offer(ref, start=CHECKED_PREFIX)) == completed
    state = recovered.state()
    assert len(state["jobs"][ref]["coverage"]) == CHECKED_PREFIX
    assert state["credits"][principal(worker)] == state["credits"][principal(reserve)] == CHECKED_PREFIX
    clock[0] = FIRST_EXPIRY + ENROLLMENT_END
    with pytest.raises(PermissionError, match="capability"):
        reserved.ask("receipt", "expired-enrollment", for_id="complete")


def test_signed_endpoint_response_is_pinned(team, cluster):
    from popperpad.outbound import WorkClient

    authority, _ = cluster
    writer = authority.takeover("primary")
    key, mismatched, worker = (Ed25519PrivateKey.generate() for _ in ("trusted", "wrong", "worker"))
    endpoint, _ = outbound(authority, writer, mismatched, worker, set(), [REVIEW])
    client = WorkClient(SCOPE, worker, "approved", principal(key), endpoint.handle)
    with pytest.raises(PermissionError, match="endpoint"):
        client.ask("receipt", "read", for_id="uncommitted")
    trusted, _ = outbound(authority, writer, key, worker, set(), [REVIEW])

    def altered(endpoint_pin, request):
        reply = trusted.handle(endpoint_pin, request)
        reply["receipt"] = {"head": RUNTIME, "value": None}
        return reply

    client = WorkClient(SCOPE, worker, "approved", principal(key), altered)
    with pytest.raises(PermissionError, match="signature"):
        client.ask("receipt", "read", for_id="uncommitted")


def test_prepaid_clearing_alternates_contribution_with_oldest_due(team, cluster):
    authority, _ = cluster
    writer = authority.takeover("primary")
    key, donor, worker = (Ed25519PrivateKey.generate() for _ in ("endpoint", "contributor", "worker"))
    ref = signed_rank(team, kind="counterexample")
    funded(authority, writer, ref)
    clock = [REVIEW]
    _, contributing = outbound(authority, writer, key, donor, {ref}, clock)
    attempt = contributing.ask("pull", "earning-lease", manifest=ref).value["attempt"]
    earned = contributing.ask("complete", "earn", manifest=ref, attempt=attempt, offer=rank_offer(ref))
    assert contributing.ask("complete", "earn", manifest=ref, attempt=attempt, offer=rank_offer(ref)) == earned
    with pytest.raises(ValueError, match="stale attempt"):
        contributing.ask("complete", "second-award", manifest=ref, attempt=attempt, offer=rank_offer(ref))

    def job(target):
        science, author = team
        return science.manifest({**rank_spec(kind="counterexample", target=target), "domain": [0, RANK_PRICE]}, author)

    unfunded, older, later, later_still, separate = (
        job(target) for target in range(FUNDING_END, FUNDING_END + len(
            ("unfunded", "older", "later", "later still", "separate enrollment"),
        ))
    )
    funded(authority, writer, unfunded, fund=False)
    funded(authority, writer, older, due=OLD_DUE)
    funded(authority, writer, later, sponsor=principal(donor), due=NEW_DUE)
    funded(authority, writer, separate, sponsor=principal(donor), due=NEW_DUE)
    funded(authority, writer, later_still, sponsor=principal(donor), due=NEW_DUE)
    clock[0] = authority.state()["time"]
    _, client = outbound(authority, writer, key, worker, {unfunded, older, later, later_still}, clock)
    with pytest.raises(ValueError, match="funded"):
        client.ask("pull", "unfunded", manifest=unfunded)
    first = client.ask("pull", "contribution-turn").value
    assert first["manifest"] == later
    assert client.ask("pull", "contribution-turn").value == first
    _, other_scope = outbound(authority, writer, key, donor, {separate}, clock)
    assert other_scope.ask("pull", "separate-turn").value["manifest"] == separate
    second = client.ask("pull", "oldest-due-turn").value
    assert second["manifest"] == older
    client.ask("complete", "cleared", manifest=older, attempt=second["attempt"],
               offer=rank_offer(older, stop=RANK_PRICE))
    state = authority.state()
    escrow = sum(job["bounty"]["escrow"] for job in state["jobs"].values())
    assert sum(state["credits"].values()) + escrow == INITIAL_CREDITS
