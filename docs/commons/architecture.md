# How the commons is built

```
 page in the browser ──(this computer only)── popperpad-play
                                               │  engine: reads lines, publishes what is due
                                               │  desk:   what the page sees, what its buttons do
             ┌─────────────────────────────────┼──────────────────────────────┐
       popperpad-helper                 popperpad-commons               popperpad-net
  one locked-down child process   the rules, as pure functions    keys, store, exchange, relay
  for each search                              │                              │
             │                                 │                     other computers and relays
       popperpad-kernels ── popperpad-pocket   │
   problems, checks, searches   programs that  │
                                strangers send ┘
```

## Lines and pages

Every person has one numbered feed of signed lines. A line names the one before it, so a feed cannot be changed
afterwards, and two different lines with one number prove for good that a key told two stories. Longer things (answers,
the list of a round) travel as files named by their hash.

Lines and files prove themselves, so it does not matter who hands them over: a relay, a friend's computer, or a USB
stick. **There is no server that has to be trusted, and no shared chain that everybody has to agree on.** Every reader
computes every game from the lines it has. Two readers with the same lines always get the same result, and a reader who
lacks something says "I am missing this" instead of guessing.

## Who does what in a game

- The **host** announces the rules in one line. They cannot change later. The host deals the work, or publishes the list
  of sealed answers, and settles each round. Each of these pages is only a claim: every reader computes it again and
  stops following a host whose page differs.
- **Players** ask, answer, seal and open in their own feeds.
- **Witnesses** are up to eight people named in the rules. They stamp what they see arrive and write something after
  each deadline. A host may only say "this did not arrive" on the word of more than half of them. Two such halves always
  share a person, so with an honest majority nothing that arrived in time can be passed over, and an honest host never
  has to wait for the one witness who is asleep.
- **Relays** pass lines on. They can delay or drop them, and cannot change them. Anybody can run one with
  `popperpad commons relay`, and using two makes dropping useless.

For a level field the instances have to be drawn after all programs are sealed, by nobody in particular. Each witness
pledges the end of a hash chain before the game opens and drops one value in each round. One honest witness is enough to
make the draw unknown until then.

## A round of sealed answers

```
 answers go in sealed │ witnesses confirm the list │ everyone opens │ settled when most witnesses have been heard
                    close                        drop              due
```

An answer is sealed as the hash of game, round, player, answer and a secret number, so a copied seal is useless to
anybody else. Players open once most witnesses have confirmed the list. If the list came too late or a draw failed, the
round is repeated with the same sealed answers and takes no new ones.

## The engine

The engine writes nothing that does not follow from the store. After a crash it looks at the lines and goes on. Secrets
that would be needed later (the number behind a seal, the chain behind a draw) are derived from the key, and a sealed
answer is saved in the same transaction as its seal.

Everything the helper finds is checked again before it is published. Everything that arrives from others is checked
before it counts.

Checking a stranger's answer can mean running a stranger's program, so three things keep it from holding anybody up:

- One check may take at most 20 million steps, about a third of a second in the worst case we could build.
- New checks get a tenth of a second in each turn, and the rest waits for the next one. An answer that waits counts as
  one whose bytes have not arrived, so nothing is concluded from it and nobody is blamed. Between long turns the engine
  rests as long as it worked. Results are kept, so nothing is checked twice.
- Swaps between two strangers are not checked at all, and games you only looked at are checked while the page is open.

The helper's off switch, the battery and the temperature are watched by a thread of their own, so stopping never waits
for a check.

## Programs from strangers

Checkers and contest entries are written in Pocket, a small language that can count, compare and use lists. It has no
files, no network and no clock, and every step has a fixed price. The same program gives the same result and uses the
same number of steps on every computer. See [../pocket.md](../pocket.md).

Searches run in a child process with no network, no files, a fixed amount of memory and the lowest priority. It never
sees the key.

## The page

The page is served to this computer only, on an address nobody else can reach. It needs a key that only the program that
started it knows. It loads nothing from the internet.

## What is not there

- **Finding strangers.** Somebody has to give you an address first: a friend's link, or a relay's address. There is no
  public relay run by the project.
- **Hiding who you are.** Lines are public and signed. A key is a made-up name, but everything it does is linked.
- **Erasing.** What has been passed on can't be taken back.
