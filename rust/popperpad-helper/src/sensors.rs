//! What this computer tells about itself without special rights: heat, power and memory.
//!
//! Only readings whose meaning is known count. Anything missing, odd or unreadable is `None`, never a guess, and
//! [`crate::policy`] does not run jobs on a guess.

use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// Heat and memory change over seconds, and a look costs up to some milliseconds.
const FRESH: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Sensors {
    /// The warmest part of the processor, rounded up.
    pub celsius: Option<u64>,
    /// For systems that do not tell degrees: whether the system itself says that it is too warm.
    pub warm: Option<bool>,
    pub on_battery: Option<bool>,
    /// Bytes that programs can still get without slowing others down.
    pub memory_free: Option<u64>,
}

/// The readings now, at most five seconds old.
#[must_use]
pub fn sensors() -> Sensors {
    static LAST: Mutex<Option<(Instant, Sensors)>> = Mutex::new(None);
    // Holding the lock while reading keeps two callers from reading twice. A plain value cannot be half written.
    let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
    match *last {
        Some((at, seen)) if at.elapsed() < FRESH => seen,
        _ => {
            let seen = system::read();
            *last = Some((Instant::now(), seen));
            seen
        }
    }
}

/// How many cores programs may use here.
#[must_use]
pub fn cores() -> u64 {
    std::thread::available_parallelism().map_or(1, |cores| cores.get() as u64)
}

/// Seconds since midnight where this computer is, at a time in Unix seconds.
#[must_use]
pub fn second_of_day(now: u64) -> u64 {
    use chrono::{Local, TimeZone, Timelike};
    let time = i64::try_from(now)
        .ok()
        .and_then(|now| Local.timestamp_opt(now, 0).single());
    time.map_or(now % 86_400, |time| {
        u64::from(time.num_seconds_from_midnight())
    })
}

