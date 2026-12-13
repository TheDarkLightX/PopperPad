/- Local Peershare scheduling. The operator supplies an eligible list and
   scores. The model concerns priority only. A turn grants no work.
   Positions for selection are in descending score order with ties broken
   locally. Rotation is in stable label order before this sorting. -/
namespace Peershare

def due (n spacing turn : Nat) : Option Nat :=
  if turn % spacing + 1 = spacing then some (turn / spacing % n) else none

theorem due_in_range (n spacing turn i : Nat) (hn : 0 < n)
    (h : due n spacing turn = some i) : i < n := by
  unfold due at h
  split at h
  · cases h
    exact Nat.mod_lt _ hn
  · contradiction

-- Each label has an explicit opportunity in every aligned rotation.
theorem own_turn (n spacing cycle i : Nat) (h : 0 < spacing) (hi : i < n) :
    due n spacing ((spacing-1) + spacing * (i + n*cycle)) = some i := by
  have hr : spacing-1 < spacing := by omega
  have he : spacing-1 + 1 = spacing := by omega
  unfold due
  rw [Nat.add_mul_mod_self_left, Nat.mod_eq_of_lt hr, if_pos he,
      Nat.add_mul_div_left _ _ h, Nat.div_eq_of_lt hr, Nat.zero_add,
      Nat.add_mul_mod_self_left, Nat.mod_eq_of_lt hi]

theorem other_turn (n spacing frame offset : Nat) (h : offset + 1 < spacing) :
    due n spacing (offset + spacing * frame) = none := by
  have lt : offset < spacing := by omega
  unfold due
  rw [Nat.add_mul_mod_self_left, Nat.mod_eq_of_lt lt, if_neg (by omega)]

def cut (k : Nat) : Option Nat → Nat
  | none => k
  | some r => if r < k then k else k-1

def pick (k : Nat) (d : Option Nat) (i : Nat) : Bool :=
  decide (i < cut k d ∨ d = some i)

theorem includes_due (k i : Nat) : pick k (some i) i = true := by simp [pick]

-- A new ranking each turn is allowed. Each stable label still has a turn.
theorem rotation (n spacing cycle k i : Nat) (h : 0 < spacing) (hi : i < n)
    (rank : Nat → Nat → Nat) :
    let t := (spacing-1) + spacing * (i + n*cycle)
    pick k ((due n spacing t).map (rank t)) (rank t i) = true := by
  dsimp only
  rw [own_turn n spacing cycle i h hi]
  exact includes_due _ _

def value (a : Nat → Bool) (score : Nat → Nat) : Nat → Nat
  | 0 => 0
  | n+1 => value a score n + if a n then score n else 0

def count (a : Nat → Bool) (n : Nat) := value a (fun _ => 1) n

theorem prefix_count (k n : Nat) : count (pick k none) n = min k n := by
  unfold count
  induction n with
  | zero => simp [value]
  | succ n ih =>
    rw [value, ih]
    simp [pick, cut]
    split <;> omega

theorem already_selected (k r : Nat) (inTop : r < k) :
    pick k (some r) = pick k none := by
  funext i
  simp [pick, cut, inTop]
  omega

theorem replacement_value (k r n : Nat) (outside : k-1 ≤ r) (score : Nat → Nat) :
    value (pick k (some r)) score n =
    value (pick (k-1) none) score n + if r < n then score r else 0 := by
  have chosen : ∀ i, pick k (some r) i = true ↔ i < k-1 ∨ r = i := by
    intro i
    simp [pick, cut]
    split <;> omega
  induction n with
  | zero => simp [value]
  | succ n ih =>
    rw [value, value, ih]
    by_cases eq : r = n
    · subst r
      have no : pick (k-1) none n = false := by simp [pick, cut, Nat.not_lt.mpr outside]
      simp [includes_due, no]
    · have h : r < n+1 ↔ r < n := by omega
      have same : pick k (some r) n = pick (k-1) none n := by
        apply Bool.eq_iff_iff.mpr
        rw [chosen]
        simp [pick, cut, eq]
      simp only [same, h]
      omega

theorem exact_slots (k n : Nat) (d : Option Nat) (pos : 0 < k) (cap : k ≤ n)
    (valid : ∀ i, d = some i → i < n) : count (pick k d) n = k := by
  cases d with
  | none => exact (prefix_count k n).trans (Nat.min_eq_left cap)
  | some r =>
    by_cases inside : r < k
    · rw [already_selected k r inside, prefix_count, Nat.min_eq_left cap]
    · have aux : count (pick k (some r)) n = count (pick (k-1) none) n + 1 := by
        unfold count
        rw [replacement_value k r n (by omega), if_pos (valid r rfl)]
      rw [aux, prefix_count]
      omega

