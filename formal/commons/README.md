# What is proved about the commons

The rules in `src/popperpad/commons/core` are small functions of whole numbers. These files write the
same functions down in Lean and prove what people rely on. Lean 4.30.0 and Mathlib v4.30.0 check them.

    lake exe cache get && lake build                        # in this directory
    python tools/check_commons_proofs.py PATH_TO_MATHLIB     # from the root: a stricter check, see its first lines

Nothing here is a proof about the Python program itself. `vectors.json` holds 2,384 answers that Lean
computed from these definitions, and `tests/commons/test_lean_vectors.py` checks that the program gives
the same ones. That covers `level`, `_fill`, `deal`, `share`, `Prices.at`, `relay`, `per_unit`, the
ledger's `_cover`, `shelf.miss` and every move of the round model. A difference on some other input
would not be noticed. `Circles`, `Seed` and `Commit` have no such vectors.

The tables name every main theorem. The last column says what it needs, or what must not be read into it.

## Pay

`f n` is the pay for `n` checked units under one key. `perUnit` and `share` are the rules in `core/pay.py`.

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

`Relay.relay` is `relay` in `core/pay.py`: only the best entry of a round is paid, for the whole rise.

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

`Lanes.level`, `Lanes.fill` and `Lanes.deal` are `level`, `_fill` and `deal` in `core/seats.py`, with the
odd units dealt one each in the given order, shared seats and the lobby.

| Theorem | What it says | Needs, or does not say |
|---|---|---|
| `Lanes.level_is_highest` | `level` is the highest number of full passes that fits the pot. | Unless every ask is met. Then it is the largest ask. |
| `Lanes.fill_sum` | What is dealt is the pot or everything asked for, whichever is less. | |
| `Lanes.place_kept` | Everybody gets their ask or an equal part of the pot, whatever the others ask for. | An equal part is one over the number of seats that ask. |
| `Lanes.more_seats_make_parts_smaller` | More seats make that part smaller. | An example. Seats have to cost something, and the proof cannot see to that. |
| `Lanes.small_asks_are_met` | An ask no larger than an equal part is met in full. | |
| `Lanes.no_envy` | Nobody holds two units more than somebody who still wanted more. | |
| `Lanes.the_odd_unit_goes_somewhere` | One unit more does happen. | An example. |
| `Lanes.short_stays_short` | Who got less than they asked for gets no more by asking differently, or when others ask for more. | The order stays the same. |
| `Lanes.honest_asks_are_best` | Asking for another amount never gets you more of what you want. | The order stays the same. A new order can be worth one unit. |
| `Lanes.a_growing_rival` | When another seat asks for more, you never get more, and never less than your ask or an equal part. | The same seats and order. |
| `Lanes.deal_total` | The whole deal hands out the pot or everything asked for, whichever is less. | |
| `Lanes.seat_total` | The keys on an earned seat together get what one key asking for the sum would. | |
| `Lanes.splitting_on_a_seat_changes_nothing` | Splitting one ask over keys of the same seat changes nobody else's units, key by key, nor the seat's sum. | An earned seat, and the new keys take the old key's place in the order. |
| `Lanes.earned_seat_keeps_its_place` | An earned seat gets its asks or the pot over the number of earned seats and lobby seats, however many keys there are. | At least one lobby seat. How a seat is earned is not modelled. |
| `Lanes.the_lobby_can_be_crowded` | Inside the lobby new keys do push each other out. | A real weakness, shown by an example. |

## Credit

One issuer's promises, as `core/credit.py` counts them. `accepted` is the smallest outcome that is closed
under the rule: a holder's items count in order while they are covered.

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
| `Credit.always_inside_the_line` | If I take promises only while they fit my line, they always stay inside it. | Only promises taken in return for something. Gifts are not counted as a loss. |
| `Credit.loss_bound` | Any set of keys can cost me at most `share` percent of the work they did for me, however many keys it is. | Work is counted at the price I agreed to. Every line starts at zero. |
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

## Draws, Audit and Seed

A chance is a share of all equally likely lists of draws, counted exactly. Each statement holds even if
the other side changes its plan after every draw. That real draws are uniform and independent is an
assumption about the hash and about at least one honest person, and is not proved.

