//! Runs a recipe: puts its files into a new folder, starts its program there, and looks at what that leaves behind.
//!
//! The program gets an environment of its own, no open files of ours and no terminal. When its time is over, all that
//! it has started is stopped with it.

use crate::cas::Store;
use crate::files;
use close_fds::set_fds_cloexec;
use popperpad_core::commit::Payload;
use popperpad_core::evidence::{CapturedOutput, OutputFields};
use popperpad_core::pyre::{Pattern, Refused};
use popperpad_core::pyrepr::to_str;
use popperpad_core::recipe::{
    evaluate_observation, plan_recipe, Compiled, Evaluation, InputKind, InputSpec, NoPlan,
    ProcessObservation, RecipeEvaluation, RecipePlan,
};
use popperpad_core::refs::CheckStatus;
use popperpad_core::result::Reject;
use popperpad_core::{object, BigInt, Error, Json, Map, Result};
use process_wrap::std::{ChildWrapper, CommandWrap, ProcessSession};
use rustix::event::{poll, PollFd, PollFlags, Timespec};
use rustix::io::{ioctl_fionbio, Errno};
use rustix::process::{kill_process_group, Pid, Signal};
use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::io::{self, ErrorKind, Read, Write};
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

/// A killed program closes its pipes at once. Only one that has left its session can keep them open longer.
const DRAIN: Duration = Duration::from_secs(1);
/// As much as Python reads from a pipe at once.
const PIPE_READ: usize = 32_768;
/// How long to sleep at most between two looks at a program that has closed its pipes and still runs.
const LONGEST_NAP: Duration = Duration::from_millis(50);
/// Where to look for programs if no variable says so, as Python's `os.defpath`.
const DEFAULT_PATH: &str = "/bin:/usr/bin";

#[derive(Debug, Clone, PartialEq)]
pub struct RunRecipeResult {
    pub status: CheckStatus,
    pub reason: String,
    /// None if the program did not run to its end. Negative for a signal.
    pub exit_code: Option<i64>,
    /// Empty if the program wrote nothing.
    pub stdout_ref: String,
    pub stderr_ref: String,
    pub outputs: Vec<CapturedOutput>,
    pub toolchain: Map,
    pub duration_ms: u64,
    pub argv: Vec<String>,
    pub stdout_truncated: bool,
    pub stderr_truncated: bool,
    /// The bytes that the refs above name, in the same order.
    pub blobs: Vec<Payload>,
}

impl RunRecipeResult {
    /// The result of a program that did not end by itself.
    fn unfinished(status: CheckStatus, reason: String) -> Self {
        Self {
            status,
            reason,
            exit_code: None,
            stdout_ref: String::new(),
            stderr_ref: String::new(),
            outputs: Vec::new(),
            toolchain: executables(Map::new()),
            duration_ms: 0,
            argv: Vec::new(),
            stdout_truncated: false,
            stderr_truncated: false,
            blobs: Vec::new(),
        }
    }
}

fn executables(entries: Map) -> Map {
    Map::from_iter([("executables".to_owned(), Json::Object(entries))])
}

fn shown(error: &Error) -> String {
    format!("{}: {}", error.class, error.message)
}

