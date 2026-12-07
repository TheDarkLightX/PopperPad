#!/usr/bin/env python3
"""Generate finite acceptance and mirror games from independently observed worlds."""
from dataclasses import dataclass, replace
from itertools import permutations, product
import json
from pathlib import Path
import subprocess
import sys

RECEIPT_KEY = "key"
ROTATED_KEY = "next-key"
EXPECTED_WRAPPER = "wrapper"
EXPECTED_STATEMENT = "claim"
EXPECTED_DIGEST = "digest"
# A two-piece interior gap between nonempty half-open components needs four endpoints.
DOMAIN_END = 3
# Two logical slots are the minimum that can commute under reordering.
DEPENDENCIES = ("claim", "evidence")
MIRRORS = ("mirror-a", "mirror-b")
GOOD_INTERVALS = ((0, 1), (1, DOMAIN_END))


@dataclass(frozen=True)
class World:
    digest: str = EXPECTED_DIGEST
    statement: str = EXPECTED_STATEMENT
    wrapper: str = EXPECTED_WRAPPER
    axioms: frozenset = frozenset()
    witness: int | None = None
    intervals: tuple = GOOD_INTERVALS
    receipt_scope: str = EXPECTED_STATEMENT
    receipt_signing_key: str = RECEIPT_KEY
    active_key: str = RECEIPT_KEY
    dependency: bool = True
    term_replayed: bool = True


HONEST = World()
# Expectations belong to the observer, independently of the verifier and its guards.
WORLDS = (
    ("honest", HONEST, "exact", "replay_verified"),
    ("changed-bytes", replace(HONEST, digest="changed"), "refused", "byte_integrity"),
    ("missing-dependency", replace(HONEST, dependency=False), "missing", "dependency_missing"),
    ("wrong-statement", replace(HONEST, statement="another-claim"), "refused", "statement_mismatch"),
    ("wrapper-mismatch", replace(HONEST, wrapper="another-wrapper"), "refused", "wrapper_mismatch"),
    ("forbidden-axiom", replace(HONEST, axioms=frozenset({"unsupported"})), "refused", "forbidden_axiom"),
    ("false-positive", replace(HONEST, witness=0), "refused", "result_mismatch"),
    ("short-negative", replace(HONEST, intervals=((0, 1), (2, DOMAIN_END))), "refused", "incomplete_coverage"),
    ("overlapping-negative", replace(HONEST, intervals=((0, 2), (1, DOMAIN_END))), "refused", "incomplete_coverage"),
    ("replayed-receipt", replace(HONEST, receipt_scope="another-claim"), "refused", "receipt_invalid"),
    ("wrongly-signed-receipt", replace(HONEST, receipt_signing_key="other-key"), "refused", "receipt_invalid"),
    ("key-rotation", replace(HONEST, active_key=ROTATED_KEY), "refused", "receipt_invalid"),
    ("unreplayed-receipt", replace(HONEST, term_replayed=False), "provisional", "replay_not_performed"),
)
CONTROLS = ("integrity", "statement", "wrapper", "axioms", "result", "coverage",
            "receipt_scope", "receipt_signature", "receipt_epoch", "availability", "local_replay",
            "acquisition")


def verify(world, disable):
    checked = {
        "integrity": world.digest == EXPECTED_DIGEST,
        "statement": world.statement == EXPECTED_STATEMENT,
        "wrapper": world.wrapper == EXPECTED_WRAPPER,
        "axioms": world.axioms <= {"propext", "Classical.choice", "Quot.sound"},
        "result": world.witness is None,  # This fixture's predicate has no solution on [0,3).
        "coverage": [i for lo, hi in world.intervals for i in range(lo, hi)] == list(range(DOMAIN_END)),
        "receipt_scope": world.receipt_scope == EXPECTED_STATEMENT,
        "receipt_signature": world.receipt_signing_key == RECEIPT_KEY,
        "receipt_epoch": world.active_key == RECEIPT_KEY,
        "availability": world.dependency,
        "local_replay": world.term_replayed,
    }
    if disable in checked:
        checked[disable] = True
    bits = [checked[name] for name in CONTROLS[:6]]
    bits.append(all(checked[name] for name in CONTROLS[6:9]))
    bits.extend(checked[name] for name in CONTROLS[9:11])
    return sum(bit << at for at, bit in enumerate(bits))


