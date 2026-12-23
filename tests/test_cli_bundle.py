"""Moving parts of one pad to another: bundle files, signatures, IPFS, and a bounty two pads work on together."""
from __future__ import annotations

import itertools
import json
import shutil

import pytest

from adapters.test_kubo_client import node, tree  # noqa: F401
from popperpad import cli
from popperpad.adapters import (
    SignatureAlgorithm,
    TrustedSigner,
    TrustPolicy,
    bundle_root,
    bundle_signer_ref,
    export_bundle,
    gather_from_pad,
    import_bundle,
    load_bundle_dir,
    prepare_directory,
    related_refs,
    sign_bundle,
)
from popperpad.core.codec import canonical_json_bytes, sha256_bytes
from popperpad.keys import SigningKey
from popperpad.market_book import Market
from popperpad.pad import PopperPad
from popperpad.refs import ValidationError
from test_market_events import ALICE, BOB, JUDGE, SPONSOR, bounty, signed, submit

ED25519 = SignatureAlgorithm.ED25519
NO_NODE = "http://127.0.0.1:1"


@pytest.fixture
def pads(tmp_path):
    made = [PopperPad(root=tmp_path / name) for name in ("source", "target")]
    for pad in made:
        pad.init()
    return made


@pytest.fixture
def key(tmp_path):
    return SigningKey.create(tmp_path / "key.pem")


def run(capsys, pad, *args):
    code = cli.main(["--pad", str(pad.root), *map(str, args)])
    result = json.loads(capsys.readouterr().out)
    assert code == (0 if result["ok"] else 1)
    return result


def recipe(name):
    return {"schema": "popperpad/recipe/v1", "recipe_id": name, "kind": "command", "mode": "refute",
            "verdict_on_pass": "refute", "command": ["/bin/true"], "argv": ["/bin/true"], "timeout_ms": 1000}


def claim(name, *recipes):
    """A claim. Without a recipe it names one that this pad does not have, which is allowed."""

    return {"schema": "popperpad/hypothesis/v1", "hypothesis_id": name, "title": name,
            "statement": {"lang": "text", "body": name}, "check_recipe_refs": list(recipes) or ["sha256:" + "f" * 64]}


def refuted_claim(pad, name):
    checked = pad.put_object(claim(name, pad.put_object(recipe(name)).obj_ref)).obj_ref
    assert pad.run_hypothesis(checked, context_ref=None, mode="refute").ok
    return checked


def refs(pad):
    return {record.get("obj_ref") or record.get("blob_ref") for record in pad.log.iter_records()} - {None}


def test_a_claim_moves_with_everything_known_about_it(pads, tmp_path, capsys):
    source, target = pads
    wanted, other = refuted_claim(source, "wanted"), refuted_claim(source, "other")
    out = tmp_path / "out"
    made = run(capsys, source, "bundle", "export", wanted, "--out", out)
    assert (made["dir"], made["signed"]) == (str(out), False)
    assert run(capsys, source, "bundle", "verify", out)["bundle_root"] == made["bundle_root"]
    done = run(capsys, target, "bundle", "import", out, "--root", made["bundle_root"])
    assert (done["status"], done["objects"], done["blobs"]) == ("imported", made["objects"], made["blobs"])
    moved = refs(target)
    assert wanted in moved and other not in moved
    kinds = {target.get_object(ref)["schema"] for ref in moved if not is_blob(target, ref)}
    assert kinds == {f"popperpad/{kind}/v1" for kind in ("hypothesis", "recipe", "evidence", "edge")}
    assert target.doctor(strict=True).ok
    assert load_bundle_dir(out).manifest.entry_refs == (wanted,)


def is_blob(pad, ref):
    return ref in {record.get("blob_ref") for record in pad.log.iter_records()}


