"""Python's ``re`` as recipes use it: whether a pattern compiles, and whether it is found in a text."""

from __future__ import annotations

import random
import re
import warnings
from collections.abc import Iterator
from typing import Any


def search(pattern: str, texts: list[str]) -> Any:
    with warnings.catch_warnings():
        warnings.simplefilter("ignore")
        try:
            compiled = re.compile(pattern)
        except (re.error, OverflowError, RecursionError) as error:
            return {"refused": str(error)}
    return [_is_in(compiled, text) for text in texts]


def _is_in(pattern: re.Pattern[str], text: str) -> bool:
    try:
        return pattern.search(text) is not None
    except SystemError:  # It has found a match, and cannot show one of the groups.
        return True


CALLS = {"search": search}
TEXTS = [
    "", "a", "b", "A", "ab", "ba", "aab", "abab", "a b", "a\nb", "a\n", "\n", "\na", "ab\nab\n", "1", "a1_", "-", "é", "É", "aé", "ß", "ſ", "S", "K", "\u212a",
    "İ", "ı", "ὶͅ", "ΐ", "ς", "Σ", "٣", "²", "Ⅷ", "ⓐ", "\x1c", "\xa0", "\u2028", "\u0301", "😀", "\x00", "x]", "[a]", "{", "a{2}", "aa}", "ab,", "\\", "^$", "aaaaab",
]
# One for each form and each error of the parser.
PATTERNS = [
    "", "a", ".", "a|b", "|", "a||b", "^", "$", "^$", "\\A", "\\Z", "\\b", "\\B", "\\ba", "a\\b", "\\Ba", "a\\B", "(?m)^b", "(?m)a$", "(?m)^$", "a$", "a\\Z", "(?s)a.b", "a.b", "(?s:.)a",
    "\\d", "\\D", "\\s", "\\S", "\\w", "\\W", "[\\d]", "[^\\d]", "[\\D]", "[\\s\\S]", "[^\\w\\s]", "(?a)\\w", "(?a)\\d", "(?a)\\s", "(?a)\\b", "(?a)\\W", "(?u)\\w", "(?a:\\w)", "(?a)(?=)(?u:\\w)\\W",
    "[a]", "[^a]", "[]a]", "[^]a]", "[a-c]", "[a-]", "[-a]", "[a\\-c]", "[\\b]", "[.]", "[[]", "[a||b]", "[&&]", "[a--b]", "[\\]]", "[^\\W\\d_]", "[\\w-]", "[\\x41-\\x43]", "[\\0-\\x20]",
    "[", "[]", "[^", "[^]", "[a", "[a-", "[b-a]", "[a-\\d]", "[\\d-a]", "[\\d-\\s]", "[\\q]", "[\\8]", "[\\400]", "[\\x4]", "[\\u12]", "[\\U00110000]", "[\\é]", "[\\101]", "[\\A]",
    "a*", "a+", "a?", "a*?b", "a+?b", "a??b", "a*+a", "a++b", "a?+a", "a{2}", "a{2,}", "a{,2}b", "a{1,2}?b", "a{1,2}+a", "a{", "a{}", "a{x}", "a{1", "a{1,", "a{1,2", "a{,}", "a{ 1}", "{", "{}", "{2}", "x{2}{3}",
    "a{2,1}", "a{0}b", "a{4294967294}", "a{4294967295}", "a{1,4294967295}", "a{99999999999999999999}", "*", "+a", "?", "a**", "a*?*", "a+*", "a?{2}", "^*", "$+", "\\b*", "(?:^)*a", "(?=a)*a", "|*", "(*)", "(?:*)", "a|*",
    "(a)", "(a)\\1", "(a)(b)\\2", "(?:a)", "(?:a|b)+$", "(a|b)*", "(?P<n>a)(?P=n)", "(?P<n>a)\\1", "(?P<é>a)", "(?P<1>a)", "(?P<>a)", "(?P<n", "(?P<n>a", "(?P<n>a)(?P<n>b)", "(?P<a b>a)", "(?P<a'b>a)", "(?P<n>a)(?P=m)",
    "(?P=n)", "(?P=", "(?P=)", "(?P>n)", "(?P", "(?Px", "\\1", "(a)\\2", "(a\\1)", "(?P<n>a(?P=n))", "\\8", "\\9a", "\\18", "\\081", "\\0", "\\07", "\\012", "\\141", "\\377", "\\400", "\\1a", "(a)\\1a", "(a)\\11", "(a)\\111",
    "(", ")", "a)", "(a", "(a))", "(?", "(?)", "(?q)", "(?q:a)", "(?<a)", "(?<", "(?<n>a)", "(?#", "(?#x", "(?#x)a", "a(?#x)*", "(?>a|ab)b", "(?>a*)a", "(?>", "(?&a)",
    "(?=a)a", "(?=a)b", "(?!a)b", "(?!b)b", "(?<=a)b", "(?<!a)b", "(?<=^)a", "(?<!^)a", "(?<=a+)b", "(?<=a|bc)d", "(?<=a|b)b", "(?<=ab?)", "(?<=(a))b\\1", "(a)(?<=\\1)b", "(?<=(a)\\1)b", "(?<=(a)(?<=\\1))b", "(?<=a{2})b",
    "(?<=(?:a{4294967294}){2})b", "(?<!ab)a", "(?=(a))\\1b", "(?!(a))b\\1", "(?<=\\b)a", "(?=", "(?=a", "(?<=a",
    "(a)?(?(1)b|c)", "(a)?(?(1)b)", "(?P<n>a)?(?(n)b|a)", "(?(1)a|b)", "(?(1)a|b)(c)", "(?(2)a)(b)", "(?(0)a)", "(?(n)a)", "(?()a)", "(?(1", "(a)(?(1", "(a)(?(1)b", "(a)(?(1)b|c|d)", "(a)(?(1)b|c", "(a)(?(+1)b)", "(?(1073741823)a)",
    "(a)(?(01)b)", "(a)(?(\u0661)b)", "(?<=(a)(?(1)b))c", "(?:(a)|b)*(?(1)a|b)$", "(?i)a", "(?i)A", "(?i)[a]", "(?i)[^a]", "(?i)[a-z]", "(?i)é", "(?i)É", "(?i)ß", "(?i)s", "(?i)ſ", "(?i)k", "(?i)\u212a", "(?i)i", "(?i)İ", "(?i)ı",
    "(?i)[i]", "(?i)[^i]", "(?i)[\\W]", "(?i)[aé-ü]", "(?i)σ", "(?i)Σ", "(?i)ς", "(?i)[Α-Ω]", "(?i)(s)\\1", "(?i)(É)\\1", "(?i)[😀-😂]", "(?i)[😀-😂a]", "(?ia)k", "(?ia)\u212a", "(?ia)é", "(?ia)[é-ýa]", "(?ia)[a-z]\\W?", "(?i:a)b", "(?i:a)B", "(?-i:a)", "(?i)(?-i:a)b",
    "(?x) a b # c\n | d", "(?x)a\\ b", "(?x)[ ]", "(?x: a )b", "(?x: a ) b", "(?x)(?-x: b)", "(?x)a #", "(?x)a{ 2 }", "(?i)(?m)a", "(?im)a", "(?i", "(?i-", "(?i-:a)", "(?i-i:a)", "(?i-m:a)", "(?i-mm:a)", "(?-", "(?-)", "(?-a:a)", "(?-L:a)", "(?L)a", "(?L:a)",
    "(?au)a", "(?a)(?u)a", "(?ua:a)", "(?iq)a", "(?i1)a", "(?iéa)", "(?i\\d)", "(?-q:a)", "(?-1:a)", "(?i-s1)", "(?i-s", "a(?i)", "a(?i)b", "(a(?i))", "(?i)|(?i)a", "|(?i)", "a|(?i)b", "(?#c)(?i)A", "(?m)(?s).", "\\", "a\\", "\\q", "\\é", "\\-", "\\ ", "\\x", "\\x4", "\\x41", "\\xg1",
    "\\u0041", "\\u004", "\\ud800", "\\U00000041", "\\U0010ffff", "\\U00110000", "\\U0001f600", "\\N", "\\N{", "\\N{}", "\\N{x", "\\a\\f\\n\\r\\t\\v", "\\n", "é", "a\n(", "a\n\nb(", "\n)", "(\n", "\n[a", "(a\n)\\2", "(?x)\n# c\n(",
    "(?:a*)*b", "(?:a*)*?b", "(?:a*)*+b", "(?:a|ab){2}+", "(?:a|ab)++b", "(?:ab?)*+b", "(?:a|b)*?ab$", "(?:(a)|b)*\\1$", "(?:(a)|(b))+\\2", "(?:a??)+?b", "(a?)*?b\\1$", "((a)|b)*(?:\\2|x)$", "(?:(?=(a))a|b)*\\1$", "(?:(?!a)|a){2}b",
    "(?:){3}a", "(?:a{0,2}){2,3}b", "(?:(?:a|b){2})*$", "((?:a|b)*)a\\1$", "(?>(a)|b)*\\1$", "(a|(b))*+(?(2)a|b)?$", "(?s).*b", ".*?b$", "[ab]*b", "[ab]*?a$", "(?:[ab])*+b", "a{0}", "(?:a){0}b", "(?:ab){0,}$",
]  # fmt: skip


