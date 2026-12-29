//! What people wrote about swaps, as far as it is in memory.
//!
//! **Of somebody either everything is read or nothing.** A reader without some people sees what somebody sees who never
//! heard of them, and the rules are made for that, because nobody has heard of everybody. A reader without some lines
//! is misled: a closed circle looks open, and an answer looks as if it never came.
//!
//! Everybody on whom the owner's own swaps rest is always read, however much others write. Strangers share a limited
//! space, and whoever wrote last goes first.

use popperpad_commons::credit;
use popperpad_commons::name::{Key, Ref};
use popperpad_commons::value::reference;
use popperpad_commons::{Entry, Json};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// Memory for strangers who write to or about the owner, and for all others: some thirty thousand short lines, and half
/// as many.
const MOST: [usize; 2] = [64 << 20, 32 << 20];
/// Four people have room there at least. Whoever wrote more than that is not read as long as they are a stranger.
const SHARES: usize = 4;

/// So much of what strangers wrote is read from the disk in one go, which takes some fifty milliseconds. Somebody who
/// makes others come and go in memory can do that every second.
const MOST_READ: usize = MOST[0] / SHARES;

/// What a line takes up in memory: its bytes, and about twice as much again for its parts.
fn weight(line: &Entry) -> usize {
    3 * line.raw.len() + 500
}

/// Whether a line names somebody, anywhere in it.
fn names(value: &Json, who: &str) -> bool {
    match value {
        Json::Str(text) => text == who,
        Json::Array(items) => items.iter().any(|item| names(item, who)),
        Json::Object(map) => map.values().any(|item| names(item, who)),
        _ => false,
    }
}

/// The requests, circles and answers that a line belongs to.
pub(crate) fn about(line: &Entry) -> impl Iterator<Item = Ref> + '_ {
    let fields = ["order", "agree", "close", "line"].into_iter();
    fields.filter_map(|name| reference(line.body.get(name)?).ok())
}

#[derive(Default)]
struct Diary {
    lines: BTreeMap<Ref, Arc<Entry>>,
    /// Whether that is all of it. Otherwise it is only on the disk.
    here: bool,
    weight: usize,
    /// When something last came from them.
    last: u64,
    /// Whether anything in it names the owner or a line of theirs.
    to_me: bool,
    /// Whether it has a place among the strangers.
    queued: bool,
}

pub(crate) struct Diaries {
    me: Key,
    all: BTreeMap<Key, Diary>,
    /// People who are always read.
    near: BTreeSet<Key>,
    /// Strangers with a place, the longest silent first, and how much memory they take.
    queues: [(BTreeSet<(u64, Key)>, usize); 2],
    count: u64,
}

impl Diaries {
    pub fn new(me: Key) -> Self {
        Self {
            me,
            all: BTreeMap::new(),
            near: BTreeSet::new(),
            queues: Default::default(),
            count: 0,
        }
    }

    fn is_to_me(&self, line: &Entry) -> bool {
        let mine = self.all.get(&self.me);
        let of_mine = |id: Ref| mine.is_some_and(|mine| mine.lines.contains_key(&id));
        names(&line.body, &self.me.to_string()) || about(line).any(of_mine)
    }

    /// Take in a line that arrived. True if it can change what the owner sees.
    pub fn note(&mut self, line: &Arc<Entry>) -> bool {
        // Whoever writes nonsense takes no room with it.
        if !credit::counts(line) {
            return false;
        }
        let (who, to_me) = (line.feed, self.is_to_me(line));
        self.leave(who);
        let fresh = || Diary {
            here: true,
            ..Diary::default()
        };
        let diary = self.all.entry(who).or_insert_with(fresh);
        let new = !diary.here || diary.lines.insert(line.id, line.clone()).is_none();
        self.count += u64::from(new);
        if new {
            diary.weight += weight(line);
            diary.last = self.count;
            diary.to_me |= to_me;
        }
        self.enter(who);
        to_me || self.near.contains(&who) || self.all[&who].queued
    }

