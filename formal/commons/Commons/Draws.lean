import Mathlib

/-!
# Counting over draws

A tape is the list of draws somebody meets, first one first, each from the finite set `draws`. All
tapes of one length are equally likely when the draws are independent and uniform, so a chance is a
share of the tapes. What counts as good may depend on everything drawn before.
-/
namespace Commons.Draws
open Finset

variable {X : Type*} [DecidableEq X]

/-- Every list of `n` draws. -/
def tapes (draws : Finset X) : ℕ → Finset (List X)
  | 0 => {[]}
  | n + 1 => (draws ×ˢ tapes draws n).image fun p => p.1 :: p.2

theorem mem_tapes {draws : Finset X} {n : ℕ} {t : List X} : t ∈ tapes draws n ↔ t.length = n ∧ ∀ x ∈ t, x ∈ draws := by
  induction n generalizing t with
  | zero => cases t <;> simp [tapes]
  | succ n ih =>
    cases t with
    | nil => simp [tapes]
    | cons x rest =>
      simp only [tapes, mem_image, mem_product, Prod.exists, List.cons.injEq, List.length_cons, Nat.add_right_cancel_iff,
        List.mem_cons, forall_eq_or_imp]
      constructor
      · rintro ⟨a, b, ⟨ha, hb⟩, rfl, rfl⟩; exact ⟨(ih.mp hb).1, ha, (ih.mp hb).2⟩
      · rintro ⟨l, ha, hb⟩; exact ⟨x, rest, ⟨ha, ih.mpr ⟨l, hb⟩⟩, rfl, rfl⟩

-- Count the tapes with a property by their first draw.
theorem count_by_first (draws : Finset X) (n : ℕ) (good : List X → Prop) [DecidablePred good] :
    ((tapes draws (n + 1)).filter good).card = ∑ x ∈ draws, ((tapes draws n).filter fun t => good (x :: t)).card := by
  have inj : Function.Injective fun p : X × List X => p.1 :: p.2 := by
    rintro ⟨a, b⟩ ⟨c, d⟩ h; simpa using h
  rw [tapes, filter_image, card_image_of_injective _ inj, card_filter, sum_product]
  exact sum_congr rfl fun x _ => (card_filter _ _).symm

theorem count_tapes (draws : Finset X) (n : ℕ) : (tapes draws n).card = draws.card ^ n := by
  induction n with
  | zero => simp [tapes]
  | succ n ih =>
    have := count_by_first draws n fun _ => True
    simp only [filter_true, ih, sum_const, smul_eq_mul] at this
    rw [this, pow_succ, Nat.mul_comm]

/-- Every draw is good. `seen` holds the earlier draws, the latest first. -/
def All (good : List X → Finset X) : List X → List X → Prop
  | _, [] => True
  | seen, x :: rest => x ∈ good seen ∧ All good (x :: seen) rest

open scoped Classical in
/-- If at most `g` of the draws are good each time, whatever came before, at most `g ^ n` tapes are
good throughout. -/
theorem all_good (draws : Finset X) (good : List X → Finset X) (g : ℕ) (few : ∀ seen, (draws.filter (· ∈ good seen)).card ≤ g)
    (n : ℕ) (seen : List X) : ((tapes draws n).filter (All good seen)).card ≤ g ^ n := by
  induction n generalizing seen with
  | zero => simp [tapes, All, filter_singleton]
  | succ n ih =>
    rw [count_by_first]
    calc ∑ x ∈ draws, ((tapes draws n).filter fun t => All good seen (x :: t)).card
        = ∑ x ∈ draws, if x ∈ good seen then ((tapes draws n).filter (All good (x :: seen))).card else 0 :=
          sum_congr rfl fun x _ => by by_cases c : x ∈ good seen <;> simp [All, c]
      _ ≤ ∑ x ∈ draws, if x ∈ good seen then g ^ n else 0 :=
          sum_le_sum fun x _ => by split_ifs; exacts [ih _, le_rfl]
      _ = (draws.filter (· ∈ good seen)).card * g ^ n := by rw [← sum_filter, sum_const, smul_eq_mul]
      _ ≤ g ^ (n + 1) := by rw [pow_succ, Nat.mul_comm (g ^ n)]; exact Nat.mul_le_mul_right _ (few seen)

end Commons.Draws
