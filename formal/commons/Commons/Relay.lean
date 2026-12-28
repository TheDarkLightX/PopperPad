import Commons.Pay

/-!
# A relay: the best entry of a round is paid for the whole rise of the record

The definitions are those of `Prices.at` and `relay` in `core/pay.py`, on natural numbers.
-/
namespace Commons.Relay
open Commons.Pay

/-- `Prices` in `core/pay.py`. -/
structure Prices where
  start : ℕ
  target : ℕ
  pot : ℕ
  up : start < target

/-- `Prices.at`: the price of a height, on one list fixed when the relay opens. -/
def Prices.at (p : Prices) (height : ℕ) : ℕ :=
  p.pot * (max p.start (min height p.target) - p.start) / (p.target - p.start)

/-- The start costs nothing and the target costs the whole pot, exactly. -/
theorem price_ends (p : Prices) : p.at p.start = 0 ∧ p.at p.target = p.pot := by
  have := p.up
  constructor
  · simp [Prices.at, Nat.min_eq_left this.le]
  · simp [Prices.at, Nat.max_eq_right this.le, Nat.mul_div_cancel _ (Nat.sub_pos_of_lt this)]

theorem price_mono (p : Prices) : Monotone p.at := by
  intro a b h
  refine Nat.div_le_div_right (Nat.mul_le_mul_left _ ?_)
  omega

theorem price_le_pot (p : Prices) (h : ℕ) : p.at h ≤ p.pot := by
  refine Nat.div_le_of_le_mul ?_
  rw [Nat.mul_comm]
  refine Nat.mul_le_mul_right _ ?_
  have := p.up
  omega

variable {K S : Type*}

/-- An opened and checked entry: key, seat, score. -/
abbrev Entry (K S : Type*) := K × S × ℕ

/-- `best` in `relay`: the highest score, cut off at the target. With no entry it is the record. -/
def best (p : Prices) (record : ℕ) (entries : List (Entry K S)) : ℕ :=
  match entries.map fun e => min e.2.2 p.target with
  | [] => record
  | s :: rest => rest.foldl max s

def winners (p : Prices) (top : ℕ) (entries : List (Entry K S)) : List (K × S) :=
  (entries.filter fun e => min e.2.2 p.target = top).map fun e => (e.1, e.2.1)

/-! ## What `best` is -/

theorem foldl_max_ge (l : List ℕ) (a : ℕ) : a ≤ l.foldl max a ∧ ∀ x ∈ l, x ≤ l.foldl max a := by
  induction l generalizing a with
  | nil => simp
  | cons b rest ih =>
    have := ih (max a b)
    simp only [List.foldl_cons, List.mem_cons, forall_eq_or_imp]
    exact ⟨by omega, by omega, this.2⟩

theorem foldl_max_mem (l : List ℕ) (a : ℕ) : l.foldl max a ∈ a :: l := by
  induction l generalizing a with
  | nil => simp
  | cons b rest ih =>
    have := ih (max a b)
    simp only [List.foldl_cons, List.mem_cons] at this ⊢
    rcases this with h | h
    · rcases le_total a b with c | c
      · right; left; omega
      · left; omega
    · right; right; exact h

theorem le_best (p : Prices) (record : ℕ) (entries : List (Entry K S)) {e : Entry K S} (h : e ∈ entries) :
    min e.2.2 p.target ≤ best p record entries := by
  unfold best
  have m : min e.2.2 p.target ∈ entries.map fun e => min e.2.2 p.target := List.mem_map_of_mem (f := fun e : Entry K S => min e.2.2 p.target) h
  cases c : entries.map fun e => min e.2.2 p.target with
  | nil => rw [c] at m; simp at m
  | cons s rest =>
    rw [c] at m
    rcases List.mem_cons.mp m with r | r
    · rw [r]; exact (foldl_max_ge rest s).1
    · exact (foldl_max_ge rest s).2 _ r

