"""Check finite peer-search models with ZenoFCIS and replay every receipt.

The models cover the decision rules only. Run the Python differential and
integration tests separately to check how the application implements them.
Each model also has a deliberately incorrect replacement that must be refuted.
"""
from __future__ import annotations

import argparse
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
    return dict(inputs=inputs, outputs=outputs, nodes=nodes, roots=roots)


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
    args = parser.parse_args()
    binary = args.binary.resolve(strict=True)
    args.output.mkdir()
    check(binary, args.output, "cover",
          [interval(0, 3)] * 2 + [BOOL, BOOL, interval(1, 3), interval(0, 3), BOOL],
          [BOOL], cover)
    check(binary, args.output, "offers", [BOOL] * 6 + [interval(0, 2)] * 2, [BOOL, BOOL], offers)
    check(binary, args.output, "rank",
          [BOOL, BOOL, interval(0, 7), interval(0, 8), interval(1, 8)], [BOOL], rank)


if __name__ == "__main__":
    main()
