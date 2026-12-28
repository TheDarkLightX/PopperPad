import Mathlib

/-!
# Clearing a circle of debts without money

`owes a b` is what `a` still owes `b`. A proposal is a list of debts `(debtor, creditor, amount)` that
are struck off together, as in `circle` in `core/credit.py`. That code accepts a proposal only when
`net` is zero for everybody and every debt covers what is struck off it.
-/
namespace Commons.Circles
open Finset

abbrev Edge (P : Type*) := P × P × ℕ

section
variable {P : Type*} [Fintype P] [DecidableEq P]

/-- What a proposal strikes off the debt from `a` to `b`. -/
def cut (edges : List (Edge P)) (a b : P) : ℤ := (edges.map fun e => if e.1 = a ∧ e.2.1 = b then (e.2.2 : ℤ) else 0).sum

/-- The debts after the circle. -/
def clear (owes : P → P → ℤ) (edges : List (Edge P)) (a b : P) : ℤ := owes a b - cut edges a b

/-- What a person is freed from, less what they give up. -/
def net (edges : List (Edge P)) (p : P) : ℤ :=
  (edges.map fun e => (if e.1 = p then (e.2.2 : ℤ) else 0) - if e.2.1 = p then (e.2.2 : ℤ) else 0).sum

/-- What a person is owed, less what they owe. -/
def position (owes : P → P → ℤ) (p : P) : ℤ := ∑ q, owes q p - ∑ q, owes p q

theorem cut_row (edges : List (Edge P)) (p : P) :
    ∑ q, cut edges p q - ∑ q, cut edges q p = net edges p := by
  induction edges with
  | nil => simp [cut, net]
  | cons e rest ih =>
    have out : ∑ q, (if e.1 = p ∧ e.2.1 = q then (e.2.2 : ℤ) else 0) = if e.1 = p then (e.2.2 : ℤ) else 0 := by
      by_cases c : e.1 = p <;> simp [c]
    have inn : ∑ q, (if e.1 = q ∧ e.2.1 = p then (e.2.2 : ℤ) else 0) = if e.2.1 = p then (e.2.2 : ℤ) else 0 := by
      by_cases c : e.2.1 = p <;> simp [c]
    unfold cut net at *
    simp only [List.map_cons, List.sum_cons, Finset.sum_add_distrib, out, inn]
    linarith

-- Clearing moves a person's position by exactly their `net`.
theorem position_after (owes : P → P → ℤ) (edges : List (Edge P)) (p : P) :
    position (clear owes edges) p = position owes p + net edges p := by
  have := cut_row edges p
  unfold position clear
  simp only [Finset.sum_sub_distrib]
  linarith

/-- **Nobody wins or loses, exactly when the proposal is balanced.** The check on `net` is not only
enough, it is needed. -/
theorem position_unchanged_iff (owes : P → P → ℤ) (edges : List (Edge P)) :
    (∀ p, position (clear owes edges) p = position owes p) ↔ ∀ p, net edges p = 0 := by
  simp [position_after]

omit [Fintype P] in
/-- No debt turns into a claim when nothing larger than the debt is struck off it. -/
theorem stays_a_debt (owes : P → P → ℤ) (edges : List (Edge P)) (enough : ∀ a b, cut edges a b ≤ owes a b) (a b : P) :
    0 ≤ clear owes edges a b := by
  have := enough a b
  unfold clear; linarith

/-- The total of all debts falls by the sum of the amounts, balanced or not. -/
theorem total_falls (owes : P → P → ℤ) (edges : List (Edge P)) :
    ∑ a, ∑ b, clear owes edges a b = (∑ a, ∑ b, owes a b) - (edges.map fun e => (e.2.2 : ℤ)).sum := by
  have all : ∑ a, ∑ b, cut edges a b = (edges.map fun e => (e.2.2 : ℤ)).sum := by
    induction edges with
    | nil => simp [cut]
    | cons e rest ih =>
      have one : ∑ a, ∑ b, (if e.1 = a ∧ e.2.1 = b then (e.2.2 : ℤ) else 0) = e.2.2 := by
        rw [Finset.sum_eq_single e.1]
        · simp
        · intro a _ ne; simp [Ne.symm ne]
        · simp
      unfold cut at *
      simp only [List.map_cons, List.sum_cons, Finset.sum_add_distrib, one, ih]
  unfold clear
  simp only [Finset.sum_sub_distrib, all]

/-- A plain circle: every member owes the next one, and the same amount is struck off all debts. -/
def ring (members : List P) (next : P → P) (amount : ℕ) : List (Edge P) := members.map fun p => (p, next p, amount)

omit [Fintype P] in
theorem ring_is_balanced (members : List P) (next : Equiv.Perm P) (amount : ℕ) (once : members.Nodup)
    (closed : ∀ p, p ∈ members ↔ next p ∈ members) (p : P) : net (ring members next amount) p = 0 := by
  have count : ∀ q : P, (members.map fun m => if m = q then (amount : ℤ) else 0).sum = if q ∈ members then (amount : ℤ) else 0 := by
    intro q
    clear closed
    induction members with
    | nil => simp
    | cons m rest ih =>
      rw [List.nodup_cons] at once
      simp only [List.map_cons, List.sum_cons, ih once.2, List.mem_cons]
      by_cases c : m = q
      · subst c; simp [once.1]
      · simp [c, Ne.symm c]
  have split : net (ring members next amount) p
      = (members.map fun m => if m = p then (amount : ℤ) else 0).sum - (members.map fun m => if next m = p then (amount : ℤ) else 0).sum := by
    unfold net ring
    clear once closed count
    induction members with
    | nil => simp
    | cons m rest ih => simp only [List.map_cons, List.sum_cons, ih]; ring
  have turn : (members.map fun m => if next m = p then (amount : ℤ) else 0)
      = members.map fun m => if m = next.symm p then (amount : ℤ) else 0 := by
    refine List.map_congr_left fun m _ => ?_
    simp [Equiv.eq_symm_apply]
  have same : next.symm p ∈ members ↔ p ∈ members := by simpa using closed (next.symm p)
  rw [split, turn, count, count]
  simp [same]

/-- The total falls by the amount once for every member. -/
theorem ring_total (owes : P → P → ℤ) (members : List P) (next : P → P) (amount : ℕ) :
    ∑ a, ∑ b, clear owes (ring members next amount) a b = (∑ a, ∑ b, owes a b) - members.length * amount := by
  rw [total_falls]
  simp [ring, Function.comp_def]

end

/-- Struck off half way round, a circle takes from one and gives to another. That is why it takes
effect as a whole or not at all. -/
theorem half_a_circle_is_not_fair :
    net [((0 : Fin 3), 1, 5), (1, 2, 5), (2, 0, 5)] = (fun _ => 0) ∧ net [((0 : Fin 3), 1, 5), (1, 2, 5)] = ![5, 0, -5] := by
  constructor <;> decide

end Commons.Circles