def test_a_whole_pad_moves(pads, tmp_path, capsys):
    source, target = pads
    refuted_claim(source, "one")
    source.put_blob(b"on its own", media_type="text/plain")
    twin = canonical_json_bytes(claim("two"))
    source.put_blob(twin, media_type="text/plain")
    source.put_object(claim("two"))
    made = run(capsys, source, "bundle", "export", "--all", "--out", tmp_path / "out")
    run(capsys, target, "bundle", "import", tmp_path / "out", "--root", made["bundle_root"])
    assert refs(target) == refs(source)


def test_exactly_the_related_objects_are_exported(pads):
    """On every small graph of links and findings, against the definition: the least closed set."""

    source = pads[0]
    names = "abc"
    for number, links in enumerate(itertools.product([False, True], repeat=6)):
        points = dict(zip(itertools.permutations(names, 2), links))
        made: dict[str, str] = {}
        # Objects are named by their contents, so a link can only point at an earlier object.
        for name in names:
            earlier = [made[other] for other in made if points[name, other]]
            made[name] = source.put_object(claim(f"{number}{name}", *earlier)).obj_ref
        found = {}
        for (left, right), linked in points.items():
            if linked and left < right:
                kind = "supports" if number % 2 else "refutes"
                edge = {"schema": "popperpad/edge/v1", "edge_type": kind, "from_ref": made[right],
                        "to_ref": made[left], "evidence_refs": []}
                found[left, right] = source.put_object(edge).obj_ref
        for start in names:
            expected = {made[start]}
            while True:
                grown = set(expected)
                for (left, right), linked in points.items():
                    if linked and left > right and made[left] in expected:
                        grown.add(made[right])
                    if (left, right) in found and made[left] in expected:
                        grown |= {found[left, right], made[right]}
                if grown == expected:
                    break
                expected = grown
            assert related_refs(source, [made[start]]) == (tuple(sorted(expected)), ())


def test_blobs_go_with_the_evidence_that_names_them(pads):
    source = pads[0]
    blob = source.put_blob(b"seen", media_type="text/plain").obj_ref
    twin = source.put_object(claim("twin")).obj_ref
    source.put_blob(canonical_json_bytes(claim("twin")), media_type="text/plain")
    wanted = source.put_object(claim("wanted", blob, twin)).obj_ref
    assert related_refs(source, [wanted]) == (tuple(sorted((wanted, twin))), (blob,))


def test_only_objects_of_the_pad_can_be_exported(pads, tmp_path, capsys):
    source = pads[0]
    blob = source.put_blob(b"seen", media_type="text/plain").obj_ref
    for ref in (blob, "sha256:" + "0" * 64, "b1"):
        result = run(capsys, source, "bundle", "export", ref, "--out", tmp_path / "out")
        assert result == {"ok": False, "error": f"{ref} is not an object in this pad"}
    assert not (tmp_path / "out").exists()


def test_several_people_can_sign_one_bundle(pads, tmp_path):
    source = pads[0]
    ref = source.put_object(claim("x")).obj_ref
    gathered, objects, blobs = gather_from_pad(source, object_refs=(ref,), blob_refs=(), entry_refs=(ref,),
                                               bundle_id="b")
    when = "2026-01-01T00:00:00Z"
    signers = [TrustedSigner(bundle_signer_ref(algorithm=ED25519, public_key=key.public_bytes), ED25519, key.public_bytes)
               for key in (ALICE, BOB)]
    policy = TrustPolicy(require_bundle_root_match=False, minimum_signatures=2, trusted_signers=tuple(sorted(signers, key=lambda s: s.key_id)))
    for name, keys in (("1", (ALICE, BOB)), ("2", (BOB, ALICE))):
        twice = sign_bundle(sign_bundle(gathered, keys[0], created_at=when), keys[1], created_at=when)
        export_bundle(twice, tmp_path / name, objects=objects, blobs=blobs, created_at=when)
        assert len(load_bundle_dir(tmp_path / name).manifest.signatures) == 2
        copy = PopperPad(root=tmp_path / f"copy{name}")
        copy.init()
        done = import_bundle(tmp_path / name, copy, policy)
        assert done.status == "imported", done.checks
    assert tree(tmp_path / "1") == tree(tmp_path / "2")


