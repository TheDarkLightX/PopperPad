//! The locks a child puts on itself before it reads its job.
//!
//! The searches are our own code without unsafe parts, so none of this should ever be needed. It is here for the day
//! that belief is wrong. A lock counts only if the child has checked from inside that it holds.

use rustix::event::{poll, PollFd, PollFlags};
use rustix::io::Errno;
use rustix::process::{getrlimit, getuid, setrlimit, Resource, Rlimit};
use std::ffi::OsStr;
use std::io::ErrorKind;

/// How the names of the empty folders begin in which children start.
pub const FOLDER: &str = "popperpad-job-";

/// Something that holds a child.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Guard {
    /// It ends when PopperPad ends, however that happens.
    Parent,
    /// It gets processor time only where nothing else wants it.
    Idle,
    /// The system ends it when its processor time is used up.
    Time,
    Memory,
    /// Not a byte into any file.
    Writes,
    /// It cannot start another process. The system does not count those of the administrator.
    Forks,
    /// It cannot open any file.
    Files,
    /// Of all system calls, it can make only those a running search needs.
    Calls,
}

impl Guard {
    pub const ALL: [Self; 8] = [
        Self::Parent,
        Self::Idle,
        Self::Time,
        Self::Memory,
        Self::Writes,
        Self::Forks,
        Self::Files,
        Self::Calls,
    ];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Parent => "parent",
            Self::Idle => "idle",
            Self::Time => "time",
            Self::Memory => "memory",
            Self::Writes => "writes",
            Self::Forks => "forks",
            Self::Files => "files",
            Self::Calls => "calls",
        }
    }

    #[must_use]
    pub fn of(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|guard| guard.name() == name)
    }
}

/// What holds a job on this computer, for its owner. Whatever is missing is said too.
#[must_use]
pub fn words(guards: &[Guard]) -> Vec<String> {
    let has = |guard| guards.contains(&guard);
    let mut out = vec![
        "Each job runs in a program of its own, which is never given your keys, your name or your settings.",
    ];
    if has(Guard::Calls) {
        out.push("A job can only calculate: it cannot open a file, use the internet or start another program.");
    } else {
        out.push(match (has(Guard::Files), has(Guard::Writes)) {
            (true, _) => "A job cannot open any of your files.",
            (false, true) => "A job cannot write to a file. This system has no lock that keeps it from reading one.",
            (false, false) => "This system has no lock that keeps a job away from your files.",
        });
        out.push("This system has no lock that keeps a job off the internet.");
        if has(Guard::Forks) {
            out.push("A job cannot start another program beside itself.");
        }
    }
    out.push(if has(Guard::Memory) {
        "A job cannot use more memory than you allow."
    } else {
        "This system does not hold a job to a limit of memory."
    });
    if has(Guard::Time) {
        out.push("A job ends when its time is used up.");
    }
    out.push(if has(Guard::Idle) {
        "A job has the lowest priority there is, so your own programs go first."
    } else {
        "A job has a low priority, so your own programs go first."
    });
    if has(Guard::Parent) {
        out.push("When PopperPad ends, for whatever reason, its jobs end too.");
    }
    out.into_iter().map(str::to_owned).collect()
}

/// A limit that nothing in this process can raise again. True if it holds.
fn cap(resource: Resource, soft: u64, hard: u64) -> bool {
    let old = getrlimit(resource).maximum;
    let (soft, hard) = old.map_or((soft, hard), |most| (soft.min(most), hard.min(most)));
    let new = Rlimit {
        current: Some(soft),
        maximum: Some(hard),
    };
    setrlimit(resource, new).is_ok() && getrlimit(resource) == new
}

/// The folder it starts in goes as soon as it is inside. The parent does the same, unless it is killed first.
fn leave_no_folder() {
    let ours = |name: &OsStr| name.to_str().is_some_and(|name| name.starts_with(FOLDER));
    if let Some(folder) = std::env::current_dir()
        .ok()
        .filter(|path| path.file_name().is_some_and(ours))
    {
        _ = std::fs::remove_dir(folder);
    }
}

