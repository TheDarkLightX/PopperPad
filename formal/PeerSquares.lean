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

-- Python stores each row as a bit string. Bit i in the corresponding
-- natural is the character at position i, with the least significant first.
-- tools/check_peer_search.py requires an exact match with these declarations.
abbrev Row := Nat × Nat

def mod16 : List Row := [(4, 1), (8, 147), (2, 2), (1, 0), (2, 1), (8, 198), (1, 0), (1, 0), (4, 4), (8, 57), (2, 2), (1, 0), (1, 0), (8, 108), (1, 0), (1, 0)]
def mod9 : List Row := [(3, 1), (9, 331), (3, 6), (1, 0), (9, 205), (3, 6), (1, 0), (9, 121), (3, 6)]
def mod5 : List Row := [(1, 1), (5, 19), (5, 18), (5, 12), (5, 13)]
def mod7 : List Row := [(7, 1), (7, 103), (7, 91), (7, 90), (7, 61), (7, 102), (7, 60)]

def rowAt (rows : List Row) (target : Nat) : Row :=
  rows.getD (target % rows.length) (0, 0)

def accepts (row : Row) (x : Nat) : Bool :=
  row.2 / 2 ^ (x % row.1) % 2 == 1

-- Kernel reduction checks both the length law and every pair of *original*
-- residues. Even rows for targets with no solutions must have a valid width.
def tableOK (rows : List Row) : Bool :=
  let domain := List.range rows.length
  (domain.all fun t =>
     let w := (rowAt rows t).1
     decide (0 < w ∧ w ∣ rows.length)) &&
  (domain.all fun a => domain.all fun b => accepts (rowAt rows (a*a + b*b)) a)

theorem ok16 : tableOK mod16 = true := by decide +kernel
theorem ok9 : tableOK mod9 = true := by decide +kernel
theorem ok5 : tableOK mod5 = true := by decide +kernel
theorem ok7 : tableOK mod7 = true := by decide +kernel

structure Stage (target : Nat) where
  row : Row
  pos : 0 < row.1
  necessary : ∀ a b, target = a*a + b*b → accepts row a = true

theorem same_row (rows : List Row) (x y : Nat) (h : x % rows.length = y % rows.length) :
    rowAt rows x = rowAt rows y := by
  unfold rowAt
  rw [h]

def stage (rows : List Row) (pos : 0 < rows.length) (ok : tableOK rows = true)
    (n : Nat) : Stage n := by
  unfold tableOK at ok
  simp only [Bool.and_eq_true, List.all_eq_true, List.mem_range, decide_eq_true_eq] at ok
  have h := ok.1 (n % rows.length) (Nat.mod_lt _ pos)
  rw [same_row rows _ n (Nat.mod_mod _ _)] at h
  refine ⟨rowAt rows n, h.1, ?_⟩
  intro a b hn
  let m := rows.length
  have kept := ok.2 (a % m) (Nat.mod_lt _ pos) (b % m) (Nat.mod_lt _ pos)
  have reduction : ((a%m)*(a%m) + (b%m)*(b%m)) % m = n % m := by
    rw [hn, Nat.add_mod, Nat.add_mod (a*a) (b*b)]
    change (residue m (a % m) + residue m (b % m)) % m =
           (residue m a + residue m b) % m
    rw [full_period, full_period]
  rw [same_row rows _ n reduction] at kept
  unfold accepts at kept ⊢
  rw [Nat.mod_mod_of_dvd a h.2] at kept
  exact kept

def factors (n : Nat) : List (Stage n) :=
  [stage mod16 (by decide) ok16 n, stage mod9 (by decide) ok9 n,
   stage mod5 (by decide) ok5 n, stage mod7 (by decide) ok7 n]

-- A period and an ordered list of offsets. The invariant allows extra
-- candidates, so it also holds if the construction stops before a large lift.
structure Wheel where
  period : Nat
  offsets : List Nat

structure Sound (n : Nat) (w : Wheel) : Prop where
  pos : 0 < w.period
  inside : ∀ x ∈ w.offsets, x < w.period
  sorted : w.offsets.Pairwise (· < ·)
  kept : ∀ a b, n = a*a + b*b → a % w.period ∈ w.offsets

def unitWheel : Wheel := ⟨1, [0]⟩

theorem unit_sound (n : Nat) : Sound n unitWheel := by
  constructor <;> simp [unitWheel]

-- Same nesting as the worker. The outer loop advances by a whole period.
def blocks (w : Wheel) (base : Nat) : Nat → List Nat
  | 0 => []
  | k+1 => blocks w base k ++ w.offsets.map (fun x => w.period*(base+k) + x)

