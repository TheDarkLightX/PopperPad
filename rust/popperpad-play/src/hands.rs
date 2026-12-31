//! Through whose hands promises went.
//!
//! Only somebody who holds a promise can spend it, so whether one is covered depends on everybody who had it before. Most
//! of them are strangers, and their diaries have to be read for it. There has to be an end to that, because one promise
//! can go to and fro between thousands of made-up people.
//!
//! So those come first through whose hands most of somebody's promises went. **Whoever was given two of them cannot get in
//! the way of ten**, however often and through however many keys the two are passed on: less goes through any hand behind
//! them. That order depends on the promises alone, so it is the same after a restart.

use popperpad_commons::credit::Ledger;
use popperpad_commons::name::Key;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};

/// So many bytes about swaps are read of people whom the owner did not choose, such as those behind a payment.
pub(crate) const ROOM: u64 = 32 << 20;
/// What one more person costs beside their lines: every look at the book goes through all of them.
pub(crate) const EACH: u64 = 10_000;

/// Room for diaries that is used up bit by bit.
pub(crate) struct Room<'a> {
    pub left: u64,
    /// What somebody has written about swaps, in bytes, if anything of theirs is here.
    pub size: &'a dyn Fn(&Key) -> Option<u64>,
}

impl Room<'_> {
    /// Take the room for one more person, if there is enough.
    pub fn take(&mut self, who: &Key) -> Option<u64> {
        if self.left < EACH {
            return None;
        }
        let size = (self.size)(who)?.saturating_add(EACH);
        self.left = self.left.checked_sub(size)?;
        Some(size)
    }
}