/// Descriptors that some program before us left open, by number. The three that the parent made stay.
fn close_inherited() {
    let folder = if cfg!(target_os = "linux") {
        "/proc/self/fd"
    } else {
        "/dev/fd"
    };
    // Without that list, try as many as a program may have unless somebody asked for more.
    let open: Vec<i32> = std::fs::read_dir(folder).map_or_else(
        |_| (3..1_024).collect(),
        |entries| {
            let names = entries.flatten().map(|entry| entry.file_name());
            names
                .filter_map(|name| name.to_str()?.parse().ok())
                .collect()
        },
    );
    for number in open.into_iter().filter(|number| *number > 2) {
        // The list itself was open while it was read, and is closed by now.
        _ = nix::unistd::close(number);
    }
}

/// Lets a killed child go to its end sooner. It still needs a moment of processor time for that, and with the lowest
/// priority it could wait a long time for it on a busy computer. False if this may work later.
pub fn hurry(pid: u32) -> bool {
    // Only the priority of its group can be given back without special rights, and only ten times a second.
    let given = std::fs::write(format!("/proc/{pid}/autogroup"), "0");
    given.map_or_else(|error| error.kind() != ErrorKind::WouldBlock, |()| true)
}

/// Ends this process when the other end of the pipe on 0 is gone, for systems that do not offer that themselves.
#[cfg_attr(target_os = "linux", expect(dead_code))]
pub fn watch_parent() -> bool {
    let watch = || {
        let input = rustix::stdio::stdin();
        // The end of a pipe is reported without being asked for.
        let mut end = [PollFd::new(&input, PollFlags::empty())];
        while matches!(poll(&mut end, None), Ok(0) | Err(Errno::INTR)) {}
        std::process::exit(0);
    };
    std::thread::Builder::new().spawn(watch).is_ok()
}

/// Puts on every lock this system has and returns those that hold. `without` leaves some off, so that a test can see
/// what the others do.
pub fn down(cpu_seconds: u64, memory: u64, without: &[Guard]) -> Result<Vec<Guard>, &'static str> {
    let wanted = |guard: &Guard| !without.contains(guard);
    let mut held = Vec::new();
    let mut hold = |guard: Guard, lock: &dyn Fn() -> bool| {
        if wanted(&guard) && lock() {
            held.push(guard);
        }
    };
    leave_no_folder();
    close_inherited();
    hold(Guard::Parent, &system::end_with_parent);
    system::apart();
    hold(Guard::Idle, &system::idle);
    // The child ends a job by itself when the time is used up. These two are for a search that never returns: the
    // first ends it with a signal that names the reason, the second cannot be caught.
    hold(Guard::Time, &|| {
        cap(Resource::Cpu, cpu_seconds + 1, cpu_seconds + 2)
    });
    system::no_image();
    hold(Guard::Writes, &|| cap(Resource::Fsize, 0, 0));
    hold(Guard::Files, &|| {
        let locked = system::no_files();
        // Exactly the three that are open. This stops accidents also where the lock does not exist.
        _ = cap(Resource::Nofile, 3, 3);
        locked
    });
    hold(Guard::Forks, &|| {
        cap(Resource::Nproc, 0, 0) && !getuid().is_root()
    });
    hold(Guard::Memory, &|| {
        system::MEMORY_LIMITS && cap(system::SPACE, memory, memory)
    });
    hold(Guard::Calls, &system::few_calls);
    let must = |guard: &Guard| wanted(guard) && !held.contains(guard);
    if must(&Guard::Time) || must(&Guard::Parent) || (system::MEMORY_LIMITS && must(&Guard::Memory))
    {
        return Err("this system refused a limit that every job needs");
    }
    Ok(held)
}

#[cfg(target_os = "linux")]
mod system {
    use super::ErrorKind;
    use landlock::{
        Access, AccessFs, AccessNet, Ruleset, RulesetAttr, RulesetError, RulesetStatus, Scope, ABI,
    };
    use rustix::process::{
        nice, set_parent_process_death_signal, setpriority_process, setsid, Resource, Signal,
    };
    use rustix::thread::{
        set_capabilities, set_name, set_no_new_privs, CapabilitySet, CapabilitySets,
    };
    use seccompiler::{
        apply_filter, BackendError, BpfProgram, SeccompAction, SeccompCmpArgLen, SeccompCmpOp,
        SeccompCondition, SeccompFilter, SeccompRule,
    };
    use std::collections::BTreeMap;
    use std::thread::sleep;
    use std::time::Duration;
    use thread_priority::{
        set_thread_priority_and_policy, thread_native_id, thread_schedule_policy,
        NormalThreadSchedulePolicy, ThreadPriority, ThreadSchedulePolicy,
    };

