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

-- A finite row is sufficient at every magnitude when its width divides the
-- modulus. The checked premise concerns just the two original residues.
theorem checked_row (m width a b : Nat) (positive : 0 < m) (periodDivides : width ∣ m)
    (accept : Nat → Bool)
    (checked : ∀ u < m, ∀ v < m, (u*u + v*v) % m = (a*a + b*b) % m →
      accept (u % width) = true) :
    accept (a % width) = true := by
  rw [← Nat.mod_mod_of_dvd a periodDivides]
  apply checked _ (Nat.mod_lt _ positive) (b % m) (Nat.mod_lt _ positive)
  rw [Nat.add_mod, Nat.add_mod (a*a) (b*b)]
  change (residue m (a % m) + residue m (b % m)) % m =
         (residue m a + residue m b) % m
  rw [full_period, full_period]

-- Given the previous surviving offset a % p, a stage constructs the
-- corresponding offset for the longer period and the new test retains it.
theorem lift_solution (p width a : Nat) (hp : 0 < p) (hw : 0 < width)
    (accept : Nat → Bool) (kept : accept (a % width) = true) :
    ∃ k, k < width ∧ a % (p * width) = p*k + a % p ∧
      accept ((p*k + a % p) % width) = true := by
  let r := a % (p * width)
  have bound : r < p * width := Nat.mod_lt _ (Nat.mul_pos hp hw)
  have old : r % p = a % p := Nat.mod_mod_of_dvd _ (Nat.dvd_mul_right p width)
  have form : p*(r/p) + a % p = r := by
    rw [← old, Nat.add_comm, Nat.mod_add_div]
  have same : r % width = a % width := Nat.mod_mod_of_dvd a (Nat.dvd_mul_left width p)
  refine ⟨r/p, (Nat.div_lt_iff_lt_mul hp).mpr ?_, form.symm, ?_⟩
  · rw [Nat.mul_comm]
    exact bound
  · rw [form, same]
    exact kept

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

-- A direct prefix may use the same leftmost answer rule before any setup.
theorem direct_prefix (hit : Nat → Bool) (xs ys : List Nat) :
    (xs ++ ys).find? hit = ((xs.find? hit).or (ys.find? hit)) := by
  induction xs with
  | nil => rfl
  | cons x xs ih => cases hx : hit x <;> simp [List.find?, hx, ih]

-- Compare the cost of two adjacent full lifts, each with at least one
-- survivor. Their final cardinality is the same for coprime widths.
theorem order_cost (p q a b : Nat) :
    p + (a+1)*q ≤ q + (b+1)*p ↔ a*q ≤ b*p := by
  rw [Nat.succ_mul, Nat.succ_mul]
  omega

end PeerSquares
