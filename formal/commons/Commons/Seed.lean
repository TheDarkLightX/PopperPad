import Commons.Draws

/-!
# Randomness nobody can choose

A round's draw mixes values that pledgers fixed before the game. Somebody who keeps a value back sees
what the draw would have been, and may not like it. In `core/seed.py` and `core/rounds.py` that voids
the round, strikes whoever kept the value back, and the same entries are drawn again without them.

What is assumed here and not proved: an honest pledger is left in every draw and is never struck, its
value is unknown until the round is locked, and the hash that mixes the values acts like a random
function. Then each new draw is uniform and independent of everything seen before.
-/
namespace Commons.Seed
open Finset Commons.Draws

variable {P X : Type*} [DecidableEq P] [DecidableEq X]

/-- The dishonest pledgers who are left play against the tape of draws. After seeing a draw they keep
back the values of `hide`, which may depend on every draw so far. If nobody left does, the draw stands
and they have won when it is a good one for them. Otherwise it is void and those are struck. -/
def Wins (hide : List X → Finset P) (good : List X → Finset X) : Finset P → List X → List X → Prop
  | _, _, [] => False
  | left, seen, x :: rest =>
    if hide (x :: seen) ∩ left = ∅ then x ∈ good seen else Wins hide good (left \ hide (x :: seen)) (x :: seen) rest

/-- The draw that stands, if the tape is long enough to get there. -/
def stands (hide : List X → Finset P) : Finset P → List X → List X → Option X
  | _, _, [] => none
  | left, seen, x :: rest =>
    if hide (x :: seen) ∩ left = ∅ then some x else stands hide (left \ hide (x :: seen)) (x :: seen) rest

/-- How many rounds of a whole game are void, when the game goes on after a draw that stands. -/
def voids (hide : List X → Finset P) : Finset P → List X → List X → ℕ
  | _, _, [] => 0
  | left, seen, x :: rest =>
    if hide (x :: seen) ∩ left = ∅ then voids hide left (x :: seen) rest else voids hide (left \ hide (x :: seen)) (x :: seen) rest + 1

omit [DecidableEq X] in
theorem fewer_left (h left : Finset P) (c : ¬ h ∩ left = ∅) : (left \ h).card < left.card := by
  refine card_lt_card ⟨sdiff_subset, fun back => c ?_⟩
  rw [← disjoint_iff_inter_eq_empty]
  exact disjoint_of_subset_right back disjoint_sdiff

omit [DecidableEq X] in
/-- `k` dishonest pledgers see at most `k + 1` draws before one stands. -/
theorem a_draw_stands (hide : List X → Finset P) (left : Finset P) (seen tape : List X) (long : left.card < tape.length) :
    ∃ i, ∃ h : i < tape.length, i ≤ left.card ∧ stands hide left seen tape = some tape[i] := by
  induction tape generalizing left seen with
  | nil => simp at long
  | cons x rest ih =>
    by_cases c : hide (x :: seen) ∩ left = ∅
    · exact ⟨0, by simp, Nat.zero_le _, by simp [stands, c]⟩
    · have fewer := fewer_left _ _ c
      obtain ⟨i, hi, le, e⟩ := ih (left \ hide (x :: seen)) (x :: seen) (by simp only [List.length_cons] at long; omega)
      exact ⟨i + 1, by simpa using hi, by omega, by simp [stands, c, e]⟩

omit [DecidableEq X] in
/-- Over a whole game, however many rounds it has, at most `k` rounds are void. -/
theorem few_voids (hide : List X → Finset P) (left : Finset P) (seen tape : List X) : voids hide left seen tape ≤ left.card := by
  induction tape generalizing left seen with
  | nil => simp [voids]
  | cons x rest ih =>
    unfold voids
    split_ifs with c
    · exact ih _ _
    · have := fewer_left _ _ c
      have := ih (left \ hide (x :: seen)) (x :: seen)
      omega

omit [DecidableEq X] in
theorem wins_needs_luck (hide : List X → Finset P) (good : List X → Finset X) (left : Finset P) (seen tape : List X)
    (w : Wins hide good left seen tape) : Some good seen tape := by
  induction tape generalizing left seen with
  | nil => exact w
  | cons x rest ih =>
    unfold Wins at w
    split_ifs at w
    · exact Or.inl w
    · exact Or.inr (ih _ _ w)

open scoped Classical in
/-- **Keeping values back buys one more draw each.** Whatever the `k` dishonest pledgers do, and even
if what is good for them changes with every draw, the share of tapes on which a good draw stands is at
most `(k + 1)` times the share `g / |draws|` of good draws. -/
theorem withholding_bound (hide : List X → Finset P) (good : List X → Finset X) (dishonest : Finset P) (draws : Finset X) (g : ℕ)
    (few : ∀ seen, (draws.filter (· ∈ good seen)).card ≤ g) :
    ((tapes draws (dishonest.card + 1)).filter (Wins hide good dishonest [])).card * draws.card
      ≤ (dishonest.card + 1) * g * (tapes draws (dishonest.card + 1)).card := by
  rw [count_tapes]
  refine le_trans (Nat.mul_le_mul_right _ (card_le_card fun t ht => ?_)) (some_good draws good g few (dishonest.card + 1) [])
  rw [mem_filter] at ht ⊢
  exact ⟨ht.1, wins_needs_luck _ _ _ _ _ ht.2⟩