/// Compiled everywhere, so that its tests run everywhere.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod linux {
    use super::Sensors;
    use std::fs;
    use std::path::{Path, PathBuf};

    /// The drivers for the sensors inside processors from Intel and AMD.
    const DRIVERS: [&str; 3] = ["coretemp", "k10temp", "zenpower"];
    /// Outside of these no processor runs, so the sensor is wrong. In thousandths of a degree.
    const SANE: std::ops::RangeInclusive<u64> = 5_000..=125_000;

    pub fn read(root: &Path) -> Sensors {
        let info = fs::read_to_string(root.join("proc/meminfo"));
        Sensors {
            celsius: heat(&root.join("sys/class/hwmon")),
            warm: None,
            on_battery: on_battery(&root.join("sys/class/power_supply")),
            memory_free: info.ok().and_then(|info| memory(&info)),
        }
    }

    fn text(path: &Path) -> Option<String> {
        Some(fs::read_to_string(path).ok()?.trim().to_owned())
    }

    /// `None` also if a single entry cannot be read.
    fn entries(folder: &Path) -> Option<Vec<PathBuf>> {
        fs::read_dir(folder)
            .ok()?
            .map(|entry| Some(entry.ok()?.path()))
            .collect()
    }

    /// The warmest of all processors. One without a reading that can be trusted makes the whole answer unknown.
    pub fn heat(folder: &Path) -> Option<u64> {
        let mut most = None;
        for chip in entries(folder)? {
            if text(&chip.join("name")).is_some_and(|name| DRIVERS.contains(&name.as_str())) {
                most = most.max(Some(chip_heat(&chip)?));
            }
        }
        most.map(|heat: u64| heat.div_ceil(1_000))
    }

    /// The best kind of reading that a processor has. Lower ranks are better.
    fn chip_heat(chip: &Path) -> Option<u64> {
        let mut seen = Vec::new();
        for path in entries(chip)? {
            let name = path.file_name()?.to_str()?;
            let Some(sensor) = name
                .strip_prefix("temp")
                .and_then(|name| name.strip_suffix("_label"))
            else {
                continue;
            };
            let Some(rank) = rank(&text(&path)?) else {
                continue;
            };
            let heat = text(&chip.join(format!("temp{sensor}_input")))?
                .parse()
                .ok()?;
            seen.push((rank, heat));
        }
        let best = seen.iter().map(|(rank, _)| *rank).min()?;
        let readings = seen
            .iter()
            .filter(|(rank, _)| *rank == best)
            .map(|(_, heat)| *heat);
        readings.max().filter(|heat| SANE.contains(heat))
    }

    fn rank(label: &str) -> Option<u8> {
        if label == "Tdie" || label.starts_with("Core ") || label.starts_with("Package id ") {
            Some(0)
        } else if label.starts_with("Tccd") {
            // One of the dies.
            Some(1)
        } else if label == "Tctl" {
            // What AMD's fan control goes by. On some models it is up to 27 degrees above the real one, never below.
            Some(2)
        } else {
            None
        }
    }

    pub fn on_battery(folder: &Path) -> Option<bool> {
        let (mut batteries, mut mains) = (Vec::new(), Vec::new());
        for supply in entries(folder)? {
            // The battery of a mouse says nothing about the computer.
            if text(&supply.join("scope")).is_some_and(|scope| scope == "Device") {
                continue;
            }
            match text(&supply.join("type"))?.as_str() {
                "Battery" => batteries.push(text(&supply.join("status"))?),
                "Mains" => mains.push(text(&supply.join("online"))?),
                _ => {}
            }
        }
        let all = |fine: &[&str]| {
            batteries
                .iter()
                .all(|status| fine.contains(&status.as_str()))
        };
        if batteries.is_empty() {
            Some(false)
        } else if batteries.iter().any(|status| status == "Discharging") {
            Some(true)
        } else if mains.iter().any(|online| online == "1") {
            // "Not charging" is a full battery whose owner wants it to last.
            all(&["Charging", "Full", "Not charging"]).then_some(false)
        } else if all(&["Charging"]) {
            // Some computers do not tell about the plug.
            Some(false)
        } else {
            (!mains.is_empty()).then_some(true)
        }
    }

    pub fn memory(info: &str) -> Option<u64> {
        let line = info
            .lines()
            .find_map(|line| line.strip_prefix("MemAvailable:"))?;
        line.trim()
            .strip_suffix(" kB")?
            .parse::<u64>()
            .ok()?
            .checked_mul(1_024)
    }
}

/// Compiled everywhere, so that its tests run everywhere.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod mac {
    pub fn on_battery(told: &str) -> Option<bool> {
        let first = told.lines().next()?;
        match (
            first.contains("'AC Power'"),
            first.contains("'Battery Power'"),
        ) {
            (true, false) => Some(false),
            (false, true) => Some(true),
            _ => None,
        }
    }

    /// Free pages and those that no program has used for a while.
    pub fn memory(told: &str) -> Option<u64> {
        let size: u64 = told
            .split_once("page size of ")?
            .1
            .split_once(" bytes")?
            .0
            .parse()
            .ok()?;
        let pages = |name: &str| -> Option<u64> {
            let line = told.lines().find_map(|line| line.strip_prefix(name))?;
            line.trim().strip_suffix('.')?.parse().ok()
        };
        let free = pages("Pages free:")?.checked_add(pages("Pages inactive:")?)?;
        matches!(size, 4_096 | 16_384).then(|| free.checked_mul(size))?
    }
}

#[cfg(target_os = "linux")]
mod system {
    pub fn read() -> super::Sensors {
        super::linux::read(std::path::Path::new("/"))
    }
}

#[cfg(target_os = "macos")]
mod system {
    use super::{mac, Sensors};
    use objc2_foundation::{NSProcessInfo, NSProcessInfoThermalState};
    use std::io::Read;
    use std::process::{Command, Stdio};
    use std::thread::sleep;
    use std::time::{Duration, Instant};

    /// Both answer in a few milliseconds. More means that something is wrong.
    const PATIENCE: Duration = Duration::from_secs(2);

