# What is proved about the commons

The rules in `rust/popperpad-commons/src` are small functions of whole numbers and of signed lines. These files write
the ones that decide who gets what down in Lean, and prove what people rely on. Lean 4.30.0 and Mathlib v4.30.0 check
them.

    lake exe cache get && lake build                        # in this directory
    python3 tools/check_commons_proofs.py PATH_TO_MATHLIB   # from the root: a stricter check, see its first lines

**Nothing here is a proof about the Rust program itself.** The link is a file of examples. `vectors.json` holds 2,765
rows that Lean worked out from these definitions, and two Rust tests check that the program gives the same answers:

| In Lean | In Rust | Compared on |
|---|---|---|
| `Lanes.level`, `Lanes.fill`, `Lanes.deal` | `seats.rs`: `level`, `deal` | 1,290 tables with one key on each seat, 300 whole deals with shared seats, the lobby and seats that waited for different times |
| `Lanes.after`, one round after the other | `rounds.rs`: `History::dealt` and its `served` | 60 games of 5 rounds |
| `Pay.share`, `Pay.perUnit`, `Relay.relay`, `Relay.Prices.at` | `pay.rs` | 150, 40 and 300 rounds |
| `Credit.accepted`, `balance`, `back` | `credit.rs`: `fold`, through real lines | 250 ledgers of one issuer and four holders. Kept files that are paid in part are not among them. |
| `Audit`, the binomials in it | `shelf.rs`: `once_in` | 60 files |
| `Witnesses.most`, `few`, `Quorum`, `MayBeWanted`, `InTime`, `Late`, `stampers` | `terms.rs` and `facts.rs`: `most`, `few`, `quorum`, `may_be_wanted`, `shown`, `witnesses_of` | 300 games with up to six witnesses |
| `Rounds.moves`, the whole game | `rust/popperpad-models`: `sealed.rs` | every move in every state of 15 games |

A difference on some other input would not be noticed. `Circles`, `Seed` and `Commit` have no such rows.

The tables below name every main theorem. The last column says what it needs, or what must not be read into it.

## Pay

`f n` is the pay for `n` checked units under one key. `perUnit` and `share` are rules in `pay.rs`.

| Theorem | What it says | Needs, or does not say |
|---|---|---|
| `Pay.linear_iff` | A pay rule that neither splitting work over keys nor pooling it can improve is a fixed price per unit, and every fixed price is such a rule. | About total pay for total units. Rules that look at time, order or identity are outside it. |
| `Pay.square_rewards_pooling` | Paying the square of the work survives splitting and rewards pooling. | Shows that the second half of the condition is needed. |
| `Pay.gift_rewards_splitting` | A gift for taking part survives pooling and rewards splitting. | Shows that the first half is needed. |
| `Pay.SplitProof.sum_le` | If two keys never earn more than one, no number of keys does. | Doing nothing must not cost money: `0 ≤ f 0`. |
| `Pay.no_discount_for_size` | If splitting cannot pay, a player `k` times larger is paid at least `k` times as much. | `k` is at least 1. It is a limit on what fairness can mean here, not a promise. |
| `Pay.no_discount_needs_a_player` | With `k = 0` that fails for a rule with an entry fee. | An example. |
| `Pay.small_bonus_is_splittable` | Any bonus for small players is a bonus for splitting. | Holds as long as keys are free. Seats exist because of it. |
| `Pay.keys_earn_what_their_results_earn` | What a set of keys earns is the rate times the units of the results they handed in. | Every result has one author. |
| `Pay.spreading_changes_nothing` | Moving the same results between the same person's keys changes nothing for that person. | As above. |
| `Pay.total_owed` | A host owes the rate times the checked units, whoever did them. | As above. Not that the host pays. |
| `Pay.a_result_counted_twice_pays_twice` | If one result counted for every key that hands it in, two keys would earn double. | Shows why one author per result is needed. |
| `Pay.even_total` | An even split hands out the whole amount. | At least one part. |
| `Pay.even_total_needs_somebody` | With no part the amount stays where it was. | An example. |
| `Pay.even_is_even` | Two even parts differ by at most one. | |
| `Pay.share_total` | `share` hands out the whole amount. | At least one claim. |
| `Pay.share_by_seat` | The keys on one seat together get one even part per seat. | Every key sits on one seat. More seats do get more parts. |

## Relay

`Relay.relay` is `relay` in `pay.rs`: only the best entry of a round is paid, for the whole rise.

