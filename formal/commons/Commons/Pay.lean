import Mathlib

/-!
# What a pay rule can and cannot do when keys are free

`f n` is what one key is paid for `n` checked units. The first part holds for any such rule. The
second part is the rule in `core/pay.py`: `per_unit`, and `share` for equal bests in a relay.
-/
namespace Commons.Pay
open Finset

/-! ## Any rule -/

/-- Working under two keys never pays more than working under one. -/
def SplitProof (f : ℕ → ℚ) : Prop := ∀ a b, f a + f b ≤ f (a + b)

/-- Pooling the work of two people under one key never pays more than working apart. -/
def MergeProof (f : ℕ → ℚ) : Prop := ∀ a b, f (a + b) ≤ f a + f b

/-- Any number of keys: the parts together never earn more than the whole. -/
theorem SplitProof.sum_le {f : ℕ → ℚ} (h : SplitProof f) (h0 : 0 ≤ f 0) (parts : List ℕ) :
    (parts.map f).sum ≤ f parts.sum := by
  induction parts with
  | nil => simpa using h0
  | cons a rest ih =>
    simp only [List.map_cons, List.sum_cons]
    exact le_trans (by linarith) (h a rest.sum)

/-- A rule that neither splitting nor pooling can improve is a fixed price per unit, and only that. -/
theorem linear_iff (f : ℕ → ℚ) : (SplitProof f ∧ MergeProof f) ↔ ∀ n, f n = n * f 1 := by
  constructor
  · rintro ⟨s, m⟩ n
    have add : ∀ a b, f (a + b) = f a + f b := fun a b => le_antisymm (m a b) (s a b)
    induction n with
    | zero => have := add 0 0; simp at this ⊢; linarith
    | succ k ih => rw [add, ih]; push_cast; ring
  · intro h
    refine ⟨fun a b => ?_, fun a b => ?_⟩ <;>
      · rw [h (a + b), h a, h b]; push_cast; linarith

/-- Both halves are needed. Paying the square of the work survives splitting but rewards pooling. -/
theorem square_rewards_pooling : SplitProof (fun n => (n : ℚ) ^ 2) ∧ ¬ MergeProof (fun n => (n : ℚ) ^ 2) := by
  refine ⟨fun a b => ?_, fun h => ?_⟩
  · push_cast
    nlinarith [mul_nonneg (Nat.cast_nonneg (α := ℚ) a) (Nat.cast_nonneg (α := ℚ) b)]
  · have := h 1 1
    norm_num at this

/-- Paying a welcome gift on top of the work survives pooling but rewards splitting. -/
theorem gift_rewards_splitting :
    MergeProof (fun n => if n = 0 then 0 else (n : ℚ) + 1) ∧ ¬ SplitProof (fun n => if n = 0 then 0 else (n : ℚ) + 1) := by
  refine ⟨fun a b => ?_, fun h => ?_⟩
  · rcases Nat.eq_zero_or_pos a with rfl | ha
    · simp
    rcases Nat.eq_zero_or_pos b with rfl | hb
    · simp
    · simp only [Nat.add_eq_zero_iff, ha.ne', hb.ne', and_self, if_false]
      push_cast; linarith
  · have := h 1 1
    norm_num at this

/-- The hard limit. If splitting cannot pay, somebody `k` times larger is paid at least `k` times as
much. No rule over free keys can pay large players a lower rate. -/
theorem no_discount_for_size {f : ℕ → ℚ} (h : SplitProof f) (n k : ℕ) (hk : 0 < k) :
    k * f n ≤ f (k * n) := by
  induction k, hk using Nat.le_induction with
  | base => simp
  | succ k _ ih =>
    have := h (k * n) n
    push_cast
    rw [show (k + 1) * n = k * n + n by ring]
    linarith

/-- `0 < k` is needed: a split-proof rule may charge a fee, and zero keys pay no fee. -/
theorem no_discount_needs_a_player : SplitProof (fun n => (n : ℚ) - 1) ∧ ¬ (0 : ℚ) * ((5 : ℕ) - 1) ≤ ((0 * 5 : ℕ) : ℚ) - 1 := by
  refine ⟨fun a b => ?_, by norm_num⟩
  push_cast; linarith

