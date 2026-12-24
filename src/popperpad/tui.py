from __future__ import annotations

from collections.abc import Mapping
from contextlib import suppress
from pathlib import Path
from typing import Any

from rich.console import Console
from rich.panel import Panel
from rich.table import Table
from rich.text import Text
from rich.tree import Tree
from textual.app import App, ComposeResult
from textual.binding import Binding
from textual.containers import Container, Horizontal, Vertical
from textual.widgets import Footer, Header, Label, ListItem, ListView, Static

from .pad import PopperPad


CSS = """
Screen {
    background: $surface;
    color: $text;
}

#main {
    layout: vertical;
    padding: 0 1;
}

.browser {
    height: 1fr;
    border: solid $accent;
    padding: 0 1;
}

.detail {
    height: 1fr;
    border: solid $secondary;
    padding: 0 1;
}

ListView {
    height: 1fr;
}

ListItem {
    padding: 0 1;
}

ListItem:hover {
    background: $primary 20%;
}
"""

STATUS_COLORS = {
    "supported": "bold green",
    "falsified": "bold red",
    "disputed": "bold yellow",
    "unknown": "dim",
}


# What a pad holds is shown as ``Text``. In a plain string, "[...]" would be read as markup.


def _plain(value: Any) -> str:
    """The value as text, without the characters that steer a terminal or change the order of others."""
    return "".join(one if one.isprintable() else " " if one.isspace() else "\ufffd" for one in str(value))


class DashboardWidget(Static):
    """Pad statistics: object count, log head, schema distribution. A message can take their place."""

    def __init__(self, pad: PopperPad) -> None:
        super().__init__("")
        self._pad = pad

    def on_mount(self) -> None:
        self.show_stats()

    def show_stats(self) -> None:
        try:
            self.update(self._stats())
        except (OSError, ValueError) as error:
            self.update(_error(error))

    def _stats(self) -> Panel:
        stats = self._pad.log.stats()
        doctor = self._pad.doctor(strict=False)
        table = Table(show_header=False, box=None, padding=(0, 1))
        table.add_column("key", style="dim")
        table.add_column("value", style="bold")
        table.add_row("objects", str(doctor.stats.get("objects", 0)))
        table.add_row("blobs", str(doctor.stats.get("blobs", 0)))
        table.add_row("log events", str(stats.get("event_count", 0)))
        table.add_row("log head", Text(_plain(stats.get("head", ""))[:20] + "..."))
        table.add_row("integrity", "OK" if doctor.ok else f"{len(doctor.issues)} issues")
        schemas = doctor.stats.get("schemas", {})
        schema_str = ", ".join(f"{k}: {v}" for k, v in sorted(schemas.items()))
        table.add_row("schemas", Text(_plain(schema_str) or "(none)"))
        return Panel(table, title="[bold]Pad Dashboard[/]", border_style="blue")


class ObjectListWidget(ListView):
    """Browseable list of all objects in the pad."""

    def __init__(self, pad: PopperPad) -> None:
        super().__init__()
        self._pad = pad

    def on_mount(self) -> None:
        self.refresh_objects()

    def refresh_objects(self) -> None:
        self.clear()
        with suppress(OSError, ValueError):  # The dashboard says what is wrong with the log.
            for record in self._pad.log.iter_records():
                if record.get("op") != "add_object":
                    continue
                ref = str(record.get("obj_ref", ""))
                schema = str(record.get("obj_schema", ""))
                label = Text(f"{_plain(schema.removeprefix('popperpad/'))}  ", style="cyan")
                label.append(_plain(ref[:20]), style="dim")
                self.append(ListItem(Label(label), name=ref))


class DetailWidget(Static):
    """Detail view for the selected object."""

    def __init__(self, pad: PopperPad) -> None:
        super().__init__("[dim]Select an object to view details.[/]")
        self._pad = pad
        self.current_ref: str | None = None

    def show_object(self, ref: str) -> None:
        self.current_ref = ref
        try:
            obj = self._pad.get_object(ref)
        except Exception as e:
            self.update(_error(e))
            return
        self.update(_object_tree(obj))


def _object_tree(obj: Any) -> Text | Tree:
    if not isinstance(obj, dict):
        return Text(_plain(obj), style="dim")
    tree = Tree(Text(_plain(obj.get("schema", "unknown")), style="bold cyan"))
    _add_fields(tree, obj, depth=0)
    return tree


