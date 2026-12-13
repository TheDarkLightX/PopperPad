/- An exact square test stays authoritative. The filter only removes candidates
   that cannot pass. The lemmas apply to every positive quarter-modulus and
   every ordered input list, including a final partial block. -/
namespace PeerSquares

def residue (m x : Nat) := x * x % m

theorem period (d x : Nat) : residue (4*d) (x + 2*d) = residue (4*d) x := by
  have identity : (x + 2*d) * (x + 2*d) = x*x + 4*d*(x+d) := by
    grind
  unfold residue
  rw [identity, Nat.add_mul_mod_self_left]

theorem reduce (d x : Nat) : residue (4*d) (x % (2*d)) = residue (4*d) x := by
  have multiples (a k : Nat) : residue (4*d) (a + 2*d*k) = residue (4*d) a := by
    induction k with
    | zero => simp
    | succ k ih => rw [Nat.mul_succ, ← Nat.add_assoc, period, ih]
  conv => rhs; rw [← Nat.mod_add_div x (2*d)]
  exact (multiples _ _).symm

def keep (d n x : Nat) : Bool :=
  decide ((n - residue (4*d) (x % (2*d))) % (4*d) ∈
    (List.range (2*d)).map (residue (4*d)))

theorem keep_solution (d : Nat) (positive : 0 < d) (a b : Nat) :
    keep d (a*a + b*b) a = true := by
  unfold keep
  apply decide_eq_true
  rw [reduce, List.mem_map]
  refine ⟨b % (2*d), List.mem_range.mpr (Nat.mod_lt _ (by omega)), ?_⟩
  rw [reduce]
  unfold residue
  have rest : a*a + b*b - a*a % (4*d) = b*b + 4*d * (a*a / (4*d)) := by
    have := Nat.mod_add_div (a*a) (4*d)
    omega
  rw [rest, Nat.add_mul_mod_self_left]

theorem first_witness (d : Nat) (positive : 0 < d) (n : Nat)
    (hit : Nat → Bool) (sound : ∀ a, hit a = true → ∃ b, n = a*a + b*b)
    (xs : List Nat) : (xs.filter (keep d n)).find? hit = xs.find? hit := by
  induction xs with
  | nil => rfl
  | cons x xs ih =>
    cases hx : hit x with
    | false => cases hk : keep d n x <;> simp [List.filter, List.find?, hk, hx, ih]
    | true =>
      obtain ⟨b, eq⟩ := sound x hx
      have hk : keep d n x = true := by rw [eq]; exact keep_solution d positive x b
      simp [List.filter, List.find?, hk, hx]

end PeerSquares
