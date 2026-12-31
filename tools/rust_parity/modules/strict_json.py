"""JSON of other tools, read without losing a digit."""

from __future__ import annotations

import random
from collections.abc import Iterator
from typing import Any

from popperpad.discovery.strict_json import canonical_bytes, parse_strict_json


def _read(raw: bytes, noun: str) -> str:
    return canonical_bytes({"value": parse_strict_json(raw, noun=noun, malformed=ValueError)}).decode()


CALLS = {
    "read": lambda text, noun: _read(text.encode(), noun),
    "read_bytes": lambda data, noun: _read(bytes.fromhex(data), noun),
}

TEXTS = (
    "", " ", "null", "true", "[false,1,-0,0]", '"a"', '{"b":1,"a":[{}, []]}', '{"é":"\\u00e9\\n\\u2028\\"","":0}',
    "\ufeff1", "nul", "[1,]", "{1:2}", "1 2", '"\n"', "'a'",
    "[1.0,1.50,-0.0,0.000,1e3,1.5E+2,12e-1,-1.25e-3,100000000000000000000.00000000000000000001]",
    "123456789012345678901234567890123456789", "01", "1.", ".5", "1e", "-",
    '{"a":1,"b":2,"a":3}', '{"a":{"b":1,"b":2},"a":1}', '{"a":1,"\\u0061":1}', '{"":1,"":2}', '{"a":1,"a":2',
    '{"a":1,"a":NaN}', '{"a":NaN,"a":1}',
    "NaN", "[1,Infinity]", "-Infinity", "NaN x", "1e999 x", "[1e999,NaN]", '{"$decimal":"1.5"}',
    # exponents: 400 and the length of the literal
    "1e403", "1e405", "1e406", "1e0406", "1e00407", "1e-406", "1e-407", "1.0e408", "1.0e409", "0e405", "0e406",
    "-1e406", "-1e407", "1e99999999999999999999", "1.5e-1999999999999999999",
    # halves of surrogate pairs
    '"\\ud83d\\ude00"', '"\\ud83d"', '["\\udE00",1]', '{"\\ud83d":1}', '"\\\\ud83d"', '"\\ud83d\\ud83d\\ude00"',
    '"\\ud83d x"',
    "[" * 10_000,
)
DATA = ("ff", "22ff22", "c3a9", "22c3a922", "22eda08022", "31c3", "efbbbf31", "2200")


def cases() -> Iterator[list[Any]]:
    for text in TEXTS:
        yield ["strict_json.read", text, "export"]
    for data in DATA:
        yield ["strict_json.read_bytes", data, "response"]


SCALARS = ("null", "true", '"x"', '""', '"\\u00e9é"', '"\\ud83d\\ude00"', "0", '" \\t"')
NOT_STRICT = ("NaN", "Infinity", '"\\ud800"', "nul")
MARKS = ("", " ", ",", '"', "}", "]", "0", "e5", ".5", "\n", "\\")


def _value(rng: random.Random, depth: int) -> str:
    kind = rng.randrange(9 if depth else 6)
    if kind < 2:
        return _number(rng)
    if kind < 5:
        return rng.choice(SCALARS if rng.random() < 0.97 else NOT_STRICT)
    if kind == 5:
        return str(rng.choice((0, 1, -1, 2**64, -(2**70), rng.randrange(10**6))))
    items = [_value(rng, depth - 1) for _ in range(rng.randrange(4))]
    if kind == 6:
        return "[" + rng.choice((",", ", ")).join(items) + "]"
    keys = [rng.choice("abcdefghé") + (str(index) if rng.random() < 0.95 else "") for index in range(len(items))]
    return "{" + ",".join(f'"{key}":{item}' for key, item in zip(keys, items, strict=True)) + "}"


def _number(rng: random.Random) -> str:
    digits = "".join(rng.choice("0123456789") for _ in range(rng.choice((1, 2, 5, 25))))
    exponent = rng.choice(("", "", "", "e2", "E-3", "e+17", "e-40"))
    if rng.random() < 0.03:
        exponent = f"e{rng.choice((-1, 1)) * rng.randrange(395, 440)}"
    return f"{rng.choice(('', '-'))}{digits.lstrip('0') or 0}{rng.choice(('', '.0', '.50', '.' + digits))}{exponent}"


def random_call(rng: random.Random) -> list[Any]:
    text = _value(rng, 4)
    if rng.random() < 0.1:
        at = rng.randrange(len(text))
        text = text[:at] + rng.choice(MARKS) + text[at + rng.randrange(2) :]
    if rng.random() < 0.1:
        data = bytearray(text.encode())
        data[rng.randrange(len(data)) if data else 0 : 0] = bytes([rng.randrange(256)])
        return ["strict_json.read_bytes", data.hex(), "response"]
    return ["strict_json.read", text, rng.choice(("export", "response"))]
