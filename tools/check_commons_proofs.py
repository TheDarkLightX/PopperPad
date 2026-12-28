"""Check the Lean proofs in formal/commons against a built copy of Mathlib.

    python3 tools/check_commons_proofs.py MATHLIB
    python3 tools/check_commons_proofs.py MATHLIB --write-vectors

`MATHLIB` is a checkout of Mathlib v4.30.0 with its compiled files. For every module the tool

- compiles a fresh copy, with warnings as errors,
- lists what the results rest on: only Lean's three usual axioms are allowed, so no `sorry`, no axiom
  of our own and no `native_decide`,
- hands everything to the kernel again with `leanchecker`, which finds declarations that never went
  through it,
- compares the README with the theorems, and vectors.json with what the model computes now.

Before that it runs the same steps on small wrong files and stops unless each is turned down for the
right reason. A pass says that the statements are proved. What they mean is in formal/commons/README.md.
That the Rust program agrees with vectors.json is checked by `cargo test --test lean` in rust/.
"""
from __future__ import annotations

import argparse
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
from collections.abc import Mapping
from dataclasses import dataclass
from pathlib import Path

HOME = Path(__file__).resolve().parents[1] / "formal/commons"
VERSION = "4.30.0"
MATHLIB = "c5ea00351c28e24afc9f0f84379aa41082b1188f"     # tag v4.30.0, the same as in lake-manifest.json
ALLOWED = {"propext", "Classical.choice", "Quot.sound"}
OPTIONS = ("-DautoImplicit=false", "-DrelaxedAutoImplicit=false")       # the same as in lakefile.toml
LIMIT = 900                       # seconds for one step. The slowest takes under a minute on four busy cores

AUDIT = """
import Lean
open Lean
run_cmd Elab.Command.liftCoreM do
  let env ← getEnv
  let mut own := #[]
  let mut count := 0
  let mut used : NameSet := {}
  let mut theorems := #[]
  for h : i in [0:env.header.moduleNames.size] do
    if !(`Commons).isPrefixOf env.header.moduleNames[i] then continue
    for c in env.header.moduleData[i]!.constNames do
      let some info := env.find? c | throwError "lost {c}"
      count := count + 1
      if info.isAxiom then own := own.push c.toString
      -- Direct uses of everybody else's constants. Together these cover every path, because all of ours are listed.
      let value := (info.value? (allowOpaque := true)).getD (mkConst ``True)
      for d in info.type.getUsedConstants ++ value.getUsedConstants do
        if let some j := env.getModuleIdxFor? d then
          if !(`Commons).isPrefixOf env.header.moduleNames[j.toNat]! && !used.contains d then
            used := used.insert d
      if info matches .thmInfo _ then
        if !c.isInternalDetail then theorems := theorems.push (c.toString, (← findDocString? env c).isSome)
  let mut axioms : NameSet := {}
  for d in used do
    for a in ← collectAxioms d do axioms := axioms.insert a
  let row := Json.mkObj [("own", toJson own), ("axioms", toJson (axioms.toList.map Name.toString)),
    ("count", toJson count), ("theorems", toJson theorems)]
  IO.println s!"AUDIT {row.compress}"
"""


class Rejected(ValueError):
    pass


@dataclass(frozen=True)
class Lean:
    """Where the compiler is and what it can import."""

    mathlib: Path
    path: str

    @staticmethod
    def find(mathlib: Path) -> Lean:
        said = _run(["lean", "--version"], mathlib)
        if not said.startswith(f"Lean (version {VERSION},"):
            raise Rejected(f"need Lean {VERSION}, found {said.strip()}")
        at = _run(["git", "rev-parse", "HEAD"], mathlib).strip()
        if at != MATHLIB:
            raise Rejected(f"need Mathlib at {MATHLIB}, found {at}")
        return Lean(mathlib, _run(["lake", "env", "printenv", "LEAN_PATH"], mathlib).strip())

    def run(self, work: Path, *command: str) -> str:
        return _run(command, work, dict(os.environ, LEAN_PATH=f"{work}{os.pathsep}{self.path}"))


def _run(command, cwd: Path, env: Mapping[str, str] | None = None) -> str:
    done = subprocess.run(command, cwd=cwd, env=env, text=True, capture_output=True, check=False, timeout=LIMIT)
    if done.returncode:
        raise Rejected(f"{command[0]} failed with {done.returncode}: {(done.stdout + done.stderr).strip()[:2000]}")
    return done.stdout


def in_order(sources: Mapping[str, str]) -> list[str]:
    """Every module after the ones it imports."""
    out: list[str] = []

    def visit(name: str, above: tuple[str, ...]) -> None:
        if name in above:
            raise Rejected(f"{name} imports itself")
        if name in out:
            return
        for other in re.findall(r"^import (Commons[\w.]*)", sources[name], re.MULTILINE):
            if other not in sources:
                raise Rejected(f"{name} imports {other}, which is not there")
            visit(other, (*above, name))
        out.append(name)

    for name in sorted(sources):
        visit(name, ())
    return out