/-- The same fact as a designer meets it: a bonus for the small is a bonus for splitting. -/
theorem small_bonus_is_splittable {f : ℕ → ℚ} {n k : ℕ} (hk : 0 < k) (h : f (k * n) < k * f n) :
    ¬ SplitProof f :=
  fun s => absurd (no_discount_for_size s n k hk) (not_le.mpr h)

/-! ## `per_unit` -/

section PerUnit
variable {R K : Type*} [DecidableEq K]

/-- The units of the results `done` that were handed in under key `k`. Every result has one author. -/
def checked (done : Finset R) (units : R → ℕ) (author : R → K) (k : K) : ℕ :=
  ∑ r ∈ done with author r = k, units r

/-- `per_unit` in `core/pay.py`. A key that is owed nothing is left out there and is 0 here. -/
def perUnit (work rate : ℕ) : ℕ := work * rate

/-- What a set of keys earns depends on which results they handed in, not on how the results are
spread over the keys. -/
theorem keys_earn_what_their_results_earn (done : Finset R) (units : R → ℕ) (author : R → K) (rate : ℕ) (mine : Finset K) :
    ∑ k ∈ mine, perUnit (checked done units author k) rate = (∑ r ∈ done with author r ∈ mine, units r) * rate := by
  unfold perUnit checked
  rw [← Finset.sum_mul]
  congr 1
  rw [← Finset.sum_fiberwise_of_maps_to (s := done.filter fun r => author r ∈ mine) (t := mine) (g := author)
    (fun r hr => (Finset.mem_filter.mp hr).2)]
  refine Finset.sum_congr rfl fun k hk => Finset.sum_congr ?_ fun _ _ => rfl
  ext r
  simp only [Finset.mem_filter]
  constructor
  · rintro ⟨h, rfl⟩; exact ⟨⟨h, hk⟩, rfl⟩
  · rintro ⟨⟨h, _⟩, e⟩; exact ⟨h, e⟩

/-- Two ways to spread the same results over the same person's keys pay that person the same. -/
theorem spreading_changes_nothing (done : Finset R) (units : R → ℕ) (one other : R → K) (rate : ℕ) (mine : Finset K)
    (same : ∀ r ∈ done, one r ∈ mine ↔ other r ∈ mine) :
    ∑ k ∈ mine, perUnit (checked done units one k) rate = ∑ k ∈ mine, perUnit (checked done units other k) rate := by
  rw [keys_earn_what_their_results_earn, keys_earn_what_their_results_earn, Finset.filter_congr same]

/-- What the host owes for a round is the rate times the checked units, whoever did them. -/
theorem total_owed [Fintype K] (done : Finset R) (units : R → ℕ) (author : R → K) (rate : ℕ) :
    ∑ k, perUnit (checked done units author k) rate = (∑ r ∈ done, units r) * rate := by
  simpa using keys_earn_what_their_results_earn done units author rate Finset.univ

end PerUnit

/-- One author per result is needed. If a result counted for every key that hands it in, one result
of three units under two keys would be paid twice. -/
theorem a_result_counted_twice_pays_twice :
    ∑ k : Fin 2, perUnit (∑ c ∈ ({(0, 0), (0, 1)} : Finset (Fin 1 × Fin 2)) with c.2 = k, 3) 1
      = 2 * perUnit 3 1 := by decide

/-! ## `share` -/

/-- `_even` in `core/pay.py`: what part `i` of `parts` gets. The first `amount % parts` get one more. -/
def even (amount parts i : ℕ) : ℕ := amount / parts + if i < amount % parts then 1 else 0

/-- Nothing is lost and nothing is made up. -/
theorem even_total (amount parts : ℕ) (h : 0 < parts) : ∑ i ∈ range parts, even amount parts i = amount := by
  unfold even
  rw [sum_add_distrib, sum_const, card_range, smul_eq_mul, ← card_filter]
  have : (range parts).filter (fun i => i < amount % parts) = range (amount % parts) := by
    ext i; simp only [mem_filter, mem_range]
    exact ⟨fun h => h.2, fun hi => ⟨hi.trans (Nat.mod_lt _ h), hi⟩⟩
  rw [this, card_range]
  exact Nat.div_add_mod amount parts

/-- With nobody to share with, the amount stays where it was. -/
theorem even_total_needs_somebody : ∑ i ∈ range 0, even 5 0 i ≠ 5 := by decide

