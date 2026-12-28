//! When this computer may help. A pure function of the owner's rules, the sensors and the moment.
//!
//! What cannot be read is never assumed to be fine: then the computer does not run jobs, and says why.

use crate::sensors::{cores, Sensors};
use popperpad_commons::value::{bad, row, uint, Fields, MAX_INT};
use popperpad_commons::{object, Json, Result};

/// `paused_until` for "until I say". The page shows any time more than five years away in those words.
pub const UNTIL_I_SAY: u64 = MAX_INT;

/// Below this an idle computer in a warm room is already too hot.
const COOLEST: u64 = 40;
/// Processors slow themselves down somewhere between 95 and 105 degrees. Stay below all of them.
const HOTTEST: u64 = 90;
/// Under a tenth of the time, a job takes longer than anybody waits for it.
const LEAST_SHARE: u64 = 10;
/// After a rest for heat, start again only this far below the limit. A smaller step makes the fan go up and down.
const COOL_DOWN: u64 = 5;
/// The owner's programs need this much. Below it, systems start to write memory to the disk.
const FREE_MEMORY: u64 = 2 << 30;
/// Room for a job on top, so that a job that starts again does not end its own turn.
const ROOM: u64 = FREE_MEMORY + (512 << 20);

/// The most that runs when nobody can watch the temperature. A quarter of one core adds about 4 of the 15 watts that
/// we count for a busy one, which no computer notices.
const GENTLE: (u64, u64) = (1, 25);

const HOUR: u64 = 3_600;
const DAY: u64 = 24 * HOUR;

/// What the owner allows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rules {
    pub on: bool,
    /// Unix seconds. `UNTIL_I_SAY` has no end.
    pub paused_until: Option<u64>,
    /// One job uses at most one core, so this is also how many jobs may run at once.
    pub cores: u64,
    /// The warmest the processor may get.
    pub celsius: u64,
    /// Hours of the day in local time, from the first up to but without the second. May go past midnight.
    pub quiet: Option<(u64, u64)>,
    /// Also help on battery.
    pub battery: bool,
    /// Percent of the time that each of those cores may work.
    pub share: u64,
    /// Also help while the page is closed.
    pub keep_going: bool,
    /// Also help, but gently, when this computer does not tell its temperature or whether it runs on battery.
    pub unwatched: bool,
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            // Nothing runs until the owner says so.
            on: false,
            paused_until: None,
            // Leaves the rest for the owner on any computer with two cores or more.
            cores: 1,
            // Warmer than an idle laptop, and cool enough to keep on a lap. The owner can change it.
            celsius: 53,
            // Fans are loud at night.
            quiet: Some((22, 8)),
            battery: false,
            // A core that rests half of the time stays a good deal cooler.
            share: 50,
            keep_going: false,
            unwatched: false,
        }
    }
}

const NAMES: [&str; 10] = [
    "battery",
    "celsius",
    "cores",
    "keep_going",
    "max_cores",
    "on",
    "paused_until",
    "quiet",
    "share",
    "unwatched",
];

impl Rules {
    /// Every field, and the number of cores there are for the page to offer.
    #[must_use]
    pub fn json(&self) -> Json {
        object! {
            "battery" => self.battery, "celsius" => self.celsius, "cores" => self.cores, "keep_going" => self.keep_going,
            "max_cores" => cores(), "on" => self.on, "paused_until" => self.paused_until,
            "quiet" => self.quiet.map(|(from, to)| vec![from, to]), "share" => self.share, "unwatched" => self.unwatched,
        }
    }

    /// The rules in what [`Rules::json`] writes. `max_cores` is only for the page and may be left out.
    pub fn read(value: &Json) -> Result<Self> {
        Self::read_with(value, cores())
    }

