"""Semantic reference for externally serialized service credits.

There is no RPC, network, wallet, signing key, actual contract or ZK verifier
in this module. A caller supplies the trusted state of one external contract
and a current round. Every acceptance replays *all* operations against that
state. A digest or a journal alone has no authority.
"""
from __future__ import annotations

from dataclasses import dataclass

from popperpad.core.codec import canonical_hash, canonical_json_bytes, sha256_bytes
from popperpad.core.peer_codec import MAX_FRAME, uint
from popperpad.core.values import DeeplyImmutable

from . import book, init_terms

Observations = tuple[init_terms.Observation | None, ...]

LIMIT = 64
POLICIES = ("snapshot", "inputs")
PROFILE = "popperpad/model/external/replay/1"


@dataclass(frozen=True, slots=True)
class Action(DeeplyImmutable):
    command: bytes
    evidence: bytes = b""
    received: bytes = b""

    def __post_init__(self):
        if any(type(b) is not bytes for b in (self.command, self.evidence, self.received)):
            raise ValueError("expected exact action bytes")
        uint(len(self.command), MAX_FRAME, 1)
        uint(len(self.evidence), MAX_FRAME)
        if len(self.received) not in (0, 64):
            raise ValueError("unexpected receipt length")
        DeeplyImmutable.__post_init__(self)


def _current(state: book.State, tick: int) -> None:
    if type(state.group) is not book.Contract:
        raise ValueError("external domain required")
    state.group.validate()
    if uint(tick) < max(c.since for c in state.unspent):
        raise ValueError("round reversal")


def direct(state: book.State, tick: int, action: Action, *,
           local: init_terms.Observation | None = None) -> book.State:
    """Baseline for a ledger that evaluates the service itself."""
    _current(state, tick)
    if type(action) is not Action:
        raise ValueError("expected an action")
    proposal = book.propose(state, action.command, tick, action.evidence, action.received, local=local)
    return book._project(state, proposal)


def _snapshot(state: book.State) -> str:
    return canonical_hash("popperpad/model/external/snapshot/1", [
        state.group.book, sorted(map(book.output_id, state.unspent)), sorted(state.retired),
    ])


def _step(state: book.State, tick: int, index: int, action: Action,
          local: init_terms.Observation | None) -> tuple[book.State, str]:
    """Bind the complete source, evidence and transition in execution order."""
    plan = book.propose(state, action.command, tick, action.evidence, action.received, local=local)
    source = next(c for c in state.unspent if c.key == plan.source)
    leaf = canonical_hash("popperpad/model/external/leaf/1", [
        plan.book, tick, index, source.key, book.output_id(source), plan.decision,
        sha256_bytes(action.command), sha256_bytes(action.evidence), sha256_bytes(action.received),
        [book.output_id(c) for c in plan.outputs],
    ])
    return book._project(state, plan), leaf


def _range(state: book.State, tick: int, actions: tuple[Action, ...],
           lo: int, hi: int, local: Observations) -> tuple[book.State, str]:
    """Nonempty ordered range. Recompute the right side from the left result."""
    if hi == lo + 1:
        return _step(state, tick, lo, actions[lo], local[lo])
    mid = (lo + hi) // 2
    intermediate, left = _range(state, tick, actions, lo, mid, local)
    final, right = _range(intermediate, tick, actions, mid, hi, local)
    return final, canonical_hash("popperpad/model/external/join/1", [lo, mid, hi, left, right])


def _replay(state: book.State, tick: int, actions: tuple[Action, ...],
            policy: str, local: Observations) -> tuple[book.State, bytes]:
    _current(state, tick)
    if type(policy) is not str or policy not in POLICIES or type(actions) is not tuple:
        raise ValueError("unsupported statement or batch")
    count = uint(len(actions), LIMIT, 1)
    if any(type(a) is not Action for a in actions):
        raise ValueError("expected actions")
    if type(local) is not tuple or len(local) not in (0, count):
        raise ValueError("unmatched local observation slots")
    final, digest = _range(state, tick, actions, 0, count, local or (None,) * count)
    journal = {
        "domain": PROFILE, "contract": state.group.book, "round": tick,
        "policy": policy, "count": count, "effects": digest,
    }
    if policy == "snapshot":
        journal.update(before=_snapshot(state), after=_snapshot(final))
    return final, canonical_json_bytes(journal)


def prepare(state: book.State, tick: int, actions: tuple[Action, ...], policy: str, *,
            local: Observations = ()) -> bytes:
    """An untrusted submitter can prepare either candidate while disconnected."""
    return _replay(state, tick, actions, policy, local)[1]


def accept(current: book.State, tick: int, actions: tuple[Action, ...],
           policy: str, statement: bytes, *, local: Observations = ()) -> book.State:
    """Model a single atomic ledger invocation against current canonical state.

    The contract selects the domain, time and policy. Only the supplied
    action bytes and the proposed statement come from the submitter.
    Optional Init checks are trusted first-hand observations, one slot
    per action. They cannot come from the submitter or the statement.
    """
    if type(statement) is not bytes or not 0 < len(statement) <= 1024:
        raise ValueError("expected a bounded statement")
    final, expected = _replay(current, tick, actions, policy, local)
    if statement != expected:
        raise ValueError("statement changed or stale")
    return final