    /// Give a stranger a place, and take it from those who have been silent for longest.
    fn enter(&mut self, who: Key) {
        let Some(diary) = self.all.get_mut(&who).filter(|_| !self.near.contains(&who)) else {
            return;
        };
        let class = usize::from(!diary.to_me);
        if diary.weight > MOST[class] / SHARES {
            (diary.here, diary.lines) = (false, BTreeMap::new());
            return;
        }
        diary.queued = true;
        let (queue, used) = &mut self.queues[class];
        queue.insert((diary.last, who));
        *used += diary.weight;
        while *used > MOST[class] {
            let Some((_, oldest)) = queue.pop_first() else {
                break;
            };
            let diary = self.all.get_mut(&oldest).expect("somebody with a place");
            *used -= diary.weight;
            (diary.here, diary.queued, diary.lines) = (false, false, BTreeMap::new());
        }
    }

    fn leave(&mut self, who: Key) {
        let diary = self.all.get_mut(&who).filter(|diary| diary.queued);
        if let Some(diary) = diary {
            let (queue, used) = &mut self.queues[usize::from(!diary.to_me)];
            queue.remove(&(diary.last, who));
            *used -= diary.weight;
            diary.queued = false;
        }
    }

    pub const fn near(&self) -> &BTreeSet<Key> {
        &self.near
    }

    /// Say who is always read from now on. Everybody else is a stranger.
    pub fn stay_near(&mut self, near: BTreeSet<Key>) {
        for who in near.difference(&self.near.clone()) {
            self.leave(*who);
            // What came so far may be a part, because the lines on the disk are read in portions after a start.
            self.all.insert(*who, Diary::default());
        }
        let before = std::mem::replace(&mut self.near, near);
        let strangers: Vec<Key> = before.difference(&self.near).copied().collect();
        strangers.into_iter().for_each(|who| self.enter(who));
    }

    /// Whose diary is to be read from the disk now: everybody near, and a few strangers with a place, the last ones to
    /// write first. The others have their turn when something else arrives. Until then it is as if they had never been
    /// heard of.
    pub fn absent(&self) -> Vec<Key> {
        let away = |who: &&Key| self.all.get(who).is_none_or(|diary| !diary.here);
        let mut out: Vec<Key> = self.near.iter().filter(away).copied().collect();
        let mut room = MOST_READ;
        for (queue, _) in &self.queues {
            let last = queue.iter().rev().map(|(_, who)| who).filter(away);
            for who in last {
                match room.checked_sub(self.all[who].weight) {
                    Some(left) => room = left,
                    None => break,
                }
                out.push(*who);
            }
        }
        out
    }

    /// Everything of somebody, from the disk.
    pub fn load(&mut self, who: Key, lines: Vec<Arc<Entry>>) {
        self.leave(who);
        let lines: BTreeMap<Ref, Arc<Entry>> = lines
            .into_iter()
            .filter(|line| credit::counts(line))
            .map(|line| (line.id, line))
            .collect();
        let diary = Diary {
            here: true,
            weight: lines.values().map(|line| weight(line)).sum(),
            last: self.all.get(&who).map_or(0, |before| before.last),
            to_me: lines.values().any(|line| self.is_to_me(line)),
            queued: false,
            lines,
        };
        self.all.insert(who, diary);
        self.enter(who);
    }

    /// Forget whom the disk has forgotten.
    pub fn only(&mut self, here: impl Fn(&Key) -> bool) {
        let gone: Vec<Key> = self.all.keys().filter(|who| !here(who)).copied().collect();
        for who in gone {
            self.leave(who);
            self.all.remove(&who);
        }
    }

    /// Everybody whose diary is here, with all of it.
    pub fn read(&self) -> impl Iterator<Item = (&Key, &BTreeMap<Ref, Arc<Entry>>)> {
        let here = self.all.iter().filter(|(_, diary)| diary.here);
        here.map(|(who, diary)| (who, &diary.lines))
    }

    /// Whether this line was read, with everything else by the same person.
    pub fn has(&self, line: &Entry) -> bool {
        let diary = self.all.get(&line.feed).filter(|diary| diary.here);
        diary.is_some_and(|diary| diary.lines.contains_key(&line.id))
    }