/// Run a recipe. `bindings` are the refs of what the recipe only names, and `repo_root` is where paths that it
/// requires start, if that is not the current folder.
pub fn run_recipe(
    store: &mut Store,
    recipe: &Json,
    bindings: &BTreeMap<String, String>,
    repo_root: Option<&Path>,
) -> Result<RunRecipeResult> {
    let skip = |reason| {
        let result = RunRecipeResult::unfinished(CheckStatus::Skip, reason);
        Ok(result)
    };
    let error = |reason| RunRecipeResult::unfinished(CheckStatus::Error, reason);
    let mut patterns = Patterns::default();
    let plan = match patterns.plan(recipe)? {
        Ok(plan) => plan,
        Err(reject) => {
            let detail = |name: &str, usual: &str| {
                let detail = reject.details.get(name);
                detail.map_or_else(|| usual.to_owned(), to_str)
            };
            let field = detail("field", "recipe");
            return Ok(error(format!(
                "{field}: {}",
                detail("reason", &reject.code)
            )));
        }
    };
    let ours = std::env::var_os("PATH").unwrap_or_else(|| DEFAULT_PATH.into());
    if let Some(missing) = plan
        .requires
        .iter()
        .find(|name| files::which(name, &ours).is_none())
    {
        return skip(format!("missing required executable: {missing}"));
    }
    for path in &plan.requires_paths {
        if !files::exists(&repo_root.unwrap_or(Path::new("")).join(path))? {
            return skip(format!("missing required path: {path}"));
        }
    }

    let folder = files::temporary_folder("popperpad_recipe_")?;
    let input = match prepare(store, &plan, bindings, folder.path()) {
        Ok(input) => input,
        Err(problem) => {
            let reason = format!("input materialization failed: {}", shown(&problem));
            return Ok(error(reason));
        }
    };
    let argv: Vec<String> = plan
        .argv
        .iter()
        .map(|argument| match &**argument {
            "${PYTHON}" => python(&ours),
            other => other.to_owned(),
        })
        .collect();
    let program = Program {
        env: environment(&plan, folder.path()),
        argv,
        folder: folder.path(),
    };
    let toolchain = program.toolchain(&plan.requires)?;
    let run = program.run(
        input.as_deref(),
        &plan.timeout_ms,
        kept(&plan.max_output_bytes),
    );
    let mut result = match run {
        Ok(ended) => observe(store, &plan, &patterns, folder.path(), ended)?,
        Err(stopped) => RunRecipeResult {
            duration_ms: stopped.duration_ms,
            ..RunRecipeResult::unfinished(stopped.status, stopped.reason)
        },
    };
    result.toolchain = toolchain;
    result.argv = program.argv;
    Ok(result)
}

/// A limit in bytes. One that is larger than any memory is none.
fn kept(limit: &BigInt) -> usize {
    usize::try_from(limit).unwrap_or(usize::MAX)
}

/// The interpreter that a recipe asks for with `${PYTHON}`: the first one that a shell would find.
fn python(folders: &OsStr) -> String {
    let found = ["python3", "python"].iter();
    let found = found.filter_map(|name| files::which(name, folders)).next();
    let found = found.and_then(|path| std::path::absolute(path).ok());
    found.map_or_else(
        || "python3".to_owned(),
        |path| path.to_string_lossy().into_owned(),
    )
}

// --- the recipe's patterns ---

/// Answers what the recipe's plan asks about its patterns.
#[derive(Default)]
struct Patterns(BTreeMap<String, Pattern>);

impl Patterns {
    fn plan(&mut self, recipe: &Json) -> Result<std::result::Result<RecipePlan, Reject>> {
        let mut compiled: Vec<Compiled> = Vec::new();
        loop {
            let pattern = match plan_recipe(recipe, &compiled) {
                Ok(plan) => return Ok(Ok(plan)),
                Err(NoPlan::Rejected(reject)) => return Ok(Err(reject)),
                Err(NoPlan::Failed(error)) => return Err(error),
                Err(NoPlan::Compile(pattern)) => pattern,
            };
            compiled.push(match Pattern::new(&pattern) {
                Ok(ready) => {
                    self.0.insert(pattern, ready);
                    Ok(())
                }
                Err(Refused::Invalid(problem)) => Err(problem),
                Err(Refused::Raised(problem)) => return Err(Error::value(problem)),
            });
        }
    }

    fn evaluate(&self, plan: &RecipePlan, observed: &ProcessObservation) -> RecipeEvaluation {
        let mut found = Vec::new();
        loop {
            match evaluate_observation(plan, observed, &found) {
                Evaluation::Done(evaluation) => return evaluation,
                Evaluation::Search { pattern, text } => {
                    found.push(self.0[pattern].is_in(text));
                }
            }
        }
    }
}

