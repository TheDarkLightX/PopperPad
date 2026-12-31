# Pocket: small programs for strangers

Pocket is the language for programs that people send each other in PopperPad. A
program can check answers to a task you made up, play a Level Field contest, or work
through a sweep. It looks like Python and does what Python does, with less in it: the
only values are whole numbers and lists. A program sees what it is given and gives one
value back. It cannot read files, use the network, look at the clock or see the
computer, because the language has no words for any of that.

The same program with the same values gives the same result and uses the same number of
steps on every computer. That is what makes a contest fair and an answer checkable by
everyone.

## A program

```python
# Is this a list of different numbers with this sum?

def main(numbers, total):
    assert len(set(numbers)) == len(numbers), "a number appears twice"
    return sum(numbers) == total
```

`main` runs. Its values are the ones the task describes, here an answer and a number.
What it returns is the result: for a check, usually the number of units that are right
or the score. If an `assert` fails, the program stops and the text tells why. A text
can stand nowhere else.

## What there is

- Numbers from -9223372036854775808 to 9223372036854775807. A result that does not fit
  stops the program. There are no fractions: count in thousandths. `True` and `False`
  are 1 and 0.
- Lists, also inside each other. As in Python, `b = a` gives a list a second name and
  makes no copy.
- `+ - * // % **`, `& | ^ ~ << >>`, `== != < <= > >=` also in chains, `in`, `not in`,
  `and`, `or`, `not`, `a if test else b`
- `xs[i]`, `xs[-1]`, `xs[from:to:step]`, `[x * x for x in xs if x > 2]`
- `=`, `a, b = b, a`, `+=` and so on, `if`, `elif`, `else`, `while`, `for`, `break`,
  `continue`, `return`, `pass`, `assert`
- your own functions with `def`, in any order. They may call themselves, up to 1,000
  calls deep.
- `len range list sorted set reversed enumerate zip sum min max any all abs int bool
  divmod pow(a, b, m)`
- `xs.append(x) pop() pop(i) insert(i, x) extend(ys) sort() reverse() clear() copy()
  index(x) count(x)`
- `gcd(a, b)`, `isqrt(n)` (the root, rounded down), `popcount(n)` (ones in binary),
  `bit_length(n)`, `mulmod(a, b, m)` (`a * b % m`, exact even if `a * b` does not fit)
- `mix(n)`: a number from 0 up that looks random but is always the same for the same
  `n`. For a search, count up and use `mix(seed + i) % size`.

## Where it differs from Python

- A function without `return` gives 0, because there is no `None`.
- `range`, `zip`, `enumerate` and `reversed` give lists. `set(xs)` is the sorted list
  without repeats, so it has an order and no `add`.
- Inside a list, a number comes before any list. So lists of both can be sorted.
- `sum`, `min`, `max`, `any` and `all` of `[... for ...]` do not make the list, and
  `any` and `all` stop at the first answer.
- There are no imports, classes, strings, tables, sets with `{ }`, exceptions,
  generators, default values or types. If you write one, you are told the line and what
  to write instead.

## Steps

Everything costs steps, and a run has a limit. When it is used up, the program stops
without a result.

| What | Steps |
| --- | --- |
| each line that runs, each look for the next turn of a loop | 1 |
| an operation, a comparison, reading or writing an item, `and`, `or`, `not`, a choice | 1 |
| `//` and `%` | 3 |
| `**` | 8 |
| calling your own function | 5, and 1 for each name in it |
| setting several names at once | 1 for each |
| a new list | 16, and 1 for each item |
| going through a list in one go: `sum`, `max`, `in`, `index`, `reverse`, `==` | 1 for each item |
| opening a list to compare it, to sort it, to bring it in or to give it back | 4 |
| sorting `n` items | `n` times the binary digits of `n`; items inside the items count too |
| `insert` and `pop(i)` | 1 for every 4 items that move |
| `mix` 3, `mulmod` 8, `isqrt` 20, `gcd` 60 | |
| `pow(a, b, m)` | 8, and 16 for each binary digit of `b` |

An operation pays before it works. A comparison of lists stops at the first difference
but pays for the shorter list. The exact rules are in
`rust/popperpad-pocket/src/price.rs`.

A step takes 1 to 3 nanoseconds in most programs, on a computer with 2 GHz. The slowest
programs we know jump from one short list to the next, all over the memory, so that the
computer waits at every step. How long it waits depends on how much memory they have:

| Cells | Nanoseconds for the slowest step we know |
| --- | --- |
| 32,768 | 13 to 16 |
| 1,048,576 | 60 to 200 |

## What a check may use

Everybody who reads a game runs its checks, so the rules keep them short even if
somebody writes them to be slow:

- A check, a program that makes cases and a contest entry get at most 32,768 cells and
  20 million steps for each run. That is 0.05 seconds for most programs, and a third of a
  second for the slowest we know.
- In a contest, all cases of one entry together get at most 120 million steps: cases
  times the steps for playing plus twice the steps for marking, because making a case may
  take as many. That is two seconds for the slowest programs we know.
- A search is not run by readers but by whoever wants to help, in a locked process that
  can be stopped at any time. It may have 1,048,576 cells and take days.

## Memory

Memory is counted in cells: 4 for a list and 1 for each item. Lists that nothing uses
any more are cleared away, at the start of a turn of a loop or of a call, once the count
is more than twice what was in use the last time plus 4,096. So a program that makes
many short-lived lists needs a limit of twice what it keeps, plus 5,000 cells. A cell
takes 16 bytes.

## Other limits

- A program has at most 64 kilobytes in its stored form, 100 functions, and 16 values
  for each function.
- A function has up to 250 places for its names and the values it is working on.
- At most 20 blocks and 60 expressions inside each other.
- Lists that are compared, sorted, brought in or given back can be 64 deep.

## How it travels

What is signed, sent and compared is not the text but the tree of the program: the steps
without comments, spaces and other spelling. PopperPad prints every tree as readable
text, with the names its author chose, so you can read a program before you run it, change
it and send your own version. That text always gives the same tree again.
Comments do not travel. Say what a program is for in the text of the game.

## Examples

`rust/popperpad-pocket/programs` has four to start from: a check of a stretch of
Lemoine's conjecture for a sweep, a colouring of graphs, a search for quiet sequences,
and a check of sorting networks.
