//! A tree as steps, and the machine that tries them on a text.

use super::characters::{lower, Fold, Set};
use super::parse::{Flags, Group, Kind, Node, Place, Sequence, NO_LIMIT};
use super::Refused;

/// A place in a text that is not known.
const NOWHERE: usize = usize::MAX;

/// What a step looks at and remembers is in slots: two for each group, for where its match starts and ends, and some
/// for each loop, group and look ahead that needs them.
#[derive(Debug)]
enum Step {
    One(Set),
    /// Many of the same kind, which need only one entry on the stack.
    Many {
        of: Set,
        min: usize,
        max: usize,
        kind: Kind,
    },
    At(Check),
    /// Try the next step first, and this one if that fails.
    Or(usize),
    Go(usize),
    /// Remember the place.
    Mark(usize),
    /// The same text as that of a group.
    Same {
        group: usize,
        fold: Fold,
    },
    /// Go there unless the group has matched.
    Unless(usize, usize),
    /// Start to count in `slot`.
    LoopStart(usize),
    /// Decide whether the loop goes on, which is two steps further, or ends.
    Loop {
        slot: usize,
        min: usize,
        max: usize,
        kind: Kind,
        end: usize,
    },
    /// Go on with a loop that had tried to end.
    LoopOn(usize),
    /// Count one time, and go back to the loop.
    LoopNext(usize, usize),
    /// Remember how much is on the stack, to forget all ways that come after it.
    Fence(usize),
    Cut(usize),
    /// Look so far back, or fail.
    Back(usize),
    /// Return to a place.
    Return(usize),
    /// What must not match has matched.
    CutAndFail(usize),
    Found,
}

/// Something about a place.
#[derive(Debug)]
enum Check {
    TextStart,
    TextEnd,
    LineStart,
    LineEnd,
    /// The end, or a line feed at the end.
    LastLineEnd,
    WordEdge {
        word: Set,
        wanted: bool,
    },
}

#[derive(Debug)]
pub struct Program {
    steps: Vec<Step>,
    slots: usize,
}

impl Program {
    pub fn new(sequence: &Sequence, flags: Flags) -> Result<Self, Refused> {
        let mut program = Self {
            steps: Vec::new(),
            slots: 2 * groups_in(sequence),
        };
        program.sequence(sequence, flags)?;
        program.steps.push(Step::Found);
        Ok(program)
    }

    fn new_slots(&mut self, count: usize) -> usize {
        self.slots += count;
        self.slots - count
    }

    /// Add a step whose target is not known yet.
    fn hole(&mut self) -> usize {
        self.steps.push(Step::Found);
        self.steps.len() - 1
    }

    fn sequence(&mut self, sequence: &Sequence, flags: Flags) -> Result<(), Refused> {
        let mut nodes = sequence.nodes.iter();
        nodes.try_for_each(|node| self.node(node, flags))
    }

    fn node(&mut self, node: &Node, flags: Flags) -> Result<(), Refused> {
        match node {
            Node::Any | Node::Set { .. } => {
                let set = one_character(node, flags).expect("one character");
                self.steps.push(Step::One(set));
            }
            Node::At(place) => self.steps.push(Step::At(check(*place, flags))),
            Node::Branch(ways) => self.branch(ways, flags)?,
            Node::Group(group) => {
                let slot = group.number.map(slot_of);
                self.steps.extend(slot.map(Step::Mark));
                self.sequence(&group.body, flags.changed(group))?;
                self.steps.extend(slot.map(|slot| Step::Mark(slot + 1)));
            }
            Node::Atomic(body) => {
                let slot = self.new_slots(1);
                self.steps.push(Step::Fence(slot));
                self.sequence(body, flags)?;
                self.steps.push(Step::Cut(slot));
            }
            Node::Repeat {
                kind,
                min,
                max,
                body,
            } => self.repeat(*kind, *min, *max, body, flags)?,
            Node::Look {
                behind,
                negate,
                body,
            } => self.look(*behind, *negate, body, flags)?,
            Node::Same(group, _) => self.steps.push(Step::Same {
                group: *group,
                fold: fold_of(flags),
            }),
            Node::IfMatched { group, yes, no } => {
                let start = self.hole();
                self.sequence(yes, flags)?;
                let end = self.hole();
                self.steps[start] = Step::Unless(*group, end + 1);
                if let Some(no) = no {
                    self.sequence(no, flags)?;
                }
                self.steps[end] = Step::Go(self.steps.len());
            }
        }
        Ok(())
    }

