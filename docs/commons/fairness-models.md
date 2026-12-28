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
| Whoever has a seat and keeps asking gets work at least once in as many rounds as it takes to serve every seat, or there is a visible mark on the host. | the host keeps dealing, and at most 1,024 seats ask |
| A host that follows the rules is never stopped, whatever others stamp, hold back or date back. | most are honest |
| That host can always go on. | most are honest |
| Nobody knows the tests of a Level Field before the programs are locked in. | most are honest |
| An honest witness is never put out of the draw for nothing. | most are honest |
| A program that was opened by the rules is scored, even if the host would rather not. So a Level Field can carry a pot. | most are honest |
| Whoever helps on an order is entitled to its price, or there is proof. Whoever asks never pays without a right answer. | always |
| Nobody in a circle is told one ending while the record shows another, without proof against the closer. | always |
| A quiet owner costs somebody who keeps a file one window's pay at most. | the keeper stops when told |

If a host simply disappears, the lines of the honest witnesses are enough to work out what everybody is owed. Whether
it is ever paid is another matter: no rule here can make somebody pay.

## What does not hold

- **Half is not enough.** With four, six or eight witnesses and exactly half of them honest, a line that all honest ones
  stamped still cannot be passed over. But the other half can hold a round up for good, so that an open answer ends
  neither paid nor proven. They can call a lock late, and show as many stamps for a made-up line as a proof needs. A
  host that waits as it should is not caught out by that, but nobody should rely on it. And they can choose the tests if
  honest witnesses fall asleep after they stamped the list. An odd number does not have this gap. Choose three, or five
  for a large prize.
- **With most witnesses on its side, a host can do almost anything**: pass answers over, or know the tests early. The
  page shows who the witnesses are.
- **Games without witnesses** rest on the host's word that a result never came. Use them only among friends.
- **The tests of a Level Field can be nudged.** A bad witness decides whether its own value counts, after it has seen
  the others. See the next section.
- **A tie can be tilted.** Two people with the same best answer share, and the parts go by seat. The lobby counts as one
  seat. So somebody with a seat and a free key can hand in the same answer twice and take two parts of three, not one of
  two. Between two newcomers it is worse: the one with more keys takes nearly all of the lobby's part.
- **Newcomers without a seat** share the lobby with any number of new keys, so they can be out of luck for long. An
  invitation by somebody with a seat ends that, and so does checked work in a frontier. In a Break it nobody earns a seat
  before the pot is paid.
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

## Known holes, not closed yet

A review by an independent attacker found these. Each was acted out, and each can be closed without changing the format of
lines.

- **Places for newcomers in sealed games can be computed in advance.** The lots that decide who gets in when more than 256
  newcomers come are known when the game opens. Somebody who tries a few thousand keys can fill every place ahead of one
  chosen newcomer in every round. The plan is to draw the lots from what the witnesses write after the close.
- **A host can show a dealt round late** to everybody but a friend. The others have no time to work, and there is no mark.
  The plan is that witnesses stamp deals as they stamp lists of answers.
- **A reader can be blinded.** Somebody who writes hundreds of contradicting lines under one key can fill the space that
  your computer keeps for such a key. If the page of a host then names a line of that key which your computer refused, it
  cannot read the game. The plan is that lines named by a page always find room.
- **A keeper can be asked too late.** An owner who dates a question in time and sends it after the window costs the keeper
  that window, and nobody else can tell. The plan is that the keeper notes when a question came and stops.
- **A record can be padded with copies.** Somebody can hand in an answer that is already public under many keys, and each
  of them has a deed that others believe. The plan is that only an answer the asker thanked for counts.
- **Pages can be made slow.** One stranger with a few thousand games or requests makes the lists of problems and swaps take
  ten seconds and more, and what strangers write about swaps stays in memory until PopperPad ends. Both need limits.
- **A forged line that comes first stays.** Every line can need a second signature, but your computer still keeps the first
  of two lines that contradict each other. Whoever can forge the first signature can freeze a diary that way. This matters
  once such computers exist.
- **A wrong clock still harms a host.** After a jump of the clock a host waits until it has heard from others. If that
  happens before the clock is right again, it deals the rounds of the skipped time without anybody in them.
- **An answer can be lost.** If it is found while nothing can be written, for example because the disk is full, the search
  starts again. And an answer from a stranger to an open request can be dropped again when strangers fill their space.
- **An open answer can stay unpaid** when one of three witnesses sleeps and another one works against the finder.
- **A finished frontier goes on talking.** People ask, witnesses stamp and the host deals empty rounds until the last round
  of the game is over. It costs space, not money.
- **A seat never lapses**, so a large computer that works under many keys keeps the seats it once earned.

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