| Theorem | What it says | Needs, or does not say |
|---|---|---|
| `Relay.price_ends` | The price of the start is 0 and the price of the target is the pot, exactly. | The target is above the start. |
| `Relay.round_pays_the_rise` | A round pays exactly the price of the new record less the price of the old one, and the record never falls. | |
| `Relay.run_telescopes` | Over any number of rounds, players and keys the pay adds up to the price of the last record less the first, with nothing lost to rounding. | One price list for the whole relay. |
| `Relay.rounding_each_step_loses` | Rounding every step by itself would lose units. | An example. |
| `Relay.pot_is_enough` | A relay never owes more than its pot. | It starts at its start. Not that the pot is there. |
| `Relay.pay_le_own_rise` | In one round nobody gets more than the price between the old record and the score they brought. | |
| `Relay.run_pay_le_own_rise` | The same over any number of rounds and keys. | |
| `Relay.sole_winner_gets_the_rise` | A player who holds every best entry gets the whole rise. | |
| `Relay.extra_keys_change_nothing` | For such a player, any further entries that are no better change nothing. | Nobody else has an equal best. |
| `Relay.equal_bests_share_by_seat` | Equal bests share by seat, so a second key on the same seat adds nothing. | Every key sits on one seat. |
| `Relay.a_second_seat_helps_in_a_tie` | In a tie, a second key on another seat does add a part. | A real weakness, shown by an example: 30 of 60 becomes 40. The lobby counts as such a seat. |
| `Relay.waiting_never_pays` | Holding an entry back earns no more than handing it in now, whatever the others do now or later. | The answer does not get better while you wait. One price list. |
| `Relay.a_growing_pot_pays_for_waiting` | If the sponsor adds to the pot on the way, waiting pays. | Shows why the list is fixed. |
| `Relay.a_lead_is_paid_once` | Once a score is reached, handing in the same or less earns nothing in any later round. | |
| `Relay.margin_rule_is_gameable` | If every entry were paid for its margin over the next one, a leader could take part of a rival's pay with a poor entry under a second key. | The poor entry lies between the record and the rival. |
| `Relay.margin_rule_in_numbers` | The same best answer earns 4 instead of 2, and the rival 1 instead of 3. | An example. |

## Lanes

How work is dealt in `seats.rs`: one unit per seat per pass, whoever was served longest ago first, odd units one each in
that order, with shared seats and the lobby. The theorems are about the people on the page. The program lets in at most
eight keys on a seat, 1,024 people with a seat and 256 newcomers.