theorem best_is_someones (p : Prices) (record : ℕ) (entries : List (Entry K S)) (h : entries ≠ []) :
    ∃ e ∈ entries, min e.2.2 p.target = best p record entries := by
  unfold best
  cases c : entries.map fun e => min e.2.2 p.target with
  | nil => exact absurd (List.map_eq_nil_iff.mp c) h
  | cons s rest =>
    have := foldl_max_mem rest s
    rw [← c] at this
    simpa using this

theorem best_eq (p : Prices) (record : ℕ) (entries : List (Entry K S)) {top : ℕ} {e : Entry K S}
    (he : e ∈ entries) (ht : min e.2.2 p.target = top) (all : ∀ x ∈ entries, min x.2.2 p.target ≤ top) :
    best p record entries = top := by
  obtain ⟨x, hx, e'⟩ := best_is_someones p record entries (List.ne_nil_of_mem he)
  exact le_antisymm (e' ▸ all x hx) (ht ▸ le_best p record entries he)

variable [DecidableEq S]

/-- `relay` in `core/pay.py`: the pay of one round and the new record. -/
def relay (p : Prices) (record : ℕ) (entries : List (Entry K S)) : List (K × ℕ) × ℕ :=
  if best p record entries ≤ record then ([], record)
  else (share (p.at (best p record entries) - p.at record) (winners p (best p record entries) entries), best p record entries)

/-! ## The pot -/

/-- One round pays exactly the price of the rise, whoever took part and however many keys they used. -/
theorem round_pays_the_rise (p : Prices) (record : ℕ) (entries : List (Entry K S)) :
    total (relay p record entries).1 + p.at record = p.at (relay p record entries).2 ∧ record ≤ (relay p record entries).2 := by
  unfold relay
  split_ifs with h
  · simp [total]
  · push Not at h
    have ne : entries ≠ [] := by rintro rfl; simp [best] at h
    obtain ⟨e, he, ht⟩ := best_is_someones p record entries ne
    have w : winners p (best p record entries) entries ≠ [] :=
      List.ne_nil_of_mem (List.mem_map_of_mem (List.mem_filter.mpr ⟨he, by simpa using ht⟩))
    refine ⟨?_, h.le⟩
    simp only [share_total _ _ w]
    exact Nat.sub_add_cancel (price_mono p h.le)

/-- A whole relay: the pay of every round, one after the other, and the last record. -/
def run (p : Prices) : ℕ → List (List (Entry K S)) → List (K × ℕ) × ℕ
  | record, [] => ([], record)
  | record, entries :: rest =>
    ((relay p record entries).1 ++ (run p (relay p record entries).2 rest).1, (run p (relay p record entries).2 rest).2)

/-- The pay telescopes in whole units, with no rounding left over: it is the price of the last record
less the price of the first, for any number of rounds, players and keys. -/
theorem run_telescopes (p : Prices) (record : ℕ) (rounds : List (List (Entry K S))) :
    total (run p record rounds).1 + p.at record = p.at (run p record rounds).2 := by
  induction rounds generalizing record with
  | nil => simp [run, total]
  | cons entries rest ih =>
    have a := (round_pays_the_rise p record entries).1
    have b := ih (relay p record entries).2
    simp only [run, total_append]
    omega

/-- A relay that starts at its start never owes more than its pot. -/
theorem pot_is_enough (p : Prices) (rounds : List (List (Entry K S))) :
    total (run p p.start rounds).1 = p.at (run p p.start rounds).2 ∧ total (run p p.start rounds).1 ≤ p.pot := by
  have := run_telescopes p p.start rounds
  rw [(price_ends p).1, Nat.add_zero] at this
  exact ⟨this, this ▸ price_le_pot p _⟩

/-- Rounding each step by itself would not telescope: three steps of a third of ten pay nine. -/
theorem rounding_each_step_loses : 10 * 1 / 3 + 10 * 1 / 3 + 10 * 1 / 3 ≠ 10 * 3 / 3 := by decide

/-! ## One player -/

section OnePlayer

/-- What the keys in `mine` get together. -/
def payTo (mine : K → Prop) [DecidablePred mine] (rows : List (K × ℕ)) : ℕ := total (rows.filter fun r => mine r.1)

theorem payTo_le_total (mine : K → Prop) [DecidablePred mine] (rows : List (K × ℕ)) : payTo mine rows ≤ total rows := by
  induction rows with
  | nil => simp [payTo]
  | cons r rest ih =>
    unfold payTo total at *
    by_cases h : mine r.1 <;> simp [h] <;> omega

theorem payTo_all {mine : K → Prop} [DecidablePred mine] {rows : List (K × ℕ)} (h : ∀ r ∈ rows, mine r.1) :
    payTo mine rows = total rows := by
  unfold payTo; rw [List.filter_eq_self.mpr (by simpa using h)]

theorem payTo_none {mine : K → Prop} [DecidablePred mine] {rows : List (K × ℕ)} (h : ∀ r ∈ rows, ¬ mine r.1) :
    payTo mine rows = 0 := by
  unfold payTo; rw [List.filter_eq_nil_iff.mpr (by simpa using h)]; rfl

theorem paid_keys_won {p : Prices} {record : ℕ} {entries : List (Entry K S)} {row : K × ℕ} (h : row ∈ (relay p record entries).1) :
    record < best p record entries ∧ ∃ e ∈ entries, e.1 = row.1 ∧ min e.2.2 p.target = best p record entries := by
  unfold relay at h
  split_ifs at h with c
  · simp at h
  · obtain ⟨s, hs⟩ := share_only_claims h
    simp only [winners, List.mem_map, List.mem_filter, decide_eq_true_eq] at hs
    obtain ⟨e, ⟨he, ht⟩, q⟩ := hs
    exact ⟨not_le.mp c, e, he, by rw [Prod.mk.injEq] at q; exact q.1, ht⟩

/-- Nobody is paid more than the price between the record they found and the score they brought. -/
theorem pay_le_own_rise (p : Prices) (record : ℕ) (entries : List (Entry K S)) (mine : K → Prop) [DecidablePred mine]
    {m : ℕ} (h : ∀ e ∈ entries, mine e.1 → e.2.2 ≤ m) :
    payTo mine (relay p record entries).1 ≤ p.at m - p.at record := by
  by_cases w : ∃ row ∈ (relay p record entries).1, mine row.1
  · obtain ⟨row, hr, hm⟩ := w
    obtain ⟨up, e, he, ek, et⟩ := paid_keys_won hr
    have a := payTo_le_total mine (relay p record entries).1
    have b := (round_pays_the_rise p record entries).1
    have c : (relay p record entries).2 = best p record entries := by simp [relay, not_le.mpr up]
    have d : p.at (best p record entries) ≤ p.at m := by
      rw [← et]; exact price_mono p ((min_le_left _ _).trans (h e he (ek ▸ hm)))
    rw [c] at b
    omega
  · push Not at w
    rw [payTo_none w]; exact Nat.zero_le _

/-- A player whose keys hold every best entry gets the whole rise, however many keys that is. -/
theorem sole_winner_gets_the_rise (p : Prices) (record : ℕ) (entries : List (Entry K S)) (mine : K → Prop) [DecidablePred mine]
    (sole : ∀ e ∈ entries, min e.2.2 p.target = best p record entries → mine e.1) :
    payTo mine (relay p record entries).1 + p.at record = p.at (relay p record entries).2 := by
  rw [payTo_all, (round_pays_the_rise p record entries).1]
  intro r hr
  obtain ⟨_, e, he, ek, et⟩ := paid_keys_won hr
  exact ek ▸ sole e he et

/-- **More keys do not help a sole winner.** Add any entries, anywhere in the round, under any keys
and any seats, that score no higher than the best one already has: the player gets the same. -/
theorem extra_keys_change_nothing (p : Prices) (record : ℕ) (before after : List (Entry K S)) (mine : K → Prop) [DecidablePred mine]
    (extra : List (Entry K S)) (ne : before ++ after ≠ [])
    (own : ∀ e ∈ extra, mine e.1) (low : ∀ e ∈ extra, min e.2.2 p.target ≤ best p record (before ++ after))
    (sole : ∀ e ∈ before ++ after, min e.2.2 p.target = best p record (before ++ after) → mine e.1) :
    payTo mine (relay p record (before ++ extra ++ after)).1 = payTo mine (relay p record (before ++ after)).1 := by
  obtain ⟨t, ht, et⟩ := best_is_someones p record _ ne
  have same : best p record (before ++ extra ++ after) = best p record (before ++ after) := by
    refine best_eq p record _ (e := t) ?_ et ?_
    · simp only [List.mem_append] at ht ⊢; tauto
    · intro x hx
      simp only [List.mem_append] at hx
      rcases hx with (h | h) | h
      · exact le_best p record _ (List.mem_append_left _ h)
      · exact low x h
      · exact le_best p record _ (List.mem_append_right _ h)
  have a := sole_winner_gets_the_rise p record (before ++ after) mine sole
  have b := sole_winner_gets_the_rise p record (before ++ extra ++ after) mine (by
    intro x hx e
    simp only [List.mem_append] at hx
    rcases hx with (h | h) | h
    · exact sole x (List.mem_append_left _ h) (e.trans same)
    · exact own x h
    · exact sole x (List.mem_append_right _ h) (e.trans same))
  have r : (relay p record (before ++ extra ++ after)).2 = (relay p record (before ++ after)).2 := by
    simp only [relay, same]; split_ifs <;> rfl
  rw [r] at b
  omega

theorem price_of_capped (p : Prices) (m : ℕ) : p.at (min m p.target) = p.at m := by
  unfold Prices.at; congr 4; omega

/-- From a given record on, one player's scores up to `m` can earn at most the rest of the way to `m`,
over any number of rounds and keys. -/
theorem run_pay_le_own_rise (p : Prices) (record : ℕ) (rounds : List (List (Entry K S))) (mine : K → Prop) [DecidablePred mine]
    {m : ℕ} (h : ∀ entries ∈ rounds, ∀ e ∈ entries, mine e.1 → e.2.2 ≤ m) :
    payTo mine (run p record rounds).1 ≤ p.at m - p.at record := by
  induction rounds generalizing record with
  | nil => simp [run, payTo, total]
  | cons entries rest ih =>
    have now := h entries (List.mem_cons_self ..)
    have later := ih (relay p record entries).2 fun x hx => h x (List.mem_cons_of_mem _ hx)
    have rise := round_pays_the_rise p record entries
    have up := price_mono p rise.2
    have split : payTo mine (run p record (entries :: rest)).1
        = payTo mine (relay p record entries).1 + payTo mine (run p (relay p record entries).2 rest).1 := by
      simp [run, payTo, total_append]
    rw [split]
    by_cases w : ∃ row ∈ (relay p record entries).1, mine row.1
    · obtain ⟨row, hr, hm⟩ := w
      obtain ⟨won, e, he, ek, et⟩ := paid_keys_won hr
      have a := payTo_le_total mine (relay p record entries).1
      have c : (relay p record entries).2 = best p record entries := by simp [relay, not_le.mpr won]
      have d : p.at (relay p record entries).2 ≤ p.at m := by
        rw [c, ← et]; exact price_mono p ((min_le_left _ _).trans (now e he (ek ▸ hm)))
      omega
    · push Not at w
      rw [payTo_none w]
      omega

/-- **Waiting never pays.** Your entry `e` goes in now, against any other entries, or you hold it back.
Held back, the others move the record to where they move it or beyond, and whatever you hand in later,
in any number of rounds and keys, as long as it is no better than `e`, earns no more than `e` earns now. -/
theorem waiting_never_pays (p : Prices) (record later : ℕ) (before after : List (Entry K S)) (e : Entry K S)
    (mine : K → Prop) [DecidablePred mine] (me : mine e.1)
    (moved : (relay p record (before ++ after)).2 ≤ later) (rounds : List (List (Entry K S)))
    (same : ∀ entries ∈ rounds, ∀ x ∈ entries, mine x.1 → x.2.2 ≤ e.2.2) :
    payTo mine (run p later rounds).1 ≤ payTo mine (relay p record (before ++ e :: after)).1 := by
  have cap := run_pay_le_own_rise p later rounds mine same
  have up := (round_pays_the_rise p record (before ++ after)).2
  rcases le_or_gt (min e.2.2 p.target) (relay p record (before ++ after)).2 with low | high
  · have : p.at e.2.2 ≤ p.at later := by rw [← price_of_capped]; exact price_mono p (low.trans moved)
    omega
  · have others : ∀ x ∈ before ++ after, min x.2.2 p.target < min e.2.2 p.target := by
      intro x hx
      refine lt_of_le_of_lt ((le_best p record _ hx).trans ?_) high
      unfold relay; split_ifs with c
      · exact c
      · exact le_rfl
    have top : best p record (before ++ e :: after) = min e.2.2 p.target := by
      refine best_eq p record _ (e := e) (by simp) rfl fun x hx => ?_
      simp only [List.mem_append, List.mem_cons] at hx
      rcases hx with h | h | h
      · exact (others x (List.mem_append_left _ h)).le
      · rw [h]
      · exact (others x (List.mem_append_right _ h)).le
    have mineIs := sole_winner_gets_the_rise p record (before ++ e :: after) mine (by
      intro x hx hb
      simp only [List.mem_append, List.mem_cons] at hx
      rcases hx with h | h | h
      · exact absurd (hb.trans top) (others x (List.mem_append_left _ h)).ne
      · rw [h]; exact me
      · exact absurd (hb.trans top) (others x (List.mem_append_right _ h)).ne)
    have now : (relay p record (before ++ e :: after)).2 = min e.2.2 p.target := by
      simp [relay, top, not_le.mpr (lt_of_le_of_lt up high)]
    rw [now, price_of_capped] at mineIs
    have := price_mono p (up.trans moved)
    omega

/-- One price list for the whole relay is needed. If the sponsor adds to the pot on the way, the same
entry earns more by waiting. -/
theorem a_growing_pot_pays_for_waiting :
    payTo (· = 0) (relay ⟨0, 10, 100, by decide⟩ 0 [((0 : ℕ), (0 : ℕ), 6)]).1
      < payTo (· = 0) (relay ⟨0, 10, 200, by decide⟩ 0 [((0 : ℕ), (0 : ℕ), 6)]).1 := by decide

/-- **A lead is paid once.** Once some entry scored `m`, whoever sent it, nothing that scores `m` or
less earns anything in any later round. -/
theorem a_lead_is_paid_once (p : Prices) (record : ℕ) (entries : List (Entry K S)) (e : Entry K S) (he : e ∈ entries)
    (rounds : List (List (Entry K S))) (mine : K → Prop) [DecidablePred mine]
    (same : ∀ later ∈ rounds, ∀ x ∈ later, mine x.1 → x.2.2 ≤ e.2.2) :
    payTo mine (run p (relay p record entries).2 rounds).1 = 0 := by
  have cap := run_pay_le_own_rise p (relay p record entries).2 rounds mine same
  have : min e.2.2 p.target ≤ (relay p record entries).2 := by
    refine (le_best p record entries he).trans ?_
    unfold relay; split_ifs with c
    · exact c
    · exact le_rfl
  have := price_mono p this
  rw [price_of_capped] at this
  omega

/-- Equal bests share by seat: the keys on seat `s` get one even part together, so a second key on the
same seat adds nothing. -/
theorem equal_bests_share_by_seat (p : Prices) (record : ℕ) (entries : List (Entry K S)) (seat : K → S)
    (sits : ∀ e ∈ entries, e.2.1 = seat e.1) (up : record < best p record entries) (s : S)
    (won : ∃ e ∈ entries, e.2.1 = s ∧ min e.2.2 p.target = best p record entries) :
    let seats := firsts ((winners p (best p record entries) entries).map Prod.snd)
    payTo (fun k => seat k = s) (relay p record entries).1
      = even (p.at (best p record entries) - p.at record) seats.length (seats.idxOf s) := by
  intro seats
  have w : winners p (best p record entries) entries
      = ((winners p (best p record entries) entries).map Prod.fst).map fun k => (k, seat k) := by
    rw [List.map_map]
    conv_lhs => rw [← List.map_id (winners p (best p record entries) entries)]
    refine List.map_congr_left fun c hc => ?_
    simp only [winners, List.mem_map, List.mem_filter] at hc
    obtain ⟨e, ⟨he, _⟩, rfl⟩ := hc
    simp [sits e he]
  have names : (winners p (best p record entries) entries).map Prod.snd
      = ((winners p (best p record entries) entries).map Prod.fst).map seat := by
    conv_lhs => rw [w]
    simp
  have mem : s ∈ ((winners p (best p record entries) entries).map Prod.fst).map seat := by
    obtain ⟨e, he, hs, ht⟩ := won
    rw [← names, ← hs]
    exact List.mem_map_of_mem (f := Prod.snd) (List.mem_map_of_mem (f := fun e : Entry K S => (e.1, e.2.1))
      (List.mem_filter.mpr ⟨he, by simpa using ht⟩))
  have := share_by_seat (p.at (best p record entries) - p.at record) _ seat s mem
  rw [← names, ← w] at this
  simpa [payTo, relay, not_le.mpr up, seats] using this

/-- What that does not give: a second key on another seat does help in a tie. Two players share 60 as
30 and 30. The first adds a key with the same answer on a third seat and holds 40. -/
theorem a_second_seat_helps_in_a_tie :
    let p : Prices := ⟨0, 10, 60, by decide⟩
    payTo (· ≠ 1) (relay p 0 [((0 : ℕ), (0 : ℕ), 10), (1, 1, 10)]).1 = 30 ∧
    payTo (· ≠ 1) (relay p 0 [((0 : ℕ), (0 : ℕ), 10), (1, 1, 10), (2, 2, 10)]).1 = 40 := by decide

end OnePlayer
/-! ## Why the runner-up is not paid -/

/-- The rule that looks fairer: every entry is paid for its margin over the next one below it. -/
def marginPay (p : Prices) (record : ℕ) (entries : List (K × ℕ)) : List (K × ℕ) :=
  entries.map fun e => (e.1, p.at e.2 - p.at (((entries.map Prod.snd).filter (· < e.2)).foldl max record))

/-- **The margin rule can be gamed by a second key.** You lead at `m`, a rival stands at `t`. Hand in
any poor answer `w` below the rival's under a second key: you gain the price of the way from the record
to `w`, and it comes out of the rival's pay. -/
theorem margin_rule_is_gameable (p : Prices) (record w t m : ℕ) (b : w < t) (c : t < m) :
    payTo (· ≠ 1) (marginPay p record [((0 : ℕ), m), (1, t), (2, w)])
      = payTo (· ≠ 1) (marginPay p record [((0 : ℕ), m), (1, t)]) + (p.at w - p.at record) := by
  have e1 : ¬ m < t := by omega
  have e2 : ¬ m < w := by omega
  have e3 : ¬ t < w := by omega
  have e4 : w < m := by omega
  have e5 : max (max record t) w = max record t := by omega
  simp [marginPay, payTo, total, b, c, e1, e2, e3, e4, e5]

/-- In numbers: 2 becomes 4 for the same best answer, and the rival's 3 becomes 1. -/
theorem margin_rule_in_numbers :
    let p : Prices := ⟨0, 10, 10, by decide⟩
    marginPay p 0 [((0 : ℕ), 5), (1, 3)] = [(0, 2), (1, 3)] ∧
    marginPay p 0 [((0 : ℕ), 5), (1, 3), (2, 2)] = [(0, 2), (1, 1), (2, 2)] := by decide

end Commons.Relay