def test_two_pads_work_on_one_bounty(pads, tmp_path, capsys):
    source, target = pads
    checked = refuted_claim(source, "offered")
    recipe_ref = source.get_object(checked)["check_recipe_refs"][0]
    [evidence] = [ref for ref in refs(source) if not is_blob(source, ref)
                  and source.get_object(ref)["schema"] == "popperpad/evidence/v1"]
    offer = {**submit("s1", evidence=evidence), "recipe_ref": recipe_ref}
    market = Market(source)
    opened = market.open(bounty(checked, recipe_ref), SPONSOR, now=1).history.book
    ref = opened.bounty_ref
    market.post(ref, offer, ALICE, now=5)
    # Bob signed a rival first step that this pad recorded too late, and one that breaks the rules.
    # Neither counts here, so neither may travel and count in a copy.
    source.put_object(signed(opened, offer, BOB, 4))
    source.put_object(signed(market.history(ref).book, {**offer, "submission_id": "s0", "bond_atoms": 1}, BOB, 5))

    def carry(giver, taker, name):
        made = run(capsys, giver, "bundle", "export", ref, "--out", tmp_path / name)
        assert run(capsys, taker, "bundle", "import", tmp_path / name, "--root", made["bundle_root"])["ok"]
        assert Market(taker).history(ref).book == Market(giver).history(ref).book
        assert Market(taker).history(ref).applied == Market(giver).history(ref).applied

    assert len(market.history(ref).refused) == 1
    carry(source, target, "there")
    assert Market(target).history(ref).refused == ()
    Market(target).post(ref, {**offer, "submission_id": "s2"}, BOB, now=6)
    Market(target).post(ref, {"kind": "verify", "submission_id": "s1", "accepted": True}, JUDGE, now=7)
    carry(target, source, "back")
    assert len(Market(source).history(ref).applied) == 4
    assert source.doctor(strict=False).ok and target.doctor(strict=False).ok


def test_a_copy_repeats_the_decided_history_of_a_bounty(pads, tmp_path, capsys):
    """Objects in a bundle are in hash order, so an event that lost could otherwise win in the copy."""

    source, target = pads
    checked = refuted_claim(source, "wanted")
    recipe_ref, evidence = source.get_object(checked)["check_recipe_refs"][0], next(
        ref for ref in refs(source) if not is_blob(source, ref) and "evidence" in source.get_object(ref)["schema"]
    )
    opened = Market(source).open(bounty(checked, recipe_ref), SPONSOR, now=1).history.book
    bid = {**submit("s1", evidence=evidence), "recipe_ref": recipe_ref}
    won = Market(source).post(opened.bounty_ref, bid, ALICE, now=5).event_ref
    rivals = [signed(opened, {**bid, "submission_id": f"m{n}"}, BOB, 5) for n in range(64)]
    rival = next(raw for raw in rivals if sha256_bytes(canonical_json_bytes(raw)) < won)
    lost = source.put_object(rival).obj_ref
    decided = Market(source).history(opened.bounty_ref)
    for number, what in enumerate((("--all",), (opened.bounty_ref,), (won,))):
        out, copy = tmp_path / f"out{number}", PopperPad(root=tmp_path / f"copy{number}")
        made = run(capsys, source, "bundle", "export", *what, "--out", out)
        assert made["events_left_out"] == [lost]
        done = run(capsys, copy, "bundle", "import", out, "--root", made["bundle_root"])
        assert done["events_that_do_not_count"] == []
        assert Market(copy).history(opened.bounty_ref) == decided
    made = run(capsys, source, "bundle", "export", opened.bounty_ref, lost, "--out", tmp_path / "both")
    assert made["events_left_out"] == []
    done = run(capsys, target, "bundle", "import", tmp_path / "both", "--root", made["bundle_root"])
    assert done["events_that_do_not_count"] == [won]
    made = run(capsys, source, "bundle", "export", source.put_object(claim("other")).obj_ref, "--out", tmp_path / "other")
    done = run(capsys, target, "bundle", "import", tmp_path / "other", "--root", made["bundle_root"])
    assert done["events_that_do_not_count"] == []
    # Naming an event takes it along with its bounty, but not if it does not count.
    note = source.put_object(claim("note", won, lost)).obj_ref
    objects, _ = related_refs(source, [note])
    assert {note, won, opened.bounty_ref} <= set(objects) and lost not in objects