// --- before the program starts ---

/// Write the recipe's files into the folder. Returns what the program reads from its standard input, if anything.
fn prepare(
    store: &Store,
    plan: &RecipePlan,
    bindings: &BTreeMap<String, String>,
    folder: &Path,
) -> Result<Option<Vec<u8>>> {
    let content = |input: &InputSpec| match input.kind {
        InputKind::Text => Ok(input.value.clone().into_bytes()),
        InputKind::Ref => store.get(&input.value),
        InputKind::Binding => match bindings.get(&input.value).filter(|one| !one.is_empty()) {
            Some(reference) => store.get(reference),
            None => Err(Error::validation(format!(
                "missing binding: {}",
                input.value
            ))),
        },
    };
    for (name, input) in &plan.files {
        let data = content(input)?;
        let path = files::join(folder, name);
        files::make_folders(path.parent().unwrap_or(folder))?;
        files::write(&path, &data)?;
    }
    plan.stdin.as_ref().map(content).transpose()
}

/// A small environment that is written down, instead of ours, which can hold secrets.
fn environment(plan: &RecipePlan, folder: &Path) -> BTreeMap<OsString, OsString> {
    let set = |name: &str, value: &OsStr| (OsString::from(name), value.to_owned());
    let mut env = BTreeMap::from([
        set("HOME", folder.as_os_str()),
        set("TMPDIR", folder.as_os_str()),
        set("PYTHONHASHSEED", OsStr::new("0")),
        set("LANG", OsStr::new("C.UTF-8")),
        set("LC_ALL", OsStr::new("C.UTF-8")),
    ]);
    for name in ["PATH", "SYSTEMROOT", "WINDIR"] {
        let value = std::env::var_os(name).filter(|value| !value.is_empty());
        env.extend(value.map(|value| (name.into(), value)));
    }
    for (name, value) in &plan.env {
        match value {
            Some(value) => _ = env.insert(name.into(), value.into()),
            None => _ = env.remove(OsStr::new(name)),
        }
    }
    env
}

// --- the program ---

struct Program<'a> {
    argv: Vec<String>,
    env: BTreeMap<OsString, OsString>,
    folder: &'a Path,
}

/// Why a program did not run to its end.
struct Stopped {
    status: CheckStatus,
    reason: String,
    duration_ms: u64,
}

struct Ended {
    status: ExitStatus,
    /// The standard output and the errors.
    outputs: [Output; 2],
    duration_ms: u64,
}

/// The first bytes that a program wrote.
#[derive(Default)]
struct Output {
    data: Vec<u8>,
    /// Whether it wrote more.
    is_cut: bool,
}

fn milliseconds(since: Instant) -> u64 {
    since.elapsed().as_millis().try_into().unwrap_or(u64::MAX)
}

