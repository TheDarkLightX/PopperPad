"""Restoring older bytes under the original identity must never supply a vote."""
import pytest

from popperpad.authority import Authority, Site, Unavailable

from test_round2_authority import FIRST_FAILURE_TOLERANCE, INITIAL_CREDITS, change, cluster, ready
from test_round2_science import SCOPE, rank_offer, team


def test_quarantine_out_of_date_replica(team, cluster):
    authority, sites, ref, writer, attempt = ready(team, cluster)
    stale, intact, other = tuple(sites)
    before = sites[stale].path.read_bytes()
    original = Site.open(sites[stale].path, SCOPE, stale)
    authority.sites[other] = None
    receipt = change(authority, writer, "acknowledged", "complete", manifest=ref,
                     attempt=attempt, offer=rank_offer(ref))
    assert sites[stale].path.read_bytes() != before
    sites[stale].path.write_bytes(before)
    restored = Site.open(sites[stale].path, SCOPE, stale)
    assert restored == original and restored.path.read_bytes() == before

    connections = dict(sites, **{stale: restored, intact: None})
    options = dict(f=FIRST_FAILURE_TOLERANCE, scope=SCOPE, science=team[0],
                   credits={"sponsor": INITIAL_CREDITS}, membership=authority.membership)
    unsafe = Authority(connections, **options)
    assert ref in unsafe.state()["jobs"]
    assert "result" not in unsafe.state()["jobs"][ref]  # A matching identity obscures the loss.
    with pytest.raises(ValueError, match="acknowledged tail"):
        unsafe.takeover("known-head", expected_tail=receipt.head)

    protected = Authority(connections, **options, restored_sites={stale})
    with pytest.raises(Unavailable):
        protected.takeover("cannot-open-with-minority", expected_tail=receipt.head)
    protected.sites[intact] = sites[intact]
    successor = protected.takeover("intact-quorum", expected_tail=receipt.head)
    assert successor.epoch > writer.epoch
    assert protected.state()["jobs"][ref]["result"] == receipt.value