    pub const MEMORY_LIMITS: bool = true;
    pub const SPACE: Resource = Resource::As;

    /// The kernel sends the signal when the thread that started this process is gone. If it was gone before this
    /// call, the pipe that brings the job is closed, and the child ends when it reads it.
    pub fn end_with_parent() -> bool {
        set_parent_process_death_signal(Some(Signal::KILL)).is_ok()
    }

    pub fn apart() {
        // Not "exe", so that people who look at what runs on their computer can tell what this is.
        _ = set_name(c"popperpad-job");
        // No terminal, and no signals meant for the programs of one.
        _ = setsid();
        // If memory runs out, the job goes first and not the owner's work.
        _ = std::fs::write("/proc/self/oom_score_adj", "1000");
        // Only for somebody who runs PopperPad as the administrator. Others have none.
        let none = CapabilitySet::empty();
        let sets = CapabilitySets {
            effective: none,
            permitted: none,
            inheritable: none,
        };
        _ = set_capabilities(None, sets);
        _ = set_no_new_privs(true);
    }

    /// What it had in memory is not written down when it crashes. Many systems hand such images to a program that
    /// collects them, whatever the limit is. Only a limit of exactly 1 byte turns that off too.
    pub fn no_image() {
        _ = super::cap(Resource::Core, 1, 1);
    }

    pub fn idle() -> bool {
        let idle = ThreadSchedulePolicy::Normal(NormalThreadSchedulePolicy::Idle);
        // The lowest priority there is, for systems that refuse the idle class.
        _ = nice(19);
        // Systems with automatic groups give every session the same share of the processor, whatever the priority of
        // its processes. This is the priority of the group. The kernel takes only ten such changes a second, from
        // everybody together.
        for _ in 0..5 {
            match std::fs::write("/proc/self/autogroup", "19") {
                Err(error) if error.kind() == ErrorKind::WouldBlock => {
                    sleep(Duration::from_millis(100))
                }
                _ => break,
            }
        }
        _ = set_thread_priority_and_policy(thread_native_id(), ThreadPriority::Min, idle);
        // That call sets the priority as well, to 0.
        _ = setpriority_process(None, 19);
        thread_schedule_policy() == Ok(idle)
    }

    /// No rule allows anything, so nothing can be opened any more.
    pub fn no_files() -> bool {
        // The newest version this library knows. Older kernels do what they can.
        let all = ABI::V10;
        let lock = || -> Result<RulesetStatus, RulesetError> {
            let rules = Ruleset::default()
                .handle_access(AccessFs::from_all(all))?
                .handle_access(AccessNet::from_all(all))?
                .scope(Scope::from_all(all))?;
            Ok(rules.create()?.restrict_self()?.ruleset)
        };
        let refused = || {
            let opened = std::fs::File::open("/").map_err(|error| error.kind());
            matches!(opened, Err(ErrorKind::PermissionDenied))
        };
        lock().is_ok_and(|status| status != RulesetStatus::NotEnforced) && refused()
    }

    /// Any other call ends the process at once.
    pub fn few_calls() -> bool {
        filter(std::process::id()).is_ok_and(|filter| {
            // Both look for the fast clock of the kernel on their first call, with calls that are then forbidden.
            _ = crate::child::cpu_time();
            _ = std::time::Instant::now();
            apply_filter(&filter).is_ok()
        })
    }