    fn read_with(value: &Json, most: u64) -> Result<Self> {
        let mut names = NAMES.to_vec();
        if value.get("max_cores").is_none() {
            names.retain(|name| *name != "max_cores");
        }
        let fields = Fields::of(value, &names, "set of limits")?;
        let within =
            |name: &str, least: u64, most: u64, say: String| match uint(fields.at(name), most) {
                Ok(number) if number >= least => Ok(number),
                _ => bad(say),
            };
        let quiet = match fields.at("quiet") {
            Json::Null => None,
            hours => Some(read_quiet(hours)?),
        };
        let paused_until = match fields.at("paused_until") {
            Json::Null => None,
            time => Some(uint(time, MAX_INT)?),
        };
        Ok(Self {
            on: fields.flag("on")?,
            paused_until,
            cores: within("cores", 1, most, format!("choose from 1 to {most} cores"))?,
            celsius: within(
                "celsius",
                COOLEST,
                HOTTEST,
                format!("choose a limit from {COOLEST} to {HOTTEST} °C"),
            )?,
            quiet,
            battery: fields.flag("battery")?,
            share: within(
                "share",
                LEAST_SHARE,
                100,
                format!("choose from {LEAST_SHARE} to 100 percent of the time"),
            )?,
            keep_going: fields.flag("keep_going")?,
            unwatched: fields.flag("unwatched")?,
        })
    }

    /// How many jobs may run at once, and what percent of the time each of them may work.
    #[must_use]
    pub fn allowed(&self, sensors: &Sensors) -> (u64, u64) {
        if self.unwatched && unwatched(self, sensors).is_some() {
            (self.cores.min(GENTLE.0), self.share.min(GENTLE.1))
        } else {
            (self.cores, self.share)
        }
    }
}

fn read_quiet(value: &Json) -> Result<(u64, u64)> {
    let [from, to] = row::<2>(value)?;
    match (uint(from, 23)?, uint(to, 23)?) {
        (from, to) if from == to => bad("quiet hours need two different hours"),
        hours => Ok(hours),
    }
}

/// The moment, apart from what the sensors say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Situation {
    /// Unix seconds.
    pub now: u64,
    /// Seconds since midnight in local time, as [`crate::sensors::second_of_day`] tells it.
    pub second_of_day: u64,
    /// The caller waits some minutes before it calls a page closed, because hidden pages are slow to answer.
    pub page_open: bool,
    /// A job runs, or could start now.
    pub has_job: bool,
    pub online: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Stand {
    /// The owner has not turned it on.
    #[default]
    Off,
    Working,
    /// Ready, and nothing to do.
    Waiting,
    /// By the owner.
    Paused,
    /// By itself. It goes on alone.
    Resting,
    /// This computer cannot tell whether running a job is safe.
    Unable,
    /// Nobody can be reached, and nothing is left to do.
    Offline,
}

/// What rests a helper.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hold {
    Page,
    Quiet,
    Battery,
    Heat,
    /// A paused job keeps its memory. Stop the jobs instead, so that the other programs really get it.
    Memory,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct State {
    pub stand: Stand,
    /// A sentence for the owner, or nothing if the state says it all.
    pub why: Option<String>,
    /// When it changes by itself, if that is known.
    pub until: Option<u64>,
    /// Whether a job may use the processor now.
    pub may_run: bool,
    pub hold: Option<Hold>,
    /// It was too warm and has not cooled down enough since.
    cooling: bool,
    /// Memory was short and there is not enough room since.
    short: bool,
}

impl State {
    /// The word the page knows this state by.
    #[must_use]
    pub const fn name(&self) -> &'static str {
        match self.stand {
            Stand::Off => "off",
            Stand::Working => "working",
            Stand::Waiting => "waiting",
            Stand::Paused => "paused",
            Stand::Resting => "resting",
            Stand::Unable => "unable",
            Stand::Offline => "offline",
        }
    }
}

/// Something that has to be known before a job may run, and is not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unable {
    Heat,
    Power,
    Memory,
}

