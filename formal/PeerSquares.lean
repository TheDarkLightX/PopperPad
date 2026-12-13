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

-- Odd factors use a complete period. A factor divisible by four uses
-- the shorter period from reduce.
theorem full_period (m x : Nat) : residue m (x % m) = residue m x := by
  unfold residue
  rw [Nat.mul_mod x x m]

def keep (m width n x : Nat) : Bool :=
  decide ((n - residue m x) % m ∈ (List.range width).map (residue m))

theorem keep_solution (m width : Nat) (positive : 0 < width)
    (cycle : ∀ x, residue m (x % width) = residue m x)
    (a b : Nat) : keep m width (a*a + b*b) a = true := by
  unfold keep
  apply decide_eq_true
  rw [List.mem_map]
  refine ⟨b % width, List.mem_range.mpr (Nat.mod_lt _ positive), ?_⟩
  rw [cycle]
  unfold residue
  have rest : a*a + b*b - a*a % m = b*b + m * (a*a / m) := by
    have := Nat.mod_add_div (a*a) m
    omega
  rw [rest, Nat.add_mul_mod_self_left]

-- Given the previous surviving offset a % p, a stage constructs the
-- corresponding offset for the longer period and the new test retains it.
theorem lift_solution (p m width : Nat) (hp : 0 < p) (hw : 0 < width)
    (cycle : ∀ x, residue m (x % width) = residue m x) (a b : Nat) :
    ∃ k, k < width ∧ a % (p * width) = p*k + a % p ∧
      keep m width (a*a + b*b) (p*k + a % p) = true := by
  let r := a % (p * width)
  have bound : r < p * width := Nat.mod_lt _ (Nat.mul_pos hp hw)
  have old : r % p = a % p := Nat.mod_mod_of_dvd _ (Nat.dvd_mul_right p width)
  have form : p*(r/p) + a % p = r := by
    rw [← old, Nat.add_comm, Nat.mod_add_div]
  have same : residue m r = residue m a := by
    rw [← cycle r, ← cycle a]
    exact congrArg (residue m) (Nat.mod_mod_of_dvd a (Nat.dvd_mul_left width p))
  refine ⟨r/p, (Nat.div_lt_iff_lt_mul hp).mpr ?_, form.symm, ?_⟩
  · rw [Nat.mul_comm]
    exact bound
  · rw [form]
    have pass := keep_solution m width hw cycle a b
    unfold keep at pass ⊢
    rw [same]
    exact pass

-- Expansion in block order cannot invert two offsets from different blocks.
theorem ordered_blocks (p i j x y : Nat) (inside : x < p) (earlier : i < j) :
    p*i + x < p*j + y := by
  have h : p*(i+1) ≤ p*j := Nat.mul_le_mul_left p earlier
  rw [Nat.mul_succ] at h
  omega

theorem first_witness (n : Nat) (allowed hit : Nat → Bool)
    (necessary : ∀ a b, n = a*a + b*b → allowed a = true)
    (sound : ∀ a, hit a = true → ∃ b, n = a*a + b*b)
    (xs : List Nat) : (xs.filter allowed).find? hit = xs.find? hit := by
  induction xs with
  | nil => rfl
  | cons x xs ih =>
    cases hx : hit x with
    | false => cases hk : allowed x <;> simp [List.filter, List.find?, hk, hx, ih]
    | true =>
      obtain ⟨b, eq⟩ := sound x hx
      have hk := necessary x b eq
      simp [List.filter, List.find?, hk, hx]

end PeerSquares
