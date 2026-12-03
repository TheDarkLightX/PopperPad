"""Exact job qualification fixtures. Ranks are the smallest split with a proper prefix."""
import os
from pathlib import Path

import pytest
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

from popperpad.cas import ContentAddressedStore
from popperpad.core.codec import canonical_json_bytes, sha256_bytes

SCOPE = "team"
RUNTIME = sha256_bytes(b"enrolled-fixture-runtime")
OTHER_RUNTIME = sha256_bytes(b"other-fixture-runtime")
LEAN_VERSION = "4.30.0"
LEAN_COMMIT = "d024af099ca4bf2c86f649261ebf59565dc8c622"
# A caller-side deadline for the tiny fixture, including cold starts from disk.
LEAN_SECONDS = 30
LEAN_BIN = Path.home() / ".elan/toolchains/leanprover--lean4---v4.30.0/bin/lean"


@pytest.fixture
def team(tmp_path):
    from popperpad.science import Science, LeanReplay, principal

    key = Ed25519PrivateKey.generate()
    cas = ContentAddressedStore(root=tmp_path / "cas")
    lean = LeanReplay(Path(os.environ.get("POPPERPAD_TEST_LEAN", LEAN_BIN)), LEAN_SECONDS)
    return Science(cas, SCOPE, {principal(key)}, lean=lean), key


def rank_spec(*, kind="compute", target=9):
    return {
        "kind": kind, "question": "Does any rank equal the target?",
        "runtime": RUNTIME, "domain": [0, 4], "combine": "ordered-cover",
        "predicate": {"op": "equals", "target": target},
    }


def signed_rank(team, **kwargs):
    science, key = team
    return science.manifest(rank_spec(**kwargs), key)


def rank_offer(ref, start=0, stop=4, checked_stop=None, witness=None, runtime=RUNTIME):
    output = {"witness": witness}
    return {
        "manifest": ref, "start": start, "stop": stop,
        "checked_stop": stop if checked_stop is None else checked_stop,
        "runtime": runtime, "output": output,
        "output_hash": sha256_bytes(canonical_json_bytes(output)),
    }


def proof_statement(source="0 = 0", axioms=()):
    return {
        "source": source, "sha256": sha256_bytes(source.encode()), "toolchain": LEAN_VERSION,
        "lean_commit": LEAN_COMMIT, "mathlib": None, "axioms": list(axioms),
    }


def proof_spec():
    return {
        "kind": "lean-proof", "question": "Is zero reflexive?",
        "statement": proof_statement(),
    }


def test_wrong_manifest(team):
    science, _ = team
    first = signed_rank(team)
    second = signed_rank(team, target=1)
    with pytest.raises(ValueError, match="manifest"):
        science.verify_rank(second, rank_offer(first))


def test_forged_exhaustion(team):
    science, _ = team
    ref = signed_rank(team, kind="counterexample", target=1)
    with pytest.raises(ValueError, match="replay"):
        science.verify_rank(ref, rank_offer(ref))
    assert science.verify_rank(ref, rank_offer(ref, witness=1))["output"] == {"witness": 1}
    assert science.verify_rank(ref, rank_offer(ref, stop=1))["output"] == {"witness": None}


def test_gap(team):
    science, _ = team
    ref = signed_rank(team)
    with pytest.raises(ValueError, match="gap"):
        science.combine(ref, [rank_offer(ref, stop=1), rank_offer(ref, start=2)])
    assert science.combine(ref, [rank_offer(ref, stop=2), rank_offer(ref, start=2)]) is None


def test_overlap_and_checkpoint(team):
    science, _ = team
    ref = signed_rank(team)
    prefix = rank_offer(ref, checked_stop=2)
    assert science.verify_rank(ref, prefix)["checked_stop"] == 2
    with pytest.raises(ValueError, match="overlap"):
        science.combine(ref, [prefix, rank_offer(ref)])
    assert science.combine(ref, [prefix, rank_offer(ref, start=2)]) is None


