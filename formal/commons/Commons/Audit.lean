import Commons.Draws

/-!
# Spot checks on stored files

A file has `n` pieces and its keeper has lost some. A question names `k` different pieces, chosen after
the keeper can no longer change what is lost. The keeper passes only if every named piece is intact.
-/
namespace Commons.Audit
open Nat Finset Commons.Draws

variable {α : Type*} [DecidableEq α]

/-- Every question that can be asked. -/
def questions (pieces : Finset α) (k : ℕ) : Finset (Finset α) := pieces.powersetCard k

/-- The questions a keeper passes are the choices of `k` among the intact pieces. -/
theorem passing_audits (pieces lost : Finset α) (h : lost ⊆ pieces) (k : ℕ) :
    ((questions pieces k).filter fun s => Disjoint s lost).card = (pieces.card - lost.card).choose k := by
  have : (questions pieces k).filter (fun s => Disjoint s lost) = (pieces \ lost).powersetCard k := by
    ext s
    simp only [questions, mem_filter, mem_powersetCard, subset_sdiff]
    tauto
  rw [this, card_powersetCard, card_sdiff_of_subset h]

/-- The chance to pass one question with `bad` of `n` pieces lost, `(n - bad)` choose `k` over `n` choose
`k`, is at most `((n - bad) / n) ^ k`. Asking for different pieces is never worse for the owner than
asking for each piece by a separate draw. -/
theorem escape_bound (n bad k : ℕ) : (n - bad).choose k * n ^ k ≤ n.choose k * (n - bad) ^ k := by
  rcases le_total n bad with most | h
  · rw [Nat.sub_eq_zero_of_le most]
    cases k <;> simp
  have key : ∀ k, (n - bad).descFactorial k * n ^ k ≤ n.descFactorial k * (n - bad) ^ k := by
    intro k
    induction k with
    | zero => simp
    | succ k ih =>
      rw [descFactorial_succ, descFactorial_succ, pow_succ, pow_succ]
      have step : (n - bad - k) * n ≤ (n - k) * (n - bad) := by
        rcases le_total (n - bad) k with a | a
        · simp [Nat.sub_eq_zero_of_le a]
        · obtain ⟨m, rfl⟩ := Nat.exists_eq_add_of_le h
          obtain ⟨j, hj⟩ := Nat.exists_eq_add_of_le a
          have e : bad + m - bad = m := by omega
          rw [e] at hj ⊢
          subst hj
          have e1 : k + j - k = j := by omega
          have e2 : bad + (k + j) - k = bad + j := by omega
          rw [e1, e2]; nlinarith
      calc (n - bad - k) * (n - bad).descFactorial k * (n ^ k * n)
          = ((n - bad).descFactorial k * n ^ k) * ((n - bad - k) * n) := by ring
        _ ≤ (n.descFactorial k * (n - bad) ^ k) * ((n - k) * (n - bad)) := Nat.mul_le_mul ih step
        _ = _ := by ring
  have hk := key k
  rw [descFactorial_eq_factorial_mul_choose, descFactorial_eq_factorial_mul_choose] at hk
  refine Nat.le_of_mul_le_mul_left ?_ (factorial_pos k)
  calc k ! * ((n - bad).choose k * n ^ k) = k ! * (n - bad).choose k * n ^ k := by ring
    _ ≤ k ! * n.choose k * (n - bad) ^ k := hk
    _ = k ! * (n.choose k * (n - bad) ^ k) := by ring

open scoped Classical in
/-- **Many days.** `lost seen` is what is missing when the next question comes. It may change every day
and depend on all earlier questions, as long as at least `bad` pieces are missing each time. The share
of all runs of `days` questions that the keeper passes is at most `((n - bad) / n) ^ (k * days)`. -/
theorem many_days (pieces : Finset α) (lost : List (Finset α) → Finset α) (bad k days : ℕ)
    (inside : ∀ seen, lost seen ⊆ pieces) (enough : ∀ seen, bad ≤ (lost seen).card) :
    ((tapes (questions pieces k) days).filter (All (fun seen => (questions pieces k).filter fun s => Disjoint s (lost seen)) [])).card
        * pieces.card ^ (k * days)
      ≤ (tapes (questions pieces k) days).card * (pieces.card - bad) ^ (k * days) := by
  have few : ∀ seen, ((questions pieces k).filter (· ∈ (questions pieces k).filter fun s => Disjoint s (lost seen))).card
      ≤ (pieces.card - bad).choose k := by
    intro seen
    have same : (questions pieces k).filter (· ∈ (questions pieces k).filter fun s => Disjoint s (lost seen))
        = (questions pieces k).filter fun s => Disjoint s (lost seen) := by ext s; simp
    have count := passing_audits pieces (lost seen) (inside seen) k
    rw [same]
    refine le_trans (le_of_eq ?_) (Nat.choose_le_choose k (Nat.sub_le_sub_left (enough seen) _))
    rw [← count]
  have total : (questions pieces k).card = pieces.card.choose k := card_powersetCard _ _
  calc _ ≤ (pieces.card - bad).choose k ^ days * pieces.card ^ (k * days) := Nat.mul_le_mul_right _ (all_good _ _ _ few days [])
    _ = ((pieces.card - bad).choose k * pieces.card ^ k) ^ days := by rw [mul_pow, ← pow_mul]
    _ ≤ (pieces.card.choose k * (pieces.card - bad) ^ k) ^ days := Nat.pow_le_pow_left (escape_bound _ _ _) _
    _ = _ := by rw [mul_pow, ← pow_mul, count_tapes, total]

/-- In numbers, with twenty pieces in each question as in `core/shelf.py`: with a tenth of the pieces
gone, three questions in a row are passed less than one time in five hundred. With a hundredth gone,
thirty in a row are passed less than one time in four hundred. -/
theorem in_numbers : ((9 : ℚ) / 10) ^ (20 * 3) < 1 / 500 ∧ ((99 : ℚ) / 100) ^ (20 * 30) < 1 / 400 := by
  rw [pow_mul (99 / 100 : ℚ)]; norm_num

/-- The question must be unknown until it is asked. A keeper who knows it can lose any number of the
other pieces and pass. -/
theorem a_known_question_proves_nothing (pieces s : Finset α) (hs : s ⊆ pieces) (bad : ℕ) (room : bad + s.card ≤ pieces.card) :
    ∃ lost ⊆ pieces, lost.card = bad ∧ Disjoint s lost := by
  have : bad ≤ (pieces \ s).card := by rw [card_sdiff_of_subset hs]; omega
  obtain ⟨lost, sub, card⟩ := exists_subset_card_eq this
  exact ⟨lost, sub.trans sdiff_subset, card, (disjoint_sdiff.mono_right sub)⟩

end Commons.Audit
