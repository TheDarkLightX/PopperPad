# The economics of the commons

PopperPad's commons lets people give each other computer time, check each other's results and play games that solve
open problems. This page says who can earn what, why the rules are what they are, and what they do not achieve.

The rules live in `rust/popperpad-commons`. The proofs are in
[`formal/commons`](../../formal/commons/README.md), the game models in
[fairness-models.md](fairness-models.md).

## There is no coin

Three things are counted, and none can be turned into another.

| What | Comes from | Can it be given away? | What it changes |
| --- | --- | --- | --- |
| **Promises** of computer time | somebody promises you work, or a host owes you for checked work | yes, like an IOU | who works for whom next |
| **Track record** | checked work, kept files, promises kept | no | whom a reader decides to trust |
| **Experience** | first times, milestones that double, weeks in which you helped | no | looks and a few harder tools |

A promise always has a name on it: "Ana owes the holder 40 units of work". It is worth as much as Ana's word. Nobody
issues a currency, nothing is pre-mined, and there is no price to bet on. That removes the prize that made older
systems worth attacking.

A host who wants to pay real money can: the game names any unit, for example `USD-cents`, and PopperPad prints a
signed sheet of who is owed what, with the evidence. Moving the money happens elsewhere. PopperPad never holds it.

## The limit that shapes everything

Keys are free, so one person can be a thousand people. This gives a hard limit, proved as `no_discount_for_size` in
`formal/commons/Commons/Pay.lean`:

> If splitting into many keys never pays, then no rule can pay a bigger player a lower rate.

So "make big computers earn less per unit" cannot be done without checking who people are. Anybody who promises it has
either not looked or keeps a list of identities. What can be done is this:

1. **A big computer earns more only by doing more good.** Pay is the same for every checked unit, whoever did it and
   however fast. `linear_iff` proves that this is the only rule that neither splitting nor pooling can change.
2. **A big computer cannot crowd the small one out at once.** Work is dealt out in turns, one patch per seat per pass. A
   seat is earned with checked work, or shared with the person who invited you, or it is one of a few lobby seats that
   all newcomers share. Ten thousand new keys get what the lobby gets. If there are more seats than patches, whoever
   has waited longest is next. But a big computer that works under many keys collects seats while it works, and each new
   seat makes everybody's part smaller. While keys are free, no rule can prevent that. So a seat
   costs as much checked work as one lobby seat can be dealt in a whole round, a quarter of what the game deals out.
3. **Speed inside a round is worth nothing.** Results count if they arrive before the deadline.
4. **Knowing first is worth nothing for long.** Answers go in sealed and open together. After each round they are
   public, so the next round starts from the best one for everybody.
5. **In a level field, computing power does not help while a round runs.** People send programs, not answers. Every
   program gets the same number of steps on instances drawn after the last program was sealed. Before that, a fast
   computer still helps to find and tune a program.

## The games

| Game | You do | You earn |
| --- | --- | --- |
| Frontier (`sweep`) | check patches of a large search | the posted rate for each checked unit |
| Record run (`relay`) | send your best answer, sealed | the price of the distance the best answer moves the record |
| Break it (`duel`) | send a proof or a counterexample, sealed | the pot, shared by seat between the valid answers of the first round that has one |
| Level Field (`field`) | write a program | the pot, for the best program of each round, or standing if there is none |
| Lend a hand (`order`) | do one job for one person | a promise, or thanks |
| Shelf (`keep`) | keep a file for somebody | a promise for every window in which you showed it, or in which nobody asked |

### Why the best answer takes the whole rise

It is tempting to pay the runner-up as well. Whatever the runner-up gets, the winner can take under a second key by
handing in a slightly worse copy of the winning answer. So only the best answer of a round is paid, for how far it moves
the record. Over the whole game the payments add up to the price of the distance covered (`Relay.lean`), so cutting an
answer into small steps gains nothing either.