impl Program<'_> {
    /// The variable in which the program's own folders are.
    fn search_path(&self) -> &OsStr {
        let path = self.env.get(OsStr::new("PATH"));
        path.map_or(OsStr::new(DEFAULT_PATH), OsString::as_os_str)
    }

    /// Which files the recipe's programs are.
    fn toolchain(&self, requires: &[String]) -> Result<Map> {
        let folders = files::split_path(self.search_path());
        let folders: Vec<_> = folders
            .map(|folder| self.folder.join(folder).into_os_string())
            .collect();
        let folders = folders.join(OsStr::new(":"));
        let mut entries = Map::new();
        for name in self.argv.iter().take(1).chain(requires) {
            if entries.contains_key(name) {
                continue;
            }
            if let Some(path) = self.find(name, &folders)? {
                entries.insert(name.clone(), describe_program(&path));
            }
        }
        Ok(executables(entries))
    }

    fn find(&self, name: &str, folders: &OsStr) -> Result<Option<PathBuf>> {
        let path = Path::new(name);
        let path = if path.is_absolute() {
            files::join(Path::new("/"), name)
        } else if name.contains(['/', '\\']) {
            files::resolve(&self.folder.join(name))?
        } else {
            let found = files::which(name, folders);
            return found.map(|path| files::resolve(&path)).transpose();
        };
        Ok(files::exists(&path)?.then_some(path))
    }

    fn run(
        &self,
        input: Option<&[u8]>,
        timeout_ms: &BigInt,
        limit: usize,
    ) -> std::result::Result<Ended, Stopped> {
        let start = Instant::now();
        let stopped = |status, reason| Stopped {
            status,
            reason,
            duration_ms: milliseconds(start),
        };
        let failed = |error: &Error| stopped(CheckStatus::Error, shown(error));
        let mut child = match self.start(input.is_some()) {
            Ok(child) => child,
            Err(error) if error.class == "FileNotFoundError" => {
                return Err(Stopped {
                    duration_ms: 0,
                    ..stopped(
                        CheckStatus::Skip,
                        format!("executable not found: {}", self.argv[0]),
                    )
                });
            }
            Err(error) => return Err(failed(&error)),
        };
        let limit_reached = || {
            let reason = format!("timeout after {timeout_ms}ms");
            stopped(CheckStatus::Timeout, reason)
        };
        let mut pipes = Pipes::new(&mut *child, input);
        let ended = time_limit(timeout_ms).and_then(|time| {
            let deadline = Instant::now() + time;
            if !pipes.finish(limit, deadline)? {
                return Ok(None);
            }
            wait_until(&mut *child, deadline)
        });
        match ended {
            Ok(Some(status)) => Ok(Ended {
                status,
                outputs: pipes.outputs,
                duration_ms: milliseconds(start),
            }),
            Ok(None) => {
                stop(&mut *child, pipes);
                Err(limit_reached())
            }
            Err(error) => {
                stop(&mut *child, pipes);
                Err(failed(&error))
            }
        }
    }

    /// Start the program in a session of its own, so that it has no terminal and can be stopped with all it starts.
    fn start(&self, has_input: bool) -> Result<Box<dyn ChildWrapper>> {
        let has_nul = |text: &OsStr| text.as_encoded_bytes().contains(&0);
        if self
            .env
            .keys()
            .any(|name| name.as_encoded_bytes().contains(&b'='))
        {
            return Err(Error::value("illegal environment variable name"));
        }
        let mut texts = self
            .env
            .iter()
            .flat_map(|(name, value)| [&**name, &**value]);
        if texts.any(has_nul) || self.argv.iter().any(|text| has_nul(OsStr::new(text))) {
            return Err(Error::value("embedded null byte"));
        }
        // A program must not get at what we have open, also if we got it from who started us.
        set_fds_cloexec(3, &[]);
        let name = &self.argv[0];
        let paths = if name.contains('/') {
            vec![PathBuf::from(name)]
        } else {
            let folders = files::split_path(self.search_path());
            folders.map(|folder| folder.join(name)).collect()
        };
        // Python tries each path, and tells of the first that is there and cannot be run.
        let (mut missing, mut refused) = (Errno::NOENT, None);
        for path in &paths {
            match self.start_at(path, has_input) {
                Ok(child) => return Ok(child),
                Err(error) => match Errno::from_io_error(&error) {
                    Some(errno @ (Errno::NOENT | Errno::NOTDIR)) => missing = errno,
                    _ => _ = refused.get_or_insert(error),
                },
            }
        }
        let error = refused.unwrap_or_else(|| missing.into());
        Err(files::os_error(&error, Path::new(name)))
    }

    fn start_at(&self, path: &Path, has_input: bool) -> io::Result<Box<dyn ChildWrapper>> {
        let here = self.folder.join(path);
        fs::metadata(&here)?;
        if files::is_program(&here) && !has_format(&here) {
            return Err(Errno::NOEXEC.into());
        }
        let stdin = if has_input {
            Stdio::piped()
        } else {
            Stdio::null()
        };
        let mut command = Command::new(path);
        command
            .arg0(&self.argv[0])
            .args(&self.argv[1..])
            .current_dir(self.folder)
            .env_clear()
            .envs(&self.env)
            .stdin(stdin)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let child = CommandWrap::from(command).wrap(ProcessSession).spawn()?;
        // Its first layer waits for all that the program has started, which can go on for long.
        Ok(child.into_inner())
    }
}