    fn branch(&mut self, ways: &[Sequence], flags: Flags) -> Result<(), Refused> {
        let mut ends = Vec::new();
        for (at, way) in ways.iter().enumerate() {
            let is_last = at + 1 == ways.len();
            let start = (!is_last).then(|| self.hole());
            self.sequence(way, flags)?;
            if let Some(start) = start {
                ends.push(self.hole());
                self.steps[start] = Step::Or(self.steps.len());
            }
        }
        for end in ends {
            self.steps[end] = Step::Go(self.steps.len());
        }
        Ok(())
    }

    fn repeat(
        &mut self,
        kind: Kind,
        min: u32,
        max: u32,
        body: &Sequence,
        flags: Flags,
    ) -> Result<(), Refused> {
        let min = usize::try_from(min).unwrap_or(usize::MAX);
        let max = match max {
            NO_LIMIT => usize::MAX,
            max => usize::try_from(max).unwrap_or(usize::MAX),
        };
        if let Some(of) = only_character(body, flags) {
            self.steps.push(Step::Many { of, min, max, kind });
            return Ok(());
        }
        // The count, where the last step started, and the stack for one that gives nothing back.
        let slot = self.new_slots(3);
        self.steps.push(Step::LoopStart(slot));
        let start = self.hole();
        self.steps.push(Step::LoopOn(slot));
        self.sequence(body, flags)?;
        if kind == Kind::Possessive {
            self.steps.push(Step::Cut(slot + 2));
        }
        self.steps.push(Step::LoopNext(slot, start));
        self.steps[start] = Step::Loop {
            slot,
            min,
            max,
            kind,
            end: self.steps.len(),
        };
        Ok(())
    }

    fn look(
        &mut self,
        behind: bool,
        negate: bool,
        body: &Sequence,
        flags: Flags,
    ) -> Result<(), Refused> {
        let back = if behind {
            let (least, most) = body.width();
            let refused = |text: &str| Refused::Invalid(text.to_owned());
            if least > u32::MAX.into() {
                return Err(refused("looks too much behind"));
            }
            if least != most {
                return Err(refused("look-behind requires fixed-width pattern"));
            }
            usize::try_from(least).unwrap_or(usize::MAX)
        } else {
            0
        };
        let slot = self.new_slots(2);
        self.steps.push(Step::Fence(slot));
        if negate {
            let start = self.hole();
            self.steps.push(Step::Back(back));
            self.sequence(body, flags)?;
            self.steps.push(Step::CutAndFail(slot));
            self.steps[start] = Step::Or(self.steps.len());
        } else {
            self.steps.push(Step::Mark(slot + 1));
            self.steps.push(Step::Back(back));
            self.sequence(body, flags)?;
            self.steps.push(Step::Cut(slot));
            self.steps.push(Step::Return(slot + 1));
        }
        Ok(())
    }

    /// Whether there is a match that starts anywhere in the text.
    #[must_use]
    pub fn is_in(&self, text: &[char]) -> bool {
        let mut machine = Machine {
            steps: &self.steps,
            text,
            slots: vec![NOWHERE; self.slots],
            stack: Vec::new(),
        };
        // A try that fails puts everything back, so the next one can start with the same machine.
        (0..=text.len()).any(|start| machine.matches_at(start))
    }
}

fn slot_of(group: usize) -> usize {
    2 * (group - 1)
}

/// The largest number of a group. Groups are numbered in the order in which they open.
fn groups_in(sequence: &Sequence) -> usize {
    let in_node = |node: &Node| match node {
        Node::Group(Group { number, body, .. }) => number.unwrap_or(0).max(groups_in(body)),
        Node::Branch(ways) => ways.iter().map(groups_in).max().unwrap_or(0),
        Node::Atomic(body) | Node::Repeat { body, .. } | Node::Look { body, .. } => groups_in(body),
        Node::IfMatched { yes, no, .. } => groups_in(yes).max(no.as_ref().map_or(0, groups_in)),
        Node::Any | Node::Set { .. } | Node::At(_) | Node::Same(..) => 0,
    };
    sequence.nodes.iter().map(in_node).max().unwrap_or(0)
}