    pub fn of(&self, who: &Key) -> impl Iterator<Item = &Arc<Entry>> {
        self.all
            .get(who)
            .into_iter()
            .flat_map(|diary| diary.lines.values())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use popperpad_commons::entry::{write, Draft};
    use popperpad_commons::object;
    use popperpad_net::Me;

    struct Pen(Me, u64);

    impl Pen {
        fn gives(&mut self, to: Key) -> Arc<Entry> {
            let text = "x".repeat(1_500);
            let body =
                object! {"to" => to, "issuer" => self.0.id, "amount" => 1_u64, "text" => text};
            let draft = Draft {
                keys: self.0.keys,
                seq: self.1,
                prev: (self.1 > 0).then_some(Ref([1; 32])),
                at: 1,
                kind: "give",
                body,
            };
            self.1 += 1;
            Arc::new(write(draft, |message| self.0.sign(message)).expect("a line"))
        }
    }

    fn pen(n: u8) -> Pen {
        Pen(Me::for_tests([n; 16]), 0)
    }

    /// The memory for strangers has a limit, whoever they name, and of nobody only a part is read.
    #[test]
    fn strangers_have_a_limit_in_memory() {
        let (me, mut friend, nobody) = (pen(1).0.id, pen(2), pen(3).0.id);
        for to in [me, nobody] {
            let mut diaries = Diaries::new(me);
            diaries.stay_near([me, friend.0.id].into());
            diaries.load(friend.0.id, vec![friend.gives(nobody)]);
            let class = usize::from(to != me);
            let mut strangers: Vec<Pen> = (10..18).map(pen).collect();
            // Lines with a longer number weigh a little more.
            let mut other = pen(9);
            other.1 = 1_000;
            let each = MOST[class] / SHARES / weight(&other.gives(to));
            for stranger in &mut strangers {
                for _ in 1..each {
                    let line = stranger.gives(to);
                    assert!(diaries.note(&line));
                    diaries.note(&line); // the same once more changes nothing
                }
            }
            let here = |diaries: &Diaries| {
                let read = diaries.read().filter(|(who, _)| **who != friend.0.id);
                let read: Vec<(Key, usize)> =
                    read.map(|(who, lines)| (*who, lines.len())).collect();
                read
            };
            let used = diaries.queues[class].1;
            assert!(used <= MOST[class] && used > MOST[class] / 2);
            // The last ones to write, each with everything.
            let mut last: Vec<(Key, usize)> = strangers[4..]
                .iter()
                .map(|pen| (pen.0.id, each - 1))
                .collect();
            last.sort_unstable();
            assert_eq!(here(&diaries), last);
            assert_eq!(diaries.of(&friend.0.id).count(), 1);
            // Whoever writes again takes a place from somebody else, and is read from the disk.
            let first = strangers[0].0.id;
            assert!(diaries.note(&strangers[0].gives(to)));
            assert_eq!(diaries.absent(), [me, first]);
            assert!(here(&diaries).iter().all(|(who, _)| *who != first));
            // Nobody gets more than a share.
            let greedy = &mut strangers[7];
            for _ in 0..2 * SHARES {
                diaries.note(&greedy.gives(to));
            }
            assert!(!diaries.all[&greedy.0.id].queued && !diaries.absent().contains(&greedy.0.id));
            // Once the disk has forgotten them, so does the memory.
            diaries.only(|who| *who == friend.0.id);
            assert_eq!((diaries.all.len(), diaries.queues[class].1), (1, 0));
        }
    }

    /// The lines on the disk come in portions after a start. Somebody who matters is read again from the disk, because
    /// what came so far may be a part.
    #[test]
    fn nobody_near_is_read_in_part() {
        let (me, mut ben) = (pen(1).0.id, pen(2));
        let mut diaries = Diaries::new(me);
        let lines = vec![ben.gives(me), ben.gives(me)];
        assert!(diaries.note(&lines[0]));
        assert!(diaries.absent().is_empty());
        diaries.stay_near([ben.0.id].into());
        assert_eq!(
            (diaries.absent(), diaries.read().count()),
            (vec![ben.0.id], 0)
        );
        diaries.load(ben.0.id, lines);
        assert!(diaries.absent().is_empty());
        assert_eq!(diaries.of(&ben.0.id).count(), 2);
    }

    /// Lines that break the form take no room.
    #[test]
    fn nonsense_takes_no_room() {
        let me = pen(1).0;
        let mut diaries = Diaries::new(me.id);
        let draft = Draft {
            keys: me.keys,
            seq: 0,
            prev: None,
            at: 1,
            kind: "order",
            body: object! {"to" => me.id, "x" => "x".repeat(9_000)},
        };
        let line = write(draft, |message| me.sign(message)).expect("a line");
        assert!(!diaries.note(&Arc::new(line)));
        assert!(diaries.all.is_empty());
    }
}
