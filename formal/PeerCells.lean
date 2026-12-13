/- A ledger projection of the isolated service experiment.

   Keys are abstract identifiers under the no-collision assumption. Model
   vote locks as permanently retired inputs. The shell must authenticate
   decisions and supply a coherent starting state and certified round.
   This model has no key creation, disk failure, networking or clock code. -/
namespace PeerCells

structure Cell where
  key : Nat
  owner : Nat
  value : Nat
  held : Bool

def amount : List Cell → Nat
  | [] => 0
  | c :: cs => c.value + amount cs

theorem amount_append (xs ys : List Cell) : amount (xs ++ ys) = amount xs + amount ys := by
  induction xs with
  | nil => simp [amount]
  | cons x xs ih => simp [amount, ih, Nat.add_assoc]

-- An approval fixes the exact terminal output. Different inputs,
-- beneficiaries and expiry branches do not share approvals.
inductive Change : Cell → List Cell → Prop
  | reserveAll (k o n successor : Nat) (positive : 0 < n) :
      Change ⟨k, o, n, false⟩ [⟨successor, o, n, true⟩]
  | reservePart (k o n price locked extra : Nat) (positive : 0 < price) (partialPrice : price < n) :
      Change ⟨k, o, n, false⟩ [⟨locked, o, price, true⟩, ⟨extra, o, n-price, false⟩]
  | pay (k o n successor provider tick expiry : Nat) (other : provider ≠ o) (live : tick < expiry) :
      Change ⟨k, o, n, true⟩ [⟨successor, provider, n, false⟩]
  | refund (k o n successor tick expiry : Nat) (due : expiry ≤ tick) :
      Change ⟨k, o, n, true⟩ [⟨successor, o, n, false⟩]

theorem change_preserves (input : Cell) (out : List Cell) (h : Change input out) :
    amount out = input.value := by
  cases h <;> simp [amount] <;> omega

structure Ledger where
  active : List Cell
  retired : List Nat

def separated (s : Ledger) := ∀ c ∈ s.active, c.key ∉ s.retired

-- Reordering active outputs is immaterial. No new output reuses a prior
-- key. A single commit removes exactly one active occurrence.
inductive Commit : Ledger → Nat → Ledger → Prop
  | consume (before after : List Cell) (input : Cell) (out : List Cell)
      (used : List Nat) (transition : Change input out)
      (unique : ∀ c ∈ before ++ after, c.key ≠ input.key)
      (fresh : ∀ c ∈ out, c.key ∉ input.key :: used)
      (successor : List Cell) (reorder : successor.Perm (out ++ (before ++ after))) :
      Commit ⟨before ++ (input :: after), used⟩ input.key ⟨successor, input.key :: used⟩

theorem amount_perm (xs ys : List Cell) (p : xs.Perm ys) : amount xs = amount ys := by
  induction p with
  | nil => rfl
  | cons x p ih => simp [amount, ih]
  | swap x y xs => simp [amount, Nat.add_left_comm]
  | trans _ _ left right => exact left.trans right

theorem commit_facts {s t : Ledger} {k : Nat} (step : Commit s k t) (safe : separated s) :
    amount t.active = amount s.active ∧ separated t ∧
    k ∉ s.retired ∧ t.retired = k :: s.retired := by
  cases step with
  | consume before after input out used transition unique fresh successor reorder =>
    have notUsed : input.key ∉ used := safe input (by simp)
    refine ⟨?_, ?_, notUsed, rfl⟩
    · change amount successor = amount (before ++ (input :: after))
      rw [amount_perm _ _ reorder, amount_append, amount_append, amount_append,
          change_preserves _ _ transition]
      simp [amount, Nat.add_left_comm]
    · intro c hc
      have full := reorder.mem_iff.mp hc
      rcases List.mem_append.mp full with newItem | prior
      · exact fresh c newItem
      · have member : c ∈ before ++ (input :: after) := by
          rcases List.mem_append.mp prior with l | r
          · exact List.mem_append.mpr (Or.inl l)
          · exact List.mem_append.mpr (Or.inr (List.mem_cons.mpr (Or.inr r)))
        have priorSafe : c.key ∉ used := safe c member
        have different := unique c prior
        change c.key ∉ input.key :: used
        simp [different, priorSafe]

inductive History : Ledger → List Nat → Ledger → Prop
  | empty (s : Ledger) : History s [] s
  | more {s t u : Ledger} {k : Nat} {ks : List Nat}
      (first : Commit s k t) (rest : History t ks u) : History s (k :: ks) u

-- The list records consumed inputs, including every intermediate escrow
-- and change output. This result quantifies over all finite interleavings.
theorem ledger_history {s t : Ledger} {keys : List Nat} (h : History s keys t) :
    separated s → amount t.active = amount s.active ∧ separated t ∧
    keys.Nodup ∧ (∀ k ∈ keys, k ∉ s.retired) := by
  induction h with
  | empty s => simp
  | @more a b c k ks first rest ih =>
    intro safe
    obtain ⟨v1, sep1, unused, head⟩ := commit_facts first safe
    obtain ⟨v2, sep2, nodup, unusedLater⟩ := ih sep1
    have unique : k ∉ ks := by
      intro mem
      have no := unusedLater k mem
      rw [head] at no
      simp at no
    refine ⟨v2.trans v1, sep2, List.nodup_cons.mpr ⟨unique, nodup⟩, ?_⟩
    intro i mem
    rcases List.mem_cons.mp mem with same | later
    · exact same.symm ▸ unused
    · intro old
      apply unusedLater i later
      rw [head]
      exact List.mem_cons.mpr (Or.inr old)

theorem from_genesis {initial : List Cell} {endState : Ledger} {keys : List Nat}
    (h : History ⟨initial, []⟩ keys endState) :
    amount endState.active = amount initial ∧ keys.Nodup := by
  have facts := ledger_history h (by simp [separated])
  exact ⟨facts.1, facts.2.2.1⟩

end PeerCells
