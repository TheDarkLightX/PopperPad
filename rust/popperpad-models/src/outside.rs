//! The same questions put to ZenoFCIS, a solver that shares no code with this crate.
//!
//! Its arena tool solves each game and writes a certificate. A separate program, which contains no solver, checks the
//! certificate. Its synthesiser derives the table of [`crate::verdict`] from the rule.

use crate::arena::Case;
use crate::verdict::{changed, problem, rules};
use popperpad_commons::{Json, Ref};
use popperpad_core::json::{dumps, loads_utf8, Layout};
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

pub type Checked<T = ()> = Result<T, String>;

/// Where ZenoFCIS is, and a new directory for games, certificates and receipts.
#[derive(Debug, Clone)]
pub struct Outside {
    pub binary: PathBuf,
    /// Its source, for `tools/trace_game`.
    pub checkout: PathBuf,
    pub out: PathBuf,
}

/// Write every game and the problem of the table. This needs no ZenoFCIS.
pub fn export(cases: &[Case], out: &Path) -> Checked {
    fs::create_dir(out).map_err(|error| format!("{}: {error}", out.display()))?;
    for case in cases {
        write(&file(out, case.name), &case.arena.json())?;
    }
    write(&file(out, "verdict"), &problem(&rules()))
}

fn file(out: &Path, name: &str) -> PathBuf {
    out.join(format!("{name}.json"))
}

fn write(path: &Path, value: &Json) -> Checked {
    let text = dumps(value, Layout::Compact).map_err(|error| error.to_string())?;
    fs::write(path, text + "\n").map_err(|error| format!("{}: {error}", path.display()))
}

fn copy(from: &Path, to: &Path) -> Checked {
    let done = fs::copy(from, to).map(drop);
    done.map_err(|error| format!("{}: {error}", from.display()))
}

fn expect(right: bool, what: &str, said: &Json) -> Checked {
    if right {
        return Ok(());
    }
    let said = dumps(said, Layout::Compact).unwrap_or_default();
    Err(format!("{what}: {said}"))
}

/// The exit code of a program and the JSON it printed, or its complaint as a string.
fn run<A: AsRef<OsStr>>(
    program: &OsStr,
    args: impl IntoIterator<Item = A>,
) -> Checked<(i32, Json)> {
    let done = Command::new(program).args(args).output();
    let done = done.map_err(|error| format!("{}: {error}", program.to_string_lossy()))?;
    let said = loads_utf8(&done.stdout)
        .unwrap_or_else(|_| Json::from(String::from_utf8_lossy(&done.stderr).into_owned()));
    Ok((done.status.code().unwrap_or(-1), said))
}

/// Do a piece of work for each number below `count`, on every processor. The first complaint is returned.
fn everywhere(count: usize, work: impl Fn(usize) -> Checked + Sync) -> Checked {
    let (next, wide) = (AtomicUsize::new(0), std::thread::available_parallelism());
    let turn = || {
        while let Some(at) = Some(next.fetch_add(1, Ordering::Relaxed)).filter(|at| *at < count) {
            work(at)?;
        }
        Ok(())
    };
    std::thread::scope(|scope| {
        let all: Vec<_> = (0..wide.map_or(1, usize::from))
            .map(|_| scope.spawn(turn))
            .collect();
        let ends = all.into_iter().map(|one| one.join());
        ends.map(|end| end.unwrap_or_else(|_| Err("a worker stopped".to_owned())))
            .collect()
    })
}

impl Outside {
    fn python(&self, script: &str, args: &[&OsStr]) -> Checked<(i32, Json)> {
        let script = self.checkout.join("tools/trace_game").join(script);
        let start = [OsStr::new("-B"), script.as_os_str()];
        run(OsStr::new("python3"), start.iter().chain(args))
    }

    /// Solve one game, then let the separate program check the certificate.
    fn certify(&self, case: &Case) -> Checked {
        let (game, made) = (file(&self.out, case.name), self.out.join(case.name));
        let args = [
            "solve".as_ref(),
            "--game".as_ref(),
            game.as_os_str(),
            "--out".as_ref(),
            made.as_ref(),
        ];
        let (code, said) = self.python("arena.py", &args)?;
        expect(code == 0, case.name, &said)?;
        let (code, said) = self.recheck(&made)?;
        let start = |list| said.get(list).and_then(Json::as_array).map(<[Json]>::len);
        let holds = case.kind.holds();
        let wanted = (Some(usize::from(holds)), Some(usize::from(!holds)));
        let found = (
            start("winning_concrete_roots"),
            start("losing_concrete_roots"),
        );
        expect(
            found == wanted && code == i32::from(!holds),
            case.name,
            &said,
        )
    }