def _add_fields(tree: Tree, data: dict[str, Any], depth: int) -> None:
    if depth > 4:
        tree.add("[dim]...[/]")
        return
    for key in sorted(data):
        value = data[key]
        if isinstance(value, dict) and depth < 3:
            _add_fields(tree.add(Text(_plain(key), style="yellow")), value, depth + 1)
        elif isinstance(value, list):
            branch = tree.add(Text.assemble((_plain(key), "yellow"), f" ({len(value)} items)"))
            for i, item in enumerate(value[:5]):
                if isinstance(item, dict):
                    _add_fields(branch.add(Text(f"[{i}]", style="dim")), item, depth + 1)
                else:
                    branch.add(Text.assemble((f"[{i}]", "dim"), f" {_plain(item)}"))
            if len(value) > 5:
                branch.add(f"[dim]... {len(value) - 5} more[/]")
        else:
            shown = _plain(value)
            if len(shown) > 60:
                shown = shown[:57] + "..."
            tree.add(Text.assemble((_plain(key), "yellow"), ": ", (shown, "white")))


class PopperPadTUI(App):
    """PopperPad textual TUI — minimal, polished, keyboard-driven."""

    CSS = CSS
    TITLE = "PopperPad"
    BINDINGS = [
        Binding("q", "quit", "Quit"),
        Binding("r", "refresh", "Refresh"),
        Binding("d", "doctor", "Doctor"),
        Binding("s", "status", "Status"),
    ]

    def __init__(self, pad_root: Path) -> None:
        super().__init__()
        self.pad = PopperPad(root=pad_root)
        self.pad.init()

    def compose(self) -> ComposeResult:
        yield Header()
        with Container(id="main"):
            yield DashboardWidget(self.pad)
            with Horizontal():
                with Vertical(classes="browser"):
                    yield Label("[bold]Objects[/]", id="obj-header")
                    yield ObjectListWidget(self.pad)
                with Vertical(classes="detail"):
                    yield Label("[bold]Detail[/]", id="detail-header")
                    yield DetailWidget(self.pad)
        yield Footer()

    def on_list_view_selected(self, event: ListView.Selected) -> None:
        ref = event.item.name
        if ref:
            self.query_one(DetailWidget).show_object(ref)

    def action_refresh(self) -> None:
        self.query_one(DashboardWidget).show_stats()
        self.query_one(ObjectListWidget).refresh_objects()

    def action_doctor(self) -> None:
        report = self.pad.doctor(strict=False)
        if report.ok:
            self.bell()
            message = Text(f"Doctor: all checks pass ({report.stats.get('objects', 0)} objects)", style="bold green")
        else:
            message = Text(f"Doctor: {len(report.issues)} issues found", style="bold red")
            for issue in report.issues[:5]:
                message = Text("\n  ").join([message, _issue(issue)])
        self.query_one(DashboardWidget).update(message)

    def action_status(self) -> None:
        ref = self.query_one(DetailWidget).current_ref
        try:
            state = self.pad.status(ref or "", context_ref=None).state
        except (OSError, ValueError):
            message = Text("Select a hypothesis object, then press 's' to check its status.", style="dim")
        else:
            message = Text.assemble("Status: ", (state, STATUS_COLORS[state]), (f"  {ref}", "dim"))
        self.query_one(DashboardWidget).update(message)


def _issue(issue: Mapping[str, Any]) -> Text:
    return Text.assemble((_plain(issue.get("kind", "?")), "yellow"), f": {_plain(issue.get('error', ''))}")


def _error(error: Exception) -> Text:
    return Text(f"Error: {_plain(error)}", style="red")


def run_tui(pad_root: str) -> None:
    """Entry point for the TUI."""
    app = PopperPadTUI(pad_root=Path(pad_root))
    app.run()


def print_dashboard(pad_root: str) -> None:
    """Non-interactive rich dashboard for CLI use."""
    pad = PopperPad(root=Path(pad_root))
    pad.init()
    console = Console()
    stats = pad.log.stats()
    doctor = pad.doctor(strict=False)
    table = Table(title="[bold blue]PopperPad Dashboard[/]", show_lines=True)
    table.add_column("Metric", style="cyan")
    table.add_column("Value", style="bold")
    table.add_row("Objects", str(doctor.stats.get("objects", 0)))
    table.add_row("Blobs", str(doctor.stats.get("blobs", 0)))
    table.add_row("Log Events", str(stats.get("event_count", 0)))
    table.add_row("Log Head", Text(_plain(stats.get("head", ""))[:32]))
    table.add_row("Integrity", "[green]OK[/]" if doctor.ok else f"[red]{len(doctor.issues)} issues[/]")
    schemas = doctor.stats.get("schemas", {})
    for schema, count in sorted(schemas.items()):
        table.add_row(Text(f"  {_plain(schema)}"), str(count))
    console.print(table)
    if doctor.issues:
        console.print("[bold red]Issues:[/]")
        for issue in doctor.issues[:10]:
            console.print(Text("  ").append_text(_issue(issue)))
