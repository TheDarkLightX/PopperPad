# The commons: help science with your computer, and with your friends

PopperPad's commons turns spare computer time into checked results. Your computer works on small pieces of open
problems, you play fair games against others, and you swap help with people you know. There is no account, no coin and
no company in the middle.

```bash
cargo install --path rust/popperpad
```

```bash
popperpad play --demo
```

The demo opens a practice pond in your browser: seven computers played by made-up birds, all on your machine, by the
real rules and with real work. Only the clock runs faster. When you have seen enough, start your own:

```bash
popperpad play
```

## The first five minutes

1. **Solve a puzzle by hand.** It is a small version of what your computer will work on, so you see what counts as an
   answer and why.
2. **Switch on your helper.** Until you do, nothing runs in the background. It starts with one core, stops on battery,
   when the computer gets warm, when memory is short and at night, and shows what it is doing and what that costs in
   electricity. Close the page and it stops.
3. **Get to know somebody.** An invitation link makes both of you known to each other. You share a seat with the person
   you invite until they have earned their own.

## What you can do

| | |
| --- | --- |
| **Frontier** | Everybody checks patches of one large search. Same pay for the same checked work, whoever you are. |
| **Record run** | Send your best answer sealed. When the round closes all answers open, and the best one is paid for how far it moved the record. |
| **Break it** | Somebody claims something. Send a proof or a counterexample. |
| **Level Field** | Send a small program. All programs get the same number of steps on the same instances, drawn after the last one was sealed. Once a round runs, a faster computer changes nothing. |
| **Ask for help** | Ask one person, or anybody, to run a search. Pay with a promise: "I owe you 40 units of work". |
| **Keep a file** | Somebody keeps a locked copy of your file and proves again and again that it is still there. |
| **Close a circle** | Ana owes Ben, Ben owes Cleo, Cleo owes Ana: one click and nobody owes anything. |
| **Prove a theorem** | Post a statement with a bounty, and let people and their AI agents look for the proof. Every computer checks it in milliseconds. [How it works](proofs.md) |
| **Post a problem** | Pick a ready-made one or set your own, name three people as witnesses, and anybody can work on it. |

Everything also works without the page, on a computer without a screen or for a program that acts for you:

```bash
popperpad commons --help
```

`popperpad commons run` helps with the problems you joined until you stop it.

## Who pays, and with what

Promises of computer time are the usual currency between people, and each has a name on it. A host can also name another
unit, for example euros. PopperPad then writes a signed sheet of who is owed what:

```bash
popperpad commons payouts GAME --csv
```

It never holds or moves money. Read [how the economics work](economics.md), including what they do not solve.

## Why you can trust the result without trusting us

Everybody keeps a signed diary, and every computer works out the same result from the same diaries. You can check any
game yourself, offline, long after it ended:

```bash
popperpad commons check GAME
```

It says who is owed what, and names anybody who broke a rule together with the signed lines that prove it.

- An answer that was entered and opened in time is counted, or the host is stopped with proof.
- An honest host is never stopped for what others did.
- Both hold as long as more than half of a game's witnesses are honest and switched on in every round, from its close until
  the results are due. If one of three sleeps through that time and another works with the host, an open answer can go
  unpaid, and nobody can prove it. So pick three people who do not depend on each other and keep a computer on, or
  five for a large prize. With an even number, half of them can hold a round up.
- Whoever has no seat yet is entered only while there is room: 256 people a round, drawn by lot. Made-up keys can crowd
  that. Knowing one person who has a seat is enough to be out of it.

[The fairness models](fairness-models.md) show how these claims were checked, and which attacks remain.
[The architecture](architecture.md) explains the diaries, the exchange and the process that runs the searches.

## Meeting without a server

Anybody can pass lines on for others. A relay can leave something out, but it cannot change or invent anything:

```bash
popperpad commons relay --listen 0.0.0.0:4747
```

```bash
popperpad commons connect http://relay.example:4747
```

No network at all works too. Carry a file:

```bash
popperpad commons export pond.lines
```

```bash
popperpad commons import pond.lines
```

## What your computer runs

Your helper only runs the searches that are built into PopperPad, and programs in [a tiny language](../pocket.md) that has
no way to touch files, the network or the clock. Nothing that somebody sends you is ever run as a native program.

Each search runs in a process of its own at the lowest priority, with limits on time and memory. On Linux it is also
locked out of your files and the network. On a Mac the system offers us no such locks, so there the built-in searches and
the tiny language are the protection. The page lists what really holds a job on your computer. Windows is not supported.

Many computers don't tell their temperature, most ARM boards among them. Then nothing runs until you allow it, and it
runs gently: one core, at most a quarter of the time.

Everything you publish is public and stays public: your key, the name you chose, and what you did in games and swaps. A
file that somebody keeps for you leaves your computer locked. Only your twelve words open it again. Others see how long it
is, and not what it is called.

## Your twelve words

Your key is made on your computer. Nobody can reset it. Write down the twelve words on the page **You**: they bring your
record back on a new computer.