/-- Two parts differ by at most one. -/
theorem even_is_even (amount parts i j : ℕ) : even amount parts i ≤ even amount parts j + 1 := by
  unfold even; split_ifs <;> omega

/-- The names in the order in which they first appear, as a Python dict keeps them. -/
def firsts {S : Type*} [DecidableEq S] : List S → List S
  | [] => []
  | s :: rest => s :: (firsts rest).filter (· ≠ s)

section Share
variable {K S : Type*} [DecidableEq S]

theorem mem_firsts {s : S} {l : List S} : s ∈ firsts l ↔ s ∈ l := by
  induction l with
  | nil => simp [firsts]
  | cons a rest ih =>
    by_cases h : s = a <;> simp [firsts, ih, h]

theorem firsts_nodup (l : List S) : (firsts l).Nodup := by
  induction l with
  | nil => simp [firsts]
  | cons a rest ih =>
    simp only [firsts, List.nodup_cons, List.mem_filter]
    exact ⟨by simp, ih.filter _⟩

/-- The seats behind the claims, each with its keys. -/
def seatsOf (claims : List (K × S)) : List (List K) :=
  (firsts (claims.map Prod.snd)).map fun s => (claims.filter fun c => c.2 = s).map Prod.fst

/-- Hand `amount` to a list of parts by `even`. -/
def spread {α : Type*} (amount : ℕ) (parts : List α) : List (α × ℕ) :=
  parts.zipIdx.map fun (a, i) => (a, even amount parts.length i)

/-- `share` in `core/pay.py`: evenly between the seats, then between the keys on one seat. A key that
gets nothing is left out there and has a 0 here. -/
def share (amount : ℕ) (claims : List (K × S)) : List (K × ℕ) :=
  (spread amount (seatsOf claims)).flatMap fun (keys, part) => spread part keys

def total {α : Type*} (rows : List (α × ℕ)) : ℕ := (rows.map Prod.snd).sum

theorem total_append {α : Type*} (a b : List (α × ℕ)) : total (a ++ b) = total a + total b := by
  simp [total]

theorem total_flatMap {α β : Type*} (l : List α) (f : α → List (β × ℕ)) :
    total (l.flatMap f) = (l.map fun a => total (f a)).sum := by
  induction l with
  | nil => rfl
  | cons a rest ih => simp [total_append, ih]

theorem amounts_spread {α : Type*} (amount : ℕ) (parts : List α) :
    (spread amount parts).map Prod.snd = (List.range parts.length).map (even amount parts.length) := by
  apply List.ext_getElem <;> simp [spread]

theorem names_spread {α : Type*} (amount : ℕ) (parts : List α) : (spread amount parts).map Prod.fst = parts := by
  apply List.ext_getElem <;> simp [spread]

theorem total_spread {α : Type*} (amount : ℕ) (parts : List α) (h : parts ≠ []) : total (spread amount parts) = amount := by
  rw [total, amounts_spread]
  exact even_total amount parts.length (List.length_pos_iff.mpr h)

theorem seatsOf_ne_nil {claims : List (K × S)} (h : claims ≠ []) : seatsOf claims ≠ [] := by
  cases claims with
  | nil => exact absurd rfl h
  | cons c rest => simp [seatsOf, firsts]

theorem seat_has_keys {claims : List (K × S)} {keys : List K} (h : keys ∈ seatsOf claims) : keys ≠ [] := by
  simp only [seatsOf, List.mem_map, mem_firsts] at h
  obtain ⟨s, ⟨c, hc, rfl⟩, rfl⟩ := h
  intro e
  have : c ∈ claims.filter fun d => d.2 = c.2 := by simp [hc]
  rw [List.map_eq_nil_iff.mp e] at this
  simp at this

/-- Every unit of the amount is handed out, once, as soon as there is one claim. -/
theorem share_total (amount : ℕ) (claims : List (K × S)) (h : claims ≠ []) : total (share amount claims) = amount := by
  rw [share, total_flatMap]
  have : (spread amount (seatsOf claims)).map (fun a => total (spread a.2 a.1)) = (spread amount (seatsOf claims)).map Prod.snd := by
    refine List.map_congr_left fun a ha => total_spread _ _ (seat_has_keys (claims := claims) ?_)
    rw [← names_spread amount (seatsOf claims)]
    exact List.mem_map_of_mem ha
  rw [this]
  exact total_spread amount _ (seatsOf_ne_nil h)

