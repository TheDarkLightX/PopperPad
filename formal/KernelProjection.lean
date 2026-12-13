import PeerGrant

/- The closed finite decisions and their maps to the full data domains.
   Executed Rust emits three lists in the stated order. The replay script
   checks their equalities here by kernel reduction. -/
namespace KernelProjection

def service (original repeated verified solvent positive fits : Bool) : Nat :=
  if original && verified && solvent then
    if repeated then 1 else if positive && fits then 2 else 0
  else 0

def liftService (limit spent price : Nat) (original repeated verified : Bool) : Nat × Nat :=
  let code := service original repeated verified (decide (spent ≤ limit))
    (decide (0 < price)) (decide (spent + price ≤ limit))
  (code, if code = 2 then spent + price else spent)

theorem service_exact (limit spent price : Nat) (original repeated verified : Bool) :
    liftService limit spent price original repeated verified =
      PeerGrant.effect limit spent price original repeated verified := by
  have fit : (0 < price ∧ spent + price ≤ limit) ↔ ¬ (price = 0 ∨ price > limit - spent) := by
    omega
  simp only [liftService, service, PeerGrant.effect, Bool.and_eq_true, decide_eq_true_eq,
    and_assoc, fit]
  by_cases valid : original = true ∧ verified = true ∧ spent ≤ limit
  · by_cases old : repeated = true
    · simp [valid, old]
    · by_cases fail : price = 0 ∨ price > limit - spent <;> simp [valid, old, fail]
  · simp [valid]

theorem no_overflow (spent price : Nat)
    (hs : spent ≤ 2^53 - 1) (hp : price ≤ 2^32) : spent + price < 2^64 := by omega

theorem service_balance (limit spent price : Nat) (original repeated verified : Bool)
    (h : (liftService limit spent price original repeated verified).1 = 2) :
    let next := (liftService limit spent price original repeated verified).2
    next = spent + price ∧ next + (limit - next) = limit ∧ spent < next := by
  simp only [liftService] at h ⊢
  have good : 0 < price ∧ spent + price ≤ limit := by
    unfold service at h
    split at h
    · split at h
      · contradiction
      · split at h
        · next fits => simpa using fits
        · contradiction
    · contradiction
  rw [if_pos h]
  exact ⟨rfl, Nat.add_sub_of_le good.2, by omega⟩

/-- State 0 holds, 1 has one clear poll, 2 permits, 3 stops.
    Control 0 disables, 1 pauses, 2 enables. -/
def gate (state control : Nat) (live clear : Bool) : Nat :=
  if state = 3 ∨ ¬ live ∨ control = 0 then 3
  else if control = 1 ∨ ¬ clear then 0
  else min (state + 1) 2

theorem stopped (control : Nat) (live clear : Bool) : gate 3 control live clear = 3 := by
  simp [gate]

theorem permits (state control : Nat) (live clear : Bool) (s : state ≤ 3) (c : control ≤ 2) :
    gate state control live clear = 2 ↔
      (state = 1 ∨ state = 2) ∧ control = 2 ∧ live ∧ clear := by
  unfold gate
  split
  · next h => cases live <;> cases clear <;> simp_all <;> omega
  · next h =>
      split <;> cases live <;> cases clear <;> simp_all <;> omega

def verdict (refuting passed failed inconclusive : Bool) : Nat :=
  if refuting then
    if passed then 1 else if failed && !inconclusive then 2 else 0
  else if failed then 2 else if passed then 1 else 0

inductive Category where
  | pass | fail | inconclusive
  deriving DecidableEq

structure Summary where
  passed : Bool
  failed : Bool
  uncertain : Bool

def observe (s : Summary) (c : Category) : Summary :=
  match c with
  | .pass => {s with passed := true}
  | .fail => {s with failed := true}
  | .inconclusive => {s with uncertain := true}

def collect (xs : List Category) : Summary :=
  xs.foldl observe ⟨false, false, false⟩

theorem presence (xs : List Category) (s : Summary) :
    let out := xs.foldl observe s
    (out.passed ↔ s.passed ∨ Category.pass ∈ xs) ∧
    (out.failed ↔ s.failed ∨ Category.fail ∈ xs) ∧
    (out.uncertain ↔ s.uncertain ∨ Category.inconclusive ∈ xs) := by
  induction xs generalizing s with
  | nil => simp
  | cons x xs ih =>
    simp only [List.foldl_cons, List.mem_cons]
    rw [(ih (observe s x)).1, (ih (observe s x)).2.1, (ih (observe s x)).2.2]
    cases x <;> simp [observe]

def bit (i n : Nat) : Bool := decide (i / (2^n) % 2 = 1)

def serviceRows : List Nat := (List.range 64).map fun i =>
  service (bit i 5) (bit i 4) (bit i 3) (bit i 2) (bit i 1) (bit i 0)

def gateRows : List Nat := (List.range 48).map fun i =>
  gate (i / 12) (i / 4 % 3) (bit i 1) (bit i 0)

def verdictRows : List Nat := (List.range 16).map fun i =>
  verdict (bit i 3) (bit i 2) (bit i 1) (bit i 0)

end KernelProjection
