"""Addresses of the web: their parts, and where one leads from another."""

from __future__ import annotations

import random
from collections.abc import Iterator
from typing import Any
from urllib.parse import unquote, urljoin, urlsplit


def parts(url: str) -> dict[str, Any]:
    split = urlsplit(url)
    return {"text": split.geturl(), "host": split.hostname, "user": split.username, "port": split.port}


CALLS = {"join": urljoin, "unquote": unquote, "parts": parts}
BASES = ("https://a.b/c/d;p?q#f", "https://a.b", "http://a.b/", "https://a.b/c/d/", "https://a.b/c/../d//e", "https://u:p@a.b:8/c;x/d;y;z?q?r#f#g", "https://a.b?q", "https://a.b//c//d", "https://a.b/.", "https://a.b/c/..")
PLACES = (
    "", ".", "./", "..", "../", "../..", "../../", "../../../g", "g", "./g", "g/", "/g", "//g", "//g/h", "?y", "g?y", "#s", "g#s", "g?y#s", ";x", "g;x", "g;x?y#s", "/./g", "/../g", "g.", ".g", "g..", "..g", "./../g", "./g/.", "g/./h", "g/../h", "g;x=1/./y", "g;x=1/../y",
    "http:g", "https:g", "https:", "https:/g", "https://h", "https://h?q", "http://h/i", "ftp://h/i", "mailto:x", "g//h", "//", "///", "////g", "a:b", "1:b", "/a;b/c", "..;x", ";", "g;", "?", "#", "g?a/../b", " g ", "g\th\n", "/%2e%2e/g", "é", "//[::1]/x", "//[x]/y", "//h]/y", "https:///g", "https:////g",
)  # fmt: skip
HOSTS = ("a", "A.B", "a:1", "a:", "a:x", "a:-1", "a:65535", "a:65536", "a: 1", "u@a", "u:p@a:1", "@a", ":@a", "u@v@a", "[::1]", "[::1]:5", "[::1]x", "x[::1]", "[FE80::1%Eth0]", "[v1.x]", "[1.2.3.4]", "", ":5", "a:b:5", "é", "a%41", "\u2100")
# Python puts these together again in two ways: 3.12.3 says "http:///g" for the first, and 3.12.13 says "http:g".
UNSETTLED = ("http:g", "https:g", "////g", "https:////g")
QUOTED = ("", "%", "%4", "%41", "%4g", "%%41", "%C3%A9", "%C3", "é%41", "%25%34%31", "a+b", "%c3%a9%ff", "%\u0664\u0661")


def cases() -> Iterator[list[Any]]:
    yield from (["url.join", base, place] for base in BASES for place in PLACES)
    yield from (["url.parts", f"{scheme}//{host}{rest}"] for host in HOSTS for scheme, rest in (("https:", "/a?b#c"), ("", "")))
    yield from (["url.parts", place] for place in PLACES if place not in ("mailto:x", "a:b", *UNSETTLED))
    yield from (["url.unquote", text] for text in QUOTED)


def random_call(rng: random.Random) -> list[Any]:
    def path(length: int) -> str:
        return "".join(rng.choice(("/", "/", "..", ".", "a", "b;c", ";", "?", "#", ":", "%41", "")) for _ in range(rng.randrange(length)))

    base = f"{rng.choice(('http', 'https'))}://{rng.choice(('h', 'u@h:1'))}{rng.choice(('', '/' + path(8)))}"
    return rng.choice((["url.join", base, path(9)], ["url.join", base, f"//{path(5)}"], ["url.parts", f"/{path(9)}"], ["url.parts", f"http://{path(6)}"], ["url.unquote", path(9)]))
