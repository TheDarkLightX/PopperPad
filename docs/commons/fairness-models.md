# How we checked that the games are fair

A rule can sound fair and still have a hole. So the rules of the commons were also written as small games between one
honest person and everybody else: the host, the witnesses who work with the host, and any number of extra keys. A
program then looks at every way such a game can go. If the honest person can be cheated, it finds how.

The games are in `rust/popperpad-models`. Each one is checked three times:

1. by a short solver in the same folder,
2. by [ZenoFCIS](https://github.com/TheDarkLightX/ZenoFCIS), which shares no code with it and writes a certificate that
   a separate program checks,
3. by acting the game out with signed lines, to see whether the real rules say the same as the model.

Every question also has a variant with one rule taken out, or a weaker group of witnesses, in which the honest person
loses. That shows that the question can be failed at all.

Some of the claims are also proved in Lean, for any number of witnesses and rounds: see
[formal/commons](../../formal/commons/README.md).

## What holds

"Most" means more than half of the witnesses a game names. An honest witness stamps what it gets in time and writes a
line after every deadline. It can only do that while it is switched on, so read "honest" as "honest, and on from the close
of a round until its results are due". A witness who sleeps through that time counts like one who says nothing.

| Claim | Holds when |
| --- | --- |
| Whoever opens an answer has a right to the reward, or there is proof against the host. | most witnesses are honest |
| A sealed answer is never passed over without proof. | at least half are honest |
| Work that was dealt, done and handed in on time is paid, or there is proof. | most are honest |
| Whoever has a seat and keeps asking gets work at least once in as many rounds as it takes to serve every seat, or there is a visible mark on the host. | the host keeps dealing, at most 1,024 seats ask, and they bring back at least half of what they were dealt last |
| A host that follows the rules is never stopped, whatever others stamp, hold back or date back. | most are honest |
| That host can always go on. | most are honest |
| Nobody knows the tests of a Level Field before the programs are locked in. | most are honest |
| An honest witness is never put out of the draw for nothing. | most are honest |
| A program that was opened by the rules is scored, even if the host would rather not. So a Level Field can carry a pot. | most are honest |
| Whoever helps on an order is entitled to its price, or there is proof. Whoever asks never pays without a right answer. | always |
| Nobody in a circle is told one ending while the record shows another, without proof against the closer. | always |

If a host simply disappears, the lines of the honest witnesses are enough to work out what everybody is owed. The same
holds if it hides its page, or a line that the page rests on. Whether it is ever paid is another matter: no rule here can
make somebody pay.

## What does not hold

- **Half is not enough.** With four, six or eight witnesses and exactly half of them honest, a line that all honest ones
  stamped still cannot be passed over. But the other half can hold a round up for good, so that an open answer ends
  neither paid nor proven. They can call a lock late, and show as many stamps for a made-up line as a proof needs. A
  host that waits as it should is not caught out by that, but nobody should rely on it. And they can choose the tests if
  honest witnesses fall asleep after they stamped the list. An odd number does not have this gap. Choose three, or five
  for a large prize.
- **With most witnesses on its side, a host can do almost anything**: pass answers over, or know the tests early. The
  page shows who the witnesses are.
- **One witness asleep and one against you is most of three.** Then an answer that was opened in time can stay unpaid, and
  nothing proves it: the host shows an old line of the honest witness and says it has heard nothing since. The page of
  the problem tells the finder that nobody confirmed the answer. Five witnesses make that much harder.
- **A lying witness can put a mark on an honest host.** It confirms an answer that the host never got. The mark says only
  that this happened. It stops nothing, and nobody can tell from it who is to blame.
- **Games without witnesses** rest on the host's word that a result never came. Use them only among friends.
- **The tests of a Level Field can be nudged.** A bad witness decides whether its own value counts, after it has seen
  the others. See the next section.
- **A tie can be tilted.** Two people with the same best answer share, and the parts go by seat. The lobby counts as one
  seat. So somebody with a seat and a free key can hand in the same answer twice and take two parts of three, not one of
  two. Between two newcomers it is worse: the one with more keys takes nearly all of the lobby's part.
- **Newcomers without a seat** share the lobby with any number of new keys. A witness confirms 1,024 of them in a round,
  and 256 of those get in by lot. So somebody who makes up more than a thousand keys, and is early in every round, can
  keep an honest newcomer out for as long as they like. An invitation by somebody with a seat ends that. The host and
  the witnesses have a seat from the start, so it is enough to know one of them. Checked work in a frontier ends it too,
  and also counts in the sealed games of hosts who trust that frontier. The page of a problem says which place you have
  and how to get a better one.
- **A very full house can keep somebody out.** A page holds 1,024 people. Once 2,048 people have a seat and ask in every
  round, two groups can fill the pages in turn. Somebody who never got onto a page is not remembered as waiting.
- **A host can stop** dealing whenever it likes.
- **A silent person keeps promises set aside.** If you ask for help and the other side names an answer without its
  bytes, or never writes again, nobody can tell whose fault that is, and what you offered stays reserved.
- **A late answer can carry an early date** if its writer was silent since. You still get a right answer for the price.
- **A closer can leave a circle open** by never writing again. Then nothing is cleared and nothing is lost, but the
  promises stay reserved.
- **Somebody who tells two stories** is caught as soon as one person has seen both. Until then, readers of the other
  story may wait for lines that never come.
- **A last round can be called off.** If the lock of the last round comes too late, the answers stay sealed and nobody is
  paid. In any other round they play again.
- **The lots for newcomers can be chosen by those who write last.** They are drawn from what most witnesses write after
  the close, so nobody else can compute them before. But the witness who writes last can try one line after another
  until it likes the draw, and a host can pick which lines a page rests on, in thousands of ways after a few rounds. So
  the lots are fair to newcomers only against people who work with neither.
- **A host who deals late is marked, not stopped.** The mark needs most witnesses to have been awake at that moment. A
  witness who slept proves nothing.
- **A deed for an open request needs a thank-you.** The asker's computer thanks for the answer that came first and holds,
  whatever date it carries. If it never comes back, the helper has no deed to show. A relay that holds the answer back
  and passes on its own copy first gets the thanks. And somebody can still ask and thank their own second key: such a
  deed counts for nothing more than their word.
- **A small change hides a copy.** Whoever hands in a published program again gets no deed for it. Whoever renames one
  variable first does.
- **A keeper can name an answer and never show it.** Nobody can tell whose fault that is, so it counts neither as kept nor
  as missed. The shelf says how many answers never arrived.
- **An owner can get a file kept for nothing**, by asking with the right date and too late, or by never writing again. Two
  late questions in a row end that. A silent owner's file stays for the time that was agreed, because stopping would look
  like having lost it. The limit is what the keeper allows that person to owe them.
- **An owner can make a keeper look bad once.** If a question with an old date turns up only after the whole time of the
  file is over, the file is gone, and nobody can tell that the question came too late. That is one broken promise in the
  keeper's record.
- **A lost file can be hidden.** Whoever answers all questions late breaks no promise, if they fetch the file again or
  never show the bytes. They are not paid either.
- **A host can hide its page, or a line that the page rests on.** Then nobody can check what only that could explain, and
  nobody is blamed for it. It is the same as a host that disappears: the game does not go on. After an hour the page of the
  problem says that the host's last page cannot be checked.
- **Somebody with as many promises can hide a payment.** To see that a promise is covered, you need the diaries of
  everybody who had it before, and there is room for some three thousand people. Whoever was given at least as many
  promises by the same person can fill that room with made-up people. Then a payment looks empty that is not.
- **A witness can write more than a host can pass on.** The host passes on up to 8 MB of what contradictory witnesses wrote
  about a game. If one of them writes more, others may not get to read a list in time. Then the host gets a mark and the
  round is played again.
- **A host can call its own deal late** although it was not, or stay silent about a late one. The first spares a friend's
  seat, the second can cost others theirs for a round. Both leave a mark on the host.
- **A clock can only be compared.** A computer that starts or wakes up writes nothing by itself until another one says the
  same time, or for a minute. If nobody answers in that minute, it trusts its own clock.
- **A found answer is kept in memory until it can be written.** If PopperPad ends before that, the search starts again.

## Holes that were found and closed

Independent reviewers attacked the rules and the program four times. Each hole was acted out, was closed, and has a test
that fails when its rule is taken out again. The new rules are not part of the models above yet.

The first review:

| Hole | What closes it |
| --- | --- |
| The lots that decide which newcomers get in were known when the game opened, so somebody with a few thousand keys could shut one person out for good. | They are drawn from what the witnesses write after the close. |
| A host could show a dealt round late to everybody but a friend. | Witnesses stamp deals. If most of them were there and had not seen it after a quarter of the work time, the host is marked. |
| Whoever wrote hundreds of contradicting lines could make your computer refuse a line that a page rests on. | Such lines are asked for by name and kept apart, and hosts pass on the contradictions their pages rest on. |
| An owner could date a question in time, send it late and so cost a keeper the window. | The keeper answers all the same, which keeps the record clean, and stops after one more window. |
| Copies of a public answer, handed in under many keys, each made a deed that others believed. | Only the answer that was thanked for counts. An exact copy of a program counts for nothing. |
| One stranger with thousands of games or requests made the pages take ten seconds. | Of strangers the lists show a few each and say how many more there are. What strangers write among themselves has a limit in memory. |
| Whoever could forge the first signature could freeze a diary with a line that came first. | With the switch on, lines that the second signature covers take the place of forged ones, and only they count. |
| After a jump of the clock a host dealt the skipped rounds with nobody in them. | Nothing is written by itself until the clock is confirmed. |
| An answer was lost if it was found while nothing could be written, or when strangers crowded out the one who had helped. | It waits until it can be written, and an answer that was thanked for stays. |
| A finished frontier went on with empty rounds until its last date. | Everybody stops when it is finished. |
| A seat never lapsed, so whoever once earned many could take work and bring nothing back. | A seat rests after a round in which fewer than half of its patches came back checked. |

The second review looked at those repairs. **Some of them had opened holes that were worse than what they closed:**

| Hole | What closes it |
| --- | --- |
| A line that a page rests on was fetched alone. A reader without the lines before it saw a page that did not fit, and called an honest host a cheat. | Before anybody is blamed, the reader looks for a gap in the diary the page rests on. While there is one, it asks for the missing line and blames nobody. A page that fits is accepted. |
| An invitation known to few could freeze a game for all witnesses. Whether two people read the same invitations could depend on the order in which lines came. | A page names both lines of every invitation it uses, so they can be asked for, and the order makes no difference. |
| Lines that were asked for by name had no limit, and could fill a disk or keep two computers exchanging for ever. | They are kept apart in memory: 4 MB for a game, 32 MB in all. |
| Four worthless second signatures hid a covered diary, and one forged line could silence the real person for good. | Second signatures that prove nothing are dropped at once. The longest covered diary wins, and with the switch on its owner goes on writing. |
| The clock was checked before game lines only. Second signatures, thanks, answers and results were still written with a wrong date. | Everything that is written without a click waits for the clock. |
| The late deal of a host left no mark if it quoted an old line of a witness. | The mark goes by all lines a reader has. |
| A seat did not rest if a second key did the asking, and one missed night could cost an honest seat for good. | The seat rests, whoever sits on it: one round, then two, four and up to 32, and it is back after one good round. |
| 128 made-up keys used up all confirmations for newcomers. | The first line of every key goes before the second one of any, so that takes more than a thousand keys. |
| Honest hosts were marked for an invitation with an old date, a very full house or a short round, and one lying witness could hold a host up. | Neither the date nor the crowd proves anything any more, and the host goes on once most witnesses have been heard. |
| A place in later rounds could cost one easy patch, or be out of reach, when work in one game counted for another. | Work elsewhere counts in parts of a seat, measured by what a seat costs there. |
| What strangers wrote pushed the owner's own swaps out of memory: a closed circle opened again, an answer got lost, a payment looked empty. | What had to go was read from the disk again. That was not enough, see below. |
| A keeper who stopped was blamed all the same, kept files came back after their time, and an answer given months later mended a broken promise. | After two late questions in a row stopping is no fault. Files are let go for good. How late answers count was changed once more, see below. |
| A copied answer with an older date took the thanks. | Thanks go by what came first. |
| "Quiet pulses" paid 150 units for rows that a better search finds in under two seconds. | It pays thanks only. See [the economics](economics.md#good-causes). |

The third review looked only at the repairs from the second one. **Again the worst holes were in the repairs:**

| Hole | What closes it |
| --- | --- |
| A witness who told a second story long after a round could turn an honest host into a cheat: whether an old deal had come too late, and so who had a seat, was worked out again from all lines a reader has. | The host's own page says it. Nothing that turns up later changes a settled round. |
| An accomplice who hid one line excused a lying host for ever, because nobody was blamed while a line was missing. | A missing line excuses only what it could explain. Whether something was left out follows from the lines that are here. |
| With the switch on, a made-up key with two covered diaries could make a line vanish that a page rests on, or take back a promise without leaving a trace. Two computers with one name did not notice each other any more. | A covered line never leaves. Two covered stories are proof of two stories, as without the switch. |
| More than 64 MB that named the owner pushed their own swaps out of memory again. | Diaries are read whole or not at all, and those that the owner's swaps rest on always. |
| A host passed on the contradictions its pages rest on only once in a game, so a later round could not be read. | It passes on what is new in every round. |
| A question about a kept file that arrived two days late broke the keeper's promise. | A right answer breaks no promise, however late it is, unless the keeper answered a later question first. The file is kept for the time that was agreed. |
| Slow work elsewhere never earned a place, and the page said that it did. | A page names up to 32 settlements for one person, and the page of a problem counts the same way. |
| Nine problems of a stranger that the owner had looked at took the room for lines that their own game needed. | Problems that are only looked at share two places of eight. |
| The shelf said that a file was on its way that the computer had stopped waiting for. | Both ask the same question. |

The fourth review looked only at the repairs from the third one. **They had closed less than they said, and opened three new
holes:**

| Hole | What closes it |
| --- | --- |
| A host could call a right answer wrong, or leave somebody off a list, and name one line that does not exist. Then nobody ever had proof. | Whatever is here is looked at by itself: each answer against what the page says about it, and a short list against those who were in time. |
| A witness told the host one story and others another. Whoever lacked the line that the page named called an honest host a cheat until it came. | Only witnesses whose diaries are here without a gap prove anything. |
| With the switch on, a third covered story took both others away. The switch could also delete a covered diary and keep a forged one that had come first. | Where two covered stories are here, nothing leaves any more. The switch sorts everything in again as if it came now. |
| Answers that no rule ever looks at took the places of those that wait for a check, so the right answer of a stranger was never read. | Whoever was read and has not helped makes room. |
| Somebody with two promises passed them round among made-up people until an honest payment of ten looked empty, and after a restart it did not. | The hands come first through which most promises went. That does not depend on what was read before. |
| A late answer whose bytes a reader did not have counted as a broken promise. | It counts neither way, like one in time. |

## The draw of a Level Field

Every named witness promises a chain of secret values before the game. The host publishes the locked list of programs,
and most witnesses have to stamp it in the first half of the window. Each witness who sees the list shows its value for
the round. All values that count are mixed with the list, and the result picks the tests. A value counts when another
witness confirmed it in time.

So nobody knows the tests before the list is out, and a value that an honest witness has shown cannot be left out. A
witness who works against the others can still decide, after it has seen the honest values, whether to show its own. One
alone has to decide before the programs are opened. Two can confirm each other later, with old dates.

The host can also have a round put off, if it showed the list to too few honest witnesses and its own friends say they
missed it. Nothing is opened in such a round, and everybody sees that it was put off, but the group gets a new draw. It
can do that again in every round that is left.

This is how many outcomes such a group can choose from in one round. The last column is for a whole game:

| Witnesses | Bad ones | Today | If honest witnesses waited for each other | If a missing value stopped the round |
| ---: | ---: | ---: | ---: | ---: |
| 3 | 1 | 3 | 2 | 3 |
| 5 | 1 | 3 | 2 | 3 |
| 5 | 2 | 5 | 4 | 4 |
| 7 | 3 | 9 | 8 | 5 |
| 8 | 3 | 9 | 8 | 5 |

"Waiting for each other" means: an honest witness first wants proof that the list was in time, then one other value in
the first part of the window, two in the second and so on. The model shows that this closes the way to put a round off
after seeing a value. The program does not do it. Waiting for the proof alone would be worse: it can be shown to one
witness at a time in the last second, which leaves 4 outcomes with three witnesses and 17 with five.

The last column is an older rule. It leaves less choice in large groups, but it let a host read the answers and then
stop the round by keeping a value back. Under the rule in use, an opened program is always scored. A witness whose value
did not count is out of later draws. With three or five witnesses the difference is small.

## Rules that looked good and lose

| Without this rule | What happens |
| --- | --- |
| Answers go in sealed | The sponsor reads the answer, cancels the bounty, or hands it in under another key. |
| What a page leaves out is judged by all lines a reader has, and not only by those it quotes | The host quotes old lines and says the answer never came. |
| An unclear lock makes the round wait if somebody has opened | The host reads the answer, makes the lock look unclear and calls the round off. It also works if only the last round is protected. |
| Work goes to whoever has waited longest | A shuffle, a race, or fresh seats that go first can pass one person over for ever. |
| An honest host counts witnesses before it publishes without a line | Waiting for some time instead lets one bad witness make it look guilty later, with an old date. |
| A stamp means "I have the line and its bytes" | Everybody waits for a line that nobody has. |
| A missing value does not stop a draw | The host reads the answers, then keeps its value back. |
| The list has to be out by the middle, and a round needs enough values | The host shows the list to one witness in the last second. Then only its own values count, so it knew the tests all along. |
| Promises in an open order are set aside | They are spent again while the helper works. |
| Nobody has to approve an answer | The other side reads it and says nothing. |
| One named person closes a circle | Members who go by their own clock end up with two different endings. |

## Why work is shared out and paid the way it is

We compared 48 whole designs on one small example: ten laptops, one machine 200 times larger, somebody who only copies,
and everybody free to use many keys. A design is one choice from each of four lists: how to pay, who gets work, whether
answers are open, and whether methods are published. Only four designs pass every check, and publishing the method is a
free choice in both pairs.

| Pay | Work goes to | Answers | A laptop earns | It loses to the large machine | Result |
| --- | --- | --- | ---: | ---: | --- |
| **same price for each checked unit** | **seats in turn** | **sealed** | **4.00** | **0.00** | **passes** |
| a share of one pot | seats in turn | sealed | 4.00 | 2.00 | passes |
| either of these | seats in turn | open | 4.00 | 0.00 or 2.00 | copying pays |
| either of these | keys in turn | any | 4.00 | 0.00 or 2.00 | more keys pay |
| same price for each checked unit | the fastest | any | 0.00 | 4.00 | the small player gets nothing |
| a share of one pot | everybody works | any | 0.28 | 5.71 | 780 of 840 units of work go unpaid |
| more than in proportion | any | any | 1.71 at most | 4.28 or more | teaming up under one key pays |
| the winner takes all | any | any | 0.00 | 6.00 | the small player gets nothing |

In a sealed round for a new record, the best answer takes the whole rise. The tempting alternative pays every answer for
its margin over the next one:

| Scores 9, 7 and 4 above a record of 0 | First | Second | Third | What the first gains with a second key |
| --- | ---: | ---: | ---: | --- |
| **the best answer takes the whole rise** | 9 | 0 | 0 | **nothing** |
| every answer is paid its margin | 2 | 3 | 4 | 3 more, by also handing in a 3 |

## Do it yourself

This takes seconds and needs only Rust:

```bash
cargo run -p popperpad-models -- list
```

```bash
cargo run -p popperpad-models -- designs
```

```bash
cargo test -p popperpad-models
```

With the ZenoFCIS program, its source and Python 3, this solves every game again, checks the certificates with the
separate program, and derives the table that tells people what became of their answer:

```bash
cargo run --release -p popperpad-models -- check PATH/TO/zeno-fcis PATH/TO/zenofcis-source NEW_FOLDER
```

## What this does not show

These are results about small models, and a model leaves out what its author did not think of. The solvers look at up to
eight witnesses. The tests act out every way the sealed games can go for five groups: one honest witness of one, two of
three, three of five, two of four and one of three. The draw is acted out for groups in which at least half are honest,
and the rules for who gets work with up to four others in the queue. A model takes signatures and hashes as unbreakable,
and it assumes that honest witnesses can reach each other within half of the time a round gives them. The games say
nothing about whether a problem is worth solving, or whether two witnesses who seem independent are friends.