A record run still favours whoever can search most. It is the right game when the answer matters more than who finds it,
and the page says so. Where fairness between players matters more, host a frontier or a level field. Both can carry a
pot: once a program was opened by the rules it is always scored, so a host cannot read the answers and call the round
off ([fairness models](fairness-models.md)).

Equal bests share by seat. All newcomers without a seat have one part together, and inside that part one person with many
keys can take nearly all of it. In a Break it that nobody has a seat in, that is the whole pot, as soon as two people
send a valid answer in the same round. While keys are free, no way to divide a tie among strangers is safe. Giving
newcomers nothing would close the gap and shut out the people we want most, so it stays open. A host who minds can name
other hosts whose checked work gives a seat, or invite the people who should have one.

## A market for proofs and counterexamples

Somebody has a claim and wants to know whether it holds. They post it as Break it, with the check that decides it and a
bounty. People and their AI agents search. Whoever finds a counterexample, or a proof, sends it sealed. When the round
closes the answers open, every reader's computer runs the check again, and the bounty is owed.

- **A search costs a lot and a check costs almost nothing.** That is why this needs no referee, and no zero-knowledge
  proof either: everybody can afford to look at the answer itself.
- **The seal protects the finder.** It names the game, the round and the finder, so nobody can copy an answer that is on
  its way or hand it in as their own. It rests on SHA-256 alone.
- **A race would go to the fastest machine**, so there is none inside a round. Valid answers of the same round share.
- **"First proof wins" still pays whoever has the best model.** If a small player should have a fair share, cut the
  theorem into lemmas. Dealt out as a Frontier, every lemma pays the same and goes round in turns. As a Record run, the
  score is the number of lemmas proved, and everybody starts the next round from the best set so far.
- **The bounty is a signed promise.** Nothing holds the money. Everybody can prove that it is owed and see whether it was
  paid. A payment that cannot be refused needs an outside escrow, which PopperPad does not have.

## Lending and barter

Credit between strangers fails when it costs nothing to start over with a new name. The rule is that you only extend
credit against work that was already done for you: **at most a tenth of the checked work somebody has done for you may
hang on their word**. That counts the promises of theirs you hold, requests you said yes to, and work whose payment
vanished because somebody signed two stories. If somebody pays with another person's promises, both need that much room.
Somebody new starts at zero and goes first. Above the limit your computer does nothing unless you say that you go first,
and then you can lose all of that work. `loss_bound` in `Credit.lean` proves the limit for a simplified model. A game that
pays in the promises of its host is a loan to the host, and there you judge for yourself.

Promises can be passed on, given as a gift, or cancelled in a circle: if Ana owes Ben, Ben owes Cleo and Cleo owes Ana,
all three debts can end together. Nobody's position changes (`Circles.lean`). One named person closes a circle, and
saying both yes and no is a signed contradiction that everybody can see.

For every issuer, what holders have, plus what is set aside for open orders, plus what was worked off, equals what was
issued. The tests check this after random histories, and `conservation` proves it.

## Keeping files

The keeper is asked for 20 random pieces of the file, each time different. A keeper who lost a tenth of the file passes
one such question 12 times in 100, and three in a row less than twice in 1,000. A keeper who lost one piece in a hundred
passes a month of daily questions with a chance below 1 in 400 (`Audit.lean`). Losing a few bytes goes unnoticed for
long, so files should be cut with spare pieces before they are handed out.

A keeper earns a promise for every window in which they answered the question. A window without a question counts too,
unless the last question before it failed. A right answer shows that the keeper could get the pieces, not that they are on
the keeper's own disk.

A question that was missed is one broken promise, however many follow. But a question can have the right date and arrive
late, and only the keeper knows that. So a right answer that comes late is not paid, and it is no broken promise either,
as long as the keeper has not answered a later question before. Whoever did that saw the earlier one too, and has one
more window. The same holds for a late answer whose bytes are not here, because nobody can tell whether it is right.