theorem in_blocks (w : Wheel) (base count i x : Nat) (lo : base ≤ i)
    (hi : i < base + count) (offset : x ∈ w.offsets) :
    w.period*i + x ∈ blocks w base count := by
  induction count with
  | zero => omega
  | succ k ih =>
    rw [blocks, List.mem_append]
    by_cases h : i < base + k
    · exact Or.inl (ih h)
    · have eq : i = base + k := by omega
      exact Or.inr (List.mem_map.mpr ⟨x, offset, by rw [eq]⟩)

theorem blocks_bound {n : Nat} {w : Wheel} (s : Sound n w) (base count x : Nat)
    (mem : x ∈ blocks w base count) : x < w.period * (base + count) := by
  induction count with
  | zero => simp [blocks] at mem
  | succ k ih =>
    rw [blocks, List.mem_append] at mem
    rw [Nat.add_succ, Nat.mul_succ]
    rcases mem with prev | last
    · have h := ih prev
      omega
    · obtain ⟨y, inside, rfl⟩ := List.mem_map.mp last
      have h := s.inside y inside
      omega

theorem blocks_order {n : Nat} {w : Wheel} (s : Sound n w) (base count : Nat) :
    (blocks w base count).Pairwise (· < ·) := by
  induction count with
  | zero => simp [blocks]
  | succ k ih =>
    rw [blocks, List.pairwise_append]
    refine ⟨ih, ?_, ?_⟩
    · rw [List.pairwise_map]
      apply s.sorted.imp
      intro x y h
      omega
    · intro x hx y hy
      obtain ⟨z, _, rfl⟩ := List.mem_map.mp hy
      exact Nat.lt_of_lt_of_le (blocks_bound s base k x hx) (Nat.le_add_right _ _)

def lift (w : Wheel) (r : Row) : Wheel :=
  ⟨w.period * r.1, (blocks w 0 r.1).filter (accepts r)⟩

theorem lift_sound {n : Nat} {w : Wheel} (s : Sound n w) (r : Stage n) :
    Sound n (lift w r.row) := by
  refine ⟨Nat.mul_pos s.pos r.pos, ?_, ?_, ?_⟩
  · intro x hx
    have h := blocks_bound s 0 r.row.1 x (List.mem_filter.mp hx).1
    simpa [lift] using h
  · exact (blocks_order s 0 r.row.1).filter _
  · intro a b hn
    obtain ⟨i, bound, form, _⟩ :=
      lift_solution w.period r.row.1 a s.pos r.pos (accepts r.row) (by
        have h := r.necessary a b hn
        simpa [accepts] using h)
    apply List.mem_filter.mpr
    constructor
    · change a % (w.period * r.row.1) ∈ blocks w 0 r.row.1
      rw [form]
      exact in_blocks _ 0 _ i _ (Nat.zero_le _) (by simpa using bound) (s.kept a b hn)
    · change accepts r.row (a % (w.period * r.row.1)) = true
      unfold accepts
      rw [Nat.mod_mod_of_dvd _ (Nat.dvd_mul_left _ _)]
      exact r.necessary a b hn

def build {n : Nat} (cap : Nat) (w : Wheel) : List (Stage n) → Wheel
  | [] => w
  | r :: rs =>
    if r.row.1 = 1 then build cap w rs
    else if w.period * r.row.1 > cap then w
    else build cap (lift w r.row) rs

theorem build_sound {n : Nat} (cap : Nat) (rs : List (Stage n)) (w : Wheel)
    (s : Sound n w) : Sound n (build cap w rs) := by
  induction rs generalizing w with
  | nil => exact s
  | cons r rs ih =>
    rw [build]
    split
    · exact ih _ s
    · split
      · exact s
      · exact ih _ (lift_sound s r)

def wheel {n : Nat} (cap : Nat) (rs : List (Stage n)) : Wheel :=
  if rs.any (fun r => r.row.2 == 0) then ⟨1, []⟩ else build cap unitWheel rs

theorem wheel_sound {n : Nat} (cap : Nat) (rs : List (Stage n)) :
    Sound n (wheel cap rs) := by
  unfold wheel
  split
  · next empty =>
      obtain ⟨r, _, h⟩ := List.any_eq_true.mp empty
      have zero : r.row.2 = 0 := eq_of_beq h
      refine ⟨by decide, by simp, by simp, ?_⟩
      intro a b hn
      have bad := r.necessary a b hn
      simp [accepts, zero] at bad
  · exact build_sound cap rs _ (unit_sound n)

-- No hypothesis on the sorting heuristic is needed. Reordering or omitting
-- stages can affect the number of exact tests but cannot lose a solution.
theorem deployed_sound (n cap : Nat) (order : List (Stage n) → List (Stage n)) :
    Sound n (wheel cap (order (factors n))) :=
  wheel_sound cap _

end PeerSquares
