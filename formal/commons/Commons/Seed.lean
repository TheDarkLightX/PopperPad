import Commons.Witnesses

/-!
# Randomness nobody can choose

For a level field every witness promises its values before the game. After the lock each shows its value for
the round, and the seed mixes the values that count (`mix` in `seed.rs`, `scored_page` in `rounds.rs`). A
round needs at least `few` of them. A dishonest witness sees the others first and may keep its own back, so
the question is how much that choice is worth.

`mixed set values` is the seed when exactly the values of `set` count.
-/
namespace Commons.Seed
open Finset Commons.Witnesses

variable {W V X : Type*} [Fintype W] [DecidableEq W] [Fintype V] [DecidableEq V] [Fintype X] [DecidableEq X]

/-- What a mixing function must do: whoever knows every value but that of `w` knows nothing about the seed.
Every seed comes from equally many values of `w`. Nothing is asked about how two different sets relate. -/
def Hides (mixed : Finset W → (W → V) → X) (set : Finset W) (w : W) : Prop :=
  ∀ values x, (univ.filter fun v => mixed set (Function.update values w v) = x).card * Fintype.card X = Fintype.card V

omit [Fintype W] [DecidableEq V] in
/-- **One unknown value is enough.** Somebody who knows all other values, and has chosen some of them, still
finds that a good seed comes up exactly as often as if it were drawn with a fair die. -/
theorem one_unknown_value_is_enough (mixed : Finset W → (W → V) → X) (set : Finset W) (w : W) (hides : Hides mixed set w)
    (values : W → V) (good : Finset X) :
    (univ.filter fun v => mixed set (Function.update values w v) ∈ good).card * Fintype.card X = good.card * Fintype.card V := by
  have split : (univ.filter fun v => mixed set (Function.update values w v) ∈ good).card
      = ∑ x ∈ good, (univ.filter fun v => mixed set (Function.update values w v) = x).card := by
    rw [card_eq_sum_card_fiberwise (f := fun v => mixed set (Function.update values w v)) (t := good)
      (fun v hv => by simpa using hv)]
    refine sum_congr rfl fun x hx => ?_
    congr 1
    ext v
    simp only [mem_filter, mem_univ, true_and]
    exact ⟨fun h => h.2, fun h => ⟨h ▸ hx, h⟩⟩
  rw [split, sum_mul, sum_congr rfl fun x _ => hides values x, sum_const, smul_eq_mul]

omit [Fintype W] in
/-- Such functions exist. Adding the values up, in any finite group, hides each of them. A real hash is only
believed to do so for everybody who cannot try all values. -/
theorem adding_up_hides {G : Type*} [AddCommGroup G] [Fintype G] [DecidableEq G] (set : Finset W) (w : W) (hw : w ∈ set) :
    Hides (fun set (values : W → G) => ∑ u ∈ set, values u) set w := by
  intro values x
  have one : (univ.filter fun v => ∑ u ∈ set, Function.update values w v u = x) = {x - ∑ u ∈ set.erase w, values u} := by
    ext v
    rw [mem_filter, mem_singleton, ← add_sum_erase set _ hw, Function.update_self]
    have : ∑ u ∈ set.erase w, Function.update values w v u = ∑ u ∈ set.erase w, values u :=
      sum_congr rfl fun u hu => Function.update_of_ne (ne_of_mem_erase hu) _ _
    rw [this, eq_sub_iff_add_eq]
    simp
  simp [one]

/-- All the ways the honest values can fall, when the others have fixed theirs before. -/
def draws (honest : Finset W) (fixed : W → V) : Finset (W → V) := univ.filter fun values => ∀ w ∉ honest, values w = fixed w

/-- One set of values that count: the share of draws with a good seed is the share of good seeds. -/
theorem share_of_one_set (mixed : Finset W → (W → V) → X) (honest set : Finset W) (fixed : W → V) (w : W) (hw : w ∈ honest)
    (hides : Hides mixed set w) (good : Finset X) :
    ((draws honest fixed).filter fun values => mixed set values ∈ good).card * Fintype.card X * Fintype.card V
      = (draws honest fixed).card * good.card * Fintype.card V := by
  have swap : ∑ p ∈ draws honest fixed ×ˢ (univ : Finset V), (if mixed set (Function.update p.1 w p.2) ∈ good then 1 else 0)
      = ∑ p ∈ draws honest fixed ×ˢ (univ : Finset V), if mixed set p.1 ∈ good then 1 else 0 := by
    refine sum_nbij' (fun p => (Function.update p.1 w p.2, p.1 w)) (fun p => (Function.update p.1 w p.2, p.1 w)) ?_ ?_ ?_ ?_ ?_
    · intro p hp
      simp only [draws, mem_product, mem_filter, mem_univ, true_and, and_true] at hp ⊢
      intro u hu
      rw [Function.update_of_ne (fun e => hu (by rw [e]; exact hw))]; exact hp u hu
    · intro p hp
      simp only [draws, mem_product, mem_filter, mem_univ, true_and, and_true] at hp ⊢
      intro u hu
      rw [Function.update_of_ne (fun e => hu (by rw [e]; exact hw))]; exact hp u hu
    · intro p _; simp
    · intro p _; simp
    · intro p _; rfl
  rw [sum_product, sum_product] at swap
  have left : ∀ values : W → V, (∑ v : V, if mixed set (Function.update values w v) ∈ good then 1 else 0)
      = (univ.filter fun v => mixed set (Function.update values w v) ∈ good).card := fun values => (card_filter _ _).symm
  have right : ∀ values : W → V, (∑ _v : V, if mixed set values ∈ good then 1 else 0)
      = (if mixed set values ∈ good then 1 else 0) * Fintype.card V := fun values => by
    rw [sum_const, smul_eq_mul, card_univ, Nat.mul_comm]
  simp only [left, right] at swap
  rw [← sum_mul, ← card_filter] at swap
  have scaled := congrArg (· * Fintype.card X) swap
  simp only [sum_mul, one_unknown_value_is_enough mixed set w hides, sum_const, smul_eq_mul] at scaled
  calc _ = ((draws honest fixed).filter fun values => mixed set values ∈ good).card * Fintype.card V * Fintype.card X := by ring
    _ = (draws honest fixed).card * (good.card * Fintype.card V) := scaled.symm
    _ = _ := by ring