    /// What a search, its messages and its end need. `me` is the number of the process.
    pub fn filter(me: u32) -> Result<BpfProgram, BackendError> {
        let test =
            |place, how, value| SeccompCondition::new(place, SeccompCmpArgLen::Dword, how, value);
        let is = |place, value| test(place, SeccompCmpOp::Eq, value);
        // Memory that holds data can never become memory that holds a program.
        let program = u64::from(libc::PROT_EXEC.unsigned_abs());
        let data = || test(2, SeccompCmpOp::MaskedEq(program), 0);
        let (me, abort) = (u64::from(me), u64::from(libc::SIGABRT.unsigned_abs()));
        let bound = [
            // The job and later changes of its share arrive on 0. Messages leave on 1. 2 leads nowhere.
            (libc::SYS_read, vec![is(0, 0)?]),
            (libc::SYS_write, vec![is(0, 1)?]),
            (libc::SYS_write, vec![is(0, 2)?]),
            (libc::SYS_mmap, vec![data()?]),
            (libc::SYS_mprotect, vec![data()?]),
            // How a program ends itself when it runs out of memory, so that the reason can be told. The two common C
            // libraries do it in two ways.
            (libc::SYS_tgkill, vec![is(0, me)?, is(2, abort)?]),
            (libc::SYS_tkill, vec![is(0, me)?, is(1, abort)?]),
        ];
        let free = [
            // Waiting for the parent, and going on with that after a pause.
            libc::SYS_ppoll,
            libc::SYS_restart_syscall,
            // Memory.
            libc::SYS_munmap,
            libc::SYS_mremap,
            libc::SYS_madvise,
            libc::SYS_brk,
            // Clocks where the kernel has no fast one, locks, and the keys of hash tables.
            libc::SYS_clock_gettime,
            libc::SYS_futex,
            libc::SYS_getrandom,
            // Ending, also after running out of memory or stack.
            libc::SYS_exit,
            libc::SYS_exit_group,
            libc::SYS_getpid,
            libc::SYS_gettid,
            libc::SYS_rt_sigaction,
            libc::SYS_rt_sigprocmask,
            libc::SYS_rt_sigreturn,
            libc::SYS_sigaltstack,
        ];
        // A call without rules may have any arguments.
        let mut rules: BTreeMap<i64, Vec<SeccompRule>> = free.map(|call| (call, Vec::new())).into();
        for (call, conditions) in bound {
            rules
                .entry(call)
                .or_default()
                .push(SeccompRule::new(conditions)?);
        }
        let arch = std::env::consts::ARCH.try_into()?;
        let (other, listed) = (SeccompAction::KillProcess, SeccompAction::Allow);
        SeccompFilter::new(rules, other, listed, arch)?.try_into()
    }
}

#[cfg(not(target_os = "linux"))]
mod system {
    use rustix::process::{nice, setpgid, Resource};

    /// macOS takes a limit of the address space and does not keep it reliably, so none is claimed.
    pub const MEMORY_LIMITS: bool = false;
    pub const SPACE: Resource = Resource::As;

    pub fn end_with_parent() -> bool {
        super::watch_parent()
    }

    /// A group of its own in the same session. If PopperPad ends while a job is paused, the system wakes such a group
    /// with a signal that ends it, which it does not do for a session of its own.
    pub fn apart() {
        _ = setpgid(None, None);
    }

    pub fn no_image() {
        _ = super::cap(Resource::Core, 0, 0);
    }

    /// The lowest priority there is. macOS has a class for background work, but no safe way to ask for it.
    pub fn idle() -> bool {
        _ = nice(19);
        false
    }

    pub fn no_files() -> bool {
        false
    }

    pub fn few_calls() -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_stand_for_themselves() {
        for guard in Guard::ALL {
            assert_eq!(Guard::of(guard.name()), Some(guard));
        }
        assert_eq!(Guard::of("wings"), None);
    }

    #[test]
    fn a_missing_lock_is_told_and_never_claimed() {
        let all = words(&Guard::ALL).join(" ");
        assert!(
            !all.contains("no lock") && !all.contains("does not"),
            "{all}"
        );
        let none = words(&[]).join(" ");
        for claim in ["only calculate", "cannot", "used up", "for whatever reason"] {
            assert!(!none.contains(claim), "{none}");
        }
        assert!(none.contains("no lock that keeps a job away from your files"));
        assert!(none.contains("no lock that keeps a job off the internet"));
        assert!(none.contains("does not hold a job to a limit of memory"));
    }