| Theorem | What it says | Needs, or does not say |
|---|---|---|
| `Lanes.level_is_highest` | `level` is the highest number of full passes that fits the pot. | Unless every ask is met. Then it is the largest ask. |
| `Lanes.fill_sum` | What is dealt is the pot or everything asked for, whichever is less. | |
| `Lanes.place_kept` | Everybody gets their ask or an equal part of the pot, whatever the others ask for. | An equal part is one over the number of seats that ask, rounded down. |
| `Lanes.more_seats_make_parts_smaller` | More seats make that part smaller. | An example. Seats have to cost something, and the proof cannot see to that. |
| `Lanes.small_asks_are_met` | An ask no larger than an equal part is met in full. | |
| `Lanes.no_envy` | Nobody holds two units more than somebody who still wanted more. | |
| `Lanes.the_odd_unit_goes_somewhere` | One unit more does happen. | An example. |
| `Lanes.short_stays_short` | Who got less than they asked for gets no more by asking differently, or when others ask for more. | The order stays the same. |
| `Lanes.honest_asks_are_best` | Asking for another amount never gets you more of what you want. | One round, and the order stays the same. |
| `Lanes.a_growing_rival` | When another seat asks for more, you never get more, and never less than your ask or an equal part. | The same seats and order. |
| `Lanes.deal_total` | The whole deal hands out the pot or everything asked for, whichever is less. | |
| `Lanes.seat_total` | The keys on an earned seat together get what one key asking for the sum would. | |
| `Lanes.splitting_on_a_seat_changes_nothing` | Splitting one ask over keys of the same seat changes nobody else's units, key by key, nor the seat's sum. | An earned seat, and the new keys take the old key's place in the order. |
| `Lanes.earned_seat_keeps_its_place` | An earned seat gets its asks or the pot over the number of earned seats and lobby seats, however many keys there are. | At least one lobby seat. How a seat is earned is not modelled. |
| `Lanes.the_lobby_can_be_crowded` | Inside the lobby new keys do push each other out. | A real weakness, shown by an example. |
| `Lanes.first_are_served` | With fewer shards than seats, the first seats in the order get one each. | |
| `Lanes.longest_waiting_first` | If `k` seats have waited since some round or longer, `k` such seats are served. | At least `k` shards. |
| `Lanes.unserved_has_many_before` | Who goes without had as many others before them as there are shards, and all of them waited at least as long. | |
| `Lanes.nobody_waits_for_ever` | Once you have taken part, you are served by the time as many shards were on offer as there were seats known when you began to wait. Seats that come later do not count, nor does what anybody asks for or how the order falls. | You ask in every round, and there are free shards for all that is granted. In a round without you, enough others who waited as long are on the page. |
| `Lanes.a_turn_in_every_cycle` | With `n` seats and `s` shards you are served at least once in every `n / s` rounds, rounded up. | As above, and you are on every page. Seats, not keys: people who share a seat share its turn. |
| `Lanes.left_out_behind_others` | If a full page leaves a seat out, the page is full of other seats that waited at least as long. | The queue is sorted by turn and then by waiting time. That `queue` in `seats.rs` does so is read off the code and tested, not proved. |
| `Lanes.nobody_waits_for_ever_on_full_pages` | So the first of these holds on full pages too, with the smaller of the shards and the 1,024 places. | As above, and you were on a page once. A guest is sent to the lobby when a page has no room left for the invitations that lead to their seat. |
| `Lanes.a_full_house_can_keep_a_newcomer_out` | A seat that was never on a page is not remembered. If twice as many known seats ask as a page has room for, they can take turns and keep it out for ever. | A real weakness, shown by an example with room for one. In the program it takes 2,048 earned seats that ask every time. |
| `Lanes.the_wait_can_be_that_long` | With three seats and one shard, the third seat waits for the third round. | The bound is exact. |
| `Lanes.order_alone_can_starve` | Without the memory of who was served, somebody can go without for ever. | An example of why. |

## Witnesses

A game names `n` witnesses. A quorum is `most n = n / 2 + 1` of them, and `few n = n - most n + 1`. Feeds are lists of
dated lines, dates never fall, and what a page rests on is the beginning of each feed. A witness who writes a line
itself counts as having stamped it.

| Theorem | What it says | Needs, or does not say |
|---|---|---|
| `Witnesses.quorums_meet` | Two quorums share a witness. | Not that the shared one is honest. |
| `Witnesses.quorum_meets_few` | A quorum and any `few` witnesses share one. | As above. |
| `Witnesses.few_include_an_honest_one` | Every `few` witnesses include an honest one exactly when the honest ones are a quorum. | At least one witness is named. |
| `Witnesses.quorums_include_an_honest_one` | Every quorum includes an honest one exactly when at least `few` are honest. | As above. |
| `Witnesses.honest_majority` | With an honest majority the honest ones are a quorum, they are at least `few`, and the others are fewer than `few`. | |
| `Witnesses.exactly_half` | With half of an even number honest, every quorum still includes an honest one and the honest ones still reach `few`. But the others are `few` themselves, and the honest ones are no quorum. | So some promises survive at half and others do not. |
| `Witnesses.fewer_than_half` | With fewer, the others are a quorum without anybody honest. | |
| `Witnesses.past_shows_all` | Whoever has seen a feed past a moment has seen every stamp in it from before. | Dates never fall in that feed. |
| `Witnesses.under_every_page` | What all honest witnesses stamped in time is under every page that rests on a quorum, whichever feeds it quotes. | At least `few` honest ones. |
| `Witnesses.passing_over_is_proven` | If a page leaves such a line out, a reader counts `few` stamps for it, one of them under the page itself. | As above, and the reader has the honest feeds. |
| `Witnesses.proof_has_an_honest_stamp` | `few` stamps mean that an honest witness had the line in time. | An honest majority. |
| `Witnesses.never_blamed_later` | A host that waits until its feeds are a quorum and the line can no longer reach `few` is never shown `few` stamps for it later, whatever dates turn up. | However many witnesses are honest. Whoever told two stories does not count. |
| `Witnesses.impatience_can_be_blamed` | A host that does not wait for that count can be. | An example with three witnesses. |
| `Witnesses.half_can_make_up_a_stamp` | Two of four witnesses can show `few` stamps for a line that no honest one had. | An example. |
| `Witnesses.half_can_hold_up_a_round` | Two of four can keep every page from resting on a quorum by saying nothing. | An example. |
| `Witnesses.never_both` | No lock can be in time on one page and late on another. | Nobody told two stories. |
| `Witnesses.a_lock_that_was_seen_is_never_late` | A lock that every honest witness stamped in time can never be called late. | An honest majority. It can still be unclear for a while. |
| `Witnesses.half_can_call_a_lock_late` | Two of four can call it late. | An example. |