| Theorem | What it says | Needs, or does not say |
|---|---|---|
| `Draws.all_good` | If at most `g` draws are good each time, at most `g ^ n` lists of `n` draws are good throughout. | |
| `Draws.some_good` | The share of lists with a good draw somewhere is at most `n` times the share of good draws. | |
| `Draws.some_good_exact` | With the same good draws every time the count is exact. | |
| `Audit.passing_audits` | A keeper passes exactly the questions whose pieces are all intact. | The answer proves which pieces they are. That rests on the hash tree and is not proved here. |
| `Audit.escape_bound` | With `bad` of `n` pieces lost, the chance to pass `k` pieces is at most `((n - bad) / n) ^ k`. | |
| `Audit.many_days` | Over many days the chances multiply, even if the keeper loses other pieces every day. | At least `bad` pieces are missing each time. Pieces fetched back in time count as kept. |
| `Audit.in_numbers` | A tenth lost passes three questions of twenty less than once in 500, a hundredth lost passes thirty less than once in 400. | |
| `Audit.a_known_question_proves_nothing` | A keeper who knows the question can lose any other pieces and pass. | Why the question must be a surprise. |
| `Seed.a_draw_stands` | `k` dishonest pledgers see at most `k + 1` draws before one stands. | A withheld value voids the draw and strikes its owner. Honest pledgers are never struck. |
| `Seed.few_voids` | Over a whole game at most `k` draws are void. | As above. |
| `Seed.withholding_bound` | The chance that a draw they like stands is at most `k + 1` times the chance of one such draw. | As above, and one honest pledger is left in every draw. |
| `Seed.withholding_chance` | The same as a fraction. | As above. |
| `Seed.withholding_exact` | The best plan really gets `k + 1` tries. The bound hides nothing. | |
| `Seed.choosing_exact` | If a missing value did not void the draw, they would choose among `2 ^ k` draws. | |
| `Seed.four_pledgers` | For a host with three helpers and odds of one in a hundred: at most 5 in 100 against more than 14 in 100. | |

## Commit

| Theorem | What it says | Needs, or does not say |
|---|---|---|
| `Commit.opening_a_copy_is_a_collision` | Opening somebody else's seal under your own name shows two inputs with the same hash. | Nothing is assumed about the hash. |
| `Commit.a_seal_opens_one_way` | A seal opens only for its maker, in its game and round, to its one answer. | No two inputs share a hash. No real hash is like that. It is only out of reach to find such a pair. |
| `Commit.without_the_name_a_copy_opens` | Without the name inside, a copied seal opens for the copier. | Why the name is there. |
| `Commit.without_salt_guessing_works` | Without the salt, trying a short list of answers finds the sealed one. | Why the salt is there. That the salt hides the answer is not proved. |

## Rounds

The games between solver and host in `models/commons_round/game.py`, for any number of witnesses. "Lost"
means that the answer is out and the solver has neither a right to the reward nor proof against anybody.

| Theorem | What it says | Needs, or does not say |
|---|---|---|
| `Rounds.never_given_away` | With one honest witness a sealed answer is never lost, whatever everybody does. | Old copies of a feed are no excuse, and a repeated draw takes no new entries. Being right is not being paid: a host can still refuse to do the work it owes. |
| `Rounds.never_passed_over` | If the host's witnesses are no majority, no round goes on without the answer unless there is proof. | One honest witness, late locks do not count, and the solver does not wait for draws. |
| `Rounds.the_solver_can_be_paid` | With everybody honest the solver is paid, by sealing, waiting for the lock and opening. | A game without a draw. |
| `Rounds.open_submission_loses` | Handing the answer in openly: every plan that can be paid can also be robbed. | |
| `Rounds.paid_means_opened` | In a sealed round, a plan that is ever paid seals the answer and opens it. | A game without a draw. |
| `Rounds.no_honest_witness` | With no honest witness every plan that can be paid can also be robbed. | A game without a draw. |
| `Rounds.a_majority_can_pass_over` | If the host's witnesses are a majority, it can pass anybody over without proof. | So half is the exact limit. |
| `Rounds.new_entries_lose` | If a repeated draw took new entries, a copier could join with the opened answer. | |
| `Rounds.waiting_for_draws_loses_the_turn` | A solver who waits for every draw can be passed over. | |
| `Rounds.same_verdicts` | The fourteen sealed cases of the Python model have the verdicts it gives. | The four cases about blaming the host are not here. |

## Not proved anywhere

Signatures, hashes and the network are assumed to work. Nothing here says that a host pays, that a task
is worth doing, that a checker accepts only right answers, or that a seat is hard to earn.