def test_an_older_fault_in_the_pad_does_not_hide_an_import(pads, tmp_path, capsys):
    source, target = pads
    checked = refuted_claim(target, "broken")
    terms = bounty(checked, target.get_object(checked)["check_recipe_refs"][0])
    opened = Market(target).open(terms, SPONSOR, now=1).history.book
    wanted = source.put_object(claim("x")).obj_ref
    made = run(capsys, source, "bundle", "export", wanted, "--out", tmp_path / "out")
    target.cas._path_for_ref(opened.bounty_ref).write_bytes(b"{}")
    done = run(capsys, target, "bundle", "import", tmp_path / "out", "--root", made["bundle_root"])
    assert done["ok"] and wanted in refs(target)
    [reason] = done["events_that_do_not_count"]
    assert f"{opened.bounty_ref} is damaged" in reason


def test_an_imported_event_counts_once_a_slow_clock_has_caught_up(pads, tmp_path, capsys, monkeypatch):
    source, target = pads
    checked = refuted_claim(source, "wanted")
    recipe_ref = source.get_object(checked)["check_recipe_refs"][0]
    opened = Market(source).open(bounty(checked, recipe_ref), SPONSOR, now=60).history.book
    made = run(capsys, source, "bundle", "export", opened.bounty_ref, "--out", tmp_path / "out")
    for clock, counted in (("1970-01-01T00:00:59Z", 0), ("1970-01-01T00:01:00Z", 1)):
        monkeypatch.setattr("popperpad.adapters.flow.utc_now_iso", lambda clock=clock: clock)
        run(capsys, target, "bundle", "import", tmp_path / "out", "--root", made["bundle_root"])
        assert len(Market(target).history(opened.bounty_ref).applied) == counted


def test_checking_a_bundle_needs_no_pad(pads, tmp_path, capsys):
    made = run(capsys, pads[0], "bundle", "export", refuted_claim(pads[0], "one"), "--out", tmp_path / "out")
    nowhere = PopperPad(root=tmp_path / "nowhere")
    assert run(capsys, nowhere, "bundle", "verify", tmp_path / "out")["bundle_root"] == made["bundle_root"]
    assert not nowhere.root.exists()


def test_a_signed_bundle_is_accepted_only_from_a_trusted_key(pads, key, tmp_path, capsys):
    source, target = pads
    wanted = source.put_object(claim("signed")).obj_ref
    out = tmp_path / "out"
    made = run(capsys, source, "bundle", "export", wanted, "--out", out, "--key", tmp_path / "key.pem")
    assert made["signed"]
    trusted, stranger = key.public_bytes.hex(), ALICE.public_bytes.hex()

    def attempt(*trust):
        before = target.log.head()
        result = run(capsys, target, "bundle", "import", out, *trust)
        assert result["ok"] or target.log.head() == before
        return result.get("error") or [c["detail"].split(":")[0] for c in result["checks"] if c["status"] == "fail"]

    assert "say what you trust" in attempt()
    assert attempt("--trust-key", stranger) == ["UNKNOWN_SIGNER"]
    assert attempt("--root", made["bundle_root"]) == ["UNKNOWN_SIGNER"]
    assert attempt("--root", "sha256:" + "0" * 64, "--trust-key", trusted) == ["BUNDLE_ROOT_MISMATCH"]
    assert "--root must be sha256:" in attempt("--root", "junk", "--trust-key", trusted)
    for bad in (trusted[:-1], trusted.upper(), trusted + "\n", "zz" * 32):
        assert "64 lowercase hex" in attempt("--trust-key", bad)
    assert attempt("--trust-key", stranger, "--trust-key", trusted, "--trust-key", trusted) == []
    assert attempt("--root", made["bundle_root"], "--trust-key", trusted) == []