-- Price each selection at a common threshold. A rival must also include
-- the mandatory label, so it cannot omit a chosen label below the cut.
theorem exchange_bound (a b : Nat → Bool) (s : Nat → Nat) (n price : Nat)
    (keep : ∀ i, i < n → a i = true → b i = false → price ≤ s i)
    (drop : ∀ i, i < n → a i = false → b i = true → s i ≤ price) :
    value b s n + count a n * price ≤ value a s n + count b n * price := by
  induction n with
  | zero => simp [value, count]
  | succ n ih =>
    have old := ih (fun i hi => keep i (by omega)) (fun i hi => drop i (by omega))
    have high := keep n (by omega)
    have low := drop n (by omega)
    unfold count at old ⊢
    simp only [value, Nat.add_mul]
    cases ha : a n <;> cases hb : b n <;> simp [ha, hb] at high low ⊢ <;> omega

theorem maximum_score (n k : Nat) (d : Option Nat) (s : Nat → Nat) (rival : Nat → Bool)
    (sorted : ∀ i j, i ≤ j → s j ≤ s i)
    (required : ∀ i, d = some i → rival i = true)
    (size : count rival n ≤ count (pick k d) n) :
    value rival s n ≤ value (pick k d) s n := by
  have bound := exchange_bound (pick k d) rival s n (s (cut k d)) (by
    intro i _ yes no
    have lt : i < cut k d := by
      simp only [pick, decide_eq_true_eq] at yes
      rcases yes with lt | eq
      · exact lt
      · have mandatory := required i eq
        rw [no] at mandatory
        contradiction
    exact sorted _ _ (Nat.le_of_lt lt)) (by
    intro i _ no _
    have low : cut k d ≤ i := by
      simp only [pick, decide_eq_false_iff_not] at no
      exact Nat.le_of_not_lt (fun lt => no (Or.inl lt))
    exact sorted _ _ low)
  have pay := Nat.mul_le_mul_right (s (cut k d)) size
  omega

-- No dependence on roster size or whether the roster changed this round.
theorem one_replacement (n k : Nat) (d : Option Nat) (s : Nat → Nat)
    (pos : 0 < k) (cap : k ≤ n) (valid : ∀ i, d = some i → i < n) :
    value (pick k none) s n ≤ value (pick k d) s n + s (k-1) := by
  cases d with
  | none => omega
  | some r =>
    by_cases inside : r < k
    · rw [already_selected k r inside]
      omega
    · have h : k-1 < k := by omega
      have last := replacement_value k (k-1) n (Nat.le_refl _) s
      rw [already_selected k (k-1) h, if_pos (show k-1 < n by omega)] at last
      rw [last, replacement_value k r n (by omega), if_pos (valid r rfl)]
      omega

-- An integer turn counter need only retain its phase for a fixed n and
-- spacing. These are the two observations used by the priority rule.
theorem repeats (n spacing t : Nat) (h : 0 < spacing) :
    due n spacing (t + spacing*n) = due n spacing t ∧
    (t + spacing*n) % n = t % n := by
  unfold due
  rw [Nat.add_mul_mod_self_left, Nat.add_mul_div_left _ _ h, Nat.add_mod_right,
      Nat.add_mul_mod_self_right]
  exact ⟨rfl, rfl⟩

-- Actual and baseline scores may change on every turn. Each opportunity
-- can lower the score by at most the chosen ceiling. No other turn incurs
-- a loss. Sum over a prefix starting at turn zero.
theorem cumulative_loss (spacing ceiling turns : Nat) (h : 0 < spacing)
    (baseline actual : Nat → Nat)
    (ordinary : ∀ t, t % spacing + 1 ≠ spacing → baseline t ≤ actual t)
    (special : ∀ t, baseline t ≤ actual t + ceiling) :
    value (fun _ => true) baseline turns ≤
      value (fun _ => true) actual turns + turns / spacing * ceiling := by
  induction turns with
  | zero => simp [value]
  | succ t ih =>
    have split : (t+1) / spacing = (t % spacing + 1) / spacing + t / spacing := by
      conv => lhs; rw [← Nat.mod_add_div t spacing, Nat.add_right_comm]
      rw [Nat.add_mul_div_left _ _ h]
    simp only [value, if_true, split]
    by_cases ht : t % spacing + 1 = spacing
    · have step := special t
      rw [ht, Nat.div_self h, Nat.add_mul, Nat.one_mul]
      omega
    · have step := ordinary t ht
      have less : t % spacing + 1 < spacing := by have := Nat.mod_lt t h; omega
      rw [Nat.div_eq_of_lt less, Nat.zero_add]
      omega

end Peershare
