"""A bounty as signed, hash-linked events that anyone can replay to the same state.

A bounty object fixes the terms, the policy and the unit of money. Each later step is an event
that names the one before it and carries its author's signature. The author, the payouts and the
settlement reference are derived from the signer and the state, so an event cannot claim them.
"""
from __future__ import annotations

from collections.abc import Mapping
from dataclasses import dataclass, replace
from typing import TypeAlias

from .codec import canonical_json_bytes, domain_frame
from .ed25519_keys import has_no_holder
from .market import (
    AdvanceBounty,
    BountyState,
    BountyTerms,
    CancelBounty,
    MarketCommand,
    MarketEffect,
    MarketEvidence,
    MarketPolicy,
    OpenBounty,
    OpenChallenge,
    Payout,
    ResolveChallenge,
    SettleBounty,
    SubmitCandidate,
    TransitionReceipt,
    VerifierReceipt,
    VerifierStatement,
    VerifySubmission,
    apply_market_command,
    challenge_verifier_statement,
    initial_bounty,
    submission_verifier_statement,
    verifier_receipt_ref,
    verifier_statement_signing_bytes,
)
from .result import Accept, CommittedFailure, Reject
from .values import SHA256_REF_RE, Amount, DeeplyImmutable, FrozenDict, JsonValue, freeze_json, is_text, is_time
from .verifier import ed25519_verifier_ref, verify_ed25519_signature


BOUNTY_SCHEMA = "popperpad/market/bounty/v1"
EVENT_SCHEMA = "popperpad/market/event/v1"
FIRST_VALID = "first_valid"
# Every later read of a bounty hashes all of it at each step, so nobody may post an event that makes that slow.
MAX_ENTRIES = 64  # in one list
MAX_TEXT = 256  # characters in one string
LAST_RECORDABLE_SECOND = 253_402_300_799  # 9999-12-31T23:59:59Z, the last time a log record can carry

_BOUNTY_FIELDS = ("asset", "bounty_id", "payout_rule", "policy", "schema", "terms")
_TERMS_FIELDS = (
    "accepted_recipe_refs",
    "accepted_verifier_refs",
    "challenge_window_seconds",
    "claim_ref",
    "context_ref",
    "deadline_epoch_s",
    "minimum_submission_bond_atoms",
    "reward_atoms",
    "sponsor_ref",
)
_POLICY_FIELDS = (
    "challenge_resolution_seconds",
    "minimum_bounty_atoms",
    "minimum_challenge_deposit_atoms",
    "minimum_submission_bond_atoms",
    "slashable_findings",
    "treasury_ref",
)
_EVENT_FIELDS = (
    "action",
    "bounty_ref",
    "occurred_at",
    "previous_ref",
    "schema",
    "signature_hex",
    "signer_key_hex",
)


def _action_fields(kind: object) -> tuple[str, ...] | None:
    match kind:
        case "open" | "advance" | "settle" | "cancel":
            return ("kind",)
        case "submit":
            return (
                "artifact_refs",
                "bond_atoms",
                "evidence_refs",
                "kind",
                "recipe_ref",
                "submission_id",
                "verifier_ref",
            )
        case "verify":
            return ("accepted", "kind", "receipt_signature_hex", "submission_id")
        case "challenge":
            return ("challenge_id", "deposit_atoms", "evidence_refs", "finding_kind", "kind", "submission_id")
        case "resolve":
            return ("challenge_id", "kind", "receipt_signature_hex", "upheld")
    return None


@dataclass(frozen=True, slots=True)
class Bounty(DeeplyImmutable):
    """What a sponsor offers. ``asset`` names the unit every amount is counted in."""

    terms: BountyTerms
    policy: MarketPolicy
    asset: str


@dataclass(frozen=True, slots=True)
class MarketEvent(DeeplyImmutable):
    """One authentic step. Only ``parse_market_event`` builds one from outside data."""

    bounty_ref: str
    previous_ref: str
    occurred_at: int
    action: FrozenDict[JsonValue]
    signer_key: bytes

    @property
    def signer_ref(self) -> str:
        return ed25519_verifier_ref(self.signer_key)


@dataclass(frozen=True, slots=True)
class RecordedEvent(DeeplyImmutable):
    """An event and when the log that holds it recorded it, in seconds."""

    event_ref: str
    event: MarketEvent
    recorded_at: int