def test_an_unsigned_bundle_is_not_accepted_for_a_trusted_key(pads, key, tmp_path, capsys):
    source, target = pads
    made = run(capsys, source, "bundle", "export", source.put_object(claim("x")).obj_ref, "--out", tmp_path / "out")
    refused = run(capsys, target, "bundle", "import", tmp_path / "out", "--root", made["bundle_root"],
                  "--trust-key", key.public_bytes.hex())
    assert "SIGNATURE_THRESHOLD_NOT_MET" in refused["checks"][-1]["detail"]


def test_a_bundle_names_the_one_it_follows(pads, tmp_path, capsys):
    source = pads[0]
    ref = source.put_object(claim("x")).obj_ref
    first = run(capsys, source, "bundle", "export", ref, "--out", tmp_path / "1", "--id", "first")
    run(capsys, source, "bundle", "export", ref, "--out", tmp_path / "2", "--previous", first["bundle_root"])
    manifests = [load_bundle_dir(tmp_path / name).manifest for name in "12"]
    assert [m.previous_bundle_refs for m in manifests] == [(), (first["bundle_root"],)]
    assert [m.bundle_id for m in manifests] == ["first", "popperpad-export"]


def test_an_export_that_fails_leaves_nothing_behind(pads, tmp_path, capsys, monkeypatch):
    source = pads[0]
    ref = source.put_object(claim("x")).obj_ref
    out = tmp_path / "out"
    for args in ([], [ref, "--all"], ["sha256:" + "0" * 64], ["junk"], [ref, "--previous", "junk"],
                 [ref, "--key", tmp_path / "missing.pem"]):
        assert run(capsys, source, "bundle", "export", *args, "--out", out)["error"]
        assert not out.exists()
    monkeypatch.setattr("popperpad.adapters.bundle.MAX_MANIFEST_BYTES", 100)
    assert "byte limit" in run(capsys, source, "bundle", "export", ref, "--out", out)["error"]
    assert not out.exists()
    out.mkdir()
    (out / "mine").write_text("keep")
    assert "already exists" in run(capsys, source, "bundle", "export", ref, "--out", out)["error"]
    assert tree(out) == {"mine": b"keep"}


def test_a_damaged_bundle_is_refused(pads, tmp_path, capsys):
    source, target = pads
    made = run(capsys, source, "bundle", "export", source.put_object(claim("x")).obj_ref, "--out", tmp_path / "out")
    [payload] = (tmp_path / "out" / "objects").rglob("*.json")
    payload.write_bytes(payload.read_bytes() + b" ")
    before = target.log.head()
    for args in (["verify", tmp_path / "out"], ["import", tmp_path / "out", "--root", made["bundle_root"]]):
        assert not run(capsys, target, "bundle", *args)["ok"]
    assert target.log.head() == before