/-- **What a choice is worth.** The others see all values and then decide which set counts, out of the sets
in `may`. If each of those sets has the value of an honest witness in it, the share of draws in which they
find a good seed is at most the number of sets times the share of good seeds. -/
theorem choice_bound [Nonempty V] (mixed : Finset W → (W → V) → X) (honest : Finset W) (fixed : W → V) (may : Finset (Finset W))
    (hides : ∀ set ∈ may, ∃ w ∈ honest, Hides mixed set w) (good : Finset X) :
    ((draws honest fixed).filter fun values => ∃ set ∈ may, mixed set values ∈ good).card * Fintype.card X
      ≤ may.card * good.card * (draws honest fixed).card := by
  have cover : ((draws honest fixed).filter fun values => ∃ set ∈ may, mixed set values ∈ good)
      ⊆ may.biUnion fun set => (draws honest fixed).filter fun values => mixed set values ∈ good := by
    intro values h
    obtain ⟨a, set, hs, hg⟩ := mem_filter.mp h
    exact mem_biUnion.mpr ⟨set, hs, mem_filter.mpr ⟨a, hg⟩⟩
  have each : ∀ set ∈ may, ((draws honest fixed).filter fun values => mixed set values ∈ good).card * Fintype.card X
      = (draws honest fixed).card * good.card := by
    intro set hs
    obtain ⟨w, hw, h⟩ := hides set hs
    exact Nat.eq_of_mul_eq_mul_right Fintype.card_pos (share_of_one_set mixed honest set fixed w hw h good)
  calc _ ≤ (∑ set ∈ may, ((draws honest fixed).filter fun values => mixed set values ∈ good).card) * Fintype.card X :=
        Nat.mul_le_mul_right _ ((card_le_card cover).trans card_biUnion_le)
    _ = ∑ set ∈ may, (draws honest fixed).card * good.card := by rw [sum_mul]; exact sum_congr rfl each
    _ = _ := by rw [sum_const, smul_eq_mul]; ring

/-! ## Which sets there are to choose from -/

/-- The sets that can count when every honest value does. -/
def withAllHonest (honest : Finset W) : Finset (Finset W) := univ.filter fun set => honest ⊆ set

/-- All sets that are large enough for a round. -/
def largeEnough (W : Type*) [Fintype W] [DecidableEq W] : Finset (Finset W) :=
  univ.filter fun set => few (Fintype.card W) ≤ set.card

/-- `k` dishonest witnesses choose among `2 ^ k` seeds, as long as every honest value counts. -/
theorem choices_with_all_honest (honest : Finset W) : (withAllHonest honest).card = 2 ^ honestᶜ.card := by
  rw [← card_powerset]
  refine card_nbij' (fun set => set \ honest) (fun set => set ∪ honest) ?_ ?_ ?_ ?_
  · intro set _
    simp only [mem_coe, mem_powerset]
    exact fun w hw => mem_compl.mpr (mem_sdiff.mp hw).2
  · intro set _
    simp [withAllHonest]
  · intro set h
    simp only [withAllHonest, coe_filter, mem_univ, true_and, Set.mem_setOf_eq] at h
    exact sdiff_union_of_subset h
  · intro set h
    simp only [mem_coe, mem_powerset] at h
    ext w
    simp only [mem_sdiff, mem_union]
    constructor
    · rintro ⟨a | a, b⟩
      · exact a
      · exact absurd a b
    · intro a; exact ⟨Or.inl a, mem_compl.mp (h a)⟩