/// Whether the system can know how to run a file. The C library would give one that starts with neither a format nor
/// `#!` to a shell, which runs an empty file with success. A format has a zero among its first bytes.
fn has_format(path: &Path) -> bool {
    let mut start = Vec::new();
    let read = File::open(path).and_then(|file| file.take(64).read_to_end(&mut start));
    read.is_err() || start.starts_with(b"#!") || start.contains(&0)
}

/// How long the program may run. Python's `poll` takes no longer time, so it fails when it starts to wait.
fn time_limit(milliseconds: &BigInt) -> Result<Duration> {
    let refused = |text: &str| Err(Error::new("OverflowError", text));
    match u64::try_from(milliseconds) {
        Ok(time) if time <= i32::MAX as u64 => Ok(Duration::from_millis(time)),
        Ok(time) if time <= i64::MAX as u64 / 1_000_000 => refused("timeout is too large"),
        _ if milliseconds.bits() <= 1024 => {
            refused("timestamp too large to convert to C _PyTime_t")
        }
        _ => refused("int too large to convert to float"),
    }
}

/// Our ends of the pipes to a program.
struct Pipes<'a> {
    stdin: Option<File>,
    /// What the program has not read yet.
    input: &'a [u8],
    readers: [Option<File>; 2],
    outputs: [Output; 2],
}

impl<'a> Pipes<'a> {
    fn new(child: &mut dyn ChildWrapper, input: Option<&'a [u8]>) -> Self {
        let file = |end: OwnedFd| {
            // Otherwise a write of more than fits would wait for the program, whatever the time.
            _ = ioctl_fionbio(&end, true);
            File::from(end)
        };
        let input = input.unwrap_or_default();
        let stdin = child.stdin().take().filter(|_| !input.is_empty());
        let readers = [
            child.stdout().take().map(OwnedFd::from),
            child.stderr().take().map(OwnedFd::from),
        ];
        Self {
            stdin: stdin.map(|end| file(end.into())),
            input,
            readers: readers.map(|end| end.map(file)),
            outputs: Default::default(),
        }
    }