def cases() -> Iterator[list[Any]]:
    for pattern in PATTERNS:
        yield ["pyre.search", pattern, TEXTS]
    digits = "9" * 4_301
    for pattern in (f"a{{{digits}}}", f"a{{1,{digits}}}", f"a{{{digits[1:]}}}", f"(?({digits})a)"):
        yield ["pyre.search", pattern, []]


ATOMS = (
    "a", "a", "a", "b", "b", "ab", ".", "é", "S", "ſ", " ", "\n", "#", "\\d", "\\w", "\\W", "\\s", "\\b", "\\B", "\\A", "\\Z", "^", "$", "[ab]", "[^a]", "[a-c]", "[^\\W]", "[\\s-]", "[é-ü]",
    "[b-]", "\\x61", "\\n", "\\-", "\\141", "{", "}", "]", "-", "\\1", "\\2", "(?P=n)", "\\ ", "1",
)  # fmt: skip
OPENINGS = (
    "(", "(", "(", "(?:", "(?:", "(?=", "(?!", "(?<=", "(?<!", "(?>", "(?P<n>", "(?i:", "(?a:", "(?s:", "(?m:", "(?x:", "(?-i:", "(?ia-x:", "(?(1)", "(?(2)", "(?(n)", "(?i)", "(?m)", "(?#",
)  # fmt: skip
QUANTIFIERS = ("*", "+", "?", "{2}", "{1,2}", "{,2}", "{2,}", "{0}", "{1,3}")
LETTERS = "aaaabbbb  \nAéÉsSſ1_-ß"


