"""Signed job specifications and exact replay for the supported science profiles."""

from __future__ import annotations

import json
import os
import re
import subprocess
from collections.abc import Iterable, Mapping
from dataclasses import dataclass
from pathlib import Path
from tempfile import TemporaryDirectory
from typing import Any

from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

from .cas import ContentAddressedStore
from .core.codec import canonical_hash, canonical_json_bytes, sha256_bytes
from .core.verifier import verify_ed25519_signature
from .refs import REF_RE

MANIFEST_FORMAT = "popperpad/science-manifest/1"
RANK_CHECKER = "popperpad/natural-rank-replay/1"
PROOF_CHECKER = "popperpad/lean-term-replay/1"
RECIPE_CHECKER = "popperpad/raw-recipe/1"
COMMIT_FORMAT = "popperpad/science-commitment/1"
# A secret with the same brute-force security level as the SHA-256 commitment.
SALT_BYTES = 32
RANK_KINDS = frozenset({"compute", "counterexample"})
PROOF_KINDS = frozenset({"lean-proof", "lemma-graph"})
IDENT = r"[A-Za-z][A-Za-z0-9_]*"
QUALIFIED_IDENT = rf"{IDENT}(?:\.{IDENT})*"
HEX_COMMIT = re.compile(r"[0-9a-f]{40}")  # Git SHA-1 revision.
PROOF_TOKENS = re.compile(rf"\s+|{QUALIFIED_IDENT}|[0-9]+|[()]")
AXIOM_LINE = re.compile(r"'round2_claim' depends on axioms: \[(.*)\]")


def natural(value: Any) -> bool:
    return type(value) is int and value >= 0


def _reference(value: Any) -> bool:
    return isinstance(value, str) and REF_RE.fullmatch(value) is not None


def _keys(value: Any, names: set[str], label: str) -> None:
    if not isinstance(value, dict) or value.keys() != names:
        raise ValueError(f"invalid {label} fields")


def _statement(spec: Any) -> None:
    _keys(spec, {"source", "sha256", "toolchain", "lean_commit", "mathlib", "axioms"}, "Lean statement")
    source = spec["source"]
    # The statement is a reviewed type term in a single command argument.
    if (not isinstance(source, str) or not source.strip() or len(source.splitlines()) != 1
            or any(marker in source for marker in ("--", "/-", ":=", "#", "`"))
            or sha256_bytes(source.encode()) != spec["sha256"]):
        raise ValueError("invalid Lean statement source or hash")
    if not isinstance(spec["toolchain"], str) or not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", spec["toolchain"]):
        raise ValueError("invalid Lean toolchain")
    if not isinstance(spec["lean_commit"], str) or not HEX_COMMIT.fullmatch(spec["lean_commit"]):
        raise ValueError("invalid Lean commit")
    revision = spec["mathlib"]
    if revision is not None and (not isinstance(revision, str) or not HEX_COMMIT.fullmatch(revision)):
        raise ValueError("invalid Mathlib revision")
    axioms = spec["axioms"]
    if (not isinstance(axioms, list)
            or any(not isinstance(name, str) or not re.fullmatch(QUALIFIED_IDENT, name)
                   or name == "sorryAx" for name in axioms)
            or axioms != sorted(set(axioms))):
        raise ValueError("invalid allowed axioms")


def lemma_order(lemmas: dict[str, Any]) -> tuple[str, ...]:
    """Return a deterministic dependency order after validating every edge."""
    if not isinstance(lemmas, dict) or not lemmas:
        raise ValueError("invalid lemma graph")
    pending = {}
    for name, item in lemmas.items():
        if not isinstance(name, str) or not re.fullmatch(IDENT, name):
            raise ValueError("invalid lemma name")
        _keys(item, {"statement", "requires"}, "lemma")
        _statement(item["statement"])
        requires = item["requires"]
        if (not isinstance(requires, list) or any(not isinstance(dep, str) or dep not in lemmas for dep in requires)
                or requires != sorted(set(requires))):
            raise ValueError("invalid lemma dependencies")
        pending[name] = set(requires)
    ordered = []
    while pending:
        ready = sorted(name for name, deps in pending.items() if not deps)
        if not ready:
            raise ValueError("lemma graph contains a cycle")
        ordered.extend(ready)
        pending = {name: deps.difference(ready) for name, deps in pending.items() if name not in ready}
    return tuple(ordered)