impl Unable {
    /// Whether the owner can decide to go on without it, with [`Rules::unwatched`].
    #[must_use]
    pub const fn unwatched_helps(self) -> bool {
        !matches!(self, Self::Memory)
    }

    #[must_use]
    pub const fn say(self) -> &'static str {
        match self {
            Self::Heat => "We can't read this computer's temperature, so we won't run jobs on it unless you say so.",
            Self::Power => "We can't tell whether this computer runs on battery, so we won't run jobs on it unless you say so.",
            Self::Memory => "We can't tell how much memory your other programs need, so we won't run jobs on this computer.",
        }
    }
}

/// Why this computer cannot run jobs at all, if so. If the owner's word would not be enough, that reason comes first.
#[must_use]
pub fn unable(rules: &Rules, sensors: &Sensors) -> Option<Unable> {
    if sensors.memory_free.is_none() {
        return Some(Unable::Memory);
    }
    unwatched(rules, sensors).filter(|_| !rules.unwatched)
}

/// What nobody watches here although the rules depend on it.
fn unwatched(rules: &Rules, sensors: &Sensors) -> Option<Unable> {
    if sensors.celsius.is_none() && sensors.warm.is_none() {
        Some(Unable::Heat)
    } else if sensors.on_battery.is_none() && !rules.battery {
        Some(Unable::Power)
    } else {
        None
    }
}

/// How a job runs then.
fn gently(rules: &Rules, sensors: &Sensors) -> Option<String> {
    let what = match unwatched(rules, sensors)? {
        Unable::Heat => "We don't know this computer's temperature",
        _ => "We don't know whether this computer runs on battery",
    };
    let (_, share) = rules.allowed(sensors);
    Some(format!(
        "{what}, so it helps gently: with one core and at most {share}% of the time."
    ))
}

/// `before` is the last decision, or the default. It keeps the helper from starting and stopping at every small
/// change around a limit.
#[must_use]
pub fn decide(rules: &Rules, sensors: &Sensors, at: &Situation, before: &State) -> State {
    let hot = |celsius: u64| {
        celsius
            > rules
                .celsius
                .saturating_sub(if before.cooling { COOL_DOWN } else { 0 })
    };
    let scarce = |free: u64| free < if before.short { ROOM } else { FREE_MEMORY };
    let base = State {
        cooling: sensors
            .celsius
            .map(hot)
            .or(sensors.warm)
            .unwrap_or(before.cooling),
        short: sensors.memory_free.map_or(before.short, scarce),
        ..State::default()
    };
    let idle = |stand, why: Option<String>, until| State {
        stand,
        why,
        until,
        ..base.clone()
    };
    if let Some(missing) = unable(rules, sensors) {
        return idle(Stand::Unable, Some(missing.say().into()), None);
    }
    if !rules.on {
        return idle(Stand::Off, None, None);
    }
    if let Some(until) = rules.paused_until.filter(|until| at.now < *until) {
        return idle(
            Stand::Paused,
            None,
            Some(until).filter(|until| *until < UNTIL_I_SAY),
        );
    }
    if let Some((hold, why, until)) = rest(rules, sensors, at, &base) {
        let state = idle(Stand::Resting, Some(why), until);
        return State {
            hold: Some(hold),
            ..state
        };
    }
    let stand = match (at.has_job, at.online) {
        (true, _) => Stand::Working,
        (false, true) => Stand::Waiting,
        (false, false) => Stand::Offline,
    };
    let alone = "You're offline. Finished work is saved and will go out later.";
    let alone = (at.has_job && !at.online).then(|| alone.to_owned());
    let why: Vec<String> = alone.into_iter().chain(gently(rules, sensors)).collect();
    State {
        may_run: true,
        ..idle(
            stand,
            Some(why.join(" ")).filter(|why| !why.is_empty()),
            None,
        )
    }
}