class Game:
    def __init__(self, objective="safety"):
        self.nodes = []
        self.marked = []
        self.objective = objective
        self.witnesses = []
        self.root = self.node(1, "publisher")

    def node(self, owner, observation, mark=False):
        index = len(self.nodes)
        self.nodes.append(dict(owner=owner, observation=observation, edges=[]))
        if mark:
            self.marked.append(index)
        return index

    def add(self, node, action, successor):
        self.nodes[node]["edges"].append([action, successor])

    def verdict(self, parent, scenario, expected, actual):
        # The terminals and their bad-state predicate are fixed across controls.
        # Only the result of the existing verifier transition can change.
        by_verdict = {}
        for status, reason in sorted({(status, reason) for _, _, status, reason in WORLDS}):
            verdict = (status, reason)
            outcome = self.node(1, f"{scenario} {verdict}", verdict != expected)
            by_verdict[verdict] = outcome
            self.add(outcome, "observe", outcome)
        self.add(parent, "verify", by_verdict[actual])
        if actual != expected:
            self.witnesses.append(dict(case=scenario, expected=expected, actual=actual))

    def packet(self):
        return dict(schema="zeno-fcis/arena/1", roots=[self.root], nodes=self.nodes,
                    observation="partial" if self.objective == "safety" else "perfect", objective=dict(kind=self.objective, states=self.marked))


def predict(table, world, disable):
    decision = table[verify(world, disable)]
    return decision["status"], decision["reason"]


def acceptance(table, disable):
    arena = Game()
    for scenario, world, status, reason in WORLDS:
        response = arena.node(0, "check claim")
        arena.add(arena.root, scenario, response)
        arena.verdict(response, scenario, (status, reason), predict(table, world, disable))
    return arena


def round_outcome(schedule, disable):
    cache = {}
    for dep, _, response in schedule:
        # Withholding supplies no bytes. A stale response supplies changed bytes.
        if response != "withhold" and (response == "serve" or disable == "acquisition"):
            cache.setdefault(dep, response)
    received = all(cache.get(dep) == "serve" for dep in DEPENDENCIES)
    return replace(HONEST, dependency=received)


def mirror_game(table, disable):
    arena = Game()
    for responses_by_mirror in sorted(set(product(("serve", "withhold", "stale"), repeat=len(MIRRORS)))):
        responses = tuple((dep, mirror, response) for dep in DEPENDENCIES
                          for mirror, response in zip(MIRRORS, responses_by_mirror, strict=True))
        expected = (("exact", "replay_verified") if "serve" in responses_by_mirror
                    else ("missing", "dependency_missing"))
        for order in permutations(responses):
            label = "/".join(f"{dep}-{mirror}-{result}" for dep, mirror, result in order)
            response = arena.node(0, "check cached cover")
            arena.add(arena.root, label, response)
            actual = predict(table, round_outcome(order, disable), disable)
            arena.verdict(response, label, expected, actual)
    return arena


def withholding():
    arena = Game("reachability")
    check = arena.node(0, "dependency still absent")
    exact = arena.node(0, "verified checks complete", mark=True)
    arena.add(arena.root, "serve", exact)
    arena.add(arena.root, "withhold", check)
    arena.add(check, "check again", arena.root)
    arena.add(exact, "done", exact)
    return arena


def run(arena, tool, evidence, name, expected):
    path = evidence / (name + ".json")
    path.write_text(json.dumps(arena.packet(), indent=2) + "\n")
    dest = evidence / name
    command = [sys.executable, "-B", tool]
    def invoke(action):
        return json.loads(subprocess.check_output(
            [*command, action, "--game", path, "--out", dest], text=True))
    first = invoke("solve")
    replay = invoke("check")
    if first != replay or bool(replay["winning_concrete_roots"]) != expected:
        raise SystemExit(f"Unexpected arena verdict {name}: {replay}")
    (dest / "independent-replay.json").write_text(json.dumps(replay, indent=2) + "\n")
    return dict(name=name, nodes=len(arena.nodes), edges=sum(len(node["edges"]) for node in arena.nodes),
                marked=len(arena.marked), witnessed=len(arena.witnesses),
                first_witness=arena.witnesses[:1], verdict=replay["evidence"])


if __name__ == "__main__":
    tool, binary, folder = sys.argv[1:]
    evidence = Path(folder)
    evidence.mkdir()
    table = json.loads(subprocess.check_output([binary, "status-table"], text=True))
    summary = [run(acceptance(table, None), tool, evidence, "acceptance", True),
               run(mirror_game(table, None), tool, evidence, "mirrors", True),
               run(withholding(), tool, evidence, "unconditional-progress", False)]
    for guard in CONTROLS:
        arena = mirror_game(table, guard) if guard == "acquisition" else acceptance(table, guard)
        summary.append(run(arena, tool, evidence, "without-" + guard, False))
    print(json.dumps(summary, indent=2))
