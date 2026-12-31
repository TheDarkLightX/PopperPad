"""JSON text, canonical bytes, hashes, references and amounts."""

from __future__ import annotations

import json
import random
import unicodedata
from collections.abc import Iterator
from typing import Any

from popperpad import canonical, refs
from popperpad.core import codec
from popperpad.core.values import Amount, freeze_json, thaw_json

CALLS = {
    "loads": json.loads,
    "loads_utf8": lambda data: json.loads(bytes.fromhex(data).decode("utf-8")),
    "compact": lambda text: json.dumps(json.loads(text), sort_keys=True, separators=(",", ":"), ensure_ascii=False),
    "line": lambda text: json.dumps(json.loads(text), sort_keys=True),
    "pretty": lambda text: json.dumps(json.loads(text), sort_keys=True, indent=2),
    "v1_bytes": lambda text: canonical.canonical_json_bytes(json.loads(text)).hex(),
    "v2_bytes": lambda text: codec.canonical_json_bytes(json.loads(text)).hex(),
    "freeze": lambda text: thaw_json(freeze_json(json.loads(text))),
    "domain_sha256": lambda domain, data: codec.domain_sha256(domain, bytes.fromhex(data)),
    "repr": lambda text: repr(json.loads(text)),
    "truthy": lambda text: bool(json.loads(text)),
    "equal": lambda left, right: json.loads(left) == json.loads(right),
    "is_ref": refs.is_ref,
    "parse_ref": lambda value: str(refs.Ref(value)),
    "amount": lambda atoms: Amount(atoms).atoms,
    "plus": lambda left, right: Amount(left).plus(Amount(right)).atoms,
    "minus": lambda left, right: Amount(left).minus(Amount(right)).atoms,
}
READERS = ("loads", "compact", "line", "pretty", "v1_bytes", "v2_bytes", "freeze", "repr", "truthy")

NUMBERS = (
    "0", "-0", "1", "-1", "10", "01", "-", "-01", "+1", ".5", "1.", "1.0", "-0.0", "1e5", "1E+5", "1e-5", "1e", "1e+",
    "0.1", "0.0001", "0.00001", "123456789012345680.0", "1e15", "1e16", "1e17", "1.5e300", "1e400", "-1e400", "5e-324",
    "1e-400", "2.2250738585072014e-308", "1.7976931348623157e308", "248311972552193.625", "-248311972552193.625", "4503599627370497.5", "2.98023223876953125e-08",
    "9.5367431640625e-07", "8.41e21", "2e-44", "9223372036854775808.0", "0.00012", "0.000123456", "12345.678", "9007199254740993", "9007199254740993.0",
    "340282366920938463463374607431768211456", "NaN", "Infinity", "-Infinity", "nan", "Inf", "-I", "1.2.3", "0x1", "1_0",
)
STRINGS = (
    '""', '"a"', '"', '"a', '"\\', '"\\"', '"\\""', '"\\n\\t\\r\\b\\f\\/\\\\"', '"\\x"', '"\\u0041"', '"\\u00e9"', '"\\u004"',
    '"\\u004g"', '"\\u"', '"\\u12', '"\\ud83d\\ude00"', '"é"', '"\u2028"', '"\x7f"', '"\x1f"', '"\n"', '"\t"', '"\U0001f600"',
    '"\u00a0\u00ad\u200b\ufeff"', "\"it's\"", '"say \\"it\'s\\""', '"\\u0000"', '"\ue000\U000e0001"', '"\\u0301"',
)
STRUCTURES = (
    "", " ", "null", "true", "false", "nul", "None", "[]", "{}", "[ ]", "{ }", "[", "{", "]", "}", "[1", "[1,", "[1,]", "[,1]",
    "[1 2]", "[1,2]", "[1,[2,[3]]]", '{"a"', '{"a":', '{"a":1', '{"a":1,', '{"a":1,}', '{"a" 1}', "{a:1}", "{1:2}", '{"a":1 "b":2}',
    '{"b":1,"a":2}', '{"a":1,"b":2,"a":3}', '{"a":[1,{"b":null}],"é":"\\u00e9"}', '{"a":1}\n', '\ufeff{}', "1 2", "[]x", "\r\n[1,\r\n x]",
    '[1,\n2,\n "é", x]', '{"z":{"y":[0.5]}}', '[[1,[2,{"k":1.5}]]]', "[NaN]", '{"":""}', '{"~":1,"\x7f":2,"é":3,"\U0001f600":4,"\ue000":5}',
    "\x0b1", "\u00a01", "[" * 40 + "]" * 40, '{"a":' * 30 + "1" + "}" * 30,
)
VALUES = ("null", "true", "false", "0", "1", "1.0", "0.0", "-0.0", "2", '"1"', '""', "[]", "[1]", "[true]", "{}", '{"a":1}',
          '{"a":1.0}', '{"a":1,"b":2}', '{"b":2,"a":1}', "NaN", "9007199254740993", "9007199254740992.0", "Infinity")