def test_a_bundle_travels_through_ipfs(pads, key, node, tmp_path, capsys):  # noqa: F811
    source, target = pads
    wanted = refuted_claim(source, "shared")
    out, receipt = tmp_path / "out", tmp_path / "receipt.json"
    made = run(capsys, source, "bundle", "export", wanted, "--out", out, "--key", tmp_path / "key.pem")

    def ipfs(pad, *args):
        return run(capsys, pad, "adapter", "ipfs", *args, "--api", node.api)

    published = ipfs(source, "publish", out, "--receipt", receipt)
    assert published["bundle_root"] == made["bundle_root"]
    assert node.directories[published["cid"]] == tree(out)
    assert "already exists" in ipfs(source, "publish", out, "--receipt", receipt)["error"]
    assert ipfs(target, "verify", receipt)["ok"]
    done = ipfs(target, "import", receipt, "--trust-key", key.public_bytes.hex())
    assert done["ok"] and wanted in refs(target)

    node.pinned.clear()
    checks = {c["name"]: c["status"] for c in ipfs(target, "verify", receipt)["checks"]}
    assert (checks["pinned"], checks["bundle_root_matches"]) == ("fail", "pass")
    node.directories[published["cid"]]["manifest.json"] += b" "
    assert not ipfs(target, "verify", receipt)["ok"]
    assert not ipfs(target, "import", receipt, "--trust-key", key.public_bytes.hex())["ok"]
    node.directories.clear()
    assert "not found" in ipfs(target, "import", receipt, "--trust-key", key.public_bytes.hex())["error"]


def test_the_node_cannot_swap_one_signed_bundle_for_another(pads, key, node, tmp_path, capsys):  # noqa: F811
    source, target = pads
    api = ["--api", node.api]
    roots = []
    for name in "ab":
        ref = source.put_object(claim(name)).obj_ref
        roots.append(run(capsys, source, "bundle", "export", ref, "--out", tmp_path / name, "--key", tmp_path / "key.pem"))
        run(capsys, source, "adapter", "ipfs", "publish", tmp_path / name, "--receipt", tmp_path / f"{name}.json", *api)
    one, two = node.directories
    node.directories[one] = node.directories[two]
    trust = ["--trust-key", key.public_bytes.hex()]
    refused = run(capsys, target, "adapter", "ipfs", "import", tmp_path / "a.json", *trust, *api)
    assert "BUNDLE_ROOT_MISMATCH" in refused["checks"][-1]["detail"]
    refused = run(capsys, target, "adapter", "ipfs", "import", tmp_path / "b.json", *trust, "--root", roots[0]["bundle_root"], *api)
    assert "another bundle" in refused["error"]
    assert refs(target) == set()


@pytest.mark.parametrize("name", ["notes.txt", "objects/sha256/00/extra.json", "blobs/x", "indexes/more.json"])
def test_a_stray_file_is_never_published(pads, node, tmp_path, capsys, name):  # noqa: F811
    source = pads[0]
    out = tmp_path / "out"
    run(capsys, source, "bundle", "export", source.put_object(claim("x")).obj_ref, "--out", out)
    (out / name).parent.mkdir(parents=True, exist_ok=True)
    (out / name).write_text("private")
    publish = ["adapter", "ipfs", "publish", out, "--receipt", tmp_path / "r.json", "--api", node.api]
    assert name in run(capsys, source, *publish)["error"]
    (out / name).unlink()
    (out / "indexes" / "refs.json").write_text("private")
    assert "does not match" in run(capsys, source, *publish)["error"]
    assert node.directories == {} and not (tmp_path / "r.json").exists()


def test_a_link_in_place_of_a_file_is_never_published(pads, node, tmp_path, capsys):  # noqa: F811
    source, out = pads[0], tmp_path / "out"
    source.put_blob(b"seen", media_type="text/plain")
    source.put_object(claim("x"))
    run(capsys, source, "bundle", "export", "--all", "--out", out)
    publish = ("adapter", "ipfs", "publish", out, "--api", node.api, "--receipt")
    assert run(capsys, source, *publish, tmp_path / "plain.json")["ok"]
    (out / "more").symlink_to(source.root)
    with pytest.raises(ValidationError, match="not part of the bundle: more"):
        prepare_directory(out)
    (out / "more").unlink()
    [path] = [path for path in (out / "blobs").rglob("*") if path.is_file()]
    path.rename(tmp_path / "moved")
    path.symlink_to(tmp_path / "moved")
    with pytest.raises(ValidationError, match="symlink"):
        prepare_directory(out)
    assert not run(capsys, source, *publish, tmp_path / "linked.json")["ok"]
    assert not (tmp_path / "linked.json").exists()