    pub fn read() -> Sensors {
        let heat = NSProcessInfo::processInfo().thermalState();
        Sensors {
            celsius: None,
            warm: Some(heat != NSProcessInfoThermalState::Nominal),
            on_battery: ask("/usr/bin/pmset", &["-g", "batt"])
                .and_then(|told| mac::on_battery(&told)),
            memory_free: ask("/usr/bin/vm_stat", &[]).and_then(|told| mac::memory(&told)),
        }
    }

    /// Both say less than a pipe holds, so they never wait for us.
    fn ask(program: &str, args: &[&str]) -> Option<String> {
        let mut command = Command::new(program);
        command.args(args).env_clear().env("LC_ALL", "C");
        let quiet = command.stdin(Stdio::null()).stderr(Stdio::null());
        let mut child = quiet.stdout(Stdio::piped()).spawn().ok()?;
        let since = Instant::now();
        while child.try_wait().ok()?.is_none() {
            if since.elapsed() > PATIENCE {
                _ = child.kill();
                _ = child.wait();
                return None;
            }
            sleep(Duration::from_millis(5));
        }
        let mut told = String::new();
        child.stdout?.read_to_string(&mut told).ok()?;
        Some(told)
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
mod system {
    /// Not looked into yet, so nothing is known.
    pub fn read() -> super::Sensors {
        super::Sensors::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::Path;
    use tempfile::TempDir;

    /// Files with their text, under a new folder.
    fn tree(files: &[(&str, &str)]) -> TempDir {
        let root = tempfile::tempdir().unwrap();
        for (name, text) in files {
            let path = root.path().join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, format!("{text}\n")).unwrap();
        }
        root
    }

    #[test]
    fn only_known_sensors_of_the_processor_tell_its_heat() {
        let heat = |files: &[(&str, &str)]| linux::heat(tree(files).path());
        let intel = [
            ("0/name", "coretemp"),
            ("0/temp1_label", "Package id 0"),
            ("0/temp1_input", "47000"),
            ("0/temp2_label", "Core 0"),
            ("0/temp2_input", "52001"),
        ];
        assert_eq!(heat(&intel), Some(53), "the warmest, rounded up");
        let disk = [
            ("1/name", "nvme"),
            ("1/temp1_label", "Composite"),
            ("1/temp1_input", "80000"),
        ];
        assert_eq!(heat(&[&intel[..], &disk].concat()), Some(53));
        assert_eq!(heat(&disk), None);
        assert_eq!(heat(&[]), None);
        assert_eq!(linux::heat(Path::new("/nowhere")), None);
        let ryzen = [
            ("0/name", "k10temp"),
            ("0/temp1_label", "Tctl"),
            ("0/temp1_input", "71000"),
            ("0/temp3_label", "Tccd1"),
            ("0/temp3_input", "44000"),
        ];
        assert_eq!(
            heat(&ryzen),
            Some(44),
            "the die itself and not what the fan goes by"
        );
        assert_eq!(heat(&ryzen[..3]), Some(71));
        let die = [("0/temp2_label", "Tdie"), ("0/temp2_input", "46000")];
        assert_eq!(heat(&[&ryzen[..], &die].concat()), Some(46));
        // Two processors, and one that says nothing of use.
        let second = [
            ("1/name", "coretemp"),
            ("1/temp1_label", "Core 0"),
            ("1/temp1_input", "60000"),
        ];
        assert_eq!(heat(&[&intel[..], &second].concat()), Some(60));
        assert_eq!(heat(&[&intel[..], &second[..1]].concat()), None);
        for odd in ["", "hot", "-1", "4999", "125001", "99999999999999999999999"] {
            let mut files = intel;
            (files[2].1, files[4].1) = (odd, odd);
            assert_eq!(heat(&files), None, "{odd}");
        }
        assert_eq!(heat(&intel[..4]), None, "a sensor without its reading");
    }

    #[test]
    fn a_battery_that_is_not_understood_is_not_a_plug() {
        let power = |files: &[(&str, &str)]| linux::on_battery(tree(files).path());
        let battery = |status| [("B/type", "Battery"), ("B/status", status)];
        let plug = |online| [("A/type", "Mains"), ("A/online", online)];
        let both = |status, online| power(&[battery(status), plug(online)].concat());
        assert_eq!(power(&[]), Some(false), "a desktop");
        assert_eq!(power(&plug("1")), Some(false));
        assert_eq!(linux::on_battery(Path::new("/nowhere")), None);
        for (status, plugged, without) in [
            // Through a plug that the system does not list.
            ("Charging", Some(false), Some(false)),
            ("Full", Some(false), Some(true)),
            ("Not charging", Some(false), Some(true)),
            // A weak charger that cannot keep up.
            ("Discharging", Some(true), Some(true)),
            ("Unknown", None, Some(true)),
        ] {
            assert_eq!(both(status, "1"), plugged, "{status}");
            assert_eq!(both(status, "0"), without, "{status}");
        }
        let alone = |status| power(&battery(status));
        assert_eq!(alone("Charging"), Some(false));
        assert_eq!(alone("Discharging"), Some(true));
        assert_eq!(alone("Full"), None);
        assert_eq!(power(&battery("Full")[..1]), None);
        assert_eq!(power(&[("X/online", "1")]), None);
        let mouse = [
            ("M/type", "Battery"),
            ("M/scope", "Device"),
            ("M/status", "Discharging"),
        ];
        assert_eq!(power(&mouse), Some(false));
        assert_eq!(
            power(&[&mouse[..], &battery("Full"), &plug("1")].concat()),
            Some(false)
        );
    }

    #[test]
    fn free_memory_is_what_programs_can_still_get() {
        let info = "MemTotal:       16473212 kB\nMemFree:         1000000 kB\nMemAvailable:   14794752 kB\n";
        assert_eq!(linux::memory(info), Some(14_794_752 << 10));
        for odd in [
            "",
            "MemAvailable: 5",
            "MemAvailable: x kB",
            "MemAvailable: 99999999999999999 kB",
        ] {
            assert_eq!(linux::memory(odd), None, "{odd}");
        }
        let seen = linux::read(tree(&[("proc/meminfo", info)]).path());
        let expected = Sensors {
            memory_free: Some(14_794_752 << 10),
            ..Sensors::default()
        };
        assert_eq!(seen, expected, "what is not there stays unknown");
    }

    #[test]
    fn what_a_mac_says_is_understood_or_left_alone() {
        let told = "Now drawing from 'AC Power'\n -InternalBattery-0 (id=1)\t80%; charged; 0:00 remaining present: true\n";
        assert_eq!(mac::on_battery(told), Some(false));
        assert_eq!(
            mac::on_battery("Now drawing from 'Battery Power'\n"),
            Some(true)
        );
        assert_eq!(mac::on_battery("Now drawing from 'UPS Power'\n"), None);
        assert_eq!(mac::on_battery(""), None);
        let told = "Mach Virtual Memory Statistics: (page size of 16384 bytes)\nPages free:                 100000.\n\
                    Pages active:               200000.\nPages inactive:              50000.\n";
        assert_eq!(mac::memory(told), Some(150_000 * 16_384));
        assert_eq!(mac::memory(&told.replace("16384", "1000")), None);
        assert_eq!(mac::memory(&told.replace("Pages free", "Pages gone")), None);
        assert_eq!(mac::memory(&told.replace("50000.", "many.")), None);
    }

    #[test]
    fn this_computer_can_be_read_twice() {
        let seen = sensors();
        assert_eq!(sensors(), seen, "a fresh reading is kept");
        if cfg!(target_os = "linux") {
            assert!(seen.memory_free.is_some_and(|free| free > 1 << 20));
        }
        assert!(cores() >= 1);
    }

    #[test]
    fn the_time_of_day_is_within_a_day_at_any_time() {
        for now in [0, 1, 86_399, 1_800_000_000, u64::MAX, i64::MAX as u64] {
            assert!(second_of_day(now) < 86_400, "{now}");
        }
        let (a, b) = (second_of_day(1_800_000_000), second_of_day(1_800_000_060));
        assert_eq!((b + 86_400 - a) % 86_400, 60);
    }
}
