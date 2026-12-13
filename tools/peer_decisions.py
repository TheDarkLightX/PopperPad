"""Finite observations of trusted checkouts for the peer decision checker.

All dimensions are zero-based. The receipt covers only these inputs and the
stated outputs. The synthetic view starts after authentication. No service,
user data, durable state or work credentials participate.
"""
from __future__ import annotations

import ast
import hashlib
import json
import subprocess
import sys
from dataclasses import replace
from itertools import product
from pathlib import Path

# Shape, number of distinct verdict codes, change for a negative control.
# Each mutation changes a whole class of decisions, including refusals.
DOMAINS = {
    "verify": ((4, 2, 2, 2, 4, 3, 3, 3), 4, (2, 0)),
    "batch": ((3, 3, 2, 2, 2, 2, 2, 2), 4, (3, 2)),
    "gate": ((2, 2, 4, 3, 3), 4, (1, 2)),
    "advance": ((2, 2, 8, 9, 8), 2, (1, 0)),
    "finish": ((5, 2, 2, 3, 3, 2, 5, 4), 13, (4, 6)),
}


def domain(shape):
    return product(*(range(size) for size in shape))


def legacy_chunk(kernel):
    """Lift the original loop, unmodified, from the pinned trusted worker."""
    from check_peer_behavior import BASE_KERNEL

    source = Path(kernel.__file__).read_bytes()
    if hashlib.sha256(source).hexdigest() != BASE_KERNEL:
        raise ValueError("unrecognized reference loop")
    loop, = [node for node in ast.walk(ast.parse(source)) if isinstance(node, ast.For)
             and isinstance(node.target, ast.Name) and node.target.id == "n"]
    wrapper = ast.parse("def rank(cursor, end, op, target, modulus, witness): pass; return witness")
    wrapper.body[0].body[0] = loop
    env = {}
    exec(compile(wrapper, "<reference rank>", "exec"), env)
    return env["rank"]