    /// Give the program its input and take its output until it has closed all pipes. False if time is over before.
    fn finish(&mut self, limit: usize, deadline: Instant) -> Result<bool> {
        while self.stdin.is_some() || self.readers.iter().any(Option::is_some) {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(false);
            }
            let step = self
                .wait(left)
                .and_then(|ready| self.move_bytes(ready, limit));
            step.map_err(|error| files::os_error_without_path(&error))?;
        }
        Ok(true)
    }

    /// Which pipes can do something: the input, the output and the errors. None of them once `left` is over.
    fn wait(&self, left: Duration) -> io::Result<[bool; 3]> {
        let ends = [&self.stdin, &self.readers[0], &self.readers[1]];
        let wanted = [PollFlags::OUT, PollFlags::IN, PollFlags::IN];
        let open = ends.iter().zip(wanted).filter_map(|(end, wanted)| {
            let end = end.as_ref()?.as_fd();
            Some(PollFd::from_borrowed_fd(end, wanted))
        });
        let mut open: Vec<PollFd> = open.collect();
        let left = Timespec::try_from(left).map_err(|_| Errno::INVAL)?;
        match poll(&mut open, Some(&left)) {
            Err(Errno::INTR) => return Ok([false; 3]),
            done => _ = done?,
        }
        let mut answers = open.iter().map(|end| !end.revents().is_empty());
        Ok(ends.map(|end| end.is_some() && answers.next().unwrap_or(false)))
    }

    fn move_bytes(&mut self, ready: [bool; 3], limit: usize) -> io::Result<()> {
        if let Some(stdin) = self.stdin.as_mut().filter(|_| ready[0]) {
            match stdin.write(self.input) {
                Ok(written) => self.input = &self.input[written..],
                // It has read all that it wants.
                Err(error) if error.kind() == ErrorKind::BrokenPipe => self.input = &[],
                Err(error) => can_wait(error)?,
            }
            if self.input.is_empty() {
                self.stdin = None;
            }
        }
        let ends = self.readers.iter_mut().zip(&mut self.outputs);
        for ((end, output), _) in ends.zip(&ready[1..]).filter(|(_, ready)| **ready) {
            let Some(pipe) = end else { continue };
            let mut chunk = [0; PIPE_READ];
            match pipe.read(&mut chunk) {
                Ok(0) => *end = None,
                Ok(length) => output.keep(&chunk[..length], limit),
                Err(error) => can_wait(error)?,
            }
        }
        Ok(())
    }
}

/// Nothing is lost if a pipe was not ready after all.
fn can_wait(error: io::Error) -> io::Result<()> {
    match error.kind() {
        ErrorKind::WouldBlock | ErrorKind::Interrupted => Ok(()),
        _ => Err(error),
    }
}

impl Output {
    fn keep(&mut self, data: &[u8], limit: usize) {
        let room = limit - self.data.len();
        self.is_cut = self.is_cut || data.len() > room;
        self.data.extend(&data[..data.len().min(room)]);
    }

    /// The bytes that are text, as Python's `decode(errors="ignore")` leaves them.
    fn text(&self) -> String {
        let chunks = self.data.utf8_chunks();
        chunks.map(|chunk| chunk.valid()).collect()
    }
}

/// How the program ended, or nothing if it still runs when time is over.
fn wait_until(child: &mut dyn ChildWrapper, deadline: Instant) -> Result<Option<ExitStatus>> {
    let mut nap = Duration::from_micros(500);
    loop {
        let ended = child.try_wait();
        let ended = ended.map_err(|error| files::os_error_without_path(&error))?;
        let left = deadline.saturating_duration_since(Instant::now());
        if ended.is_some() || left.is_zero() {
            return Ok(ended);
        }
        std::thread::sleep(nap.min(left));
        nap = LONGEST_NAP.min(nap * 2);
    }
}

/// Kill the program and all that it has started, and wait for the end. A part that has left the session goes on, but
/// nobody waits for it.
fn stop(child: &mut dyn ChildWrapper, mut pipes: Pipes) {
    let group = i32::try_from(child.id()).ok().and_then(Pid::from_raw);
    if let Some(group) = group {
        // It fails if nothing is left to kill.
        _ = kill_process_group(group, Signal::KILL);
    }
    pipes.stdin = None;
    pipes.outputs = Default::default();
    _ = pipes.finish(0, Instant::now() + DRAIN);
    drop(pipes);
    _ = child.wait();
}

// --- after the program has ended ---

/// Only a program is read: a pipe or a device may never end, and the hash of a private file is not for evidence.
fn describe_program(path: &Path) -> Json {
    let shown_path = path.to_string_lossy();
    if !files::is_program(path) {
        return object! {"path" => &*shown_path, "error" => "not an executable file"};
    }
    match files::sha256_of(path) {
        Ok(hash) => object! {"path" => &*shown_path, "sha256" => hash},
        Err(error) => object! {"path" => &*shown_path, "error" => shown(&error)},
    }
}

