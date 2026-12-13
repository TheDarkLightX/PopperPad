import PeerExchange

/- Proposed service exchange. This module makes no network or key assumptions
   implicitly. Votes are already authenticated at distinct roster positions.
   Delivery evidence has already passed its service-specific verifier. -/
namespace PeerMarket
open PeerExchange

-- Each index below n contributes at most one vote to a certificate.
def bit : Bool → Nat
  | true => 1
  | false => 0

def count (p : Nat → Bool) : Nat → Nat
  | 0 => 0
  | i+1 => count p i + bit (p i)

theorem overlap_bit (left right bad : Bool)
    (both : left = true → right = true → bad = true) :
    bit left + bit right ≤ 1 + bit bad := by
  cases left <;> cases right <;> cases bad <;> simp_all [bit]

theorem overlap_bound (left right bad : Nat → Bool) (n : Nat)
    (both : ∀ i, i < n → left i = true → right i = true → bad i = true) :
    count left n + count right n ≤ n + count bad n := by
  induction n with
  | zero => simp [count]
  | succ n ih =>
    have lower := ih (fun i hi => both i (by omega))
    have last := overlap_bit _ _ _ (both n (by omega))
    simp only [count]
    omega

-- A key identifies a consumed input, including its version and original
-- domain. The decision binds the whole transition. Two different jobs,
-- encodings or membership epochs cannot reset a lock on that same input.
theorem unique_decision {Key Decision : Type} (n q f : Nat) (key : Key)
    (signed : Key → Decision → Nat → Bool) (bad : Nat → Bool)
    (honest : ∀ i, i < n → bad i = false → ∀ k a b,
      signed k a i = true → signed k b i = true → a = b)
    (faults : count bad n ≤ f) (threshold : n + f < 2*q)
    (x y : Decision) (cx : q ≤ count (signed key x) n) (cy : q ≤ count (signed key y) n) :
    x = y := by
  apply Classical.byContradiction
  intro different
  have bound := overlap_bound (signed key x) (signed key y) bad n (by
    intro i hi left right
    cases h : bad i with
    | false => exact False.elim (different (honest i hi h key x y left right))
    | true => rfl)
  omega

-- Availability here means only that sufficiently many positions remain.
-- It does not prove progress under delay, split votes or malicious clients.
theorem roster_floor (n q f : Nat) (intersection : n + f < 2*q)
    (withholding : q + f ≤ n) : 3*f + 1 ≤ n ∧ 2*f + 1 ≤ q := by
  omega

theorem tight_roster (f : Nat) : (3*f+1) + f < 2*(2*f+1) ∧ (2*f+1) + f ≤ 3*f+1 := by
  omega

-- Signed transitions here may only observe and replace their own cell.
-- Every shared dependency must instead participate in the conflict key.
section
variable {Key Entry Receipt : Type} [DecidableEq Key]

def write (s : Key → Entry) (k : Key) (act : Entry → Entry × Receipt) :=
  fun i => if i = k then (act (s k)).1 else s i

theorem unaffected (s : Key → Entry) (a b : Key) (other : a ≠ b)
    (f : Entry → Entry × Receipt) : write s a f b = s b := by
  simp [write, Ne.symm other]

theorem independent_updates (s : Key → Entry) (a b : Key) (other : a ≠ b)
    (f g : Entry → Entry × Receipt) :
    write (write s a f) b g = write (write s b g) a f ∧
    (g (write s a f b)).2 = (g (s b)).2 ∧ (f (write s b g a)).2 = (f (s a)).2 := by
  rw [unaffected s a b other f, unaffected s b a (Ne.symm other) g]
  refine ⟨?_, rfl, rfl⟩
  funext i
  by_cases ha : i = a
  · subst i
    simp [write, other]
  · simp [write, ha, Ne.symm other]

end

inductive Verdict where
  | valid
  | checkedRejection
  | unknown

inductive Service where
  | check (payRejections : Bool)
  | storage (period : Nat)
  | computation

inductive Evidence where
  | result (v : Verdict)
  | retrieved (period : Nat)
  | exactOutput