def observe(root):
    source = root.resolve() / "src"
    sys.path[:0] = [str(source), str(Path(__file__).resolve().parent)]
    from measure_peer import Snapshot
    from popperpad.core import peer_control, peer_exchange as trade, peer_plan as planner, peer_reader
    from popperpad.core.codec import canonical_json_bytes, sha256_bytes
    from popperpad.core.result import Reject
    from popperpad.peer import _kernel, journal

    digests = {}
    for module in (peer_control, trade, planner, peer_reader, _kernel, journal):
        path = Path(module.__file__).resolve()
        digests[str(path.relative_to(source))] = hashlib.sha256(path.read_bytes()).hexdigest()

    rank = _kernel.rank_chunk if hasattr(_kernel, "rank_chunk") else legacy_chunk(_kernel)
    a, b, other = ("01" * 32, "02" * 32, "03" * 32)
    head = sha256_bytes(b"snapshot")
    workers = (None, a, b, other)

    def verify(assignment, left, right, covered, target, first, second, size):
        slots = (planner.Slot(head, workers[target], size + 1, 1),)
        keys = tuple(w for w, selected in ((a, left), (b, right)) if selected)
        assignments = ((workers[assignment], head),) if assignment else ()
        plan = planner.Plan(assignments, keys, (head,) if covered else ())
        try:
            planner.verify(((a, first + 1), (b, second + 1)), slots, plan)
        except ValueError as exc:
            return {"matching and cover disagree": 1, "uncovered edge": 2,
                    "ineligible assignment": 3}[str(exc)]
        return 0

    def batch(first, second, active_a, topic_a, live_a, active_b, topic_b, live_b):
        snapshot = Snapshot(2)
        book = snapshot.book
        keys = list(book.active) + [head]
        for key, active, topic, live in ((keys[0], active_a, topic_a, live_a),
                                         (keys[1], active_b, topic_b, live_b)):
            deal = book.orders[key]
            label = "math" if topic else "other"
            cmd = replace(deal.terms.order, expires=3 if live else 2)
            terms = replace(deal.terms, order=cmd, topic=label)
            book.orders[key] = replace(deal, terms=terms, phase="open" if active else "complete")
            if active:
                book.active[key] = label
            else:
                del book.active[key]
        try:
            rows = snapshot.offers("math", [keys[first], keys[second]])
        except ValueError as exc:
            return {"duplicate job": 0, "offers changed, refresh the plan": 1}[str(exc)]
        ids = tuple(sha256_bytes(canonical_json_bytes(row)) for row in rows)
        return {(keys[0], keys[1]): 2, (keys[1], keys[0]): 3}[ids]

    def gate(stopped, live, state, clear, count):
        label = ("enabled", "paused", "disabled", "unknown")[state]
        result = peer_control.Gate(count, bool(stopped)).poll(
            clear=(None, False, True)[clear], live=bool(live), control=label)
        code = {(False, 0): 0, (False, 1): 1, (False, 2): 2, (True, 0): 3}[
            result.stopped, result.clear_polls]
        if result.permitted is not (code == 2):
            raise ValueError("inconsistent gate")
        return code

    def advance(found, modular, index, target, divisor):
        # Positions 1..8 leave room for a carried witness at zero.
        x = index + 1
        prior = 0 if found else None
        op = "mod-equals" if modular else "equals"
        value = rank(x, x + 1, op, target, divisor + 1, prior)
        if value not in (prior, x) or (value is not None and type(value) is not int):
            raise ValueError("unexpected witness")
        return int(value == x)

    def finish(phase, enabled, exact, mode_index, price, smaller, debt, limit):
        buyer, seller = (a, b) if smaller else (b, a)
        amount = price + 1 if mode_index else 0
        mode = ("gift", "credit", "barter")[mode_index]
        record = {"spec": {"n": 65}}
        claim = sha256_bytes(canonical_json_bytes(record))
        problem = peer_reader.Problem(claim, other, buyer, head, 0, 6, "two-squares", 65, None)
        raw = canonical_json_bytes({"body": {"record": record, "mode": mode, "amount": amount}})
        job = sha256_bytes(raw)
        order = trade.Command(raw, other, buyer, a, "post", 1, 100, job, None)
        terms = trade.Terms(order, problem, mode, amount, seller, "math")
        # Phase 0 is closed, 1 is unstarted, 2 has an old epoch, 3 is
        # exactly expired and 4 is running with a current grant.
        lease = trade.Lease(head, seller, 50 if phase == 3 else 51, int(phase != 2),
                            1, phase != 1, limit if mode == "barter" else 0, head)
        deal = trade.Deal(terms, 1, ("complete", "leased", "running", "running", "running")[phase], lease)
        line = trade.Line(debt - 2 if smaller else 2 - debt, job if mode == "barter" else None)
        worker = trade.Member("worker" if enabled else "none", 1)
        owner = trade.Member("both", 1)
        view = trade.View(head, 1, 50, 1, worker, owner, owner, 4, 6, line, deal, buyer, 0)
        answer = peer_reader.result_for(problem, [1, 8] if exact else None)
        data = canonical_json_bytes({"body": {"attempt": head, "answer": answer, "job": job}})
        cmd = trade.Command(data, other, seller, b, "finish", 1, 60, job, None)
        refusal = next((code for condition, code in (
            (phase == 0, "unknown_or_closed"), (not enabled, "worker_refused"),
            (phase in (2, 3), "stale_grant"), (phase == 1, "wrong_phase"),
            (not exact, "invalid_evidence"), (mode == "barter" and debt - 2 + amount > limit, "debt_limit")
        ) if condition), None)
        decision = trade.step(view, cmd)
        if refusal is not None:
            if decision != Reject(refusal):
                raise ValueError(f"expected {refusal} without effects")
            return ("unknown_or_closed", "worker_refused", "stale_grant", "wrong_phase",
                    "invalid_evidence", "debt_limit").index(decision.code)
        patch = decision.next_state
        expected = (trade.Balance(seller, 4, 4 + amount),) if mode == "credit" else ()
        net = line.net + (amount if smaller else -amount)
        change = (buyer, seller, trade.Line(net)) if mode == "barter" else None
        receipt = dict(job=job, phase="complete", worker=seller, attempt=head,
                       answer=sha256_bytes(canonical_json_bytes(answer)), mode=mode, amount=amount)
        if (decision.effects != expected or patch.line != change or patch.member is not None
                or patch.deal != replace(deal, phase="complete", answer=canonical_json_bytes(answer))
                or dict(decision.receipt) != receipt):
            raise ValueError("different terminal effect")
        return 6 if mode == "gift" else (6 if mode == "credit" else 9) + amount

    functions = dict(verify=verify, batch=batch, gate=gate, advance=advance, finish=finish)
    observations = {}
    for name, (shape, limit, _) in DOMAINS.items():
        values = [functions[name](*args) for args in domain(shape)]
        if set(values) != set(range(limit)):
            raise ValueError(f"missing or unexpected outcomes in {name}")
        observations[name] = values
    return {"sources": digests, "observations": observations}


