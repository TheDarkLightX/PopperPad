#!/usr/bin/env python3
"""Replay the science and receipt fixtures through both public readers."""
from dataclasses import replace
import json
from pathlib import Path
import shutil
import subprocess
import sys

from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
from popperpad.adapters.bundle import Bundle, bundle_root, export_bundle, load_bundle_dir, unsigned_bundle_root
from popperpad.adapters.import_receipts import admit_trusted_truth
from popperpad.canonical import canonical_json_bytes, sha256_bytes
from popperpad.cas import ContentAddressedStore
from popperpad.core.result import Reject
from popperpad.core.verifier_receipts import VerifierResult, verifier_key_ref, ReceiptSignatureAlgorithm
from popperpad.refs import Ref
from popperpad.science import LeanReplay, Science, principal
import test_round2_science as fixture
import test_import_authority as authority


class Fixtures:
    def __init__(self, binary, root, lean):
        self.binary = binary
        self.root = root
        self.key = Ed25519PrivateKey.from_private_bytes(bytes(range(32)))
        self.lean = Path(lean)
        self.science = Science(ContentAddressedStore(root=root / "cas"), fixture.SCOPE,
                               {principal(self.key)}, lean=LeanReplay(self.lean, fixture.LEAN_SECONDS))
        self.rows = []

    def pack(self, name, objects, entries):
        bundle_dir = self.root / name
        manifest = export_bundle(
            Bundle(name, tuple(map(Ref, sorted(objects))), (), tuple(map(Ref, sorted(entries)))),
            bundle_dir, objects=objects, blobs={}, created_at=authority._CREATED_AT)
        assert load_bundle_dir(bundle_dir).manifest == manifest
        return bundle_dir, manifest

    def read(self, name, folder, options, claim, status, reason, *, peer=True):
        raw = canonical_json_bytes(options)
        path = folder.parent / (name + ".options.json")
        path.write_bytes(raw)
        actual = json.loads(subprocess.check_output(
            [self.binary, "check-dir", folder, path], text=True))
        citation = actual["citation"]
        claims = {item["claim_ref"]: item for item in actual["claims"]}
        row = claims[claim]
        assert (row["status"], row["reason"]) == (status, reason), (name, row)
        if peer:
            request = {
                "manifest_hex": (folder / "manifest.json").read_bytes().hex(),
                "payloads": {f"sha256:{item.stem[7:]}": item.read_bytes().hex()
                             for item in folder.glob("objects/sha256/*/*.json")},
                **{key: val for key, val in options.items() if key in {"offers", "receipt_policy"}},
            }
            path.with_suffix(".request.json").write_bytes(canonical_json_bytes(request))
            byte_route = json.loads(subprocess.check_output(
                [self.binary, "request"], input=canonical_json_bytes(request)))
            assert byte_route == actual, (name, byte_route, actual)
        self.rows.append(dict(case=name, status=status, reason=reason, citation=citation))
        return row

    def rank(self, name, spec, offers_for, refusal=None):
        ref = self.science.manifest(spec, self.key)
        folder, manifest = self.pack(name, {ref: self.science.cas.get_bytes(ref)}, [ref])
        offers = offers_for(ref)
        try:
            expected = self.science.combine(ref, offers)
        except ValueError:
            assert refusal, name
            self.read(name, folder, {"offers": {ref: offers}}, ref, "refused", refusal)
        else:
            assert refusal is None
            row = self.read(name, folder, {"offers": {ref: offers}}, ref, "exact", "replay_verified")
            assert row["outcome"] == {"witness": expected}, (name, row, expected)
            assert self.rows[-1]["citation"] == {
                "bundle_root": bundle_root(manifest), "content_root": manifest.root_hash,
                "unsigned_bundle_root": unsigned_bundle_root(manifest),
            }

    def proof(self, name, spec, terms, refusal=None):
        ref = self.science.manifest(spec, self.key)
        folder, _ = self.pack(name, {ref: self.science.cas.get_bytes(ref)}, [ref])
        spec = self.science.load(ref)["spec"]
        accepted = {}
        try:
            for lemma, term in sorted(terms.items()):
                kwargs = {"lemma": lemma, "accepted": accepted} if spec["kind"] == "lemma-graph" else {}
                self.science.verify_proof(ref, term, **kwargs)
                accepted[lemma] = term
        except ValueError:
            assert refusal is not None, name
        else:
            assert refusal is None, name
        options = {"lean": {"binary": str(self.lean),
                            "timeout_ms": 1000 * fixture.LEAN_SECONDS,
                            "reviewed_statements": [
                                item["statement"]["sha256"] for item in spec.get("lemmas", {}).values()
                            ] if "lemmas" in spec else [spec["statement"]["sha256"]]},
                   "proofs": {ref: terms}}
        self.read(name, folder, options, ref, "refused" if refusal else "exact",
                  refusal or "replay_verified", peer=False)
        self.read(name + "-without-lean", folder, {}, ref, "provisional", "replay_not_performed")

    def receipt(self, name, *, wrong=False, replay=False, rotated=False):
        objects, claim, _ = authority._truth_objects(
            receipt_result=VerifierResult.REFUTES if replay else VerifierResult.SUPPORTS,
            forge_receipt=wrong)
        folder, manifest = self.pack(name, objects, [claim])
        loaded = load_bundle_dir(folder)
        policy = authority._trusted_policy(manifest)
        public_key = authority._PUBLIC
        key_id = authority._VERIFIER_KEY_ID
        if rotated:
            public_key = self.key.public_key().public_bytes_raw()
            key_id = verifier_key_ref(algorithm=ReceiptSignatureAlgorithm.ED25519, public_key=public_key)
            policy = replace(policy, trusted_verifiers=(replace(policy.trusted_verifiers[0],
                                                                key_id=key_id, public_key=public_key),))
        reference = admit_trusted_truth(loaded, policy)
        assert isinstance(reference, Reject) == (wrong or replay or rotated)
        options = {"receipt_policy": dict(
            verifier_keys={key_id: public_key.hex()},
            accepted_versions=[authority._VERIFIER_VERSION],
            accepted_policy_hashes=[authority._RECEIPT_POLICY_HASH],
            accepted_toolchain_hashes=[authority._TOOLCHAIN_HASH])}
        status = ("refused", "receipt_invalid") if wrong or replay or rotated else ("provisional", "replay_not_performed")
        row = self.read(name, folder, options, claim, *status)
        evidence, = row["receipts"]
        assert evidence["kind"] == "receipt" and evidence["verifier_key"] == authority._VERIFIER_KEY_ID
        if not isinstance(reference, Reject):
            assert evidence["receipt_root"] == reference[0]

    def availability(self):
        spec = fixture.rank_spec()
        ref = self.science.manifest(spec, self.key)
        payload = self.science.cas.get_bytes(ref)
        folder, _ = self.pack("mirror", {ref: payload}, [ref])
        path, = folder.glob("objects/sha256/*/*.json")
        backup = path.read_bytes()
        path.write_bytes(b"changed")
        try:
            load_bundle_dir(folder)
        except ValueError:
            pass
        else:
            raise AssertionError("Python accepted changed bytes")
        process = subprocess.run([self.binary, "check-dir", folder], capture_output=True)
        assert process.returncode, process.stdout
        self.rows.append(dict(case="changed-bytes", status="refused"))
        path.unlink()
        self.read("missing-dependency", folder, {}, ref, "missing", "dependency_missing")
        path.write_bytes(backup)
        self.read("honest-mirror", folder, {"offers": {ref: [fixture.rank_offer(ref)]}},
                  ref, "exact", "replay_verified")
        manifest = folder / "manifest.json"
        raw = manifest.read_bytes()
        manifest.write_bytes(raw.replace(b'"anchor_hints":[]', b'"anchor_hints":{},"anchor_hints":[]'))
        process = subprocess.run([self.binary, "check-dir", folder], capture_output=True)
        assert process.returncode
        manifest.write_bytes(raw)


