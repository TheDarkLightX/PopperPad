/- Models of the peer planner and catalog. Capacities and step requirements
   come from one validated snapshot. These lemmas do not model the transport,
   authentication, clocks, or the implementation of a hash table. -/
namespace PeerSearch

def peak : List Nat → Nat
  | [] => 0
  | n :: ns => max n (peak ns)

theorem reaches_peak (steps : Nat) (positive : 0 < steps) (ns : List Nat) :
    steps ≤ peak ns ↔ ∃ n ∈ ns, steps ≤ n := by
  induction ns with
  | nil => simp [peak, Nat.not_le.mpr positive]
  | cons n ns ih =>
    have split : steps ≤ peak (n :: ns) ↔ steps ≤ n ∨ steps ≤ peak ns := by
      simp only [peak]
      omega
    rw [split, ih]
    simp

-- The map contains precisely the uncovered workers. A missing worker is
-- distinct from a worker that cannot run this job.
def fits (free : Nat → Option Nat) (steps key : Nat) :=
  ∃ n, free key = some n ∧ steps ≤ n

theorem uncovered_edge (free : Nat → Option Nat) (ns : List Nat)
    (listed : ∀ n, n ∈ ns ↔ ∃ key, free key = some n)
    (target : Option Nat) (steps : Nat) (positive : 0 < steps) :
    (∃ key, (target = none ∨ target = some key) ∧ fits free steps key) ↔
      match target with
      | none => steps ≤ peak ns
      | some key => fits free steps key := by
  cases target with
  | some key => simp
  | none =>
    simp only [true_or, true_and, reaches_peak steps positive ns]
    constructor
    · rintro ⟨key, n, atKey, enough⟩
      exact ⟨n, (listed n).mpr ⟨key, atKey⟩, enough⟩
    · rintro ⟨n, mem, enough⟩
      obtain ⟨key, atKey⟩ := (listed n).mp mem
      exact ⟨key, n, atKey, enough⟩

-- Compare filtering the whole catalog then fetching against probing only
-- the requested keys. The order and any all-or-nothing refusal are observable.
theorem ordered_offers {α : Type} (active requests : List Nat)
    (visible : Nat → Bool) (payload : Nat → α) :
    requests.mapM (fun k => if k ∈ active.filter visible then some (payload k) else none) =
    requests.mapM (fun k => if k ∈ active ∧ visible k then some (payload k) else none) := by
  simp [List.mem_filter]

end PeerSearch