fn fold_of(flags: Flags) -> Fold {
    match (flags.has(Flags::IGNORE_CASE), flags.has(Flags::ASCII)) {
        (false, _) => Fold::None,
        (true, true) => Fold::Ascii,
        (true, false) => Fold::Unicode,
    }
}

fn check(place: Place, flags: Flags) -> Check {
    let every_line = flags.has(Flags::MULTILINE);
    let word_edge = |wanted| Check::WordEdge {
        word: Set::word(flags.has(Flags::ASCII)),
        wanted,
    };
    match place {
        Place::LineStart if every_line => Check::LineStart,
        Place::LineEnd if every_line => Check::LineEnd,
        Place::LineStart | Place::TextStart => Check::TextStart,
        Place::LineEnd => Check::LastLineEnd,
        Place::TextEnd => Check::TextEnd,
        Place::WordEdge => word_edge(true),
        Place::NoWordEdge => word_edge(false),
    }
}

/// The set of a node that matches exactly one character.
fn one_character(node: &Node, flags: Flags) -> Option<Set> {
    match node {
        Node::Any if flags.has(Flags::DOT_ALL) => Some(Set::all()),
        Node::Any => Some(Set::all_but('\n')),
        Node::Set { items, negate } => {
            let ascii = flags.has(Flags::ASCII);
            Some(Set::new(items, *negate, fold_of(flags), ascii))
        }
        _ => None,
    }
}

/// The same for a sequence. A group that nothing refers to does not matter.
fn only_character(body: &Sequence, flags: Flags) -> Option<Set> {
    match &body.nodes[..] {
        [Node::Group(group)] if group.number.is_none() => {
            only_character(&group.body, flags.changed(group))
        }
        [node] => one_character(node, flags),
        _ => None,
    }
}

/// What to do when a way fails.
#[derive(Debug, Clone, Copy)]
enum Entry {
    /// Put the old value back.
    Undo { slot: usize, old: usize },
    /// Try this step at this place.
    Or { step: usize, at: usize },
    /// Try the step with one character less, but not before `least`.
    Fewer {
        step: usize,
        least: usize,
        at: usize,
    },
    /// Take one more character for the step, up to `most`, and try the one after it.
    More { step: usize, most: usize, at: usize },
}

struct Machine<'a> {
    steps: &'a [Step],
    text: &'a [char],
    slots: Vec<usize>,
    stack: Vec<Entry>,
}

/// The next step and its place in the text, or nothing if this way fails.
type Next = Option<(usize, usize)>;

impl<'a> Machine<'a> {
    fn matches_at(&mut self, start: usize) -> bool {
        let mut now = (0, start);
        while !matches!(self.steps[now.0], Step::Found) {
            match self.take(now).or_else(|| self.go_back()) {
                Some(next) => now = next,
                None => return false,
            }
        }
        true
    }

    /// The way that was left for later last.
    fn go_back(&mut self) -> Next {
        while let Some(entry) = self.stack.pop() {
            match entry {
                Entry::Undo { slot, old } => self.slots[slot] = old,
                Entry::Or { step, at } => return Some((step, at)),
                Entry::Fewer { step, least, at } => {
                    let at = at - 1;
                    if at > least {
                        self.stack.push(Entry::Fewer { step, least, at });
                    }
                    return Some((step, at));
                }
                Entry::More { step, most, at } => {
                    let Step::Many { of, .. } = &self.steps[step] else {
                        continue;
                    };
                    if at < most && self.text.get(at).is_some_and(|one| of.has(*one)) {
                        let at = at + 1;
                        self.stack.push(Entry::More { step, most, at });
                        return Some((step + 1, at));
                    }
                }
            }
        }
        None
    }

    fn set(&mut self, slot: usize, value: usize) {
        let old = std::mem::replace(&mut self.slots[slot], value);
        self.stack.push(Entry::Undo { slot, old });
    }

    /// Forget the ways since the fence, but not what they have changed.
    fn cut(&mut self, slot: usize) {
        let fence = self.slots[slot];
        let mut kept = fence;
        for at in fence..self.stack.len() {
            if let Entry::Undo { .. } = self.stack[at] {
                self.stack[kept] = self.stack[at];
                kept += 1;
            }
        }
        self.stack.truncate(kept);
    }

    fn matched(&self, group: usize) -> Option<(usize, usize)> {
        let (start, end) = (self.slots[slot_of(group)], self.slots[slot_of(group) + 1]);
        (start != NOWHERE && end != NOWHERE && start <= end).then_some((start, end))
    }