if __name__ == "__main__":
    binary, folder, lean = sys.argv[1:]
    root = Path(folder)
    root.mkdir()
    f = Fixtures(binary, root, lean)
    offer = fixture.rank_offer
    spec = fixture.rank_spec()
    f.rank("clean-negative", spec, lambda ref: [offer(ref)])
    f.rank("partial-checkpoint", spec, lambda ref: [offer(ref, checked_stop=2), offer(ref, start=2)])
    f.rank("reordered-offers", spec, lambda ref: [offer(ref, start=2), offer(ref, checked_stop=2)])
    f.rank("wrong-statement", spec, lambda ref: [offer(sha256_bytes(b"other manifest"))], "statement_mismatch")
    f.rank("wrapper-mismatch", spec, lambda ref: [offer(ref, runtime=fixture.OTHER_RUNTIME)], "wrapper_mismatch")
    f.rank("short-negative", spec, lambda ref: [offer(ref, stop=1), offer(ref, start=2)], "incomplete_coverage")
    f.rank("overlap", spec, lambda ref: [offer(ref, stop=2), offer(ref, start=1)], "incomplete_coverage")
    f.rank("wrong-output-hash", spec, lambda ref: [{**offer(ref), "output_hash": ref}], "result_mismatch")
    f.rank("false-positive", spec, lambda ref: [offer(ref, witness=1)], "result_mismatch")
    f.rank("false-negative", fixture.rank_spec(target=1), lambda ref: [offer(ref)], "result_mismatch")
    f.rank("honest-positive", fixture.rank_spec(target=1), lambda ref: [offer(ref, witness=1)])
    f.rank("empty-domain", {**spec, "domain": [0, 0]}, lambda ref: [])
    beyond = 2 ** 64  # Smallest natural beyond the u64 rank domain.
    f.rank("beyond-u64", {**fixture.rank_spec(target=beyond), "domain": [beyond, beyond + 1]},
           lambda ref: [offer(ref, start=beyond, stop=beyond + 1, witness=beyond)])
    # Same residues and interval endpoints as the pinned Python fixture census.
    for modulus in range(1, spec["domain"][1] + 1):
        for remainder in range(modulus):
            predicate = dict(op="mod-equals", modulus=modulus, remainder=remainder)
            witness = next((i for i in range(*spec["domain"]) if i % modulus == remainder), None)
            f.rank(f"modulo-{modulus}-{remainder}", {**spec, "predicate": predicate},
                   lambda ref: [offer(ref, witness=witness)])
    f.availability()
    f.receipt("signed-receipt")
    f.receipt("bad-receipt-signature", wrong=True)
    f.receipt("receipt-replay", replay=True)
    f.receipt("rotated-key", rotated=True)
    f.proof("lean-rfl", fixture.proof_spec(), {"claim": "rfl"})
    trailing = {**fixture.proof_spec(), "statement": fixture.proof_statement("0 = 0\n")}
    f.proof("lean-single-terminal-line-break", trailing, {"claim": "rfl"})
    f.proof("lean-wrong-term", fixture.proof_spec(), {"claim": "True.intro"}, "result_mismatch")
    f.proof("lean-sorry", fixture.proof_spec(), {"claim": "sorry"}, "result_mismatch")
    choice = "Nonempty.intro (Classical.choice (Nonempty.intro true))"
    theorem = {**fixture.proof_spec(), "statement": fixture.proof_statement("Nonempty Bool")}
    f.proof("lean-forbidden-axiom", theorem, {"claim": choice}, "forbidden_axiom")
    theorem["statement"] = fixture.proof_statement("Nonempty Bool", ("Classical.choice",))
    f.proof("lean-allowed-axiom", theorem, {"claim": choice})
    lemma = {"statement": fixture.proof_statement(), "requires": []}
    f.proof("lemma-graph", {"kind": "lemma-graph", "question": "Two lemmas",
                            "lemmas": {"first": lemma, "second": {**lemma, "requires": ["first"]}}},
            {"first": "rfl", "second": "prior_first"})
    print(json.dumps(f.rows, indent=2))
