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

## What holds

"Most" means more than half of the witnesses a game names. An honest witness stamps what it gets in time and writes a
line after every deadline.

| Claim | Holds when |
| --- | --- |
| Whoever opens an answer has a right to the reward, or there is proof against the host. | most witnesses are honest |
| A sealed answer is never passed over without proof. | at least half are honest |
| Work that was dealt, done and handed in on time is paid, or there is proof. | most are honest |
| Whoever has a seat and keeps asking gets work, or a visible mark on the host, again and again. | the host keeps dealing |
| A host that follows the rules is never stopped, whatever others stamp, hold back or date back. | at least half are honest |
| That host can always go on. | most are honest |
| Nobody knows the tests of a Level Field before the programs are locked in. | most are honest |
| A program that was opened by the rules is scored, even if the host would rather not. So a Level Field can carry a pot. | most are honest |
| Whoever helps on an order is entitled to its price, or there is proof. Whoever asks never pays without a right answer. | always |
| Nobody in a circle is told one ending while the record shows another, without proof against the closer. | always |
| A quiet owner costs somebody who keeps a file one window's pay at most. | the keeper stops when told |

If a host simply disappears, the lines of the honest witnesses are enough to work out what everybody is owed. Whether
it is ever paid is another matter: no rule here can make somebody pay.

## What does not hold

- **Half is not enough.** With four, six or eight witnesses, half of them can hold a round up for good, and an answer
  that was opened by then is neither paid nor proven. An odd number does not have this gap. Choose three, or five for a
  large prize.
- **With most witnesses on its side, a host can do almost anything**: pass answers over, or know the tests early. The
  page shows who the witnesses are.
- **Games without witnesses** rest on the host's word that a result never came. Use them only among friends.
- **The tests of a Level Field can be nudged.** A bad witness decides whether its own value counts, after it has seen
  the others. See the next section.
- **Newcomers without a seat** share the lobby with any number of new keys, so they can be out of luck for long. One
  invitation or two checked patches end that.
- **A host can stop** dealing whenever it likes.
- **A silent person keeps promises set aside.** If you ask for help and the other side names an answer without its bytes,
  or never writes again, nobody can tell whose fault that is, and what you offered stays reserved.
- **A late answer can carry an early date** if its writer was silent since. You still get a right answer for the price.
- **A closer can leave a circle open** by never writing again. Then nothing is cleared and nothing is lost, but the
  promises stay reserved.
- **Somebody who tells two stories** is caught as soon as one person has seen both. Until then, readers of the other
  story may wait for lines that never come.

## The draw of a Level Field

Every named witness promises a chain of secret values before the game. Once most witnesses have stamped the locked
list of programs, each shows its value for the round. All values that count are mixed with the list, and the result
picks the tests. A round needs enough values that one of them must come from an honest witness.

A witness who works against the others can still hold its value back, or show it so late that it is unclear whether it
counts. This is how many outcomes such a group can choose from in one round, putting the round off included. The last
column is for a whole game:

| Witnesses | Bad ones | Today | If honest witnesses went step by step | If a missing value stopped the round |
| ---: | ---: | ---: | ---: | ---: |
| 3 | 1 | 5 | 2 | 3 |
| 5 | 1 | 17 | 2 | 3 |
| 5 | 2 | 17 | 4 | 4 |
| 7 | 3 | 65 | 8 | 5 |
| 8 | 3 | 164 | 8 | 5 |

The high numbers in the third column need precise timing: the group shows the proof that the list is in time to each
honest witness alone in the last moment, so that no other honest witness can confirm the value. An honest witness that
waits to see one other value in the first part of the window, two in the second and so on would close this. The model
shows it, and the program does not do it yet.

The last column is an older rule. It leaves less choice in large groups, but it let a host read the answers and then
stop the round by keeping a value back. Under the rule in use, an opened program is always scored. A witness whose value
did not count is out of later draws.

## Rules that looked good and lose

| Without this rule | What happens |
| --- | --- |
| Answers go in sealed | The sponsor reads the answer, cancels the bounty, or hands it in under another key. |
| A page rests on most witnesses, as they were after the deadline | The host quotes old lines and says the answer never came. |
| An unclear lock makes the round wait if somebody has opened | The host reads the answer, makes the lock look unclear and calls the round off. It also works if only the last round is protected. |
| Work goes to whoever has waited longest | A shuffle, a race, or fresh seats that go first can pass one person over for ever. |
| An honest host counts witnesses before it publishes without a line | Waiting for some time instead lets one bad witness make it look guilty later, with an old date. |
| A stamp means "I have the line and its bytes" | Everybody waits for a line that nobody has. |
| A missing value does not stop a draw | The host reads the answers, then keeps its value back. |
| A round needs enough values | The host knows the tests before it locks the list. |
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

One case is left: two people with the same best score share, and somebody with two seats counts twice in such a tie.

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

These are results about small models. The tests act out every way the bounded games can go, but a model leaves out what
its author did not think of. It takes signatures and hashes as unbreakable, and it assumes that honest witnesses can
reach each other within half of the time a round gives them. The games say nothing about whether a problem is worth
solving, or whether two witnesses who seem independent are friends.
