/- A certificate for any bipartite eligibility predicate. Keys stand for
   entries from the authenticated snapshot. The checker supplies the cover
   inequalities and equality of the two totals. No liveness assumption. -/
namespace PeerPool

abbrev Edge := Nat × Nat

def total (price : Nat → Nat) : List Nat → Nat
  | [] => 0
  | i :: rest => price i + total price rest

def dropKey (k : Nat) : List Nat → List Nat
  | [] => []
  | i :: rest => if k = i then rest else i :: dropKey k rest

theorem keep_other (k j : Nat) (xs : List Nat) (other : j ≠ k) (mem : j ∈ xs) :
    j ∈ dropKey k xs := by
  induction xs with
  | nil => simp at mem
  | cons i rest ih =>
    rw [dropKey]
    split
    next eq => subst i; exact (List.mem_cons.mp mem).resolve_left other
    next =>
      rw [List.mem_cons] at mem ⊢
      rcases mem with h | h
      · exact Or.inl h
      · exact Or.inr (ih h)

theorem remove_once (f : Nat → Nat) (k : Nat) (xs : List Nat) (mem : k ∈ xs) :
    f k + total f (dropKey k xs) = total f xs := by
  induction xs with
  | nil => simp at mem
  | cons i rest ih =>
    rw [dropKey, total]
    split
    next eq => rw [eq]
    next ne =>
      have := ih ((List.mem_cons.mp mem).resolve_left ne)
      rw [total]
      omega

theorem subset_price (f : Nat → Nat) (chosen keys : List Nat)
    (unique : chosen.Nodup) (included : ∀ i ∈ chosen, i ∈ keys) :
    total f chosen ≤ total f keys := by
  induction chosen generalizing keys with
  | nil => simp [total]
  | cons i rest ih =>
    obtain ⟨fresh, tail⟩ := List.nodup_cons.mp unique
    obtain ⟨mem, sub⟩ := List.forall_mem_cons.mp included
    have pay := remove_once f i keys mem
    have small := ih (dropKey i keys) tail (by
      intro j jmem
      exact keep_other i j keys (by intro eq; rw [eq] at jmem; contradiction) (sub j jmem))
    rw [total]
    omega

theorem edge_bound (u v weight : Nat → Nat) (t : Nat) (es : List Edge)
    (cover : ∀ e ∈ es, weight e.2 ≤ t + u e.1 + v e.2) :
    total weight (es.map Prod.snd) ≤
    es.length * t + total u (es.map Prod.fst) + total v (es.map Prod.snd) := by
  induction es with
  | nil => simp [total]
  | cons e rest ih =>
    obtain ⟨pay, tail⟩ := List.forall_mem_cons.mp cover
    have := ih tail
    simp only [List.map_cons, List.length_cons, total, Nat.add_mul, Nat.one_mul]
    omega

def feasible (workers jobs : List Nat) (eligible : Edge → Prop) (k : Nat) (es : List Edge) :=
  es.length ≤ k ∧ (es.map Prod.fst).Nodup ∧ (es.map Prod.snd).Nodup ∧
  (∀ w ∈ es.map Prod.fst, w ∈ workers) ∧ (∀ j ∈ es.map Prod.snd, j ∈ jobs) ∧
  ∀ e ∈ es, eligible e

theorem maximum_points (workers jobs : List Nat) (eligible : Edge → Prop)
    (k t : Nat) (u v weight : Nat → Nat)
    (cover : ∀ e, eligible e → weight e.2 ≤ t + u e.1 + v e.2)
    (selected : List Edge) (legal : feasible workers jobs eligible k selected)
    (tight : total weight (selected.map Prod.snd) = k*t + total u workers + total v jobs) :
    feasible workers jobs eligible k selected ∧
    ∀ alt, feasible workers jobs eligible k alt →
      total weight (alt.map Prod.snd) ≤ total weight (selected.map Prod.snd) := by
  refine ⟨legal, ?_⟩
  intro alt ok
  obtain ⟨size, dw, dj, sw, sj, edges⟩ := ok
  have a := subset_price u _ _ dw sw
  have b := subset_price v _ _ dj sj
  have c := Nat.mul_le_mul_right t size
  have d := edge_bound u v weight t alt (fun e mem => cover e (edges e mem))
  omega

-- The least price among eligible workers suffices to check the whole column.
theorem repriced (weight cutoff cheapest u : Nat) (le : cheapest ≤ u) :
    weight ≤ cutoff + (u-cutoff) + (weight - max cutoff cheapest) := by
  omega

theorem selected_tight (weight cutoff cheapest u v : Nat)
    (cheap : cheapest ≤ u) (paid : weight = u + v)
    (covered : weight ≤ cheapest + v) :
    (u - cutoff) + (weight - max cutoff cheapest) = weight - cutoff := by
  omega

-- The completed useful work and provider budget are inputs. No forecast,
-- number of aliases, or receipt timestamp supplies additional credit.
def share (budget denom n : Nat) := budget * n / denom

theorem split_bound (budget denom a b : Nat) (positive : 0 < denom) :
    share budget denom a + share budget denom b ≤ share budget denom (a+b) := by
  unfold share
  apply (Nat.le_div_iff_mul_le positive).mpr
  rw [Nat.add_mul, Nat.mul_add]
  exact Nat.add_le_add (Nat.div_mul_le_self _ _) (Nat.div_mul_le_self _ _)

theorem allocation_bound (budget denom : Nat) (xs : List Nat) (positive : 0 < denom) :
    total (share budget denom) xs ≤ share budget denom xs.sum := by
  induction xs with
  | nil => simp [total]
  | cons x xs ih =>
    rw [total, List.sum_cons]
    have := split_bound budget denom x xs.sum positive
    omega

theorem conserved (budget : Nat) (completed : List Nat) :
    total (share budget completed.sum) completed ≤ budget := by
  by_cases pos : 0 < completed.sum
  · have bound := allocation_bound budget completed.sum completed pos
    unfold share at bound
    rw [Nat.mul_div_cancel budget pos] at bound
    exact bound
  · have zero : completed.sum = 0 := by omega
    rw [zero]
    clear zero pos
    induction completed with
    | nil => simp [total]
    | cons x xs ih =>
      rw [total]
      have none : share budget 0 x = 0 := by simp [share]
      rw [none, Nat.zero_add]
      exact ih

theorem retain_provider (budget : Nat) (all others : List Nat)
    (accepted : others.sum ≤ all.sum) (positive : 0 < all.sum) :
    total (share budget all.sum) others ≤ budget := by
  have bound := allocation_bound budget all.sum others positive
  apply Nat.le_trans bound
  unfold share
  have le : budget * others.sum / all.sum ≤ budget * all.sum / all.sum :=
    Nat.div_le_div_right (Nat.mul_le_mul_left budget accepted)
  rw [Nat.mul_div_cancel budget positive] at le
  exact le

end PeerPool
