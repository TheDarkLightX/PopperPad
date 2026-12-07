//! Native replay of a proof term for a locally reviewed Init statement.
use crate::Reason;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

// Round 5's pinned Lean and its built-in initialization library.
const VERSION: &str = "4.30.0";
const REVISION: &str = "d024af099ca4bf2c86f649261ebf59565dc8c622";
const AXIOMS: [&str; 3] = ["Classical.choice", "Quot.sound", "propext"];
// The replay protocol expects one short JSON information entry. Share the
// pinned bundle manifest byte bound across checked incoming JSON messages.
const MAX_DIAGNOSTICS: usize = crate::MAX_MANIFEST_BYTES;
// The operator's timeout is given in milliseconds.
const POLL_INTERVAL: Duration = Duration::from_millis(1);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LeanReplay {
    pub binary: PathBuf,
    pub timeout_ms: u64,
    /// Exact hashes a local operator has reviewed as Init type terms.
    pub reviewed_statements: BTreeSet<String>,
}

pub(crate) type Terms = BTreeMap<String, String>;

impl LeanReplay {
    pub(crate) fn check(&self, spec: &Value, terms: &Terms) -> Result<Option<Value>, Reason> {
        let mut definitions = Vec::<(&str, &Value, &str)>::new();
        match spec["kind"].as_str() {
            Some("lean-proof") if terms.len() == 1 => definitions.push((
                "claim",
                &spec["statement"],
                terms.get("claim").ok_or(Reason::StatementMismatch)?,
            )),
            Some("lemma-graph") => {
                let graph = spec["lemmas"]
                    .as_object()
                    .ok_or(Reason::StatementMismatch)?;
                if terms.keys().any(|name| !graph.contains_key(name)) {
                    return Err(Reason::StatementMismatch);
                }
                if terms.len() != graph.len() {
                    return Err(Reason::DependencyMissing);
                }
                let order = crate::science::lemma_order(&spec["lemmas"])?;
                for name in order {
                    definitions.push((name, &graph[name]["statement"], &terms[name]));
                }
            }
            _ => return Err(Reason::StatementMismatch),
        }

        for (_, statement, term) in &definitions {
            if statement["toolchain"] != VERSION || statement["lean_commit"] != REVISION {
                return Err(Reason::WrapperMismatch);
            }
            let sha = statement["sha256"]
                .as_str()
                .ok_or(Reason::StatementMismatch)?;
            if !statement["mathlib"].is_null() || !self.reviewed_statements.contains(sha) {
                return Ok(None);
            }
            if !proof_term(term) {
                return Err(Reason::ResultMismatch);
            }
        }

        let version = self.execute(&["--version"], "", Reason::WrapperMismatch)?;
        if !version.starts_with(&format!("Lean (version {VERSION},"))
            || !version.contains(&format!(", commit {REVISION},"))
        {
            return Err(Reason::WrapperMismatch);
        }
        let mut completed = BTreeMap::<_, Vec<String>>::new();
        for (name, statement, proof) in &definitions {
            let mut source = String::from("import Init\n");
            if spec["kind"] == "lemma-graph" {
                let dependencies = dependency_closure(&spec["lemmas"], name)?;
                for (dep, statement, term) in &definitions {
                    if dependencies.contains(dep) {
                        let ty = statement["source"]
                            .as_str()
                            .ok_or(Reason::StatementMismatch)?;
                        source.push_str(&format!("theorem prior_{dep} : ({ty}) := ({term})\n"));
                    }
                }
            }
            let ty = statement["source"]
                .as_str()
                .ok_or(Reason::StatementMismatch)?;
            source.push_str(&format!(
                "theorem round2_claim : ({ty}) := ({proof})\n#print axioms round2_claim\n"
            ));
            let stdout = self.execute(
                &["-j", "1", "-t", "0", "--json", "--stdin"],
                &source,
                Reason::ResultMismatch,
            )?;
            let axioms = census(&stdout)?;
            if axioms.iter().any(|axiom| {
                !AXIOMS.contains(&axiom.as_str())
                    || !statement["axioms"]
                        .as_array()
                        .is_some_and(|allowed| allowed.contains(&json!(axiom)))
            }) {
                return Err(Reason::ForbiddenAxiom);
            }
            completed.insert(*name, axioms);
        }
        Ok(Some(json!({"axioms": completed})))
    }

