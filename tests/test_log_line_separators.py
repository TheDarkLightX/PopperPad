from __future__ import annotations

from pathlib import Path

import pytest

from popperpad.log import AppendOnlyLog
from popperpad.pad import PopperPad

# str.splitlines() treats each of these as a line end; the log format only uses "\n".
SEPARATORS = ("\x85", "\u2028", "\u2029")


@pytest.mark.parametrize("separator", SEPARATORS)
def test_unicode_line_separator_in_committed_text_does_not_block_later_commits(
    tmp_path: Path, separator: str
) -> None:
    pad = PopperPad(root=tmp_path / "pad")
    pad.init()
    pad.put_blob(b"one", media_type=f"text/plain{separator}x")
    pad.put_blob(b"two")
    pad.log.verify()
    assert pad.log.stats()["event_count"] == 2


@pytest.mark.parametrize("separator", SEPARATORS)
def test_unicode_line_separator_in_legacy_record_does_not_block_later_appends(
    tmp_path: Path, separator: str
) -> None:
    log = AppendOnlyLog(path=tmp_path / "log.jsonl")
    log.init()
    log.append({"schema": "popperpad/log_record/v1", "op": "note", "created_at": "t", "text": f"a{separator}b"})
    second = log.append({"schema": "popperpad/log_record/v1", "op": "note", "created_at": "t", "text": "c"})
    log.verify()
    assert log.head() == second.record_hash