def check(lean: Lean, sources: Mapping[str, str], work: Path, *, strict: bool = True) -> dict:
    """Compile, audit and replay. Returns the audit or raises `Rejected`."""
    order = in_order(sources)
    for name in order:
        file = work / (name.replace(".", "/") + ".lean")
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_text(sources[name], encoding="utf-8")
        if strict:
            print("compiling", name, flush=True)
        said = lean.run(work, "lean", *OPTIONS, *(["-DwarningAsError=true"] if strict else []),
                        "-o", str(file.with_suffix(".olean")), str(file))
        if strict and said.strip():
            raise Rejected(f"{name} prints something: {said[:500]}")
    (work / "Audit.lean").write_text("".join(f"import {name}\n" for name in order) + AUDIT, encoding="utf-8")
    said = [line for line in lean.run(work, "lean", "Audit.lean").splitlines() if line.startswith("AUDIT ")]
    if len(said) != 1:
        raise Rejected("the audit said nothing, or more than one thing")
    audit = json.loads(said[0][6:])
    if audit["own"]:
        raise Rejected(f"axioms of our own: {audit['own']}")
    if other := set(audit["axioms"]) - ALLOWED:
        raise Rejected(f"rests on {sorted(other)}")
    for name in order:
        # One by one, because each holds all of Mathlib in memory. A name also stands for everything below it, so the
        # root is left out. It has nothing but imports.
        if name == "Commons":
            continue
        if strict:
            print("replaying", name, flush=True)
        lean.run(work, "leanchecker", name)
    return audit


WRONG = {
    "sorry": ("theorem wrong : 1 = 2 := sorry", "rests on ['sorryAx']"),
    "own axiom": ("axiom luck : 1 = 2\ntheorem wrong : 2 = 1 := luck.symm", "axioms of our own: ['Commons.Test.luck']"),
    "native_decide": ("theorem wrong : 2 ^ 10 = 1024 := by native_decide", "axioms of our own"),
    "own axiom in a definition": ("axiom luck : 1 = 2\ndef hidden : 1 = 2 ∨ False := .inl luck", "axioms of our own"),
    "never seen by the kernel": (
        "open Lean in\nset_option debug.skipKernelTC true in\nrun_cmd Elab.Command.liftCoreM <| addDecl (.thmDecl { "
        + "name := `Commons.Test.wrong, levelParams := [], type := mkConst ``False, value := mkConst ``True.intro })",
        "(kernel) declaration type mismatch"),
    "wrong proof": ("theorem wrong : 1 = 2 := rfl", "Not a definitional equality"),
}


def try_the_checker(lean: Lean) -> None:
    """A checker that accepts everything would also print a pass."""
    def one(body: str) -> dict:
        with tempfile.TemporaryDirectory() as tmp:
            source = f"import Lean\nnamespace Commons.Test\n{body}\nend Commons.Test\n"
            return check(lean, {"Commons.Test": source}, Path(tmp), strict=False)

    if one("theorem right : 1 + 1 = 2 := rfl")["theorems"] != [["Commons.Test.right", False]]:
        raise SystemExit("the checker does not see a good theorem")
    for name, (body, reason) in WRONG.items():
        try:
            one(body)
        except Rejected as error:
            if reason not in str(error):
                raise SystemExit(f"{name}: turned down for another reason: {error}") from error
            print("turned down as it should be:", name, flush=True)
        else:
            raise SystemExit(f"the checker accepts a file with {name}")


def compare_readme(theorems: list[list]) -> None:
    """Every theorem that carries a description is explained in the README, and nothing else is."""
    told = set(re.findall(r"^\| `([\w.']+)` \|", (HOME / "README.md").read_text(encoding="utf-8"), re.MULTILINE))
    real = {name.removeprefix("Commons.") for name, described in theorems if described}
    if told != real:
        raise Rejected(f"README.md: not explained {sorted(real - told)}, not there {sorted(told - real)}")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("mathlib", type=Path)
    parser.add_argument("--write-vectors", action="store_true", help="save what the model computes as vectors.json")
    args = parser.parse_args()
    if missing := [tool for tool in ("lean", "lake", "leanchecker") if shutil.which(tool) is None]:
        raise SystemExit(f"not on the path: {missing}. leanchecker is in the bin directory of the Lean toolchain")
    files = [*sorted((HOME / "Commons").glob("*.lean")), HOME / "Commons.lean"]
    sources = {".".join(file.relative_to(HOME).with_suffix("").parts): file.read_text(encoding="utf-8")
               for file in files}
    if re.sub(r"^import \S+$", "", sources["Commons"], flags=re.MULTILINE).strip():
        raise SystemExit("Commons.lean may only import")
    if left := set(sources) - {"Commons"} - set(re.findall(r"^import (\S+)", sources["Commons"], re.MULTILINE)):
        raise SystemExit(f"Commons.lean leaves out {sorted(left)}")
    try:
        lean = Lean.find(args.mathlib.resolve(strict=True))
        try_the_checker(lean)
        with tempfile.TemporaryDirectory() as tmp:
            audit = check(lean, sources, Path(tmp))
            shutil.copy(HOME / "Vectors.lean", tmp)
            vectors = lean.run(Path(tmp), "lean", *OPTIONS, "--run", "Vectors.lean")
        json.loads(vectors)
        if args.write_vectors:
            (HOME / "vectors.json").write_text(vectors, encoding="utf-8")
        elif vectors != (HOME / "vectors.json").read_text(encoding="utf-8"):
            raise Rejected("vectors.json is not what the model computes now. Write it again with --write-vectors")
        compare_readme(audit["theorems"])
    except Rejected as error:
        raise SystemExit(f"REJECTED {error}") from error
    explained = sum(described for _, described in audit["theorems"])
    written = sum(len(re.findall("^theorem ", text, re.MULTILINE)) for text in sources.values())
    print(f"passed: {len(sources) - 1} files, {written} theorems, {explained} of them in the README, "
          f"axioms {sorted(audit['axioms'])}")


if __name__ == "__main__":
    sys.exit(main())
