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

end PeerExchange
