"""Check finite peer-search models with ZenoFCIS and replay every receipt.

The models cover the decision rules only. Run the Python differential and
integration tests separately to check how the application implements them.
Each model also has a deliberately incorrect replacement that must be refuted.
"""
from __future__ import annotations

import argparse
import ast
import hashlib
import json
import math
import subprocess
from pathlib import Path

BOOL = {"kind": "Bool"}


def interval(lo: int, hi: int) -> dict:
    return {"kind": "Int", "min": str(lo), "max": str(hi)}


def program(inputs, outputs, build, variant):
    nodes = [["Input", i] for i in range(len(inputs))]

    def emit(name, *args):
        nodes.append([name, *args])
        return len(nodes) - 1

    roots = build(emit, variant, *range(len(inputs)))
    return {"inputs": inputs, "outputs": outputs, "nodes": nodes, "roots": roots}


def cover(e, variant, left, right, covered_left, covered_right, steps, target, covered_job):
    """Capacity zero means absent. Targets are shared, left, right, or unknown."""
    zero, one, two = (e("Int", str(n)) for n in range(3))
    shared = e("Eq", target, zero)

    def fits(capacity):
        return e("Not", e("Lt", capacity, steps))

    if variant == "reference":
        def either(x, y):
            return e("Not", e("And", e("Not", x), e("Not", y)))

        def edge(index, capacity, covered):
            matches = either(shared, e("Eq", target, index))
            return e("And", matches, e("And", e("Not", covered), fits(capacity)))

        eligible = either(edge(one, left, covered_left), edge(two, right, covered_right))
    else:
        # Positive job size makes zero a sentinel for an unavailable worker.
        a = e("Select", covered_left, zero, left)
        b = e("Select", covered_right, zero, right)
        peak = e("Select", e("Lt", a, b), b, a)
        keyed = e("Select", e("Eq", target, one), a,
                  e("Select", e("Eq", target, two), b, zero))
        selected = e("Select", shared, peak, keyed)
        eligible = fits(e("Select", shared, selected, peak) if variant == "wrong" else selected)
    return [e("And", e("Not", covered_job), eligible)]


def offers(e, variant, active_a, topic_a, live_a, active_b, topic_b, live_b, first, second):
    """Two indexed offers and a missing key. Keep request order and availability."""
    zero, one = e("Int", "0"), e("Int", "1")
    absent = e("Bool", False)

    def eligible(active, same_topic, live):
        return e("And", active, e("And", same_topic, live))

    def at(k, a, b):
        return e("Select", e("Eq", k, zero), a,
                 e("Select", e("Eq", k, one), b, absent))

    if variant == "reference":
        a = eligible(active_a, topic_a, live_a)
        b = eligible(active_b, topic_b, live_b)
        return [at(k, a, b) for k in (first, second)]
    return [eligible(at(k, active_a, active_b),
                     e("Bool", True) if variant == "wrong" else at(k, topic_a, topic_b),
                     at(k, live_a, live_b)) for k in (first, second)]


def rank(e, variant, modular, found, x, target, modulus):
    """Whether a single physical rank evaluation replaces the current witness."""
    remainder = e("Sub", x, e("Mul", modulus, e("DivFloor", x, modulus)))
    if variant == "reference":
        hit = e("Eq", e("Select", modular, remainder, x), target)
    else:
        hit = e("Select", modular, e("Eq", remainder, target), e("Eq", x, target))
    return [e("And", hit, found if variant == "wrong" else e("Not", found))]


def worker_tables():
    """Read the literal tables from the checked-in child without executing it."""
    path = Path(__file__).resolve().parents[1] / "src/popperpad/peer/_kernel.py"
    source = path.read_bytes()
    print("kernel sha256", hashlib.sha256(source).hexdigest())
    tree = ast.parse(source)
    for name, expected in (("CHUNK", 16384), ("SQUARE_PREFIX", 128)):
        value, = [ast.literal_eval(s.value) for s in tree.body if isinstance(s, ast.Assign)
                  and any(isinstance(t, ast.Name) and t.id == name for t in s.targets)]
        if type(value) is not int or value != expected:
            raise ValueError(f"review trace proofs after changing {name}")
    assignment, = [s for s in tree.body if isinstance(s, ast.Assign)
                   and any(isinstance(t, ast.Name) and t.id == "SQUARE_FILTERS" for t in s.targets)]
    tables = ast.literal_eval(assignment.value)
    if type(tables) is not tuple or not tables:
        raise ValueError("missing tables")
    for table in tables:
        if type(table) is not tuple or len(table) < 2:
            raise ValueError("invalid square filter")
        if any(type(row) is not str or not row or set(row) - {"0", "1"}
               or len(table) % len(row) for row in table):
            raise ValueError("invalid residue period")
    return tables