/// What rests the helper now, the reason that lasts longest first.
fn rest(
    rules: &Rules,
    sensors: &Sensors,
    at: &Situation,
    state: &State,
) -> Option<(Hold, String, Option<u64>)> {
    let plain = |hold, why: &str| Some((hold, why.to_owned(), None));
    if !at.page_open && !rules.keep_going {
        return plain(
            Hold::Page,
            "The page is closed. Helping goes on when you open it again.",
        );
    }
    if let Some(left) = rules
        .quiet
        .and_then(|hours| quiet_left(hours, at.second_of_day))
    {
        return Some((
            Hold::Quiet,
            "These are your quiet hours.".into(),
            Some(at.now.saturating_add(left)),
        ));
    }
    if sensors.on_battery == Some(true) && !rules.battery {
        return plain(Hold::Battery, "You're on battery.");
    }
    if state.cooling {
        let why = match sensors.celsius {
            Some(now) if now > rules.celsius => {
                format!(
                    "Your computer is warm: {now} °C. Your limit is {} °C.",
                    rules.celsius
                )
            }
            Some(now) => {
                let start = rules.celsius.saturating_sub(COOL_DOWN);
                format!("Your computer is cooling down: {now} °C. Helping goes on at {start} °C.")
            }
            None if sensors.warm.is_some() => "Your computer is warm.".into(),
            None => "Your computer was too warm, and now we can't read its temperature.".into(),
        };
        return Some((Hold::Heat, why, None));
    }
    if state.short {
        return plain(Hold::Memory, "Your other programs need the memory.");
    }
    None
}