-- Only the keys that claimed are paid.
theorem share_only_claims {amount : ℕ} {claims : List (K × S)} {row : K × ℕ} (h : row ∈ share amount claims) :
    ∃ s, (row.1, s) ∈ claims := by
  simp only [share, List.mem_flatMap] at h
  obtain ⟨⟨keys, part⟩, hk, hr⟩ := h
  have k1 : keys ∈ seatsOf claims := by
    rw [← names_spread amount (seatsOf claims)]; exact List.mem_map_of_mem (f := Prod.fst) hk
  have k2 : row.1 ∈ keys := by
    rw [← names_spread part keys]; exact List.mem_map_of_mem hr
  simp only [seatsOf, List.mem_map] at k1
  obtain ⟨s, _, rfl⟩ := k1
  simp only [List.mem_map, List.mem_filter] at k2
  obtain ⟨⟨k, t⟩, ⟨hc, _⟩, e⟩ := k2
  exact ⟨t, by simpa [← e] using hc⟩

/-- What the keys on seat `s` get together is one even part per seat. How many keys sit there does not
appear in it. -/
theorem share_by_seat (amount : ℕ) (keys : List K) (seat : K → S) (s : S) (h : s ∈ keys.map seat) :
    total ((share amount (keys.map fun k => (k, seat k))).filter fun row => seat row.1 = s)
      = even amount (firsts (keys.map seat)).length ((firsts (keys.map seat)).idxOf s) := by
  set names := firsts (keys.map seat) with hn
  have hs : s ∈ names := mem_firsts.mpr h
  have form : seatsOf (keys.map fun k => (k, seat k)) = names.map fun t => keys.filter fun k => seat k = t := by
    simp only [seatsOf, List.map_map, hn]
    congr 1
    funext t
    simp [List.filter_map, Function.comp_def]
  have rows : ∀ t part, (spread part (keys.filter fun k => seat k = t)).filter (fun row => seat row.1 = s)
      = if t = s then spread part (keys.filter fun k => seat k = t) else [] := by
    intro t part
    have inside : ∀ row ∈ spread part (keys.filter fun k => seat k = t), seat row.1 = t := by
      intro row hr
      have : row.1 ∈ keys.filter fun k => seat k = t := by
        rw [← names_spread part (keys.filter fun k => seat k = t)]; exact List.mem_map_of_mem hr
      simpa using (List.mem_filter.mp this).2
    split_ifs with e
    · exact List.filter_eq_self.mpr fun row hr => by simp [inside row hr, e]
    · exact List.filter_eq_nil_iff.mpr fun row hr => by simp [inside row hr, e]
  have fill : ∀ part, total (spread part (keys.filter fun k => seat k = s)) = part := by
    intro part
    refine total_spread _ _ ?_
    obtain ⟨k, hk, rfl⟩ := List.mem_map.mp h
    exact List.ne_nil_of_mem (List.mem_filter.mpr ⟨hk, by simp⟩)
  have count : names.length = (seatsOf (keys.map fun k => (k, seat k))).length := by rw [form]; simp
  rw [share, List.filter_flatMap, total_flatMap, count, form]
  have step : ∀ (l : List S) (n i : ℕ), l.Nodup →
      (((l.map fun t => keys.filter fun k => seat k = t).zipIdx i).map fun a =>
        total ((spread (even amount n a.2) a.1).filter fun row => seat row.1 = s)).sum
        = if s ∈ l then even amount n (i + l.idxOf s) else 0 := by
    intro l n
    induction l with
    | nil => intro i _; simp
    | cons t rest ih =>
      intro i nd
      rw [List.nodup_cons] at nd
      simp only [List.map_cons, List.zipIdx_cons, List.sum_cons, rows, ih (i + 1) nd.2]
      by_cases e : t = s
      · subst e; simp [nd.1, fill]
      · have e' : ¬ s = t := fun h => e h.symm
        by_cases m : s ∈ rest
        · simp [e, e', m, total, Nat.add_assoc, Nat.add_comm 1]
        · simp [e, e', m, total]
  have := step names (names.map fun t => keys.filter fun k => seat k = t).length 0 (firsts_nodup _)
  rw [if_pos hs, Nat.zero_add] at this
  rw [← this, spread, List.map_map]
  rfl

end Share
end Commons.Pay
