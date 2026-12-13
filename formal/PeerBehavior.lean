import PeerExchange
import PeerSearch
import PeerSquares

/- Project the child result through the two reader decisions to the same
   order and accounts. Authorization includes signatures, issuer, runtime,
   live attempt, start, generation, deadline and local consent. This model
   holds those facts fixed and gives no authority to a worker message. -/
namespace PeerBehavior
open PeerExchange

def squareChecked (n : Nat) (history : List PeerSquares.Frame) : Bool :=
  match history.getLast? with
  | some ⟨_, true, some (a,b)⟩ => decide (a ≤ b ∧ a*a + b*b = n)
  | _ => false

-- The rank reader supplies the expected least match algebraically.
-- A verified full miss is a valid rank answer. A square miss is not.
def rankChecked (hi : Nat) (expected : Option Nat) (history : List PeerSearch.Progress) : Bool :=
  match history.getLast? with
  | some ⟨_, cursor, true, answer⟩ => cursor == hi && answer == expected
  | _ => false

def settle (t : Terms) (s : Accounts) (authorized checked : Bool) :=
  applyEvent t s (.complete authorized checked)

theorem missing_square (t : Terms) (s : Accounts) (authorized : Bool)
    (n : Nat) (xs : List PeerSquares.Frame) (cursor : Nat) (done : Bool)
    (missing : xs.getLast? = some ⟨cursor, done, none⟩) :
    settle t s authorized (squareChecked n xs) = s := by
  apply refused_completion
  cases done <;> simp [squareChecked, missing]

theorem incomplete_rank (t : Terms) (s : Accounts) (authorized : Bool) (hi : Nat)
    (expected : Option Nat) (xs : List PeerSearch.Progress) (f : PeerSearch.Progress)
    (last : xs.getLast? = some f) (incomplete : f.cursor ≠ hi) :
    settle t s authorized (rankChecked hi expected xs) = s := by
  apply refused_completion
  cases f with
  | mk calls cursor done answer =>
    change cursor ≠ hi at incomplete
    cases done <;> simp [rankChecked, last, incomplete]

theorem no_authority (t : Terms) (s : Accounts) (verified : Bool) :
    settle t s false verified = s :=
  refused_completion t s false verified rfl

-- The worker change is unobservable to the modeled ledger at every finite
-- control prefix and remains so under every common subsequent event stream.
theorem square_accounts (t : Terms) (s : Accounts) (authorized : Bool)
    (n hi : Nat) (root : Nat → Nat)
    (order : List (PeerSquares.Stage n) → List (PeerSquares.Stage n))
    (controls : List PeerSquares.Control) (later : List Event) :
    later.foldl (applyEvent t) (settle t s authorized (squareChecked n
      (PeerSquares.run (PeerSquares.filtered n root
        (PeerSquares.wheel (min 16384 hi) (order (PeerSquares.factors n))))
        (fun a => root (n-a*a)) hi controls 0 true))) =
    later.foldl (applyEvent t) (settle t s authorized (squareChecked n
      (PeerSquares.run (PeerSquares.original n root)
        (fun a => root (n-a*a)) hi controls 0 true))) := by
  rw [PeerSquares.all_square_traces n root order]

theorem rank_accounts (t : Terms) (s : Accounts) (authorized : Bool)
    (modular : Bool) (target modulus lo hi : Nat) (expected : Option Nat)
    (controls : List PeerSearch.Poll) (later : List Event) :
    later.foldl (applyEvent t) (settle t s authorized (rankChecked hi expected
      (PeerSearch.rankTrace (PeerSearch.dispatch modular target modulus) hi controls lo none))) =
    later.foldl (applyEvent t) (settle t s authorized (rankChecked hi expected
      (PeerSearch.rankTrace (PeerSearch.literal modular target modulus) hi controls lo none))) := by
  rw [PeerSearch.all_rank_traces]

end PeerBehavior