@dataclass(frozen=True, slots=True)
class BountyBook(DeeplyImmutable):
    """A bounty after its first ``n`` events. ``effects`` are all money movements so far."""

    bounty_ref: str
    bounty: Bounty
    state: BountyState
    head_ref: str
    last_time: int = 0
    effects: tuple[MarketEffect, ...] = ()


@dataclass(frozen=True, slots=True)
class RefusedEvent(DeeplyImmutable):
    event_ref: str
    reason: Reject


@dataclass(frozen=True, slots=True)
class BountyHistory(DeeplyImmutable):
    """The one line of events that counts, and what the rules refused on the way."""

    book: BountyBook
    applied: tuple[str, ...]
    refused: tuple[RefusedEvent, ...]


BookDecision: TypeAlias = (
    Accept[BountyBook, MarketEffect, TransitionReceipt]
    | CommittedFailure[BountyBook, MarketEffect, TransitionReceipt]
    | Reject
)


def parse_bounty(raw: object) -> Bounty | Reject:
    try:
        value = _exact(raw, _BOUNTY_FIELDS, "bounty")
        terms = _exact(value["terms"], _TERMS_FIELDS, "terms")
        policy = _exact(value["policy"], _POLICY_FIELDS, "policy")
        if value["schema"] != BOUNTY_SCHEMA:
            raise ValueError(f"schema must be {BOUNTY_SCHEMA}")
        if value["payout_rule"] != FIRST_VALID:
            raise ValueError(f"payout_rule must be {FIRST_VALID}")
        context_ref = terms["context_ref"]
        last = sum(_time(terms, name) for name in ("deadline_epoch_s", "challenge_window_seconds"))
        if last + _time(policy, "challenge_resolution_seconds") >= LAST_RECORDABLE_SECOND:
            raise ValueError("a pad could never record that the last waiting period is over")
        return Bounty(
            terms=BountyTerms(
                bounty_id=_text(value, "bounty_id"),
                sponsor_ref=_ref(terms, "sponsor_ref"),
                claim_ref=_ref(terms, "claim_ref"),
                context_ref=None if context_ref is None else _ref(terms, "context_ref"),
                reward=_atoms(terms, "reward_atoms"),
                minimum_submission_bond=_atoms(terms, "minimum_submission_bond_atoms"),
                deadline_epoch_s=_time(terms, "deadline_epoch_s"),
                challenge_window_seconds=_time(terms, "challenge_window_seconds"),
                accepted_recipe_refs=frozenset(_refs(terms, "accepted_recipe_refs")),
                accepted_verifier_refs=frozenset(_refs(terms, "accepted_verifier_refs")),
            ),
            policy=MarketPolicy(
                minimum_bounty=_atoms(policy, "minimum_bounty_atoms"),
                minimum_submission_bond=_atoms(policy, "minimum_submission_bond_atoms"),
                minimum_challenge_deposit=_atoms(policy, "minimum_challenge_deposit_atoms"),
                slashable_findings=frozenset(_sorted_texts(policy, "slashable_findings")),
                treasury_ref=_text(policy, "treasury_ref"),
                challenge_resolution_seconds=_time(policy, "challenge_resolution_seconds"),
                version="popperpad/market-policy/v1",
            ),
            asset=_text(value, "asset"),
        )
    except (TypeError, ValueError) as exc:
        return _reject("INVALID_BOUNTY", str(exc))


def parse_market_event(raw: object) -> MarketEvent | Reject:
    """Check an event's form and its signature. Whether it may happen is decided by replay."""

    try:
        value = _exact(raw, _EVENT_FIELDS, "event")
        if value["schema"] != EVENT_SCHEMA:
            raise ValueError(f"schema must be {EVENT_SCHEMA}")
        event = MarketEvent(
            bounty_ref=_ref(value, "bounty_ref"),
            previous_ref=_ref(value, "previous_ref"),
            occurred_at=_time(value, "occurred_at"),
            action=_action(value["action"]),
            signer_key=_hex(value, "signer_key_hex", 32),
        )
        signature = _hex(value, "signature_hex", 64)
        if has_no_holder(event.signer_key):
            raise ValueError("anyone can sign under this signer_key")
    except (TypeError, ValueError) as exc:
        return _reject("INVALID_EVENT", str(exc))
    if not verify_ed25519_signature(
        public_key=event.signer_key,
        signature=signature,
        message=event_signing_bytes(event),
    ):
        return _reject("INVALID_SIGNATURE", "the signature does not match the event and its signer")
    return event