/// Seconds until quiet hours end, if it is quiet now.
fn quiet_left((from, to): (u64, u64), second: u64) -> Option<u64> {
    let (second, day) = (second % DAY, |hour: u64| hour * HOUR);
    let since = (second + DAY - day(from)) % DAY;
    let long = (day(to) + DAY - day(from)) % DAY;
    (since < long).then(|| long - since)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOON: u64 = 12 * HOUR;
    const FINE: Sensors = Sensors {
        celsius: Some(45),
        warm: None,
        on_battery: Some(false),
        memory_free: Some(8 << 30),
    };
    const AT: Situation = Situation {
        now: 1_000_000,
        second_of_day: NOON,
        page_open: true,
        has_job: true,
        online: true,
    };

    fn on() -> Rules {
        Rules {
            on: true,
            ..Rules::default()
        }
    }

    fn first(rules: &Rules, sensors: &Sensors, at: &Situation) -> State {
        decide(rules, sensors, at, &State::default())
    }

    #[test]
    fn nothing_runs_until_the_owner_says_so() {
        let state = first(&Rules::default(), &FINE, &AT);
        assert_eq!((state.name(), state.may_run), ("off", false));
        assert_eq!((state.why, state.until, state.hold), (None, None, None));
    }

    fn check(
        rules: Rules,
        sensors: Sensors,
        at: Situation,
        name: &str,
        until: Option<u64>,
        why: &str,
    ) {
        let state = first(&rules, &sensors, &at);
        let shown = format!("{rules:?} {sensors:?} {at:?} gives {state:?}");
        assert_eq!((state.name(), state.until), (name, until), "{shown}");
        let runs = ["working", "waiting", "offline"].contains(&name);
        assert_eq!(state.may_run, runs, "{shown}");
        assert_eq!(state.hold.is_some(), name == "resting", "{shown}");
        let said = state.why.as_deref().unwrap_or_default();
        assert!(
            said.contains(why) && why.is_empty() == said.is_empty(),
            "{shown}"
        );
    }

    #[test]
    fn each_moment_has_its_state() {
        let now = AT.now;
        let idle = Situation {
            has_job: false,
            ..AT
        };
        let away = Situation {
            online: false,
            ..AT
        };
        check(on(), FINE, AT, "working", None, "");
        check(on(), FINE, idle, "waiting", None, "");
        check(on(), FINE, away, "working", None, "You're offline.");
        check(
            on(),
            FINE,
            Situation {
                online: false,
                ..idle
            },
            "offline",
            None,
            "",
        );

        let paused = |until| Rules {
            paused_until: Some(until),
            ..on()
        };
        check(paused(now + 1), FINE, AT, "paused", Some(now + 1), "");
        check(paused(now), FINE, AT, "working", None, "");
        check(paused(UNTIL_I_SAY), FINE, AT, "paused", None, "");

        let closed = Situation {
            page_open: false,
            ..AT
        };
        check(on(), FINE, closed, "resting", None, "The page is closed.");
        check(
            Rules {
                keep_going: true,
                ..on()
            },
            FINE,
            closed,
            "working",
            None,
            "",
        );

        let heat = |celsius| Sensors {
            celsius: Some(celsius),
            ..FINE
        };
        check(on(), heat(53), AT, "working", None, "");
        check(
            on(),
            heat(54),
            AT,
            "resting",
            None,
            "Your computer is warm: 54 °C. Your limit is 53 °C.",
        );

        let battery = Sensors {
            on_battery: Some(true),
            ..FINE
        };
        check(on(), battery, AT, "resting", None, "You're on battery.");
        check(
            Rules {
                battery: true,
                ..on()
            },
            battery,
            AT,
            "working",
            None,
            "",
        );

        let free = |free| Sensors {
            memory_free: Some(free),
            ..FINE
        };
        check(on(), free(FREE_MEMORY), AT, "working", None, "");
        check(
            on(),
            free(FREE_MEMORY - 1),
            AT,
            "resting",
            None,
            "Your other programs need the memory.",
        );
    }

    #[test]
    fn quiet_hours_say_when_they_end() {
        let at = |second_of_day| Situation {
            second_of_day,
            ..AT
        };
        let quiet = |second, left| {
            check(
                on(),
                FINE,
                at(second),
                "resting",
                Some(AT.now + left),
                "quiet hours",
            )
        };
        check(on(), FINE, at(22 * HOUR - 1), "working", None, "");
        quiet(22 * HOUR, 10 * HOUR);
        quiet(0, 8 * HOUR);
        quiet(8 * HOUR - 1, 1);
        check(on(), FINE, at(8 * HOUR), "working", None, "");
    }

    #[test]
    fn what_is_unknown_is_not_assumed_to_be_fine() {
        check(
            on(),
            Sensors {
                celsius: None,
                ..FINE
            },
            AT,
            "unable",
            None,
            "temperature",
        );
        check(
            on(),
            Sensors {
                on_battery: None,
                ..FINE
            },
            AT,
            "unable",
            None,
            "battery",
        );
        check(
            on(),
            Sensors {
                memory_free: None,
                ..FINE
            },
            AT,
            "unable",
            None,
            "memory",
        );
        // Told before the owner turns it on, not after.
        check(
            Rules::default(),
            Sensors::default(),
            AT,
            "unable",
            None,
            "memory",
        );
        let anywhere = Rules {
            battery: true,
            ..on()
        };
        check(
            anywhere,
            Sensors {
                on_battery: None,
                ..FINE
            },
            AT,
            "working",
            None,
            "",
        );
    }

    /// Every mix of what matters, against the promise in plain logic.
    #[test]
    fn a_job_may_run_only_if_every_rule_agrees() {
        let bits = |n: u32, bit: u32| n >> bit & 1 == 1;
        let some = |n: u32, bit: u32| bits(n, bit + 1).then(|| bits(n, bit));
        let mut ran = 0;
        for n in 0..1_u32 << 16 {
            let rules = Rules {
                on: bits(n, 0),
                paused_until: bits(n, 1).then_some(AT.now + 1),
                battery: bits(n, 2),
                keep_going: bits(n, 3),
                unwatched: bits(n, 4),
                quiet: some(n, 5).map(|now| if now { (11, 13) } else { (13, 11) }),
                ..Rules::default()
            };
            let sensors = Sensors {
                celsius: some(n, 7).map(|hot| if hot { 54 } else { 53 }),
                warm: None,
                on_battery: some(n, 9),
                memory_free: some(n, 11)
                    .map(|enough| if enough { FREE_MEMORY } else { FREE_MEMORY - 1 }),
            };
            let at = Situation {
                page_open: bits(n, 13),
                has_job: bits(n, 14),
                online: bits(n, 15),
                ..AT
            };
            let state = first(&rules, &sensors, &at);
            let promise = rules.on
                && rules.paused_until.is_none()
                && (at.page_open || rules.keep_going)
                && rules.quiet != Some((11, 13))
                && (sensors.celsius == Some(53) || (sensors.celsius.is_none() && rules.unwatched))
                && (sensors.on_battery == Some(false)
                    || rules.battery
                    || (sensors.on_battery.is_none() && rules.unwatched))
                && sensors.memory_free == Some(FREE_MEMORY);
            assert_eq!(
                state.may_run, promise,
                "{rules:?} {sensors:?} {at:?} {state:?}"
            );
            let runs = ["working", "waiting", "offline"].contains(&state.name());
            assert_eq!(state.may_run, runs, "{state:?}");
            ran += u32::from(promise);
        }
        assert!(ran > 0);
    }

    #[test]
    fn after_heat_it_rests_until_it_has_really_cooled_down() {
        let (rules, mut state) = (on(), State::default());
        let names = [53, 54, 53, 50, 49, 48, 53, 54].map(|celsius| {
            state = decide(
                &rules,
                &Sensors {
                    celsius: Some(celsius),
                    ..FINE
                },
                &AT,
                &state,
            );
            state.name()
        });
        let (working, resting) = ("working", "resting");
        assert_eq!(
            names,
            [working, resting, resting, resting, resting, working, working, resting]
        );
        // A reading that is missing does not make it cool, not even if the owner goes without.
        let blind = Sensors {
            celsius: None,
            ..FINE
        };
        state = decide(
            &Rules {
                unwatched: true,
                ..on()
            },
            &blind,
            &AT,
            &state,
        );
        assert_eq!((state.name(), state.hold), ("resting", Some(Hold::Heat)));
        // And another reason to rest in between does not either.
        state = decide(
            &rules,
            &Sensors {
                celsius: Some(50),
                on_battery: Some(true),
                ..FINE
            },
            &AT,
            &state,
        );
        assert_eq!(state.hold, Some(Hold::Battery));
        state = decide(
            &rules,
            &Sensors {
                celsius: Some(50),
                ..FINE
            },
            &AT,
            &state,
        );
        assert_eq!(state.hold, Some(Hold::Heat));
        let why = "Your computer is cooling down: 50 °C. Helping goes on at 48 °C.";
        assert_eq!(state.why.as_deref(), Some(why));
        // A higher limit counts at once.
        state = decide(
            &Rules {
                celsius: 55,
                ..on()
            },
            &Sensors {
                celsius: Some(50),
                ..FINE
            },
            &AT,
            &state,
        );
        assert!(state.may_run);
    }

    #[test]
    fn memory_has_to_leave_room_for_a_job_before_it_starts_again() {
        let mut state = State::default();
        let free = [
            FREE_MEMORY,
            FREE_MEMORY - 1,
            FREE_MEMORY,
            ROOM - 1,
            ROOM,
            FREE_MEMORY,
        ];
        let ran = free.map(|free| {
            state = decide(
                &on(),
                &Sensors {
                    memory_free: Some(free),
                    ..FINE
                },
                &AT,
                &state,
            );
            state.may_run
        });
        assert_eq!(ran, [true, false, false, false, true, true]);
    }

    #[test]
    fn a_system_that_only_says_warm_is_believed() {
        let mac = |warm| Sensors {
            celsius: None,
            warm: Some(warm),
            ..FINE
        };
        assert_eq!(first(&on(), &mac(false), &AT).name(), "working");
        let state = first(&on(), &mac(true), &AT);
        assert_eq!(
            (state.name(), state.why.as_deref()),
            ("resting", Some("Your computer is warm."))
        );
        assert_eq!(unable(&on(), &mac(true)), None);
        assert_eq!(on().allowed(&mac(false)), (1, 50));
    }

    #[test]
    fn an_owner_can_accept_that_nobody_watches_the_temperature() {
        let strong = Rules {
            cores: 8,
            share: 100,
            ..on()
        };
        let brave = Rules {
            unwatched: true,
            ..strong.clone()
        };
        let weak = Rules {
            share: 10,
            ..brave.clone()
        };
        let (heat, power, memory) = (
            Sensors {
                celsius: None,
                ..FINE
            },
            Sensors {
                on_battery: None,
                ..FINE
            },
            Sensors {
                memory_free: None,
                ..FINE
            },
        );
        let all = Sensors::default();
        // Sensors: what is missing, and what the brave owner gets.
        let table = [
            (FINE, None, None, (8, 100)),
            (heat, Some(Unable::Heat), None, (1, 25)),
            (power, Some(Unable::Power), None, (1, 25)),
            (memory, Some(Unable::Memory), Some(Unable::Memory), (8, 100)),
            (all, Some(Unable::Memory), Some(Unable::Memory), (1, 25)),
            (
                Sensors {
                    on_battery: None,
                    ..heat
                },
                Some(Unable::Heat),
                None,
                (1, 25),
            ),
        ];
        for (sensors, before, after, allowed) in table {
            assert_eq!(unable(&strong, &sensors), before, "{sensors:?}");
            assert_eq!(unable(&brave, &sensors), after, "{sensors:?}");
            assert_eq!(brave.allowed(&sensors), allowed, "{sensors:?}");
            assert_eq!(
                strong.allowed(&sensors),
                (8, 100),
                "it could not run at all"
            );
            // The page offers the switch exactly where it changes something.
            let offered = before.is_some_and(Unable::unwatched_helps);
            assert_eq!(offered, before.is_some() && after.is_none(), "{sensors:?}");
        }
        assert_eq!(weak.allowed(&heat), (1, 10), "gentler than gently stays");
        // Battery is not looked at when the owner does not mind.
        let anywhere = Rules {
            battery: true,
            ..brave.clone()
        };
        assert_eq!(anywhere.allowed(&power), (8, 100));

        let why = |rules: &Rules, sensors: &Sensors, at: &Situation| {
            let state = first(rules, sensors, at);
            (state.name(), state.may_run, state.why.unwrap_or_default())
        };
        let gently = "so it helps gently: with one core and at most 25% of the time.";
        let said = format!("We don't know this computer's temperature, {gently}");
        assert_eq!(why(&brave, &heat, &AT), ("working", true, said.clone()));
        let idle = Situation {
            has_job: false,
            ..AT
        };
        assert_eq!(why(&brave, &heat, &idle), ("waiting", true, said.clone()));
        let away = Situation {
            online: false,
            ..AT
        };
        let both = format!("You're offline. Finished work is saved and will go out later. {said}");
        assert_eq!(why(&brave, &heat, &away), ("working", true, both));
        let said = format!("We don't know whether this computer runs on battery, {gently}");
        assert_eq!(why(&brave, &power, &AT), ("working", true, said));
        assert!(why(&weak, &heat, &AT)
            .2
            .ends_with("at most 10% of the time."));
        // All other rules still hold.
        let on_battery = Sensors {
            on_battery: Some(true),
            ..heat
        };
        assert_eq!(first(&brave, &on_battery, &AT).hold, Some(Hold::Battery));
        assert_eq!(
            first(
                &brave,
                &Sensors {
                    celsius: Some(54),
                    ..FINE
                },
                &AT
            )
            .hold,
            Some(Hold::Heat)
        );
    }

    #[test]
    fn quiet_hours_may_go_past_midnight() {
        let quiet = |hours, hour| quiet_left(hours, hour * HOUR).map(|left| left / HOUR);
        assert_eq!(quiet((22, 8), 21), None);
        assert_eq!(quiet((22, 8), 22), Some(10));
        assert_eq!(quiet((22, 8), 7), Some(1));
        assert_eq!(quiet((22, 8), 8), None);
        assert_eq!(quiet((9, 17), 8), None);
        assert_eq!(quiet((9, 17), 9), Some(8));
        assert_eq!(quiet((9, 17), 17), None);
        assert_eq!(quiet((0, 23), 23), None);
        assert_eq!(quiet((23, 0), 23), Some(1));
        for from in 0..24 {
            for to in (0..24).filter(|to| *to != from) {
                let hours = (0..24)
                    .filter(|hour| quiet((from, to), *hour).is_some())
                    .count() as u64;
                assert_eq!(hours, (to + 24 - from) % 24);
            }
        }
    }

    #[test]
    fn rules_are_read_back_as_they_were_written() {
        let odd = Rules {
            on: true,
            paused_until: Some(UNTIL_I_SAY),
            cores: 1,
            celsius: 90,
            quiet: Some((0, 23)),
            battery: true,
            share: 10,
            keep_going: true,
            unwatched: true,
        };
        for rules in [
            Rules::default(),
            odd,
            Rules {
                quiet: None,
                ..on()
            },
        ] {
            assert_eq!(Rules::read(&rules.json()), Ok(rules));
        }
    }

    #[test]
    fn only_rules_within_their_bounds_are_read() {
        let read = |name: &str, value: Json| {
            let Json::Object(mut map) = Rules::default().json() else {
                unreachable!()
            };
            map.insert(name.to_owned(), value);
            Rules::read_with(&Json::Object(map), 4)
        };
        let hours = |from: u64, to: u64| Json::from(vec![from, to]);
        let good = [
            ("cores", Json::from(1_u64)),
            ("cores", Json::from(4_u64)),
            ("celsius", Json::from(40_u64)),
            ("celsius", Json::from(90_u64)),
            ("share", Json::from(10_u64)),
            ("share", Json::from(100_u64)),
            ("quiet", Json::Null),
            ("quiet", hours(23, 0)),
            ("paused_until", Json::from(0_u64)),
        ];
        for (name, value) in good {
            assert!(read(name, value.clone()).is_ok(), "{name} {value:?}");
        }
        let bad = [
            ("cores", Json::from(0_u64)),
            ("cores", Json::from(5_u64)),
            ("cores", Json::from("1")),
            ("celsius", Json::from(39_u64)),
            ("celsius", Json::from(91_u64)),
            ("celsius", Json::Float(53.0)),
            ("celsius", Json::Null),
            ("share", Json::from(9_u64)),
            ("share", Json::from(101_u64)),
            ("quiet", hours(8, 8)),
            ("quiet", hours(24, 8)),
            ("quiet", Json::from(vec![1_u64])),
            ("quiet", Json::from(vec![1_u64, 2, 3])),
            ("paused_until", Json::from(-1_i64)),
            ("on", Json::from(1_u64)),
            ("battery", Json::Null),
            ("keep_going", Json::from("yes")),
            ("unwatched", Json::from(1_u64)),
            ("more", Json::Null),
        ];
        for (name, value) in bad {
            assert!(read(name, value.clone()).is_err(), "{name} {value:?}");
        }
        for value in [Json::Null, Json::from(vec![0_u64]), object! {}] {
            assert!(Rules::read(&value).is_err());
        }
    }
}