## Draws, Audit and Seed

A chance is a share of all equally likely draws, counted exactly. That real draws are uniform and independent is an
assumption about the hash and about honest people, and is not proved.

| Theorem | What it says | Needs, or does not say |
|---|---|---|
| `Draws.all_good` | If at most `g` draws are good each time, whatever came before, at most `g ^ n` lists of `n` draws are good throughout. | |
| `Audit.passing_audits` | A keeper passes exactly the questions whose pieces are all intact. | The answer proves which pieces they are. That rests on the hash tree and is not proved here. |
| `Audit.escape_bound` | With `bad` of `n` pieces lost, the chance to pass `k` pieces is at most `((n - bad) / n) ^ k`. | |
| `Audit.many_days` | Over many days the chances multiply, even if the keeper loses other pieces every day. | At least `bad` pieces are missing each time. Pieces fetched back in time count as kept. |
| `Audit.in_numbers` | A tenth lost passes three questions of twenty less than once in 500, a hundredth lost passes thirty less than once in 400. | |
| `Audit.a_known_question_proves_nothing` | A keeper who knows the question can lose any other pieces and pass. | Why the question must be a surprise. |
| `Seed.one_unknown_value_is_enough` | Somebody who knows all values but one finds that a good seed comes up exactly as often as with a fair die. | The mixing function hides each value: every seed comes from equally many of its values. For a real hash that is a belief. |
| `Seed.adding_up_hides` | Such functions exist: adding up is one. | So the condition is not empty. The program uses a hash, not a sum. |
| `Seed.share_of_one_set` | The same over all honest values at once, for one set of values that count. | The others fixed theirs before, and one honest value counts. |
| `Seed.choice_bound` | Whoever sees all values and then picks which set counts finds a good seed at most as many times more often as there are sets. | Each set has an honest value in it. |
| `Seed.choices_with_all_honest` | `k` dishonest witnesses choose among `2 ^ k` sets when every honest value counts. | |
| `Seed.withholding_bound` | So they find a seed they like at most `2 ^ k` times as often. | An honest majority, and every honest value counts. That the program sees to this is a result of the game in `draw.rs`, not of this file. Putting a round off, and further rounds, are further chances. |
| `Seed.withholding_bound_worst` | If honest values can be left out as well, the bound is the number of sets with at least `few` values. | An honest majority. |
| `Seed.choices_worst` | That number is 1, 4, 16, 64 and 163 for 1, 3, 5, 7 and 8 witnesses. | |
| `Seed.without_a_floor_the_seed_is_known` | If dishonest values could count alone, the seed would be known before the game. | Why a round needs `few` values. |
| `Seed.half_can_fix_the_seed` | Two of four witnesses are `few`, so they can do that in spite of the floor. | An example. |
| `Seed.choosing_exact` | If all choices give independent draws, a good one is missed only when every one of them is bad. | So a choice really is worth about as much as the bound says. |

## Credit

One issuer's promises, as `credit.rs` counts them. `accepted` is the smallest outcome that is closed under the rule: a
holder's items count in order while they are covered.

| Theorem | What it says | Needs, or does not say |
|---|---|---|
| `Credit.accepted_is_settled` | Applying the rule once more changes nothing. | A finite number of holders and items. |
| `Credit.accepted_is_least` | Anything else that is closed under the rule accepts at least as much. | |
| `Credit.a_ring_makes_nothing` | Two people who pay each other with promises nobody ever made get nothing, although counting both would also fit the rule. | An example of why the smallest outcome is taken. |
| `Credit.news_only_adds` | What one reader accepts, every reader who knows more accepts. | Knowing more means longer feeds, more delivered, less set aside. A key that tells two stories is outside it. |
| `Credit.skipping_takes_back` | If uncovered items were skipped, news of a payment could undo an accepted one. | An example of why the first uncovered item blocks. |
| `Credit.gone_le_income` | Nobody gives away more than came in. | Every item sets aside at least what it moves. |
| `Credit.conservation` | Everything an issuer promised is still owed to somebody or has come back. | As above. For one reader's knowledge, not across readers. |
| `Credit.moves_must_be_set_aside` | Without that, units appear from nowhere. | An example. |
| `Credit.always_inside_the_line` | If I take promises only while they fit my line, they always stay inside it. | Only promises taken in return for something. Gifts are not counted as a loss. The program refuses anything beyond it unless the owner says that they go first. |
| `Credit.loss_bound` | Any set of keys can cost me at most `share` percent of the work they did for me, however many keys it is. | As above. Work is counted at the price I agreed to, and every line starts at zero. |
| `Credit.a_welcome_line_has_no_bound` | Trusting each new key with one promise has no bound. | An example of why. |