/// Those of these issuers who are not `known`, and through whose hands their promises went, as far as there is room.
///
/// The promises of people who are known go first. Among several issuers the one goes next whose promises took least room
/// so far, so that nobody can fill it with promises of their own. They are listed in the order in which they were found.
pub(crate) fn hands(
    book: &Ledger,
    issuers: &BTreeSet<Key>,
    known: &BTreeSet<Key>,
    room: &mut Room<'_>,
) -> Vec<Key> {
    // (issuer, who gave) -> who got how many in all
    let mut gave: BTreeMap<(Key, Key), BTreeMap<Key, u128>> = BTreeMap::new();
    for came in book.came().filter(|came| issuers.contains(&came.issuer)) {
        let got = gave.entry((came.issuer, came.from)).or_default();
        *got.entry(came.to).or_default() += u128::from(came.amount);
    }
    // Where each issuer's promises went next: the most that can have come that way, and the fewest hands before.
    type Next = BinaryHeap<(u128, Reverse<u64>, Reverse<Key>)>;
    let start = |issuer: &Key| {
        (
            *issuer,
            Next::from([(u128::MAX, Reverse(0), Reverse(*issuer))]),
        )
    };
    let mut ways: BTreeMap<Key, Next> = issuers.iter().map(start).collect();
    let turn = |issuer: &Key| Reverse((!known.contains(issuer), 0_u64, *issuer));
    let mut turns: BinaryHeap<Reverse<(bool, u64, Key)>> = issuers.iter().map(turn).collect();
    let (mut seen, mut read, mut out) = (BTreeSet::new(), known.clone(), Vec::new());
    while let Some(Reverse((stranger, mut used, issuer))) = turns.pop() {
        let next = ways.get_mut(&issuer).expect("one for every issuer");
        let Some((most, Reverse(before), Reverse(who))) = next.pop() else {
            continue;
        };
        if seen.insert((issuer, who)) {
            let size = match read.contains(&who) {
                true => Some(0),
                false => room.take(&who),
            };
            if let Some(size) = size {
                used += size;
                if read.insert(who) {
                    out.push(who);
                }
                for (to, sum) in gave.get(&(issuer, who)).into_iter().flatten() {
                    next.push((most.min(*sum), Reverse(before + 1), Reverse(*to)));
                }
            }
        }
        turns.push(Reverse((stranger, used, issuer)));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use popperpad_commons::credit::{self, Judge, Memo, Order};
    use popperpad_commons::entry::{write, Draft};
    use popperpad_commons::name::Ref;
    use popperpad_commons::rounds::World;
    use popperpad_commons::seed::Bytes;
    use popperpad_commons::terms::Terms;
    use popperpad_commons::{object, Result};
    use popperpad_net::Me;
    use std::sync::Arc;

    struct Nobody;

    impl World for Nobody {
        fn blob(&self, _: &Ref) -> Option<Arc<[u8]>> {
            None
        }

        fn score(&self, _: &Terms, _: Option<u64>, _: &[u8], _: Option<&Bytes>) -> Result<u64> {
            unreachable!("no games here")
        }

        fn gap(&self, _: &Ref) -> Option<Ref> {
            None
        }
    }

    impl Judge for Nobody {
        fn check(&self, _: &Order, _: &[u8]) -> Option<Result<u64>> {
            None
        }
    }

    /// Eight people, and what they gave: (from, to, whose promises, how many).
    fn book(gives: &[(usize, usize, usize, u64)]) -> (Vec<Key>, Ledger) {
        let people: Vec<Me> = (1..=8).map(|n| Me::for_tests([n; 16])).collect();
        let keys: Vec<Key> = people.iter().map(|person| person.id).collect();
        let mut last: BTreeMap<usize, (u64, Ref)> = BTreeMap::new();
        let mut lines = Vec::new();
        for (from, to, issuer, amount) in gives {
            let before = last.get(from).copied();
            let body = object! {"to" => keys[*to], "issuer" => keys[*issuer], "amount" => *amount, "text" => ""};
            let draft = Draft {
                keys: people[*from].keys,
                seq: before.map_or(0, |(seq, _)| seq + 1),
                prev: before.map(|(_, id)| id),
                at: 1,
                kind: "give",
                body,
            };
            let line = write(draft, |message| people[*from].sign(message)).expect("a line");
            last.insert(*from, (line.seq, line.id));
            lines.push(Arc::new(line));
        }
        let book = credit::fold(lines, std::iter::empty(), &Nobody, &mut Memo::new());
        (keys, book)
    }

    /// Whom of the eight we find, if these are known, and they wrote so much.
    fn find(
        (keys, book): &(Vec<Key>, Ledger),
        issuers: &[usize],
        known: &[usize],
        sizes: [u64; 8],
        left: u64,
    ) -> Vec<usize> {
        let at = |who: &Key| keys.iter().position(|key| key == who).expect("one of them");
        let size = |who: &Key| Some(sizes[at(who)]);
        let set = |who: &[usize]| who.iter().map(|n| keys[*n]).collect::<BTreeSet<Key>>();
        let mut room = Room { left, size: &size };
        let found = hands(book, &set(issuers), &set(known), &mut room);
        let mut found: Vec<usize> = found.iter().map(at).collect();
        found.sort_unstable();
        found
    }

    /// Promises go from hand to hand. Everybody who had them is found, and nobody else. Whoever wrote too much ends the way
    /// there, and nobody behind them is found.
    #[test]
    fn hands_are_followed_as_far_as_there_is_room() {
        let all = [
            (0, 1, 0, 5),
            (0, 5, 0, 5),
            (1, 2, 0, 5),
            (2, 3, 0, 5),
            (5, 6, 0, 5),
            (7, 4, 7, 5),
        ];
        let book = book(&all);
        assert_eq!(find(&book, &[0], &[0], [10; 8], ROOM), [1, 2, 3, 5, 6]);
        // Room for two more: those who got as much from the first hand.
        assert_eq!(find(&book, &[0], &[0], [10; 8], 2 * (EACH + 10)), [1, 5]);
        let mut long = [10; 8];
        long[2] = ROOM;
        assert_eq!(find(&book, &[0], &[0], long, ROOM), [1, 5, 6]);
    }

    /// Ten promises went through four hands. Somebody who was given two passes them to and fro. However little there is room
    /// for, the ten come first.
    #[test]
    fn whoever_got_two_does_not_get_in_the_way_of_ten() {
        let mut all = vec![(0, 5, 0, 2), (0, 1, 0, 10)];
        for _ in 0..30 {
            all.extend([(5, 6, 0, 2), (6, 5, 0, 2), (5, 7, 0, 2), (7, 5, 0, 2)]);
        }
        all.extend([(1, 2, 0, 10), (2, 3, 0, 10), (3, 4, 0, 10)]);
        let book = book(&all);
        for people in 1..=4_u64 {
            let found = find(&book, &[0], &[0], [10; 8], people * (EACH + 10));
            assert_eq!(found, (1..=4).take(people as usize).collect::<Vec<_>>());
        }
        assert_eq!(
            find(&book, &[0], &[0], [10; 8], ROOM),
            [1, 2, 3, 4, 5, 6, 7]
        );
    }

    /// Two people were given two promises each. One passes them on once, the other round and round. That makes them no more.
    #[test]
    fn promises_that_go_round_do_not_become_more() {
        let mut all = vec![(0, 1, 0, 2), (0, 5, 0, 2), (1, 2, 0, 2)];
        for _ in 0..30 {
            all.extend([(5, 6, 0, 2), (6, 7, 0, 2), (7, 5, 0, 2)]);
        }
        let book = book(&all);
        assert_eq!(
            find(&book, &[0], &[0], [10; 8], 4 * (EACH + 10)),
            [1, 2, 5, 6]
        );
    }

    /// Somebody passes on promises by two people whom nobody knows, and very many of them. Those by a person who is known go
    /// first, and the others share what is left.
    #[test]
    fn many_promises_by_a_stranger_do_not_crowd_out_others() {
        let all = [
            (0, 1, 0, 1),
            (1, 2, 0, 1),
            (3, 4, 3, 1_000),
            (4, 5, 3, 1_000),
            (6, 7, 6, 1),
        ];
        let book = book(&all);
        let room = |people: u64| people * (EACH + 10);
        assert_eq!(find(&book, &[0, 3, 6], &[0], [10; 8], room(2)), [1, 2]);
        // Then one hand of each stranger's in turn.
        let found = find(&book, &[0, 3, 6], &[0], [10; 8], room(6));
        assert!(
            found.len() == 6 && found.contains(&6) && found.contains(&7),
            "{found:?}"
        );
    }
}