    fn execute(&self, args: &[&str], input: &str, failure: Reason) -> Result<String, Reason> {
        use Reason::WrapperMismatch;
        let deadline = Instant::now()
            .checked_add(Duration::from_millis(self.timeout_ms))
            .filter(|deadline| *deadline > Instant::now())
            .ok_or(WrapperMismatch)?;
        if !self.binary.is_absolute() {
            return Err(WrapperMismatch);
        }
        let root = self
            .binary
            .parent()
            .and_then(std::path::Path::parent)
            .ok_or(WrapperMismatch)?;
        let mut child = Command::new(&self.binary)
            .args(args)
            .env_clear()
            .env("LEAN_PATH", "")
            .env("LEAN_SYSROOT", root)
            .env("LEAN_NUM_THREADS", "1")
            .current_dir(root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| WrapperMismatch)?;
        let mut stdin = child.stdin.take().ok_or(WrapperMismatch)?;
        let stdout = child.stdout.take().ok_or(WrapperMismatch)?;
        std::thread::scope(|scope| {
            let write = scope.spawn(move || stdin.write_all(input.as_bytes()));
            let read = scope.spawn(move || {
                let mut output = String::new();
                stdout
                    .take(MAX_DIAGNOSTICS as u64 + 1)
                    .read_to_string(&mut output)?;
                std::io::Result::Ok(output)
            });
            let status = loop {
                match child.try_wait() {
                    Ok(Some(status)) => break Ok(status),
                    Ok(None) if Instant::now() < deadline => std::thread::sleep(POLL_INTERVAL),
                    _ => {
                        let _ = child.kill();
                        let _ = child.wait();
                        break Err(WrapperMismatch);
                    }
                }
            };
            let output = read
                .join()
                .map_err(|_| WrapperMismatch)?
                .map_err(|_| WrapperMismatch)?;
            let written = write.join().map_err(|_| WrapperMismatch)?;
            if status?.success() && written.is_ok() && output.len() <= MAX_DIAGNOSTICS {
                Ok(output)
            } else {
                Err(failure)
            }
        })
    }
}

fn dependency_closure<'a>(graph: &'a Value, name: &str) -> Result<BTreeSet<&'a str>, Reason> {
    let mut seen = BTreeSet::new();
    let mut pending = vec![graph[name]["requires"]
        .as_array()
        .ok_or(Reason::StatementMismatch)?];
    while let Some(deps) = pending.pop() {
        for dep in deps {
            let name = dep.as_str().ok_or(Reason::StatementMismatch)?;
            if seen.insert(name) {
                pending.push(
                    graph[name]["requires"]
                        .as_array()
                        .ok_or(Reason::StatementMismatch)?,
                );
            }
        }
    }
    Ok(seen)
}

fn proof_term(input: &str) -> bool {
    let mut depth = 0;
    let mut seen = false;
    for token in
        input.split(|character: char| character.is_whitespace() || matches!(character, '(' | ')'))
    {
        if token.is_empty() {
            continue;
        }
        seen = true;
        if !token.bytes().all(|byte| byte.is_ascii_digit())
            && !token.split('.').all(|part| {
                !matches!(part, "sorry" | "admit" | "by") && crate::science::identifier(part)
            })
        {
            return false;
        }
    }
    for byte in input.bytes() {
        match byte {
            b'(' => depth += 1,
            b')' if depth == 0 => return false,
            b')' => depth -= 1,
            _ => (),
        }
    }
    seen && depth == 0
}

fn census(input: &str) -> Result<Vec<String>, Reason> {
    let mut entries = input.lines().map(serde_json::from_str::<Value>);
    let entry = entries
        .next()
        .ok_or(Reason::WrapperMismatch)?
        .map_err(|_| Reason::WrapperMismatch)?;
    if entries.next().is_some() || entry["severity"] != "information" {
        return Err(Reason::WrapperMismatch);
    }
    let message = entry["data"]
        .as_str()
        .ok_or(Reason::WrapperMismatch)?
        .trim();
    if message == "'round2_claim' does not depend on any axioms" {
        return Ok(Vec::new());
    }
    let raw = message
        .strip_prefix("'round2_claim' depends on axioms: [")
        .and_then(|text| text.strip_suffix(']'))
        .ok_or(Reason::WrapperMismatch)?;
    let mut names: Vec<_> = raw.split(',').map(|name| name.trim().to_owned()).collect();
    names.sort();
    Ok(names)
}