## Circles

`owes a b` is what `a` owes `b`. A proposal lists amounts to strike off debts.

| Theorem | What it says | Needs, or does not say |
|---|---|---|
| `Circles.position_unchanged_iff` | Nobody wins or loses exactly when everybody gives up as much as they are freed from. | Amounts are all that count. That one person's promise is worth as much as another's is not claimed. |
| `Circles.half_a_circle_is_not_fair` | Struck off half way round, one person gains five and another loses five. | An example of why a circle closes as a whole or not at all. |
| `Circles.stays_a_debt` | No debt turns into a claim. | Nothing larger than the debt is struck off it. |
| `Circles.total_falls` | The total of all debts falls by the sum of the amounts. | |
| `Circles.ring_total` | In a plain circle it falls by the amount times the number of people. | |

## Commit

| Theorem | What it says | Needs, or does not say |
|---|---|---|
| `Commit.opening_a_copy_is_a_collision` | Opening somebody else's seal under your own name shows two inputs with the same hash. | Nothing is assumed about the hash. |
| `Commit.a_seal_opens_one_way` | A seal opens only for its maker, in its game and round, to its one answer. | No two inputs share a hash. No real hash is like that. It is only out of reach to find such a pair. |
| `Commit.without_the_name_a_copy_opens` | Without the name inside, a copied seal opens for the copier. | Why the name is there. |
| `Commit.without_salt_guessing_works` | Without the salt, trying a short list of answers finds the sealed one. | Why the salt is there. That the salt hides the answer is not proved. |

## Rounds

The sealed game of `rust/popperpad-models/src/sealed.rs`, for any number of witnesses and rounds. "Lost" means that the
answer is out and the solver has neither a right to the reward nor proof against the host. The moves are taken from the
model. That the real rules allow exactly these is checked there with signed lines, not proved.

| Theorem | What it says | Needs, or does not say |
|---|---|---|
| `Rounds.never_given_away` | An opened answer is never lost, whatever the host, its witnesses and all copiers do. | An honest majority. Being right is not being paid: a host can still refuse to do the work it owes. |
| `Rounds.never_passed_over` | A sealed answer is never passed over without proof. | The host's witnesses are no majority. Exactly half is enough. |
| `Rounds.without_a_majority_it_can_be_lost` | Without an honest majority a host can read the answer and vanish. | So half is not enough for an open answer. |
| `Rounds.a_majority_can_pass_over` | If the host's witnesses are a majority, or a late lock counts, anybody can be passed over. | |
| `Rounds.put_off_for_ever` | Once an answer is open, a round that is put off can be put off until none is left. | |
| `Rounds.putting_off_an_unclear_lock_loses` | So an unclear lock has to wait when somebody has opened. | The host has a witness to spare. |
| `Rounds.protecting_the_last_round_loses` | Doing so only in the last round does not help. | As above, and one round before it. |
| `Rounds.a_missing_value_that_stops_the_round_loses` | If a value kept back stopped the round, the host could read the answers first. | |
| `Rounds.trusting_the_page_loses` | If old copies of a feed are taken at their word, the host says that the answer never came. | |
| `Rounds.the_solver_can_be_paid` | With everybody honest the solver is paid and nobody is blamed. | So these rules are not safe by never paying. |
| `Rounds.same_verdicts` | The fifteen sealed cases have the answers that the model gives. | The games about draws, hosts, swaps, circles and kept files are solved in Rust only. |

## Not proved anywhere

Signatures, hashes and the network are assumed to work. Nothing here says that a host pays, that a task is worth doing,
that a checker accepts only right answers, that two witnesses are strangers, or that a seat is hard to earn. Reading a
whole game (`replay.rs`), what a host publishes (`host.rs`), the timing of a draw, experience and track records are
tested and not proved.