-- A checked rejection is a certified defect of a particular proof.
-- A compiler error, outage or failure to obtain evidence yields unknown.
def qualifies : Service → Evidence → Bool
  | .check _, .result .valid => true
  | .check allow, .result .checkedRejection => allow
  | .storage expected, .retrieved actual => expected == actual
  | .computation, .exactOutput => true
  | _, _ => false

structure Contract where
  service : Service
  terms : Terms

inductive Attempt where
  | redeem (authorized : Bool) (proof : Evidence)
  | returnFunds (authorized : Bool)

def project (deal : Contract) : Attempt → Event
  | .redeem ok proof => .complete ok (qualifies deal.service proof)
  | .returnFunds ok => .refund ok

def settle (deal : Contract) (s : Accounts) (action : Attempt) :=
  applyEvent deal.terms s (project deal action)

def checkAndReport {Artifact : Type} (check : Artifact → Verdict) (a : Artifact)
    (deal : Option Contract) (s : Accounts) (authorized : Bool) : Verdict × Accounts :=
  let verdict := check a
  (verdict, match deal with
    | none => s
    | some offer => settle offer s (.redeem authorized (.result verdict)))

theorem public_without_offer {Artifact : Type} (check : Artifact → Verdict) (a : Artifact)
    (s : Accounts) (ok : Bool) : checkAndReport check a none s ok = (check a, s) := rfl

theorem independent_verdict {Artifact : Type} (check : Artifact → Verdict) (a : Artifact)
    (d e : Option Contract) (s t : Accounts) (x y : Bool) :
    (checkAndReport check a d s x).1 = (checkAndReport check a e t y).1 := rfl

theorem unauthorized_no_effect (d : Contract) (s : Accounts) (p : Evidence) :
    settle d s (.redeem false p) = s :=
  refused_completion _ _ _ _ rfl

theorem unknown_no_effect (d : Contract) (s : Accounts) (ok : Bool) :
    settle d s (.redeem ok (.result .unknown)) = s := by
  apply refused_completion
  change (ok && qualifies d.service (.result .unknown)) = false
  cases d.service <;> simp [qualifies]

theorem wrong_service (d : Contract) (s : Accounts) (ok : Bool)
    (p : Evidence) (wrong : qualifies d.service p = false) :
    settle d s (.redeem ok p) = s := by
  apply refused_completion
  change (ok && qualifies d.service p) = false
  simp [wrong]

theorem storage_window (due actual : Nat) :
    qualifies (.storage due) (.retrieved actual) = true ↔ due = actual := by
  simp [qualifies]

theorem check_price (allow : Bool) (t : Terms) (s : Accounts)
    (credit : t.mode = .credit) (openSlot : s.closed = false)
    (funded : t.price ≤ s.escrow) (fits : s.worker + t.price ≤ maximum) :
    settle ⟨.check allow, t⟩ s (.redeem true (.result .valid)) =
      {s with worker := s.worker + t.price, escrow := s.escrow - t.price, closed := true} :=
  paid_credit t s credit openSlot funded fits

theorem rejection_opt_in (allow : Bool) (t : Terms) (s : Accounts) :
    settle ⟨.check allow, t⟩ s (.redeem true (.result .checkedRejection)) =
      if allow then settle ⟨.check allow, t⟩ s (.redeem true (.result .valid)) else s := by
  cases allow
  · exact refused_completion _ _ true false rfl
  · rfl

theorem project_history (d : Contract) (s : Accounts) (events : List Attempt) :
    events.foldl (settle d) s = (events.map (project d)).foldl (applyEvent d.terms) s := by
  induction events generalizing s with
  | nil => rfl
  | cons a rest ih => exact ih (settle d s a)

theorem service_conservation (d : Contract) (s : Accounts) (events : List Attempt) :
    supply (events.foldl (settle d) s) = supply s := by
  rw [project_history]
  exact all_histories_conserve _ _ _

theorem one_settlement (d : Contract) (s : Accounts) (a : Attempt) (later : List Attempt)
    (effect : settle d s a ≠ s) :
    (a :: later).foldl (settle d) s = settle d s a := by
  rw [project_history, List.map_cons]
  exact one_terminal_effect _ _ _ _ effect

end PeerMarket