/// Store what the program left behind, and compare it with what the recipe expects.
fn observe(
    store: &mut Store,
    plan: &RecipePlan,
    patterns: &Patterns,
    folder: &Path,
    ended: Ended,
) -> Result<RunRecipeResult> {
    let mut blobs = Vec::new();
    let mut put = |data: &[u8], media_type: &str| -> Result<String> {
        let reference = store.put(data)?.reference;
        blobs.push((data.to_vec(), media_type.to_owned()));
        Ok(reference)
    };
    let mut stream = |output: &Output| {
        if output.data.is_empty() {
            return Ok(String::new());
        }
        put(&output.data, "text/plain; charset=utf-8")
    };
    let [stdout, stderr] = &ended.outputs;
    let (stdout_ref, stderr_ref) = (stream(stdout)?, stream(stderr)?);
    let signal = || ended.status.signal().map(|signal| -signal);
    let exit_code = ended.status.code().or_else(signal).unwrap_or(-1).into();

    let expected = &plan.expectations;
    let mut observation = ProcessObservation {
        exit_code,
        stdout_text: stdout.text(),
        stderr_text: stderr.text(),
        existing_paths: Default::default(),
        stdout_cut: stdout.is_cut,
        stderr_cut: stderr.is_cut,
    };
    for path in expected.files_exist.iter().chain(&expected.files_not_exist) {
        if files::exists(&files::join(folder, path))? {
            observation.existing_paths.insert(path.clone());
        }
    }
    let evaluation = patterns.evaluate(plan, &observation);

    let usual = "application/octet-stream";
    let paths = plan.capture_paths.iter();
    let paths = paths.map(|path| (path, path, usual, &plan.max_capture_bytes));
    let artifacts = plan.artifacts.iter().map(|(name, artifact)| {
        let limit = artifact.max_bytes.as_ref();
        let limit = limit.unwrap_or(&plan.max_capture_bytes);
        (name, &artifact.path, &*artifact.media_type, limit)
    });
    let mut outputs = Vec::new();
    for (name, path, media_type, limit) in paths.chain(artifacts) {
        let Some((data, byte_size)) = capture(folder, path, limit)? else {
            continue;
        };
        outputs.push(CapturedOutput::new(OutputFields {
            name: name.clone(),
            blob_ref: put(&data, media_type)?,
            byte_size,
            truncated: BigInt::from(byte_size) > *limit,
            path: path.clone(),
            media_type: media_type.to_owned(),
        })?);
    }
    Ok(RunRecipeResult {
        exit_code: Some(exit_code),
        stdout_ref,
        stderr_ref,
        outputs,
        duration_ms: ended.duration_ms,
        stdout_truncated: stdout.is_cut,
        stderr_truncated: stderr.is_cut,
        blobs,
        ..RunRecipeResult::unfinished(evaluation.status, evaluation.reason)
    })
}

/// The first bytes of a file that the program made, and its size. Nothing if there is none, or if it is a link to
/// a file somewhere else.
fn capture(folder: &Path, path: &str, limit: &BigInt) -> Result<Option<(Vec<u8>, u64)>> {
    let path = files::join(folder, path);
    if !files::exists(&path)? || !path.is_file() {
        return Ok(None);
    }
    if !files::resolve(&path)?.starts_with(files::resolve(folder)?) {
        return Ok(None);
    }
    let limit = limit
        .try_into()
        .ok()
        .filter(|limit| *limit <= i64::MAX as u64);
    let limit = limit.ok_or_else(|| {
        let problem = "cannot fit 'int' into an index-sized integer";
        Error::new("OverflowError", problem)
    })?;
    let failed = |error| files::os_error(&error, &path);
    let file = File::open(&path).map_err(failed)?;
    let size = file.metadata().map_err(failed)?.len();
    let mut data = Vec::new();
    let read = file.take(limit).read_to_end(&mut data);
    read.map_err(|error| files::os_error_without_path(&error))?;
    Ok(Some((data, size)))
}