def lower(shape, reference, candidate, mutation):
    """Share identical branches, then check the encoding at every index."""
    def build(emit, variant, *inputs):
        cases = reference if variant == "reference" else candidate
        if variant == "wrong":
            old, new = mutation
            cases = [new if v == old else v for v in cases]
            if cases == candidate:
                raise ValueError("ineffective mutation")
        remaining = iter(cases)
        nodes, intern = [], {}

        def add(op, *args):
            key = (op, *args)
            if key not in intern:
                intern[key] = emit(*key)
                nodes.append(key)
            return intern[key]

        def visit(depth):
            if depth == len(shape):
                return add("Int", str(next(remaining)))
            choices = [(n, visit(depth + 1)) for n in range(shape[depth])]
            if variant != "reference":
                choices.reverse()
            _, result = choices.pop()
            for n, target in reversed(choices):
                if target != result:
                    match = add("Eq", inputs[depth], add("Int", str(n)))
                    result = add("Select", match, target, result)
            return result

        root = visit(0)
        for point, expected in zip(domain(shape), cases, strict=True):
            values = list(point)
            for op, *args in nodes:
                if op == "Int":
                    value = int(args[0])
                elif op == "Eq":
                    value = values[args[0]] == values[args[1]]
                elif op == "Select":
                    value = values[args[1]] if values[args[0]] else values[args[2]]
                else:
                    raise ValueError(op)
                values.append(value)
            if type(values[root]) is not int or values[root] != expected:
                raise ValueError(f"incorrect lowering at {point}")
        return [root]

    return build


def compare(binary, directory, baseline, check, interval):
    pairs = []
    here = Path(__file__).resolve()
    for name, tree in (("reference", baseline), ("candidate", here.parents[1])):
        cmd = [sys.executable, "-I", "-B", "-X", f"pycache_prefix={directory.resolve()}/unused",
               str(here), str(tree.resolve())]
        raw = subprocess.check_output(cmd, timeout=120)
        (directory / f"observed.{name}.json").write_bytes(raw)
        row = json.loads(raw)
        print("observed", name, hashlib.sha256(raw).hexdigest(), row["sources"], flush=True)
        pairs.append(row["observations"])
    for name, (shape, limit, mutation) in DOMAINS.items():
        before, after = (record[name] for record in pairs)
        check(binary, directory, "calls-" + name,
              [interval(0, n - 1) for n in shape], [interval(0, limit - 1)],
              lower(shape, before, after, mutation))
        if before != after:
            raise ValueError(f"unexpected difference in {name}")


if __name__ == "__main__":
    print(json.dumps(observe(Path(sys.argv[1])), sort_keys=True))