    /// 0: won and proven. 1: lost and proven. 2: this is no proof.
    fn recheck(&self, made: &Path) -> Checked<(i32, Json)> {
        self.python(
            "certificate_check.py",
            &[made.as_ref(), "certificate.json".as_ref()],
        )
    }

    /// The proof for a game that is safe must not pass for one that is not, even when the list of files is made to fit.
    fn refuse_borrowed(&self, safe: &str, unsafe_one: &str) -> Checked {
        let (from, to) = (
            self.out.join(safe),
            self.out.join(format!("borrowed-{safe}")),
        );
        fs::create_dir(&to).map_err(|error| error.to_string())?;
        for entry in fs::read_dir(&from).map_err(|error| error.to_string())? {
            let entry = entry.map_err(|error| error.to_string())?;
            copy(&entry.path(), &to.join(entry.file_name()))?;
        }
        let read =
            |path: &Path| fs::read(path).map_err(|error| format!("{}: {error}", path.display()));
        let name =
            |path: &Path| Checked::Ok(Ref::of(&read(path)?).to_string().split_off("sha256:".len()));
        let (game, list) = (to.join("game.json"), to.join("arena-binding.json"));
        let before = name(&game)?;
        copy(&self.out.join(unsafe_one).join("game.json"), &game)?;
        let text = String::from_utf8_lossy(&read(&list)?).replace(&before, &name(&game)?);
        fs::write(&list, text).map_err(|error| error.to_string())?;
        let (code, said) = self.recheck(&to)?;
        expect(code == 2, "a borrowed certificate was accepted", &said)
    }

    fn synth(
        &self,
        step: &str,
        problem: &Path,
        made: &Path,
        more: &[&OsStr],
    ) -> Checked<(i32, Json)> {
        let start = [
            "--no-kb".as_ref(),
            "synth".as_ref(),
            step.as_ref(),
            problem.as_os_str(),
        ];
        let target = [
            "--target".as_ref(),
            "rust".as_ref(),
            "--out".as_ref(),
            made.as_os_str(),
        ];
        run(
            self.binary.as_os_str(),
            start.iter().chain(&target).chain(more),
        )
    }

    /// Derive the table again and compare it with the program that is checked in.
    fn derive(&self) -> Checked {
        let (problem, made) = (file(&self.out, "verdict"), self.out.join("verdict"));
        let (code, said) = self.synth("run", &problem, &made, &[])?;
        expect(code == 0, "no program for the table", &said)?;
        let receipt = self.out.join("verdict.receipt.json");
        let (code, said) = self.synth(
            "verify",
            &problem,
            &made,
            &["--receipt".as_ref(), receipt.as_ref()],
        )?;
        let all = said.get("inputs_checked").and_then(Json::as_u64) == Some(128);
        expect(
            code == 0 && all,
            "the derived table was not confirmed",
            &said,
        )?;
        let text =
            fs::read_to_string(made.join("transition.rs")).map_err(|error| error.to_string())?;
        let same = text == include_str!("../made/verdict.rs");
        expect(
            same,
            "made/verdict.rs is not what the synthesiser writes",
            &Json::Null,
        )
    }

    /// With one input turned round, two lines of the rule contradict each other, and there is no program at all.
    fn no_program(&self, number: usize, problem: &Json) -> Checked {
        let name = format!("changed-{number}");
        let path = file(&self.out, &name);
        write(&path, problem)?;
        let (code, said) = self.synth("run", &path, &self.out.join(&name), &[])?;
        let text = dumps(&said, Layout::Compact).unwrap_or_default();
        let refused = code != 0 && text.to_lowercase().contains("unrealizable");
        expect(refused, "a changed rule was not noticed", &said)
    }

    /// Everything. `say` is told what has been shown so far.
    pub fn check(&self, cases: &[Case], mut say: impl FnMut(&str)) -> Checked {
        export(cases, &self.out)?;
        everywhere(cases.len(), |at| self.certify(&cases[at]))?;
        let count = cases.len();
        say(&format!(
            "{count} games solved, and the separate checker accepts every certificate"
        ));
        self.refuse_borrowed("sealed-two-honest-of-three", "sealed-the-page-is-trusted")?;
        self.refuse_borrowed("access-longest-wait-first", "access-new-seats-first")?;
        say("2 certificates borrowed from another game, both refused");
        self.derive()?;
        say("the table of outcomes derived again from its rule, the same program as the one checked in");
        let changed = changed();
        everywhere(changed.len(), |at| {
            self.no_program(at, &problem(&changed[at]))
        })?;
        say(&format!(
            "{} changes of one word in that rule, all noticed",
            changed.len()
        ));
        Ok(())
    }
}