The keeper keeps the file for as long as was agreed, also when its owner is silent. Those windows are paid as soon as the
owner writes again. If the owner never does, or puts late questions into them, they are not paid, and the keeper has lent
up to 64 MB for nothing. After two questions in a row that arrived too late the keeper's computer stops, without blame. An
answer that is only named, and whose bytes never come, counts neither way, and the shelf shows how many there were.

## Good causes

The games fit best where checking is cheap and the answer is wanted: covering arrays (shorter test lists for devices and
software), matrix multiplication schemes, low-echo signals, error-correcting codes, theorems and counterexamples. Each
family says plainly whether it is open science, useful, or practice.

**What a frontier can pay for.** Pay for a patch has to match its work, or the first computer to see it takes the money for
nothing. And everybody checks every patch, so checking has to cost far less than finding. None of the ready-made frontiers
meets both, so they pay thanks and no units:

- *Test lists* and *three fractions*: their patches take well under a second.
- *Quiet pulses* (`quiet-rows`): each patch asks for a row of 128 signs that begins in its own way and has a weak echo.
  Checking one takes microseconds. We searched 72 of them to the end with our own search, in 172 core-seconds on average,
  and first set the pay at 150 units a row. Then a reviewer looked only at rows whose second half nearly mirrors the
  first, and had 43 of 100 paid rows in 67 core-seconds: 1.6 seconds each. The pay would have gone to whoever knows that.

The second case is the common one. A search is as cheap as the best idea anybody has for it, and nobody can prove that
there is no better one. So a host who promises units for a patch pays for the result, whatever it cost somebody, and
should promise only what the result is worth to them. The 172 seconds are those of the search that comes with PopperPad.
Anybody can repeat that, for these settings or their own:

```bash
cd rust && cargo run --release -p popperpad-kernels --example patch_time -- labs-starts \
    '{"length":128,"energy":1364,"given":17,"salt":1}' 32 900 4
```

PopperPad does not multiply pay by a "usefulness" score. Other networks tried, and the label was gamed. The host says
what an answer is worth by paying for it, and the page shows the cause.

## Standing

- Experience comes from doing something for the first time, from milestones at 1, 2, 4, 8 and so on, and from weeks in
  which you helped. The number of weeks only rises. There is no streak to lose.
- A track record is computed by each reader from the public lines, per kind of work, with who asked for it. Work that
  somebody posted for themselves counts for nobody else, as long as both used the same key. Of many answers to an open
  request only the one that was thanked for counts, and an exact copy of a public program counts for nothing.
- Neither changes pay, seats or the odds of anything. The board shows a few people above you and a few below.

## What older systems taught

| What happened | What PopperPad does |
| --- | --- |
| Steem weighted votes by holdings and paid more than in proportion. In one study a sixth of all transfers looked like bought votes. | Nobody votes on pay or truth. A program checks. |
| Paying early voters filled the first seconds with bots. | No payment depends on when something arrived inside a round. |
| An elected board of twenty was replaced within an hour by one large holder. | There is no board. Every reader applies the rules alone, and nobody can change them for others. |
| Consensus rounds in small groups pay for guessing the majority. | Groups are for company, not for pay. |
| Referral rewards go to whoever invites their own second key. | An invitation shares a seat. It earns nothing. |
| Storage networks paid extra for "useful" data and drew fake customers. | The person who wants a file kept pays for it. |
| Machine-checked proof bounties were often correct and beside the point. | A host can only be as precise as the question. The page shows the exact check before anybody starts. |

## What this does not solve

- **Record runs favour power.** See above.
- **Help cannot be seen.** In a level field somebody can still write a better program because they had better help or
  earlier access to it. Published programs after each round shorten that lead. They do not remove it.
- **Sealed games rest on their witnesses.** More than half of the named witnesses have to be honest and awake now and
  then. If most of them work with the host, an answer can be passed over. The page shows who they are.
- **A promise is a promise.** If somebody never pays, the record shows it, and that is all that happens.
- **Newcomers share little.** With many of them, a lobby seat can go to somebody else for a while. Knowing the host, a
  witness or anybody else with a seat ends that, and so do a few checked patches.