def check_spec(spec: Any) -> str:
    """Check the closed job language and return its exact checker profile."""
    if not isinstance(spec, dict) or not isinstance(spec.get("question"), str) or not spec["question"].strip():
        raise ValueError("specification requires a question")
    kind = spec.get("kind")
    if not isinstance(kind, str):
        raise ValueError("invalid job kind")
    common = {"kind", "question"}
    if kind in RANK_KINDS:
        _keys(spec, common | {"domain", "combine", "predicate", "runtime"}, "rank specification")
        domain = spec["domain"]
        if (not isinstance(domain, list) or len(domain) != 2  # Half-open interval has two endpoints.
                or not all(map(natural, domain)) or domain[0] > domain[1]):
            raise ValueError("invalid half-open rank domain")
        if spec["combine"] != "ordered-cover" or not _reference(spec["runtime"]):
            raise ValueError("invalid combine rule or runtime")
        predicate = spec["predicate"]
        if not isinstance(predicate, dict):
            raise ValueError("invalid predicate")
        if predicate.get("op") == "equals":
            _keys(predicate, {"op", "target"}, "equality predicate")
            if not natural(predicate["target"]):
                raise ValueError("invalid equality target")
        elif predicate.get("op") == "mod-equals":
            _keys(predicate, {"op", "modulus", "remainder"}, "modular predicate")
            modulus, remainder = predicate["modulus"], predicate["remainder"]
            if not natural(modulus) or not natural(remainder) or remainder >= modulus:
                raise ValueError("invalid modular predicate")
        else:
            raise ValueError("unknown decidable predicate")
        return RANK_CHECKER
    if kind == "lean-proof":
        _keys(spec, common | {"statement"}, "proof specification")
        _statement(spec["statement"])
        return PROOF_CHECKER
    if kind == "lemma-graph":
        _keys(spec, common | {"lemmas"}, "lemma graph")
        lemma_order(spec["lemmas"])
        return PROOF_CHECKER
    if kind == "raw-recipe":
        _keys(spec, common | {"recipe"}, "raw recipe")
        if not _reference(spec["recipe"]):
            raise ValueError("invalid recipe reference")
        return RECIPE_CHECKER
    raise ValueError("unknown job kind")


def _signed(domain: str, body: dict[str, Any]) -> bytes:
    return canonical_json_bytes({"domain": domain, "body": body})


def principal(key: Ed25519PrivateKey) -> str:
    return key.public_key().public_bytes_raw().hex()


def _authenticated(domain: str, record: dict[str, Any], key_field: str) -> None:
    body = dict(record)
    try:
        signature = bytes.fromhex(body.pop("signature"))
        key = bytes.fromhex(body[key_field])
        if signature.hex() != record["signature"] or key.hex() != body[key_field]:
            raise ValueError("non-canonical key or signature")
    except (TypeError, ValueError) as error:
        raise ValueError("invalid signature encoding") from error
    if not verify_ed25519_signature(public_key=key, signature=signature, message=_signed(domain, body)):
        raise ValueError("invalid signature")


def _proof_expression(term: Any) -> str:
    """Admit applications of named terms, numerals and parentheses only."""
    if not isinstance(term, str) or not term.strip():
        raise ValueError("invalid proof term")
    offset = depth = 0
    for match in PROOF_TOKENS.finditer(term):
        value = match[0]
        if match.start() != offset or value in {"sorry", "admit", "by"}:
            raise ValueError("invalid proof term")
        offset = match.end()
        depth += (value == "(") - (value == ")")
        if depth < 0:
            raise ValueError("unbalanced proof term")
    if offset != len(term) or depth:
        raise ValueError("invalid proof term")
    return term