/-- **A round of a level field.** Most witnesses are honest, and every honest value counts. Then `k`
dishonest ones find a seed they like in at most `2 ^ k` times the share of seeds they like. -/
theorem withholding_bound [Nonempty V] (some : 0 < Fintype.card W) (mixed : Finset W → (W → V) → X) (honest : Finset W)
    (majority : most (Fintype.card W) ≤ honest.card) (fixed : W → V) (hides : ∀ set, ∀ w ∈ set, Hides mixed set w) (good : Finset X) :
    ((draws honest fixed).filter fun values => ∃ set ∈ withAllHonest honest, mixed set values ∈ good).card * Fintype.card X
      ≤ 2 ^ honestᶜ.card * good.card * (draws honest fixed).card := by
  rw [← choices_with_all_honest honest]
  refine choice_bound mixed honest fixed _ (fun set hs => ?_) good
  obtain ⟨w, hw⟩ : honest.Nonempty := card_pos.mp (by unfold most at majority; omega)
  exact ⟨w, hw, hides set w ((mem_filter.mp hs).2 hw)⟩

/-- The same if honest values can be left out too. A round still needs `few` values, so one honest value is
among them, and the bound is the number of sets of that size or larger. -/
theorem withholding_bound_worst [Nonempty V] (some : 0 < Fintype.card W) (mixed : Finset W → (W → V) → X) (honest : Finset W)
    (majority : most (Fintype.card W) ≤ honest.card) (fixed : W → V) (hides : ∀ set, ∀ w ∈ set, Hides mixed set w) (good : Finset X) :
    ((draws honest fixed).filter fun values => ∃ set ∈ largeEnough W, mixed set values ∈ good).card * Fintype.card X
      ≤ (largeEnough W).card * good.card * (draws honest fixed).card := by
  refine choice_bound mixed honest fixed _ (fun set hs => ?_) good
  obtain ⟨w, hw, h⟩ := (few_include_an_honest_one some honest).mpr majority set (mem_filter.mp hs).2
  exact ⟨w, h, hides set w hw⟩

theorem count_large_enough : (largeEnough W).card
    = ∑ i ∈ (range (Fintype.card W + 1)).filter (few (Fintype.card W) ≤ ·), (Fintype.card W).choose i := by
  rw [largeEnough, card_eq_sum_card_fiberwise (f := card) (t := (range (Fintype.card W + 1)).filter (few (Fintype.card W) ≤ ·))
    (fun set h => by simpa [Nat.lt_succ_iff, card_le_univ] using h)]
  refine sum_congr rfl fun i hi => ?_
  rw [← card_univ, ← card_powersetCard]
  congr 1
  ext set
  simp only [mem_filter, mem_univ, true_and, mem_powersetCard, subset_univ]
  exact ⟨fun h => h.2, fun h => ⟨h ▸ (mem_filter.mp hi).2, h⟩⟩

/-- In numbers, for 1, 3, 5, 7 and 8 witnesses. -/
theorem choices_worst : (largeEnough (Fin 1)).card = 1 ∧ (largeEnough (Fin 3)).card = 4 ∧ (largeEnough (Fin 5)).card = 16 ∧
    (largeEnough (Fin 7)).card = 64 ∧ (largeEnough (Fin 8)).card = 163 := by
  simp only [count_large_enough, Fintype.card_fin]
  decide

omit [Fintype X] [DecidableEq X] in
/-- **Without a floor the others can know the seed.** If a round could count fewer than `few` values, it
could count dishonest ones alone. Those are fixed before the game, so no draw of the honest values matters. -/
theorem without_a_floor_the_seed_is_known (mixed : Finset W → (W → V) → X) (honest set : Finset W) (alone : Disjoint set honest)
    (only : ∀ a b : W → V, (∀ w ∈ set, a w = b w) → mixed set a = mixed set b) (fixed : W → V) :
    ∀ values ∈ draws honest fixed, mixed set values = mixed set fixed := by
  intro values h
  exact only _ _ fun w hw => (mem_filter.mp h).2 w (disjoint_left.mp alone hw)

/-- With half of an even number dishonest that can happen in spite of the floor: they are `few` themselves. -/
theorem half_can_fix_the_seed : ∃ set ∈ largeEnough (Fin 4), Disjoint set {0, 1} := by decide

/-- The bound is no idle worry. When all choices give independent fair draws, the others find a good seed
unless every one of them is bad. -/
theorem choosing_exact {I : Type*} [Fintype I] [DecidableEq I] (good : Finset X) :
    (univ.filter fun draw : I → X => ∃ i, draw i ∈ good).card + (Fintype.card X - good.card) ^ Fintype.card I
      = Fintype.card X ^ Fintype.card I := by
  have none : (univ.filter fun draw : I → X => ¬ ∃ i, draw i ∈ good).card = (Fintype.card X - good.card) ^ Fintype.card I := by
    have : (univ.filter fun draw : I → X => ¬ ∃ i, draw i ∈ good) = Fintype.piFinset fun _ => goodᶜ := by
      ext draw; simp
    rw [this, Fintype.card_piFinset, prod_const, card_univ, card_compl]
  rw [← none, card_filter_add_card_filter_not, card_univ, Fintype.card_fun]

end Commons.Seed