    fn holds(&self, check: &Check, at: usize) -> bool {
        let text = self.text;
        match check {
            Check::TextStart => at == 0,
            Check::TextEnd => at == text.len(),
            Check::LineStart => at == 0 || text[at - 1] == '\n',
            Check::LineEnd => text.get(at).is_none_or(|one| *one == '\n'),
            Check::LastLineEnd => matches!(text[at..], [] | ['\n']),
            // An empty text has no place that is an edge, nor one that is not.
            Check::WordEdge { .. } if text.is_empty() => false,
            Check::WordEdge { word, wanted } => {
                let before = at > 0 && word.has(text[at - 1]);
                let after = text.get(at).is_some_and(|one| word.has(*one));
                (before != after) == *wanted
            }
        }
    }

    fn take(&mut self, (step, at): (usize, usize)) -> Next {
        let next = step + 1;
        let steps = self.steps;
        match steps[step] {
            Step::Found => Some((step, at)),
            Step::One(ref set) => {
                let is_right = self.text.get(at).is_some_and(|one| set.has(*one));
                is_right.then_some((next, at + 1))
            }
            Step::Many {
                ref of,
                min,
                max,
                kind,
            } => {
                let wanted = if kind == Kind::Lazy { min } else { max };
                let rest = self.text[at..].iter().take(wanted);
                let end = at + rest.take_while(|one| of.has(**one)).count();
                let least = at.checked_add(min).filter(|least| *least <= end)?;
                match kind {
                    Kind::Greedy if end > least => self.stack.push(Entry::Fewer {
                        step: next,
                        least,
                        at: end,
                    }),
                    Kind::Lazy => self.stack.push(Entry::More {
                        step,
                        most: at.saturating_add(max),
                        at: end,
                    }),
                    _ => {}
                }
                Some((next, end))
            }
            Step::At(ref check) => self.holds(check, at).then_some((next, at)),
            Step::Or(step) => {
                self.stack.push(Entry::Or { step, at });
                Some((next, at))
            }
            Step::Go(step) => Some((step, at)),
            Step::Mark(slot) => {
                self.set(slot, at);
                Some((next, at))
            }
            Step::Same { group, fold } => {
                let (start, end) = self.matched(group)?;
                let (wanted, rest) = (&self.text[start..end], &self.text[at..]);
                let small = |one: &char| lower(u32::from(*one), fold);
                let is_same = wanted.len() <= rest.len()
                    && wanted
                        .iter()
                        .map(small)
                        .eq(rest[..wanted.len()].iter().map(small));
                is_same.then_some((next, at + wanted.len()))
            }
            Step::Unless(group, other) => match self.matched(group) {
                Some(_) => Some((next, at)),
                None => Some((other, at)),
            },
            Step::LoopStart(slot) => {
                self.set(slot, 0);
                self.set(slot + 1, NOWHERE);
                Some((next, at))
            }
            Step::Loop {
                slot,
                min,
                max,
                kind,
                end,
            } => {
                let count = self.slots[slot];
                let height = self.stack.len();
                let must = count < min;
                // A step that took nothing would take nothing again.
                if !must && (count >= max || self.slots[slot + 1] == at) {
                    return Some((end, at));
                }
                if !must && kind == Kind::Lazy {
                    self.stack.push(Entry::Or { step: next, at });
                    return Some((end, at));
                }
                if kind == Kind::Possessive {
                    self.set(slot + 2, height);
                }
                if !must {
                    self.stack.push(Entry::Or { step: end, at });
                    self.set(slot + 1, at);
                }
                Some((next + 1, at))
            }
            Step::LoopOn(slot) => {
                self.set(slot + 1, at);
                Some((next, at))
            }
            Step::LoopNext(slot, start) => {
                self.set(slot, self.slots[slot] + 1);
                Some((start, at))
            }
            Step::Fence(slot) => {
                self.set(slot, self.stack.len());
                Some((next, at))
            }
            Step::Cut(slot) => {
                self.cut(slot);
                Some((next, at))
            }
            Step::Back(back) => Some((next, at.checked_sub(back)?)),
            Step::Return(slot) => Some((next, self.slots[slot])),
            Step::CutAndFail(slot) => {
                self.cut(slot);
                None
            }
        }
    }
}