@dataclass(frozen=True)
class LeanReplay:
    """Replay in an installed, operator-trusted Lean executable and Init library."""

    binary: Path
    timeout: float

    def check(self, statement: dict[str, Any], proof: str,
              premises: Iterable[tuple[str, str, str]] = ()) -> tuple[str, ...]:
        if statement["mathlib"] is not None:
            raise ValueError("Mathlib replay environment unavailable")
        if self.timeout <= 0 or not Path(self.binary).is_absolute():
            raise ValueError("Lean replay requires an absolute tool path and a positive deadline")
        executable = str(self.binary)
        environment = {**os.environ, "LEAN_PATH": "", "LEAN_NUM_THREADS": "1"}
        # No user imports, tactic blocks, macros or file/module names in submitted proof terms.
        source = ["import Init"]
        for name, type_source, term in premises:
            source.append(f"theorem prior_{name} : ({type_source}) := ({_proof_expression(term)})")
        source += [f"theorem round2_claim : ({statement['source']}) := ({_proof_expression(proof)})",
                   "#print axioms round2_claim"]
        try:
            with TemporaryDirectory(prefix="popperpad-lean-") as root:
                version = subprocess.run([executable, "--version"], cwd=root, env=environment,
                                         timeout=self.timeout, capture_output=True, text=True, check=True).stdout
                match = re.search(r"\bversion ([0-9.]+), [^,]+, commit ([0-9a-f]+),", version)
                if not match or match.groups() != (statement["toolchain"], statement["lean_commit"]):
                    raise ValueError("Lean toolchain mismatch")
                path = Path(root) / "Replay.lean"
                path.write_text("\n".join(source) + "\n", encoding="utf-8")
                # One thread supports hosts that share CPU with the authority. Trust level zero checks imports.
                result = subprocess.run([executable, "-j", "1", "-t", "0", "--json", str(path)],
                                        cwd=root, env=environment, timeout=self.timeout,
                                        capture_output=True, text=True)
        except (OSError, subprocess.SubprocessError) as error:
            raise ValueError("Lean replay unavailable") from error
        if result.returncode:
            raise ValueError(f"Lean replay failed: {result.stdout.strip() or result.stderr.strip()}")
        try:
            messages = [json.loads(line) for line in result.stdout.splitlines()]
            if any(message["severity"] in {"error", "warning"} for message in messages):
                raise ValueError("Lean replay emitted a diagnostic")
            audit, = (message["data"].strip() for message in messages if message["severity"] == "information")
        except (ValueError, KeyError, TypeError) as error:
            raise ValueError("Lean replay did not return one clean axiom census") from error
        if audit == "'round2_claim' does not depend on any axioms":
            return ()
        match = AXIOM_LINE.fullmatch(audit)
        if not match:
            raise ValueError("Lean replay returned an unrecognized axiom census")
        axioms = tuple(sorted(part.strip() for part in match[1].split(",")))
        if "sorryAx" in axioms or not set(axioms) <= set(statement["axioms"]):
            raise ValueError("forbidden Lean axiom")
        return axioms


def _submission_digest(who: str, manifest: str, lemma: str | None, proof: str, salt: str) -> str:
    if not isinstance(salt, str) or not re.fullmatch(rf"[0-9a-f]{{{2 * SALT_BYTES}}}", salt):
        raise ValueError("invalid commitment salt")
    if not isinstance(proof, str):
        raise ValueError("invalid revealed proof")
    return canonical_hash(COMMIT_FORMAT, {
        "principal": who, "manifest": manifest, "lemma": lemma,
        "proof": sha256_bytes(proof.encode()), "salt": salt,
    })


def signed_commitment(key: Ed25519PrivateKey, manifest: str, lemma: str | None,
                      proof: str, salt: str) -> dict[str, Any]:
    who = principal(key)
    body = {"principal": who, "manifest": manifest, "lemma": lemma,
            "commitment": _submission_digest(who, manifest, lemma, proof, salt)}
    return {**body, "signature": key.sign(_signed(COMMIT_FORMAT, body)).hex()}


def verify_commitment(submission: Any, manifest: str) -> None:
    _keys(submission, {"manifest", "lemma", "principal", "commitment", "signature"}, "submission")
    if submission["manifest"] != manifest or not _reference(submission["commitment"]):
        raise ValueError("commitment manifest mismatch")
    _authenticated(COMMIT_FORMAT, submission, "principal")


def check_opening(submission: dict[str, Any], proof: str, salt: str) -> None:
    digest = _submission_digest(submission["principal"], submission["manifest"], submission["lemma"], proof, salt)
    if digest != submission["commitment"]:
        raise ValueError("commitment opening mismatch")