def test_runtime_mismatch(team):
    science, _ = team
    ref = signed_rank(team)
    with pytest.raises(ValueError, match="runtime"):
        science.verify_rank(ref, rank_offer(ref, runtime=OTHER_RUNTIME))


def test_output_mismatch(team):
    science, _ = team
    ref = signed_rank(team)
    claim = rank_offer(ref)
    claim["output_hash"] = sha256_bytes(b"unrelated output")
    with pytest.raises(ValueError, match="output hash"):
        science.verify_rank(ref, claim)


def test_signed_spec_and_raw_recipe(team):
    science, key = team
    ref = signed_rank(team)
    assert science.load(ref)["spec"] == rank_spec()
    assert science.pull(ref, cuts=(2,)) == ((0, 2), (2, 4))
    tampered = science.cas.get_json(ref)
    tampered["spec"]["question"] = "Different question"
    with pytest.raises(ValueError, match="signature"):
        science.load(science.cas.put_json(tampered).ref)
    with pytest.raises(ValueError, match="domain"):
        science.manifest({**rank_spec(), "domain": [4, 0]}, key)
    recipe = science.cas.put_json({"argv": ["example"]}).ref
    raw = science.manifest({"kind": "raw-recipe", "question": "Run example", "recipe": recipe}, key)
    with pytest.raises(ValueError, match="exact rank"):
        science.pull(raw)


def test_lean_replay_and_census(team):
    science, key = team
    if not science.lean.binary.is_file():
        pytest.skip("Lean fixture requires the pinned toolchain")
    ref = science.manifest(proof_spec(), key)
    assert science.verify_proof(ref, "rfl") == ()
    with pytest.raises(ValueError, match="Lean replay"):
        science.verify_proof(ref, "True.intro")
    with pytest.raises(ValueError, match="proof term"):
        science.verify_proof(ref, "sorry")
    # This construction genuinely depends on the classical choice axiom.
    spec = {**proof_spec(), "statement": proof_statement("Nonempty Bool")}
    classical = science.manifest(spec, key)
    with pytest.raises(ValueError, match="axiom"):
        science.verify_proof(classical, "Nonempty.intro (Classical.choice (Nonempty.intro true))")
    allowed = science.manifest(
        {**spec, "statement": proof_statement("Nonempty Bool", ("Classical.choice",))}, key
    )
    assert science.verify_proof(allowed, "Nonempty.intro (Classical.choice (Nonempty.intro true))") == ("Classical.choice",)


def test_lemma_graph(team):
    science, key = team
    lemma = {"statement": proof_statement(), "requires": []}
    graph = {
        "kind": "lemma-graph", "question": "Build two lemmas",
        "lemmas": {"first": lemma, "second": {**lemma, "requires": ["first"]}},
    }
    ref = science.manifest(graph, key)
    if science.lean.binary.is_file():
        assert science.verify_proof(ref, "rfl", lemma="second") == ()
    with pytest.raises(ValueError, match="cycle"):
        science.manifest({**graph, "lemmas": {"first": {**lemma, "requires": ["first"]}}}, key)


def test_closed_rank_kernel(team):
    """Independent enumerator for the four-rank portability fixture."""
    science, signer = team
    spec = rank_spec()
    lo, hi = spec["domain"]
    for modulus in range(1, hi + 1):  # All nonzero moduli through the fixture domain size.
        for remainder in range(modulus):
            ref = science.manifest(
                {**spec, "predicate": {"op": "mod-equals", "modulus": modulus, "remainder": remainder}}, signer,
            )
            for start in range(lo, hi):
                for stop in range(start + 1, hi + 1):
                    matches = [rank for rank in range(start, stop) if rank % modulus == remainder]
                    witness = min(matches, default=None)
                    assert science.verify_rank(ref, rank_offer(ref, start=start, stop=stop, witness=witness))[
                        "output"
                    ] == {"witness": witness}
