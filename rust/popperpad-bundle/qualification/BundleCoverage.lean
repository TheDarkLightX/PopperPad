import Init

namespace PopperPad

structure Interval where
  start : Nat
  stop : Nat

def ranks (interval : Interval) : List Nat :=
  List.range' interval.start (interval.stop - interval.start)

/-- Visiting intervals in list order visits every rank exactly once, in increasing order.
Empty or reversed component intervals are excluded. -/
def Exact (lo hi : Nat) (parts : List Interval) : Prop :=
  lo ≤ hi ∧ (∀ p ∈ parts, p.start < p.stop) ∧
    parts.flatMap ranks = List.range' lo (hi - lo)

/-- Every nonempty interval starts at the preceding endpoint, with the prescribed endpoints.
Strict positivity and adjacency imply sorted starts. -/
def Adjacent (lo hi : Nat) : List Interval → Prop
  | [] => lo = hi
  | p :: ps => p.start = lo ∧ p.start < p.stop ∧ Adjacent p.stop hi ps

theorem exact_iff_adjacent (lo hi : Nat) (parts : List Interval) :
    Exact lo hi parts ↔ Adjacent lo hi parts := by
  induction parts generalizing lo with
  | nil =>
    simp [Exact, Adjacent, ← List.length_eq_zero_iff]
    omega
  | cons p ps ih =>
    constructor
    · rintro ⟨bounds, nonempty, cover⟩
      have positive := nonempty p (by simp)
      simp only [List.flatMap_cons, ranks] at cover
      have lengthEq := congrArg List.length cover
      simp only [List.length_append, List.length_range'] at lengthEq
      have split : hi - lo = (p.stop - p.start) + (hi - lo - (p.stop - p.start)) := by omega
      have splitCover :
          List.range' p.start (p.stop - p.start) ++ ps.flatMap ranks =
          List.range' lo (p.stop - p.start) ++
            List.range' (lo + (p.stop - p.start)) (hi - lo - (p.stop - p.start)) := by
        rw [List.range'_append_1, ← split]
        exact cover
      have hlen :
          (List.range' p.start (p.stop - p.start)).length =
            (List.range' lo (p.stop - p.start)).length := by simp
      have prefixEq := List.append_inj_left splitCover hlen
      have starts : p.start = lo := by
        rcases (List.range'_inj.mp prefixEq).2 with zero | equal
        · omega
        · exact equal
      have tailEq := List.append_inj_right splitCover hlen
      have endpoint : lo + (p.stop - p.start) = p.stop := by omega
      have remaining : hi - lo - (p.stop - p.start) = hi - p.stop := by omega
      rw [endpoint, remaining] at tailEq
      exact ⟨starts, positive, (ih p.stop).mp
        ⟨by omega, fun q h => nonempty q (by simp [h]), tailEq⟩⟩
    · rintro ⟨starts, positive, tail⟩
      rcases (ih p.stop).mpr tail with ⟨bounds, nonempty, cover⟩
      refine ⟨by omega, ?_, ?_⟩
      · intro q membership
        rcases List.mem_cons.mp membership with equal | rest
        · simpa [equal] using positive
        · exact nonempty q rest
      · simp only [List.flatMap_cons, ranks, cover]
        have endpoint : p.start + (p.stop - p.start) = p.stop := by omega
        have lengths : (p.stop - p.start) + (hi - p.stop) = hi - lo := by omega
        conv => lhs; arg 2; arg 1; rw [← endpoint]
        rw [List.range'_append_1, lengths, starts]

theorem adjacent_start_lower (lo hi : Nat) (parts : List Interval)
    (cover : Adjacent lo hi parts) : ∀ p ∈ parts, lo ≤ p.start := by
  induction parts generalizing lo with
  | nil => simp
  | cons first rest ih =>
    rcases cover with ⟨start, positive, tail⟩
    intro p membership
    rcases List.mem_cons.mp membership with rfl | mem
    · omega
    · have later := ih first.stop tail p mem
      omega

theorem adjacent_sorted (lo hi : Nat) (parts : List Interval)
    (cover : Adjacent lo hi parts) :
    parts.Pairwise (fun a b => a.start < b.start) := by
  induction parts generalizing lo with
  | nil => simp
  | cons first rest ih =>
    rcases cover with ⟨_, positive, tail⟩
    apply List.pairwise_cons.mpr
    refine ⟨?_, ih first.stop tail⟩
    intro p membership
    have later := adjacent_start_lower first.stop hi rest tail p membership
    omega

theorem exact_cover (n : Nat) (parts : List Interval) :
    Exact 0 n parts ↔ Adjacent 0 n parts :=
  exact_iff_adjacent 0 n parts

#print axioms exact_iff_adjacent
#print axioms exact_cover
#print axioms adjacent_sorted

end PopperPad
