/- Arithmetic of one issuer, one order and one bilateral pair.
   Scope excludes signature checking, disk durability, worker and transport. -/
namespace PeerExchange

def total (buyer escrow seller : Nat) := buyer + escrow + seller

theorem reserve (buyer escrow seller price : Nat) (afford : price ≤ buyer) :
    total (buyer - price) (escrow + price) seller = total buyer escrow seller := by
  unfold total
  omega

theorem allocate (owner requester escrow amount : Nat) (afford : amount ≤ owner) :
    total (owner - amount) escrow (requester + amount) = total owner escrow requester := by
  unfold total
  omega

theorem pay (buyer escrow seller price : Nat) (funded : price ≤ escrow) :
    total buyer (escrow - price) (seller + price) = total buyer escrow seller := by
  unfold total
  omega

theorem refund (buyer escrow seller price : Nat) (funded : price ≤ escrow) :
    total (buyer + price) (escrow - price) seller = total buyer escrow seller := by
  unfold total
  omega

theorem spend_earned (buyer seller price next : Nat) (afford : price ≤ buyer)
    (enough : next ≤ seller + price) :
    total (buyer - price) next (seller + price - next) = total buyer 0 seller := by
  unfold total
  omega

-- Net is oriented by the two distinct principal keys.
def owe (smaller : Bool) (net : Int) := if smaller then net else -net

def perform (smaller : Bool) (net : Int) (price : Nat) :=
  owe smaller (owe smaller net + price)

theorem opposite (smaller : Bool) (net : Int) :
    owe smaller net + owe (!smaller) net = 0 := by
  cases smaller <;> simp [owe] <;> omega

theorem exact_debit (smaller : Bool) (net : Int) (price : Nat) :
    owe smaller (perform smaller net price) = owe smaller net + price := by
  cases smaller <;> simp [perform, owe] <;> omega

theorem respects_limit (smaller : Bool) (net : Int) (price limit : Nat)
    (h : owe smaller net + price ≤ (limit : Int)) :
    owe smaller (perform smaller net price) ≤ (limit : Int) := by
  rw [exact_debit]
  exact h

theorem cancel_equal_trade (smaller : Bool) (net : Int) (price : Nat) :
    perform (!smaller) (perform smaller net price) price = net := by
  cases smaller <;> simp [perform, owe] <;> omega

-- One-use authorization is reset only by issuance of a different attempt.
def finish (running checked : Bool) (expiry now : Nat) : Bool × Nat :=
  if running && checked && decide (now < expiry) then (false, 1) else (running, 0)

theorem no_double_accept (running ok later : Bool) (expiry now next : Nat) :
    (finish running ok expiry now).2 +
      (finish (finish running ok expiry now).1 later expiry next).2 ≤ 1 := by
  unfold finish
  split <;> simp
  split <;> simp

theorem no_unchecked (running : Bool) (expiry now : Nat) :
    finish running false expiry now = (running, 0) := by
  simp [finish]

theorem expiry_closed (running ok : Bool) (expiry now : Nat) (h : expiry ≤ now) :
    finish running ok expiry now = (running, 0) := by
  simp [finish, Nat.not_lt_of_ge h]

-- Projection of a single posted order, with other accounts held fixed.
-- A decision is a *new* journal transition. Cached replies leave it unchanged.
-- Authority, subject, clock, role and lease checks are supplied by the caller.
inductive Mode where
  | gift
  | credit
  | barter

structure Terms where
  mode : Mode
  price : Nat
  smaller : Bool
  limit : Nat

structure Accounts where
  buyer : Nat
  worker : Nat
  escrow : Nat
  net : Int
  pending : Bool
  closed : Bool

def supply (s : Accounts) := total s.buyer s.escrow s.worker

def maximum : Nat := 9007199254740991

-- credited = true for payment, false for cancellation or expiry.
def transfer (t : Terms) (s : Accounts) (credited : Bool) : Accounts :=
  match t.mode with
  | .gift => {s with closed := true}
  | .credit =>
    if t.price ≤ s.escrow then
      if credited then
        if s.worker + t.price ≤ maximum then
          {s with worker := s.worker + t.price, escrow := s.escrow - t.price, closed := true}
        else s
      else if s.buyer + t.price ≤ maximum then
        {s with buyer := s.buyer + t.price, escrow := s.escrow - t.price, closed := true}
      else s
    else s
  | .barter =>
    if s.pending then
      if credited then
        let debt := owe t.smaller s.net + t.price
        if debt ≤ (t.limit : Int) ∧ debt.natAbs ≤ maximum then
          {s with net := owe t.smaller debt, pending := false, closed := true}
        else s
      else {s with pending := false, closed := true}
    else s