def check_lean_rows(tables):
    """Bind the Lean numerals to the source under test, including each period."""
    path = Path(__file__).resolve().parents[1] / "formal/PeerSquares.lean"
    source = path.read_text(encoding="utf-8")
    declared = [line for line in source.splitlines() if line.startswith("def mod")]
    expected = []
    for table in tables:
        rows = [(len(bits), int(bits[::-1], 2)) for bits in table]
        expected.append(f"def mod{len(table)} : List Row := {rows}")
    if declared != expected:
        raise ValueError("worker tables differ from the Lean constants")


def square_filter(table):
    """Evaluate every (target, first coordinate) residue for one stage."""
    def build(e, variant, target, x):
        def mod(value, m):
            divisor = e("Int", str(m))
            return e("Sub", value, e("Mul", divisor, e("DivFloor", value, divisor)))

        yes, no = e("Bool", True), e("Bool", False)
        result = no
        if variant == "reference":
            square = e("Mul", x, x)
            for b in range(len(table)):
                total = e("Add", square, e("Int", str(b*b)))
                match = e("Eq", target, mod(total, len(table)))
                result = e("Select", match, yes, result)
        else:
            positions = {width: mod(x, width) for width in sorted(set(map(len, table)))}
            for n, row in enumerate(table):
                hit = no
                for i, bit in enumerate(row):
                    if bit == "1" and not (variant == "wrong" and n == i == 0):
                        matches = e("Eq", positions[len(row)], e("Int", str(i)))
                        hit = e("Select", matches, yes, hit)
                result = e("Select", e("Eq", target, e("Int", str(n))), hit, result)
        return [result]

    return build


def check(binary, directory, name, inputs, outputs, build):
    def run(label, verdict, *args):
        result = subprocess.run([binary, "--no-kb", *args], cwd=directory,
                                capture_output=True, text=True, check=False)
        (directory / f"{name}.{label}.json").write_text(result.stdout, encoding="utf-8")
        code = 1 if verdict == "counterexample" else 0
        if result.returncode != code or json.loads(result.stdout).get("status") != verdict:
            raise RuntimeError(f"{name} {label} failed ({result.returncode}) "
                               f"{result.stderr[:500]} {result.stdout[:500]}")

    for variant in ("reference", "candidate", "wrong"):
        spec = program(inputs, outputs, build, variant)
        path = f"{name}.{variant}"
        (directory / f"{path}.json").write_text(json.dumps(spec), encoding="utf-8")
        run(variant + ".encode", "encoded", "loop", "encode", "--program", path + ".json",
            "--out", path + ".zcve")

    pair = ["--original", name + ".reference.zcve", "--candidate"]
    binding = [*pair, name + ".candidate.zcve", "--receipt", name + ".receipt.json"]
    run("check", "equivalent", "transform", "check", *binding)
    run("replay", "replayed", "transform", "replay", *binding)
    run("refute", "counterexample", "transform", "check", *pair, name + ".wrong.zcve")
    size = math.prod(2 if i == BOOL else int(i["max"]) - int(i["min"]) + 1 for i in inputs)
    print(name, size, "tuples, receipt replayed, negative control refuted", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path, help="path to the ZenoFCIS executable")
    parser.add_argument("output", type=Path, help="new directory for programs and receipts")
    parser.add_argument("--baseline", type=Path, help="also compare a trusted historical checkout")
    args = parser.parse_args()
    binary = args.binary.resolve(strict=True)
    args.output.mkdir()
    check(binary, args.output, "cover",
          [interval(0, 3)] * 2 + [BOOL, BOOL, interval(1, 3), interval(0, 3), BOOL],
          [BOOL], cover)
    check(binary, args.output, "offers", [BOOL] * 6 + [interval(0, 2)] * 2, [BOOL, BOOL], offers)
    check(binary, args.output, "rank",
          [BOOL, BOOL, interval(0, 7), interval(0, 8), interval(1, 8)], [BOOL], rank)
    tables = worker_tables()
    check_lean_rows(tables)
    for table in tables:
        m = len(table)
        check(binary, args.output, f"squares-{m}", [interval(0, m - 1)] * 2,
              [BOOL], square_filter(table))
    from market_design import export
    from peer_feedback import compare_feedback
    from peer_grant import compare_grant
    from peer_init import compare_init
    from peer_pool import compare_pool
    from peer_publications import compare_publications
    from peer_services import compare_services
    from peer_settlement import compare_settlement
    from peer_sharing import compare_sharing

    export(args.output)
    compare_publications(binary, args.output, check, interval)
    compare_services(binary, args.output, check, interval)
    compare_sharing(binary, args.output, check, interval)
    compare_settlement(binary, args.output, check, interval)
    compare_init(binary, args.output, check, interval)
    compare_grant(binary, args.output, check, interval)
    compare_pool(binary, args.output, check, interval)
    compare_feedback(binary, args.output, check, interval)
    if args.baseline:
        from peer_decisions import compare

        compare(binary, args.output, args.baseline, check, interval)


if __name__ == "__main__":
    main()