def event_json(event: MarketEvent, signature: bytes) -> FrozenDict[JsonValue]:
    return _event_statement(event).updated(signature_hex=signature.hex())


def event_signing_bytes(event: MarketEvent) -> bytes:
    return domain_frame("market-event/v1", canonical_json_bytes(_event_statement(event)))


def _event_statement(event: MarketEvent) -> FrozenDict[JsonValue]:
    return FrozenDict[JsonValue](
        {
            "schema": EVENT_SCHEMA,
            "bounty_ref": event.bounty_ref,
            "previous_ref": event.previous_ref,
            "occurred_at": event.occurred_at,
            "action": event.action,
            "signer_key_hex": event.signer_key.hex(),
        }
    )


def open_book(bounty_ref: str, bounty: Bounty) -> BountyBook:
    return BountyBook(bounty_ref=bounty_ref, bounty=bounty, state=initial_bounty(bounty.terms), head_ref=bounty_ref)


def verdict_statement(book: BountyBook, action: Mapping[str, JsonValue]) -> VerifierStatement | None:
    """What a verifier signs to verify or resolve now, or None when the entry does not exist."""

    state, policy = book.state, book.bounty.policy
    if action["kind"] == "verify":
        submission = next((s for s in state.submissions if s.submission_id == action["submission_id"]), None)
        if submission is None:
            return None
        verify = VerifySubmission("", submission.submission_id, "", "", action["accepted"] is True, 0)
        return submission_verifier_statement(state, verify, policy, submission)
    challenge = next((c for c in state.challenges if c.challenge_id == action["challenge_id"]), None)
    if challenge is None:
        return None
    resolve = ResolveChallenge("", challenge.challenge_id, "", "", action["upheld"] is True, 0)
    return challenge_verifier_statement(state, resolve, policy, challenge)


def verdict_signing_bytes(statement: VerifierStatement) -> bytes:
    return verifier_statement_signing_bytes(statement)


def apply_market_event(book: BountyBook, event_ref: str, event: MarketEvent) -> BookDecision:
    """Decide one event against the book it follows. A refused event changes nothing."""

    if event.bounty_ref != book.bounty_ref:
        return _reject("WRONG_BOUNTY", event.bounty_ref)
    if event.previous_ref != book.head_ref:
        return _reject("STALE_EVENT", f"the bounty is at {book.head_ref}")
    if event.occurred_at < book.last_time:
        return _reject("TIME_WENT_BACK", f"the event before it is from {book.last_time}")
    command, evidence = _command(book, event)
    decision = apply_market_command(book.state, command, book.bounty.policy, evidence)
    if isinstance(decision, Reject):
        return decision
    following = replace(
        book,
        state=decision.next_state,
        head_ref=event_ref,
        last_time=event.occurred_at,
        effects=(*book.effects, *decision.effects),
    )
    if isinstance(decision, CommittedFailure):
        return CommittedFailure(decision.code, following, decision.effects, decision.receipt, decision.details)
    return Accept(following, decision.effects, decision.receipt)


def replay_bounty(bounty_ref: str, bounty: Bounty, events: tuple[RecordedEvent, ...]) -> BountyHistory:
    """Follow the links from the bounty. Where several events follow the same one, the earliest valid one counts.

    ``events`` are in the order the log recorded them. Later additions can only extend the
    result, never change the part already decided. An event recorded before the time it claims
    never counts, so nobody can end a waiting period early by signing a later time.
    """

    followers: dict[str, list[RecordedEvent]] = {}
    for recorded in events:
        followers.setdefault(recorded.event.previous_ref, []).append(recorded)
    book = open_book(bounty_ref, bounty)
    applied: list[str] = []
    refused: list[RefusedEvent] = []
    while True:
        for recorded in followers.pop(book.head_ref, []):
            decision = _apply_recorded(book, recorded)
            if isinstance(decision, Reject):
                refused.append(RefusedEvent(recorded.event_ref, decision))
                continue
            book = decision.next_state
            applied.append(recorded.event_ref)
            break
        else:
            return BountyHistory(book, tuple(applied), tuple(refused))


