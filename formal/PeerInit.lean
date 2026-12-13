import PeerMarket

/- One escrow for an Init service. Statements and terms are actual bytes.
   A trusted local observation stands for successful independent replay.
   Signature, key, slot, time, role and profile checks are summarized by
   authorized. No digest, remote receipt or compiler invocation here. -/
namespace PeerInit
open PeerExchange PeerMarket

abbrev Bytes := List UInt8

structure Task where
  statement : Bytes
  candidate : Option Bytes

structure Observation where
  statement : Bytes
  term : Bytes

structure Submission where
  authorized : Bool
  term : Bytes
  seen : Option Observation

def fits (t : Task) (p : Bytes) : Bool :=
  match t.candidate with
  | none => true
  | some q => decide (q = p)

def check (t : Task) (x : Submission) : Bool :=
  match x.seen with
  | none => false
  | some o => decide (o.statement = t.statement) && decide (o.term = x.term) && fits t x.term

theorem exact_binding (t : Task) (x : Submission) :
    check t x = true ↔
      x.seen = some ⟨t.statement, x.term⟩ ∧ fits t x.term = true := by
  cases h : x.seen with
  | none => simp [check, h]
  | some o =>
    cases o
    simp [check, h, and_assoc]

theorem open_proof (s p : Bytes) (ok : Bool) :
    check ⟨s, none⟩ ⟨ok, p, some ⟨s,p⟩⟩ = true := by
  simp [check, fits]

theorem exact_review (s p q : Bytes) (ok : Bool) :
    check ⟨s, some q⟩ ⟨ok, p, some ⟨s,p⟩⟩ = true ↔ q = p := by
  simp [check, fits]

theorem independent_authorization (t : Task) (x : Submission) (ok : Bool) :
    check t {x with authorized := ok} = check t x := rfl

def projectCheck (t : Task) (x : Submission) : Attempt :=
  .redeem x.authorized (.result (if check t x then .valid else .unknown))

def award (t : Task) (terms : Terms) (s : Accounts) (x : Submission) : Accounts :=
  settle ⟨.check false, terms⟩ s (projectCheck t x)

theorem refused (t : Task) (terms : Terms) (s : Accounts) (x : Submission)
    (bad : check t x = false) : award t terms s x = s := by
  unfold award projectCheck
  rw [bad]
  exact unknown_no_effect _ _ _

theorem missing_replay (t : Task) (terms : Terms) (s : Accounts) (ok : Bool) (p : Bytes) :
    award t terms s ⟨ok, p, none⟩ = s := refused _ _ _ _ rfl

theorem changed_only_with_authority (t : Task) (terms : Terms) (s : Accounts) (x : Submission)
    (changed : award t terms s x ≠ s) :
    x.authorized = true ∧ x.seen = some ⟨t.statement, x.term⟩ ∧ fits t x.term = true := by
  constructor
  · cases h : x.authorized with
    | false =>
      apply False.elim
      apply changed
      unfold award projectCheck
      rw [h]
      exact unauthorized_no_effect _ _ _
    | true => rfl
  · apply (exact_binding t x).mp
    cases h : check t x with
    | false => exact False.elim (changed (refused _ _ _ _ h))
    | true => rfl

-- A successful check must refer to the intended proposition and actual term.
-- Valid is a parameter. Soundness of the local effect is an explicit premise.
theorem paid_valid (Valid : Bytes → Bytes → Prop) (t : Task) (terms : Terms)
    (s : Accounts) (x : Submission)
    (honest : ∀ o, x.seen = some o → Valid o.statement o.term)
    (changed : award t terms s x ≠ s) : Valid t.statement x.term :=
  honest _ (changed_only_with_authority _ _ _ _ changed).2.1

-- Even if two terms have a common digest and the substitute separately
-- checks, the named review remains tied to the original bytes.
theorem collision (digest : Bytes → Nat) (terms : Terms) (s : Accounts)
    (ty p q : Bytes) (same : digest p = digest q) (diff : p ≠ q) :
    decide (digest p = digest q) = true ∧
    award ⟨ty, some p⟩ terms s ⟨true, q, some ⟨ty, q⟩⟩ = s := by
  constructor
  · simp [same]
  · apply refused
    simp [check, fits, diff]

theorem funded_payment (t : Task) (terms : Terms) (s : Accounts) (x : Submission)
    (ok : x.authorized = true) (pass : check t x = true)
    (credit : terms.mode = .credit) (available : s.closed = false)
    (enough : terms.price ≤ s.escrow) (bound : s.worker + terms.price ≤ maximum) :
    award t terms s x =
      {s with worker := s.worker + terms.price, escrow := s.escrow - terms.price, closed := true} := by
  unfold award projectCheck
  rw [pass, ok]
  exact check_price false _ _ credit available enough bound

theorem projection (t : Task) (terms : Terms) (s : Accounts) (xs : List Submission) :
    xs.foldl (award t terms) s =
      (xs.map (projectCheck t)).foldl (settle ⟨.check false, terms⟩) s := by
  induction xs generalizing s with
  | nil => rfl
  | cons x xs ih => exact ih (award t terms s x)

theorem conservation (t : Task) (terms : Terms) (s : Accounts) (xs : List Submission) :
    supply (xs.foldl (award t terms) s) = supply s := by
  rw [projection]
  exact service_conservation _ _ _

theorem no_repeat (t : Task) (terms : Terms) (s : Accounts)
    (x : Submission) (xs : List Submission) (paid : award t terms s x ≠ s) :
    (x :: xs).foldl (award t terms) s = award t terms s x := by
  rw [projection, List.map_cons]
  exact one_settlement _ _ _ _ paid

end PeerInit
