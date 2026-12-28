# Proof games

Somebody posts a statement, people and their programs look for a proof, and every reader's computer checks each proof in
milliseconds. The language is [Metamath](https://us.metamath.org), and the library is the main part of its public
collection set.mm: 31,389 theorems, from the axioms of logic and set theory on.

## Settings

```json
{"library": "set.mm@b8eaa8cb3509", "upto": "ax-3", "more": "", "beat": 0,
 "goals": [{"name": "chain", "given": ["|- ( ps -> ch )", "|- ph", "|- ( ph -> ps )"], "show": "|- ch", "apart": []}]}
```

- `upto` hides everything in the library after the named statement. Empty shows all of it.
- `more` has the host's own constants, variables and axioms as Metamath text. Everybody is told when a proof uses them.
- `apart` lists pairs of variables, `["x", "y"]`, whose values share no variable. Variables that occur only inside a proof
  need no entry.
- `beat` is the number of proofs to beat in a relay, and 0 elsewhere.

A goal that the visible library states already, up to the names of variables, is refused, and so is one that makes no
sense as a formula.

## Kinds of games

- **Help or barter:** one goal, or a few.
- **Break it:** a claim, or a claim and its denial (the same with `-.` in front). A proof of either settles it.
- **Dealt pieces:** one goal is one piece. Piece 3 may use goals 0 to 2 as if they were proved, because they are the
  pieces of others. So the whole plan holds only when every piece is done, and the picture of an answer says so.
- **Relay:** the score is the number of goals proved beyond `beat`.

## Answers

```json
{"lemmas": [], "proofs": [[0, "( ax-mp ) BCABEFGDG"]]}
```

A lemma is `{"name", "given", "show", "apart", "proof"}`. Lemmas come first and use only what stands before them, then come
proofs of goals. Programs need not write this form. They write Metamath text, and it is turned into the answer:

```text
${
  chain.1 $e |- ( ps -> ch ) $.
  chain.2 $e |- ph $.
  chain.3 $e |- ( ph -> ps ) $.
  chain $p |- ch $= wps wch wph wps chain.2 chain.3 ax-mp chain.1 ax-mp $.
$}
```

If a step is wrong, the message names it, what it needs and what was on the stack.

## What you trust

- The checker, `popperpad-kernels/src/proof/checker.rs`, and the reading of settings and answers around it.
- The axioms of set.mm, and those of the host if there are any. The picture of an answer lists both.
- That the library is what set.mm proves. You need not believe it: `popperpad-kernels/examples/set_mm.rs` says how to
  download set.mm, checks every one of its proofs, and builds the library again, byte for byte.

A finder is protected by sealing: the answer is sealed first and opened later, so nobody can copy it in time. A
zero-knowledge proof would only be needed to sell a proof without ever showing it, and here proofs are meant to be read.

## What is weak

- A right proof of a badly written statement is still right. Read the goal, not only its title.
- That nobody finds a proof shows nothing.
- The search that comes with the program only tries truth tables. It proves small goals of plain logic and nothing about
  sets, numbers, "for all" or "there is". Everything else needs a person or a better program.
- An answer has at most 256 KiB, and very large proofs are refused, at the same step on every computer.
