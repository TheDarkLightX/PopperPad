"""The text interface, driven through its own test pilot."""

from __future__ import annotations

import asyncio
from collections.abc import Awaitable, Callable
from pathlib import Path
from typing import Any

import pytest
from textual.pilot import Pilot

from popperpad.canonical import stable_sha256
from popperpad.pad import PopperPad
from popperpad.tui import ObjectListWidget, PopperPadTUI, print_dashboard

DOMAIN = {"schema": "popperpad/domain/v1", "domain_id": "d", "name": "n"}
ODD_TEXTS = ["[/x]", "[bold", "[/", "[red]not red[/]", "\\[x]", "]", "[@click=app.quit]quit[/]"]


def _hypothesis(title: str = "t") -> dict[str, Any]:
    domain = stable_sha256(DOMAIN)
    return {
        "schema": "popperpad/hypothesis/v1", "hypothesis_id": "h", "title": title, "kind": "other",
        "statement": {"lang": "en", "body": "b"}, "tags": ["one", "two"], "domain_ref": domain, "check_recipe_refs": [domain],
    }  # fmt: skip


def _screen(pad: Path, use: Callable[[PopperPadTUI, Pilot[Any]], Awaitable[None]]) -> str:
    """What the screen shows after ``use``."""

    async def session() -> str:
        app = PopperPadTUI(pad)
        async with app.run_test(size=(160, 50)) as pilot:
            await pilot.pause()
            await use(app, pilot)
            await pilot.pause()
            return "\n".join("".join(segment.text for segment in line) for line in app.screen._compositor.render_strips())

    return asyncio.run(session())


async def _select_first(app: PopperPadTUI, pilot: Pilot[Any]) -> None:
    app.query_one(ObjectListWidget).focus()
    await pilot.press("down", "home", "enter")


def _pad(root: Path, *objects: Any) -> PopperPad:
    pad = PopperPad(root=root)
    pad.init()
    for value in objects:
        pad.put_object(value)
    return pad


def test_it_starts_and_counts(tmp_path: Path) -> None:
    _pad(tmp_path, _hypothesis())

    async def nothing(app: PopperPadTUI, pilot: Pilot[Any]) -> None:
        pass

    shown = _screen(tmp_path, nothing)
    assert "Pad Dashboard" in shown
    assert "popperpad/hypothesis/v1: 1" in shown


@pytest.mark.parametrize("title", ODD_TEXTS)
def test_an_objects_text_is_shown_as_it_is(tmp_path: Path, title: str) -> None:
    _pad(tmp_path, _hypothesis(title))
    shown = _screen(tmp_path, _select_first)
    assert f"title: {title}" in shown
    assert "tags (2 items)" in shown
    assert "[0] one" in shown


def test_a_text_cannot_steer_the_terminal(tmp_path: Path, capsys: pytest.CaptureFixture[str]) -> None:
    pad = _pad(tmp_path, _hypothesis("a\x1b]0;b\x07c\u202ed\ne\x9b2J"))
    shown = _screen(tmp_path, _select_first)
    assert "title: a\ufffd]0;b\ufffdc\ufffdd e\ufffd2J" in shown
    record = {"schema": "popperpad/log_record/v1", "op": "add_object", "created_at": "t", "obj_ref": "\x1b[2J", "obj_schema": "\x1b[2J"}
    pad.log.append(record)
    print_dashboard(str(tmp_path))
    for text in (_screen(tmp_path, _select_first), capsys.readouterr().out):
        assert "\x1b" not in text


def test_the_list_names_the_kind_of_each_object(tmp_path: Path) -> None:
    _pad(tmp_path, _hypothesis())
    assert "hypothesis/v1  sha256:" in _screen(tmp_path, _select_first)


def test_the_doctor_key_shows_what_the_doctor_found(tmp_path: Path) -> None:
    pad = _pad(tmp_path, DOMAIN)

    async def doctor(app: PopperPadTUI, pilot: Pilot[Any]) -> None:
        await pilot.press("d")

    assert "all checks pass (1 objects)" in _screen(tmp_path, doctor)
    ref = stable_sha256(DOMAIN)
    pad.cas.root.joinpath("objects", "sha256", ref[7:9], ref[9:]).write_bytes(b"[/x]")
    assert "1 issue" in _screen(tmp_path, doctor)


def test_the_status_key_shows_the_status_of_the_selected_hypothesis(tmp_path: Path) -> None:
    _pad(tmp_path, _hypothesis())

    async def status(app: PopperPadTUI, pilot: Pilot[Any]) -> None:
        await _select_first(app, pilot)
        await pilot.press("s")

    assert "Status: unknown" in _screen(tmp_path, status)


def test_the_status_key_needs_a_hypothesis(tmp_path: Path) -> None:
    _pad(tmp_path, DOMAIN)

    async def only_press(app: PopperPadTUI, pilot: Pilot[Any]) -> None:
        await pilot.press("s")

    async def select_and_press(app: PopperPadTUI, pilot: Pilot[Any]) -> None:
        await _select_first(app, pilot)
        await pilot.press("s")

    for use in (only_press, select_and_press):
        assert "Select a hypothesis" in _screen(tmp_path, use)


def test_the_printed_dashboard_shows_issues_as_they_are(tmp_path: Path, capsys: pytest.CaptureFixture[str]) -> None:
    pad = _pad(tmp_path)
    ref = pad.cas.put_json({"schema": "[/x]"}).ref
    record = {"schema": "popperpad/log_record/v1", "op": "add_object", "created_at": "t", "obj_ref": ref, "obj_schema": "[/x]"}
    pad.log.append(record)
    print_dashboard(str(tmp_path))
    assert "[/x]" in capsys.readouterr().out.split("Issues:")[1]


def test_a_damaged_log_is_named(tmp_path: Path) -> None:
    pad = _pad(tmp_path, _hypothesis())
    with pad.log.path.open("ab") as log:
        log.write(b"{")

    async def nothing(app: PopperPadTUI, pilot: Pilot[Any]) -> None:
        pass

    shown = _screen(tmp_path, nothing)
    assert "Error: " in shown
    assert "line 2" in shown