inductive Event where
  | complete (authorized exact : Bool)
  | refund (authorized : Bool)
  | redeliver

def applyEvent (t : Terms) (s : Accounts) (e : Event) : Accounts :=
  if s.closed then s else
  match e with
  | .complete allowed verified => if allowed && verified then transfer t s true else s
  | .refund allowed => if allowed then transfer t s false else s
  | .redeliver => s

theorem transfer_law (t : Terms) (s : Accounts) (credited : Bool) :
    supply (transfer t s credited) = supply s ∧
    (transfer t s credited = s ∨ (transfer t s credited).closed = true) := by
  cases mode : t.mode <;> simp only [transfer, mode]
  · exact ⟨rfl, Or.inr rfl⟩
  · split
    · next funded =>
      split
      · split
        · exact ⟨pay _ _ _ _ funded, Or.inr rfl⟩
        · exact ⟨rfl, Or.inl rfl⟩
      · split
        · exact ⟨refund _ _ _ _ funded, Or.inr rfl⟩
        · exact ⟨rfl, Or.inl rfl⟩
    · exact ⟨rfl, Or.inl rfl⟩
  · split
    · split
      · split
        · exact ⟨rfl, Or.inr rfl⟩
        · exact ⟨rfl, Or.inl rfl⟩
      · exact ⟨rfl, Or.inr rfl⟩
    · exact ⟨rfl, Or.inl rfl⟩

theorem event_law (t : Terms) (s : Accounts) (e : Event) :
    supply (applyEvent t s e) = supply s ∧
    (applyEvent t s e = s ∨ (applyEvent t s e).closed = true) := by
  unfold applyEvent
  split
  · exact ⟨rfl, Or.inl rfl⟩
  · cases e with
    | complete ok verified =>
      split
      · exact transfer_law _ _ _
      · exact ⟨rfl, Or.inl rfl⟩
    | refund ok =>
      split
      · exact transfer_law _ _ _
      · exact ⟨rfl, Or.inl rfl⟩
    | redeliver => exact ⟨rfl, Or.inl rfl⟩

theorem all_histories_conserve (t : Terms) (s : Accounts) (es : List Event) :
    supply (es.foldl (applyEvent t) s) = supply s := by
  induction es generalizing s with
  | nil => rfl
  | cons e es ih => exact (ih _).trans (event_law t s e).1

theorem closed_absorbs (t : Terms) (s : Accounts) (closed : s.closed = true)
    (es : List Event) : es.foldl (applyEvent t) s = s := by
  induction es with
  | nil => rfl
  | cons e es ih =>
    have noChange : applyEvent t s e = s := by simp [applyEvent, closed]
    rw [List.foldl_cons, noChange]
    exact ih

theorem one_terminal_effect (t : Terms) (s : Accounts) (e : Event) (later : List Event)
    (changed : applyEvent t s e ≠ s) :
    (e :: later).foldl (applyEvent t) s = applyEvent t s e :=
  closed_absorbs t _ ((event_law t s e).2.resolve_left changed) later

theorem refused_completion (t : Terms) (s : Accounts) (authorized checked : Bool)
    (blocked : (authorized && checked) = false) :
    applyEvent t s (.complete authorized checked) = s := by
  simp [applyEvent, blocked]

theorem paid_credit (t : Terms) (s : Accounts) (credit : t.mode = .credit)
    (live : s.closed = false) (funded : t.price ≤ s.escrow)
    (fits : s.worker + t.price ≤ maximum) :
    applyEvent t s (.complete true true) =
      {s with worker := s.worker + t.price, escrow := s.escrow - t.price, closed := true} := by
  simp [applyEvent, transfer, credit, live, funded, fits]

theorem paid_barter (t : Terms) (s : Accounts) (barter : t.mode = .barter)
    (live : s.closed = false) (reserved : s.pending = true)
    (within : owe t.smaller s.net + t.price ≤ (t.limit : Int))
    (fits : (owe t.smaller s.net + t.price).natAbs ≤ maximum) :
    applyEvent t s (.complete true true) =
      {s with net := perform t.smaller s.net t.price, pending := false, closed := true} := by
  simp [applyEvent, transfer, perform, barter, live, reserved, within, fits]

theorem over_limit (t : Terms) (s : Accounts) (barter : t.mode = .barter)
    (tooMuch : (t.limit : Int) < owe t.smaller s.net + t.price) :
    applyEvent t s (.complete true true) = s := by
  simp [applyEvent, transfer, barter, Int.not_le.mpr tooMuch]

end PeerExchange