def _pattern(rng: random.Random, depth: int) -> str:
    if depth == 0 or rng.random() < 0.4:
        part = rng.choice(ATOMS)
    elif rng.random() < 0.4:
        part = "|".join(_sequence(rng, depth - 1) for _ in range(rng.choice((2, 2, 3))))
        part = f"{rng.choice(('(', '(?:', '(?:'))}{part})"
    else:
        part = rng.choice(OPENINGS) + _sequence(rng, depth - 1) + ")"
    if rng.random() < 0.3:
        # Python 3.12 can see what a group matched in a way that it gave up, if the group's repetition is possessive.
        part += rng.choice(QUANTIFIERS) + rng.choice(("", "", "?", "?" if part.endswith(")") else "+"))
    return part


def _sequence(rng: random.Random, depth: int) -> str:
    return "".join(_pattern(rng, depth) for _ in range(rng.choice((0, 1, 1, 2, 2, 3))))


def _damaged(rng: random.Random, pattern: str) -> str:
    at = rng.randrange(len(pattern) + 1)
    cut = rng.choice((0, 1, 1, 2))
    return pattern[:at] + rng.choice(("", "", "(", ")", "[", "]", "\\", "?", "*", "{", "|", "-", "^", ":", "<", "P", "1", "i", "\n")) + pattern[at + cut:]


def random_call(rng: random.Random) -> list[Any]:
    pattern = _sequence(rng, 4)
    if "(?a:" in pattern or "(?ia-x:" in pattern:
        # Python looks for the start of a match with the flags of the whole pattern, unless it does not know how to.
        pattern = "(?=)" + pattern
    pattern = rng.choice(("", "", "", "(?i)", "(?m)", "(?s)", "(?x)", "(?a)", "(?ims)", "(?ia)")) + pattern
    while rng.random() < 0.25:
        pattern = _damaged(rng, pattern)
    texts = ["".join(rng.choice(LETTERS) for _ in range(rng.randrange(9))) for _ in range(6)]
    return ["pyre.search", pattern, texts]