UTF8 = ("", "31", "ff", "c3", "c328", "e282", "e28228", "f0288cbc", "f09f98", "f09f9880", "22c3a922", "eda080", "f4908080", "c080",
        "22e2828222", "313233ff34", "e0808080", "f5", "22f09f28", "80")
A_REF = "sha256:" + "0123456789abcdef" * 4
REFS = (A_REF, A_REF + "\n", A_REF.upper(), A_REF[:-1], A_REF + "0", "sha256:" + "g" * 64, "", None, 5, True, 1.5, [A_REF], {"a": "it's"})
ATOMS = (0, 1, 7, 2**64 - 1, 2**64, 2**128 - 1, 2**128, -1, True, 1.0, "1", None)


def cases() -> Iterator[list[Any]]:
    for text in (*NUMBERS, *STRINGS, *STRUCTURES, "1" * 4_300, "1" * 4_301, "-" + "1" * 4_301):
        for call in READERS:
            yield [f"foundation.{call}", text]
    for levels in (128, 129, 130):
        for text in ("[" * levels + "]" * levels, '{"a":' * levels + "1" + "}" * levels, '{"z":1.5,"a":' * levels + "[]" + "}" * levels):
            for call in ("freeze", "v1_bytes", "v2_bytes"):
                yield [f"foundation.{call}", text]
    yield ["foundation.freeze", '[{"b":' + "[" * 128 + "]" * 128 + ',"a":' + "[" * 129 + "]" * 129 + "}]"]
    for left in VALUES:
        for right in VALUES:
            yield ["foundation.equal", left, right]
    for data in UTF8:
        yield ["foundation.loads_utf8", data]
    for domain in ("", "a", "a\0b", "é", "x" * 65_535, "x" * 65_536):
        yield ["foundation.domain_sha256", domain, "00ff"]
    for value in REFS:
        yield ["foundation.is_ref", value]
        yield ["foundation.parse_ref", value]
    for left in ATOMS:
        yield ["foundation.amount", left]
        for right in ATOMS:
            yield ["foundation.plus", left, right]
            yield ["foundation.minus", left, right]


def _float(rng: random.Random) -> float:
    return rng.choice((
        rng.uniform(-1e3, 1e3),
        rng.random() * 10.0 ** rng.randrange(-320, 309),
        float(rng.randrange(10**18)),
        rng.randrange(1, 2**54) * 2.0 ** rng.randrange(-60, 12),  # often halfway between two short decimals
        2.0 ** rng.randrange(-1074, 1024),
    ))


def _text(rng: random.Random, depth: int = 0) -> str:
    kind = rng.random()
    if depth < 4 and kind < 0.3:
        items = [_text(rng, depth + 1) for _ in range(rng.randrange(4))]
        return "[" + ",".join(items) + "]"
    if depth < 4 and kind < 0.6:
        pairs = [f"{rng.choice(STRINGS[:22])}:{_text(rng, depth + 1)}" for _ in range(rng.randrange(4))]
        return "{" + ", ".join(pairs) + "}"
    if kind < 0.75:
        return rng.choice(STRINGS)
    if kind < 0.85:
        return repr(_float(rng))
    return rng.choice(NUMBERS + ("null", "true", "false", str(rng.randrange(-(10**30), 10**30))))


def _is_exempt(text: str) -> bool:
    """The two known differences.

    Half a surrogate pair: Rust refuses the escape when it is read, and Python when the value is written as UTF-8.
    Characters without a meaning yet: whether ``repr`` escapes them depends on the Python version.
    """
    try:
        value = json.dumps(json.loads(text), ensure_ascii=False)
    except ValueError:
        return False
    return any(unicodedata.category(character) in ("Cs", "Cn") for character in value)


def random_call(rng: random.Random) -> list[Any]:
    text = _text(rng)
    if rng.random() < 0.05:  # near the deepest that is allowed
        levels = rng.randrange(122, 132)
        text = "[" * levels + text + "]" * levels
    if rng.random() < 0.4 and text:  # damage it somewhere
        at = rng.randrange(len(text))
        text = text[:at] + rng.choice(("", " ", "\n", ",", '"', "}", "]", "\\", "é", "0", "\\u12", "e")) + text[at + rng.randrange(2):]
    if _is_exempt(text):
        return random_call(rng)
    if rng.random() < 0.1:
        return ["foundation.equal", text, _text(rng)]
    if rng.random() < 0.1:
        data = bytearray(text.encode("utf-8"))
        for _ in range(rng.randrange(3)):
            data.insert(rng.randrange(len(data) + 1), rng.randrange(256))
        if not _is_exempt(data.decode("utf-8", errors="ignore")):
            return ["foundation.loads_utf8", data.hex()]
    return [f"foundation.{rng.choice(READERS)}", text]