def test_a_missing_node_is_an_error_not_a_crash(pads, tmp_path, capsys):
    source = pads[0]
    run(capsys, source, "bundle", "export", source.put_object(claim("x")).obj_ref, "--out", tmp_path / "out")
    publish = ["adapter", "ipfs", "publish", tmp_path / "out", "--receipt", tmp_path / "r.json", "--api"]
    assert run(capsys, source, *publish, NO_NODE)["error"]
    assert "IPFS API address" in run(capsys, source, *publish, "nowhere")["error"]
    assert not (tmp_path / "r.json").exists()


RECEIPT = {
    "schema": "popperpad/adapter/storage-receipt/v1", "adapter": "ipfs-cid-v1", "network": "ipfs",
    "bundle_root": "sha256:" + "a" * 64, "content_id": "cid", "retrieval": {"kind": "cid", "value": "cid"},
    "created_at": "2026-01-01T00:00:00Z", "publisher_ref": "", "signature": "",
}


@pytest.mark.parametrize("text", [
    b"", b"[]", b"5", b"\xff", b"[" * 100_000,
    *(json.dumps({**RECEIPT, name: bad}).encode() for name in RECEIPT for bad in (None, 5, [], 1.5)),
    *(json.dumps({k: v for k, v in RECEIPT.items() if k != name}).encode() for name in RECEIPT),
    json.dumps({**RECEIPT, "extra": 1}).encode(), json.dumps({**RECEIPT, "schema": "other"}).encode(),
    json.dumps({**RECEIPT, "bundle_root": "sha256:x"}).encode(), json.dumps({**RECEIPT, "retrieval": {"x": 1.5}}).encode(),
])
def test_a_malformed_receipt_is_refused(pads, tmp_path, capsys, text):
    (tmp_path / "r.json").write_bytes(text)
    for command in (["verify"], ["import", "--root", RECEIPT["bundle_root"]]):
        result = run(capsys, pads[0], "adapter", "ipfs", command[0], tmp_path / "r.json", *command[1:], "--api", NO_NODE)
        assert "is not a storage receipt" in result["error"]


def test_an_import_leaves_no_temporary_files(pads, node, tmp_path, capsys, monkeypatch):  # noqa: F811
    monkeypatch.setattr("tempfile.tempdir", str(tmp_path / "tmp"))
    (tmp_path / "tmp").mkdir()
    source, target = pads
    api = ["--api", node.api]
    made = run(capsys, source, "bundle", "export", source.put_object(claim("x")).obj_ref, "--out", tmp_path / "out")
    run(capsys, source, "adapter", "ipfs", "publish", tmp_path / "out", "--receipt", tmp_path / "r.json", *api)
    for root, ok in ((made["bundle_root"], True), ("sha256:" + "0" * 64, False)):
        assert run(capsys, target, "adapter", "ipfs", "import", tmp_path / "r.json", "--root", root, *api)["ok"] is ok
    assert run(capsys, target, "adapter", "ipfs", "verify", tmp_path / "r.json", *api)["ok"]
    assert list((tmp_path / "tmp").iterdir()) == []


def test_a_receipt_reads_back_as_written():
    from popperpad.adapters import StorageReceipt

    receipt = StorageReceipt.from_dict(RECEIPT)
    assert receipt.as_dict() == RECEIPT
    assert StorageReceipt.from_dict(json.loads(json.dumps(receipt.as_dict()))).ref == receipt.ref


def test_an_exported_directory_can_be_copied(pads, tmp_path, capsys):
    source = pads[0]
    made = run(capsys, source, "bundle", "export", source.put_object(claim("x")).obj_ref, "--out", tmp_path / "out")
    shutil.copytree(tmp_path / "out", tmp_path / "copy")
    assert bundle_root(load_bundle_dir(tmp_path / "copy").manifest) == made["bundle_root"]