def _apply_recorded(book: BountyBook, recorded: RecordedEvent) -> BookDecision:
    if recorded.event.occurred_at > recorded.recorded_at:
        return _reject("NOT_YET_HAPPENED", f"it was recorded at {recorded.recorded_at}")
    return apply_market_event(book, recorded.event_ref, recorded.event)


def net_positions(effects: tuple[MarketEffect, ...]) -> FrozenDict[int]:
    """What each account received minus what it paid in, in atoms."""

    totals: dict[str, int] = {}
    for effect in effects:
        change = -effect.amount.atoms if effect.kind.startswith("lock_") else effect.amount.atoms
        totals[effect.account_ref] = totals.get(effect.account_ref, 0) + change
    return FrozenDict(totals)


def locked_atoms(state: BountyState) -> int:
    """Everything the bounty still holds. Together with the net positions it is always zero."""

    return (
        state.escrow_locked.atoms
        + sum(submission.bond_locked.atoms for submission in state.submissions)
        + sum(challenge.deposit_locked.atoms for challenge in state.challenges)
    )


def _command(book: BountyBook, event: MarketEvent) -> tuple[MarketCommand, MarketEvidence]:
    """The market command an event stands for. Its position in the chain is its command id."""

    action, now = event.action, event.occurred_at
    command_id, signer = event.previous_ref, event.signer_ref
    match action["kind"]:
        case "open":
            terms, policy = book.bounty.terms, book.bounty.policy
            funded = max(terms.reward.atoms, policy.minimum_bounty.atoms)
            return OpenBounty(command_id, signer, Amount(funded), now), MarketEvidence()
        case "submit":
            return SubmitCandidate(
                command_id=command_id,
                submission_id=_text(action, "submission_id"),
                submitter_ref=signer,
                recipe_ref=_ref(action, "recipe_ref"),
                verifier_ref=_ref(action, "verifier_ref"),
                evidence_refs=_refs(action, "evidence_refs"),
                artifact_refs=_refs(action, "artifact_refs"),
                bond=_atoms(action, "bond_atoms"),
                now_epoch_s=now,
            ), MarketEvidence()
        case "verify":
            receipt_ref, evidence = _receipt(book, event)
            return VerifySubmission(
                command_id=command_id,
                submission_id=_text(action, "submission_id"),
                verifier_ref=signer,
                verifier_receipt_ref=receipt_ref,
                accepted=action["accepted"] is True,
                now_epoch_s=now,
            ), evidence
        case "challenge":
            return OpenChallenge(
                command_id=command_id,
                challenge_id=_text(action, "challenge_id"),
                submission_id=_text(action, "submission_id"),
                challenger_ref=signer,
                finding_kind=_text(action, "finding_kind"),
                evidence_refs=_refs(action, "evidence_refs"),
                deposit=_atoms(action, "deposit_atoms"),
                now_epoch_s=now,
            ), MarketEvidence()
        case "resolve":
            receipt_ref, evidence = _receipt(book, event)
            return ResolveChallenge(
                command_id=command_id,
                challenge_id=_text(action, "challenge_id"),
                verifier_ref=signer,
                verifier_receipt_ref=receipt_ref,
                upheld=action["upheld"] is True,
                now_epoch_s=now,
            ), evidence
        case "advance":
            return AdvanceBounty(command_id, now), MarketEvidence()
        case "settle":
            return SettleBounty(command_id, event.previous_ref, _first_valid_payout(book.state), now), MarketEvidence()
    return CancelBounty(command_id, signer, now), MarketEvidence()


def _receipt(book: BountyBook, event: MarketEvent) -> tuple[str, MarketEvidence]:
    """The verdict's receipt. For an entry that does not exist, or a signer who is no verifier, a ref no receipt has.

    What a verifier signs covers the whole state, so this looks at the signer before it builds that.
    """

    is_verifier = event.signer_ref in book.bounty.terms.accepted_verifier_refs
    statement = verdict_statement(book, event.action) if is_verifier else None
    if statement is None:
        return event.previous_ref, MarketEvidence()
    receipt = VerifierReceipt(statement, event.signer_key, _hex(event.action, "receipt_signature_hex", 64))
    return verifier_receipt_ref(receipt), MarketEvidence((receipt,))