class Science:
    """Trusted local verifier. A worker report carries data and receives no authority."""

    def __init__(self, cas: ContentAddressedStore, scope: str, authors: Iterable[str], *,
                 lean: LeanReplay | None = None):
        if not isinstance(scope, str) or not scope:
            raise ValueError("scope required")
        self.cas, self.scope, self.authors, self.lean = cas, scope, frozenset(authors), lean

    def manifest(self, specification: dict[str, Any], author: Ed25519PrivateKey) -> str:
        spec = json.loads(canonical_json_bytes(specification))
        checker = check_spec(spec)
        body = {"format": MANIFEST_FORMAT, "scope": self.scope, "author": principal(author),
                "spec": spec, "checker": checker}
        record = {**body, "signature": author.sign(_signed(MANIFEST_FORMAT, body)).hex()}
        self.check_manifest(sha256_bytes(canonical_json_bytes(record)), record)
        if checker == RECIPE_CHECKER:
            self.cas.get_bytes(spec["recipe"])
        return self.cas.put_json(record).ref

    def load(self, ref: str) -> dict[str, Any]:
        record = self.cas.get_json(ref)
        self.check_manifest(ref, record)
        return record

    def check_manifest(self, ref: str, record: Any) -> None:
        _keys(record, {"format", "scope", "author", "spec", "checker", "signature"}, "manifest")
        if (record["format"] != MANIFEST_FORMAT or record["scope"] != self.scope
                or not isinstance(record["author"], str) or record["author"] not in self.authors
                or ref != sha256_bytes(canonical_json_bytes(record))):
            raise ValueError("manifest format, scope, author or identity mismatch")
        _authenticated(MANIFEST_FORMAT, record, "author")
        if check_spec(record["spec"]) != record["checker"]:
            raise ValueError("manifest checker mismatch")

    def pull(self, ref: str, *, cuts: tuple[int, ...] = ()) -> tuple[tuple[int, int], ...]:
        manifest = self.load(ref)
        if manifest["checker"] != RANK_CHECKER:
            raise ValueError("manifest does not have an exact rank domain")
        lo, hi = manifest["spec"]["domain"]
        points = (lo, *cuts, hi)
        if any(not natural(cut) for cut in points):
            raise ValueError("invalid rank cut")
        if lo == hi and not cuts:
            return ()
        pieces = tuple(zip(points, points[1:]))
        if any(start >= stop for start, stop in pieces):
            raise ValueError("rank cuts must be strictly ordered inside the domain")
        return pieces

    def verify_rank(self, ref: str, offer: Any, *, record: dict[str, Any] | None = None) -> dict[str, Any]:
        if record is None:
            record = self.load(ref)
        else:
            self.check_manifest(ref, record)
        _keys(offer, {"manifest", "start", "stop", "checked_stop", "runtime", "output", "output_hash"}, "offer")
        if offer["manifest"] != ref or record["checker"] != RANK_CHECKER:
            raise ValueError("exact rank manifest mismatch")
        spec = record["spec"]
        if offer["runtime"] != spec["runtime"]:
            raise ValueError("runtime mismatch")
        start, stop, checked_stop = (offer[field] for field in ("start", "stop", "checked_stop"))
        lo, hi = spec["domain"]
        if not all(map(natural, (start, stop, checked_stop))) or not lo <= start < checked_stop <= stop <= hi:
            raise ValueError("invalid checked interval")
        output = offer["output"]
        _keys(output, {"witness"}, "rank output")
        if output["witness"] is not None and not natural(output["witness"]):
            raise ValueError("invalid rank witness")
        if sha256_bytes(canonical_json_bytes(output)) != offer["output_hash"]:
            raise ValueError("output hash mismatch")
        predicate = spec["predicate"]
        if predicate["op"] == "equals":
            target = predicate["target"]
            first = target if start <= target < checked_stop else None
        else:
            # Smallest rank in this congruence class. All further solutions differ by the positive modulus.
            modulus, residue = predicate["modulus"], predicate["remainder"]
            candidate = start + (residue - start) % modulus
            first = candidate if candidate < checked_stop else None
        if output["witness"] != first:
            raise ValueError("rank replay disagrees with the claimed result")
        return json.loads(canonical_json_bytes(offer))

    def combine(self, ref: str, offers: Iterable[dict[str, Any]]) -> int | None:
        record = self.load(ref)
        if record["checker"] != RANK_CHECKER:
            raise ValueError("manifest does not have an exact rank domain")
        pieces = [self.verify_rank(ref, offer, record=record) for offer in offers]
        cursor, end = record["spec"]["domain"]
        witness = None
        for piece in sorted(pieces, key=lambda item: item["start"]):
            if piece["start"] < cursor:
                raise ValueError("overlapping coverage")
            if piece["start"] > cursor:
                raise ValueError("gap in coverage")
            cursor = piece["checked_stop"]
            if witness is None:
                witness = piece["output"]["witness"]
        if cursor != end:
            raise ValueError("gap at end of coverage")
        return witness

    def verify_proof(self, ref: str, proof: str, *, lemma: str | None = None,
                     record: dict[str, Any] | None = None,
                     accepted: Mapping[str, str] | None = None) -> tuple[str, ...]:
        if record is None:
            record = self.load(ref)
        else:
            self.check_manifest(ref, record)
        spec = record["spec"]
        if self.lean is None or record["checker"] != PROOF_CHECKER:
            raise ValueError("Lean replay unavailable for this manifest")
        if spec["kind"] == "lean-proof" and lemma is None:
            return self.lean.check(spec["statement"], proof)
        if spec["kind"] != "lemma-graph" or lemma not in spec["lemmas"]:
            raise ValueError("unknown lemma")
        graph = spec["lemmas"]
        dependencies = set(graph[lemma]["requires"])
        order = lemma_order(graph)
        for name in reversed(order):
            if name in dependencies:
                dependencies.update(graph[name]["requires"])
        premises = []
        if accepted is not None:
            for name in order:
                if name in dependencies:
                    if name not in accepted:
                        raise ValueError("missing accepted lemma prerequisite")
                    premises.append((name, graph[name]["statement"]["source"], accepted[name]))
        return self.lean.check(graph[lemma]["statement"], proof, premises)
