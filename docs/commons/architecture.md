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

## Lines that keep others in the picture

- **`thanks`** names the answer that helped with a request to anybody. An answer is public as soon as it is there, and
  everybody can hand in a copy. The asker's computer writes this line by itself for the first answer that holds.
- **`copies`** carries the lines of somebody who told two stories, as far as a host's pages rest on them. A reader who
  refused them for lack of room finds them there.

Whatever a page names and a reader lacks is asked for by name. Such lines are kept apart from the diaries, in memory and
only as long as a game needs them: 4 MB for one game and 32 MB in all. They cannot crowd anything out, and nobody can fill
a disk with them.

A page is right or wrong only in the light of the lines it rests on. So before a reader blames anybody, it follows those
diaries backwards. If a line is missing, it says so, asks for it and blames nobody. A page also names both lines of every
invitation it uses, one from each side, because otherwise a reader could not know what to ask for.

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

A signed date cannot be taken back, so a computer that starts, wakes up or finds its clock changed writes nothing by
itself at first. That holds for everything that goes out without a click: pages, stamps, results, answers, thanks and second
signatures. Computers tell each other the time when they exchange lines. When another one says the same, or after a
minute, it goes on. If they differ, it waits five minutes, and the page asks its owner to look at the clock.

What strangers write about swaps among themselves takes up to 32 MB of memory, and what they write to or about people you
know up to 64 MB more. The oldest goes first. If any of it matters later, because its author becomes a friend or a payment
rests on it, it is read from the disk again.

People who are only named in a problem you looked at keep a place on your disk as long as you follow it, and no longer.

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

## Quantum computers

A large quantum computer, which nobody has yet, could compute an Ed25519 private key from the public one. Whoever has
one could write lines in other people's names. By using an old number again they could also make an honest person look
like somebody who told two stories. Seals, draws and the names of files rest on SHA-256 alone and would hold.

A name cannot be changed later, so names are ready for that day now:

- **A name is the hash of two public keys.** One is Ed25519 and signs every line. The other is SLH-DSA-SHA2-128s, the
  most cautious of the new standards (FIPS 205), because it rests on SHA-256 alone too. Both follow from the twelve
  words. Every line carries both public keys, so it can still be checked alone.
- **A line of the kind `bind` carries a signature by the second key** over the feed, the number and the hash of the
  line before it. Each line names the one before, so this one signature holds for everything said until then. To
  relays and stores it is a line like any other.
- **Every reader has a switch, "Ask for the second signature".** While it is off, `bind` lines change nothing. With it on,
  only covered lines count in games and swaps, and two stories are no longer held against anybody, because whoever broke
  the first key can make them up. Somebody who broke it can still write lines, but nobody with the switch on listens to
  them, and the honest person goes on under the same name.

A computer writes a `bind` once a week if it wrote anything, or as soon as 256 kB of its lines are not covered. While
its own switch is on it writes one before an exchange, at most every five minutes. The second signature vouches for
every line before it. A name that never wrote one has nothing left when the switch goes on, until its owner comes back
and writes one.

It costs 138 bytes in every line, and about 11 kB, half a second of one processor core to sign and a third of a
millisecond to check for each `bind`.

What this does not do:

- **Lines after the last `bind` are not protected.** They may be forged, and their author may also leave them uncovered
  on purpose and deny them later. Once the switch is on, wait for the `bind` before you rely on a line.
- **The switch forgives.** Two stories stop counting as proof, even if they were told long before anybody could break a
  key. So it should stay off until there is a reason. The lines themselves hold enough to tell a real double story, with
  both sides covered, from a forged one (`Cover::proves`), but the store does not keep all of them yet.
- **It does not keep a forger from being a nuisance.** With the switch on, a covered diary takes the place of a forged one,
  and forged lines do not stop its owner from writing. That works while at most about a megabyte of lines lies between
  two second signatures. With the switch off, a forged line makes a person's own computer stop and ask who else is
  writing.
- **Nothing here is secret.** Lines are public, and many relays are reached over plain http. What travels proves itself,
  so there is no recorded traffic that a later computer could open. There are no zero-knowledge proofs built on
  pairings either, which would fall together with Ed25519.
- **The code behind the second signature has not been audited.** It passes the official test vectors of NIST. A mistake
  in it could not let anybody in by itself, because every line needs its Ed25519 signature as well.

## What is not there

- **Finding strangers.** Somebody has to give you an address first: a friend's link, or a relay's address. There is no
  public relay run by the project.
- **Endless room.** A relay with the usual 2 GB keeps up to 16 MB of a stranger's diary. That is many years of games and
  swaps, and then it ends unless the relay's owner knows that person.
- **Hiding who you are.** Lines are public and signed. A key is a made-up name, but everything it does is linked.
- **Erasing.** What has been passed on can't be taken back.