    /// Reads a filter as the kernel does. The three of its instructions that this one uses are enough.
    #[cfg(target_os = "linux")]
    fn verdict(filter: &seccompiler::BpfProgram, call: i64, args: [u64; 6]) -> u32 {
        let arch = if cfg!(target_arch = "x86_64") {
            0xc000_003e_u32
        } else {
            0xc000_00b7
        };
        let head = [
            (call as u32).to_le_bytes(),
            arch.to_le_bytes(),
            [0; 4],
            [0; 4],
        ]
        .concat();
        let data: Vec<u8> = head
            .into_iter()
            .chain(args.into_iter().flat_map(u64::to_le_bytes))
            .collect();
        let (mut at, mut value) = (0, 0_u32);
        loop {
            let step = &filter[at];
            at += 1;
            let jump = |yes| usize::from(if yes { step.jt } else { step.jf });
            match step.code {
                0x20 => {
                    value = u32::from_le_bytes(data[step.k as usize..][..4].try_into().unwrap())
                }
                0x54 => value &= step.k,
                0x15 => at += jump(value == step.k),
                0x05 => at += step.k as usize,
                0x06 => return step.k,
                code => panic!("instruction {code:#x}"),
            }
        }
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn only_the_calls_of_a_running_search_pass_and_only_with_their_arguments() {
        let filter = system::filter(77).unwrap();
        let passes = |call: i64, args: &[u64]| {
            let mut all = [0; 6];
            all[..args.len()].copy_from_slice(args);
            verdict(&filter, call, all) == libc::SECCOMP_RET_ALLOW
        };
        let (data, program) = (3, 4);
        for (call, args, expected) in [
            (libc::SYS_read, &[0][..], true),
            (libc::SYS_read, &[1], false),
            (libc::SYS_read, &[3], false),
            (libc::SYS_write, &[0], false),
            (libc::SYS_write, &[1], true),
            (libc::SYS_write, &[2], true),
            (libc::SYS_write, &[3], false),
            (libc::SYS_mmap, &[0, 4_096, data], true),
            (libc::SYS_mmap, &[0, 4_096, data | program], false),
            (libc::SYS_mprotect, &[0, 4_096, data], true),
            (libc::SYS_mprotect, &[0, 4_096, program], false),
            // Only itself, and only to give up.
            (libc::SYS_tgkill, &[77, 77, 6], true),
            (libc::SYS_tgkill, &[77, 77, 9], false),
            (libc::SYS_tgkill, &[78, 78, 6], false),
            (libc::SYS_tkill, &[77, 6], true),
            (libc::SYS_tkill, &[78, 6], false),
            (libc::SYS_munmap, &[1, 2, 3], true),
            (libc::SYS_exit_group, &[], true),
        ] {
            assert_eq!(passes(call, args), expected, "{call} {args:?}");
        }
        for call in [
            libc::SYS_openat,
            libc::SYS_openat2,
            libc::SYS_socket,
            libc::SYS_connect,
            libc::SYS_sendto,
            libc::SYS_clone,
            libc::SYS_clone3,
            libc::SYS_execve,
            libc::SYS_execveat,
            libc::SYS_kill,
            libc::SYS_ptrace,
            libc::SYS_process_vm_writev,
            libc::SYS_prctl,
            libc::SYS_setrlimit,
            libc::SYS_prlimit64,
            libc::SYS_io_uring_setup,
            libc::SYS_dup,
            libc::SYS_close,
            libc::SYS_ioctl,
            libc::SYS_memfd_create,
            libc::SYS_pkey_mprotect,
            libc::SYS_bpf,
            libc::SYS_perf_event_open,
            libc::SYS_userfaultfd,
            libc::SYS_unshare,
            libc::SYS_mount,
            // The same numbers as a program of 32 bits would use them.
            libc::SYS_read | 0x4000_0000,
        ] {
            assert!(!passes(call, &[0; 6]), "{call}");
        }
        // Counted, so that a new line in the list has to be meant: 17 pass with any arguments, and with zeros also read,
        // mmap and mprotect.
        let open = (0..1_024).filter(|call| passes(*call, &[0; 6]));
        assert_eq!(open.count(), 17 + 3);
    }
}