def _first_valid_payout(state: BountyState) -> tuple[Payout, ...]:
    """The whole escrow goes to the payable submission that was handed in first."""

    winner = next((s for s in state.submissions if s.submission_id in state.payable_submission_ids), None)
    return () if winner is None else (Payout(winner.submitter_ref, winner.submission_id, state.escrow_locked),)


def _action(raw: JsonValue) -> FrozenDict[JsonValue]:
    kind = raw.get("kind") if isinstance(raw, FrozenDict) else None
    fields = _action_fields(kind)
    if fields is None:
        raise ValueError("action.kind is unknown")
    action = _exact(raw, fields, "action")
    for name in fields:
        if name.endswith("_refs"):
            _refs(action, name)
        elif name.endswith("_ref"):
            _ref(action, name)
        elif name.endswith("_atoms"):
            _atoms(action, name)
        elif name.endswith("_hex"):
            _hex(action, name, 64)
        elif name in ("accepted", "upheld"):
            if type(action[name]) is not bool:
                raise TypeError(f"{name} must be true or false")
        else:
            _text(action, name)
    return action


def _exact(raw: object, fields: tuple[str, ...], name: str) -> FrozenDict[JsonValue]:
    value = freeze_json(raw)
    if not isinstance(value, FrozenDict):
        raise TypeError(f"{name} must be an object")
    if tuple(sorted(value)) != fields:
        raise ValueError(f"{name} must have exactly the fields {', '.join(fields)}")
    return value


def _text(value: Mapping[str, JsonValue], name: str) -> str:
    text = value[name]
    if not is_text(text) or not isinstance(text, str) or not text:
        raise TypeError(f"{name} must be a non-empty string")
    if len(text) > MAX_TEXT:
        raise ValueError(f"{name} must have at most {MAX_TEXT} characters")
    return text


def _ref(value: Mapping[str, JsonValue], name: str) -> str:
    ref = value[name]
    if type(ref) is not str or not SHA256_REF_RE.fullmatch(ref):
        raise ValueError(f"{name} must be sha256:<64hex>")
    return ref


def _refs(value: Mapping[str, JsonValue], name: str) -> tuple[str, ...]:
    refs = _sorted_texts(value, name)
    if not all(SHA256_REF_RE.fullmatch(ref) for ref in refs):
        raise ValueError(f"{name} must contain only sha256:<64hex>")
    return refs


def _sorted_texts(value: Mapping[str, JsonValue], name: str) -> tuple[str, ...]:
    items = value[name]
    if not isinstance(items, tuple):
        raise TypeError(f"{name} must be an array")
    if len(items) > MAX_ENTRIES:
        raise ValueError(f"{name} must hold at most {MAX_ENTRIES} entries")
    texts = tuple(item for item in items if isinstance(item, str) and is_text(item))
    if len(texts) != len(items) or texts != tuple(sorted(set(texts))):
        raise ValueError(f"{name} must contain sorted, distinct strings")
    if any(len(text) > MAX_TEXT for text in texts):
        raise ValueError(f"{name} must contain strings of at most {MAX_TEXT} characters")
    return texts


def _atoms(value: Mapping[str, JsonValue], name: str) -> Amount:
    atoms = value[name]
    if type(atoms) is not int:
        raise TypeError(f"{name} must be an integer")
    return Amount(atoms)


def _time(value: Mapping[str, JsonValue], name: str) -> int:
    seconds = value[name]
    if type(seconds) is not int or not is_time(seconds):
        raise TypeError(f"{name} must be a time in whole seconds")
    return seconds


def _hex(value: Mapping[str, JsonValue], name: str, size: int) -> bytes:
    text = value[name]
    if type(text) is not str or len(text) != 2 * size or text.strip("0123456789abcdef"):
        raise ValueError(f"{name} must be {size} bytes in lowercase hex")
    return bytes.fromhex(text)


def _reject(code: str, reason: str) -> Reject:
    return Reject(code, FrozenDict({"reason": reason}))