open scoped Classical in
/-- The same as a chance. -/
theorem withholding_chance (hide : List X → Finset P) (good : List X → Finset X) (dishonest : Finset P) (draws : Finset X) (g : ℕ)
    (some_draw : draws.Nonempty) (few : ∀ seen, (draws.filter (· ∈ good seen)).card ≤ g) :
    (((tapes draws (dishonest.card + 1)).filter (Wins hide good dishonest [])).card : ℚ) / (tapes draws (dishonest.card + 1)).card
      ≤ (dishonest.card + 1) * (g / draws.card) := by
  have pos : (0 : ℚ) < draws.card := by exact_mod_cast some_draw.card_pos
  have all : (0 : ℚ) < (tapes draws (dishonest.card + 1)).card := by rw [count_tapes]; push_cast; positivity
  have := withholding_bound hide good dishonest draws g few
  rw [div_le_iff₀ all, ← mul_le_mul_iff_left₀ pos]
  calc _ ≤ (((dishonest.card + 1) * g * (tapes draws (dishonest.card + 1)).card : ℕ) : ℚ) := by exact_mod_cast this
    _ = _ := by push_cast; field_simp

/-- The plan that uses every chance: while a draw is bad, the next of `k` pledgers keeps back. -/
def oneByOne {k : ℕ} (good : Finset X) : List X → Finset (Fin k)
  | [] => ∅
  | x :: seen => if x ∈ good then ∅ else univ.filter fun i => i.val = seen.length

theorem one_by_one_wins {k : ℕ} (good : Finset X) (seen tape : List X) (len : seen.length + tape.length ≤ k + 1) :
    Wins (oneByOne good) (fun _ => good) (univ.filter fun i : Fin k => seen.length ≤ i.val) seen tape ↔ Some (fun _ => good) seen tape := by
  induction tape generalizing seen with
  | nil => simp [Wins, Some]
  | cons x rest ih =>
    simp only [List.length_cons] at len
    unfold Wins Some oneByOne
    by_cases c : x ∈ good
    · simp [c]
    · simp only [c, if_false, false_or]
      by_cases last : seen.length < k
      · have some : ¬ (univ.filter fun i : Fin k => i.val = seen.length) ∩ (univ.filter fun i : Fin k => seen.length ≤ i.val) = ∅ := by
          exact Nonempty.ne_empty ⟨⟨seen.length, last⟩, by simp⟩
        have next : (univ.filter fun i : Fin k => seen.length ≤ i.val) \ (univ.filter fun i : Fin k => i.val = seen.length)
            = univ.filter fun i : Fin k => (x :: seen).length ≤ i.val := by
          ext i; simp; omega
        rw [if_neg some, next]
        exact ih (x :: seen) (by simp only [List.length_cons]; omega)
      · have none : (univ.filter fun i : Fin k => i.val = seen.length) ∩ (univ.filter fun i : Fin k => seen.length ≤ i.val) = ∅ := by
          ext i; have := i.isLt; simp; omega
        have : rest = [] := by
          rw [← List.length_eq_zero_iff]; omega
        simp [none, this, Some]

open scoped Classical in
/-- The bound is honest: that plan really gets `k + 1` tries, and wins unless all of them are bad. -/
theorem withholding_exact (k : ℕ) (draws good : Finset X) (sub : good ⊆ draws) :
    ((tapes draws (k + 1)).filter (Wins (oneByOne (k := k) good) (fun _ => good) univ [])).card + (draws.card - good.card) ^ (k + 1)
      = draws.card ^ (k + 1) := by
  rw [← some_good_exact draws good sub (k + 1) []]
  congr 2
  refine filter_congr fun t ht => ?_
  have := one_by_one_wins (k := k) good [] t (by rw [(mem_tapes.mp ht).1]; simp)
  simpa using this

/-! ## The other rule: mix whatever is shown -/

/-- **If a missing value does not void the round, `k` pledgers choose among `2 ^ k` draws.** Every set
`S` of values kept back gives its own draw, and once the honest values are out the dishonest pledgers
can work out all of them. Only when all `2 ^ k` draws are bad have they nothing to choose. -/
theorem choosing_exact [Fintype X] (dishonest : Finset P) (good : Finset X) :
    (univ.filter fun draw : {S // S ∈ dishonest.powerset} → X => ∃ S, draw S ∈ good).card
        + (Fintype.card X - good.card) ^ 2 ^ dishonest.card
      = Fintype.card X ^ 2 ^ dishonest.card := by
  have count : Fintype.card {S // S ∈ dishonest.powerset} = 2 ^ dishonest.card := by
    rw [Fintype.card_coe, card_powerset]
  have none : (univ.filter fun draw : {S // S ∈ dishonest.powerset} → X => ¬ ∃ S, draw S ∈ good).card
      = (Fintype.card X - good.card) ^ 2 ^ dishonest.card := by
    have : (univ.filter fun draw : {S // S ∈ dishonest.powerset} → X => ¬ ∃ S, draw S ∈ good) = Fintype.piFinset fun _ => goodᶜ := by
      ext draw; simp
    rw [this, Fintype.card_piFinset, prod_const, card_univ, card_compl, count]
  rw [← none, card_filter_add_card_filter_not, card_univ, Fintype.card_fun, count]

/-- In numbers, for the host and three of eight witnesses, and a draw that is good for them one time in
a hundred: at most five in a hundred with this rule, more than fourteen with the other. -/
theorem four_pledgers : ((4 : ℚ) + 1) * (1 / 100) = 5 / 100 ∧ 14 / 100 < 1 - ((99 : ℚ) / 100) ^ 2 ^ 4 := by norm_num

end Commons.Seed
