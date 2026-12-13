import PeerMarket

/- A ledger projection of the isolated service experiment.

   Keys and request digests are abstract identifiers. The caller validates
   signatures, authenticates the round, derives evidence by exact replay
   and supplies a coherent starting state. The model has no networking,
   wall clock, disk recovery or key management. -/
namespace PeerCells
open PeerMarket

structure Terms where
  request : Nat
  service : Service
  provider : Option Nat
  expiry : Nat

structure Cell where
  key : Nat
  owner : Nat
  value : Nat
  since : Nat
  offer : Option Terms

structure Request where
  input : Nat
  provider : Nat
  tick : Nat
  subject : Nat
  evidence : Evidence

def window : Service → Nat → Prop
  | .storage period, now => period = now
  | _, _ => True

def mayPay (c : Cell) (r : Request) : Prop :=
  match c.offer with
  | none => False
  | some t =>
    r.input = c.key ∧ r.subject = t.request ∧ r.provider ≠ c.owner ∧
    (t.provider = none ∨ t.provider = some r.provider) ∧
    c.since ≤ r.tick ∧ r.tick < t.expiry ∧ window t.service r.tick ∧
    qualifies t.service r.evidence = true

def mayRefund (c : Cell) (actor tick : Nat) : Prop :=
  match c.offer with
  | none => False
  | some t => actor = c.owner ∧ c.since ≤ tick ∧ t.expiry ≤ tick

theorem pinned_provider (c : Cell) (t : Terms) (r : Request) (provider : Nat)
    (held : c.offer = some t) (pin : t.provider = some provider) (ok : mayPay c r) :
    r.provider = provider ∧ r.subject = t.request ∧ r.input = c.key := by
  simp [mayPay, held, pin] at ok
  obtain ⟨input, expected, _, named, _⟩ := ok
  exact ⟨named.symm, expected, input⟩

theorem exclusive_deadline (c : Cell) (r : Request) (actor : Nat) (pay : mayPay c r) :
    ¬ mayRefund c actor r.tick := by
  cases held : c.offer with
  | none => simp [mayPay, held] at pay
  | some t =>
    simp only [mayPay, held] at pay
    intro reclaim
    simp only [mayRefund, held] at reclaim
    exact Nat.not_lt_of_le reclaim.2.2 pay.2.2.2.2.2.1

theorem exact_window (c : Cell) (t : Terms) (r : Request) (due : Nat)
    (held : c.offer = some t) (kind : t.service = .storage due)
    (pay : mayPay c r) : r.tick = due := by
  simp only [mayPay, held, kind, window] at pay
  exact pay.2.2.2.2.2.2.1.symm

def amount : List Cell → Nat
  | [] => 0
  | c :: cs => c.value + amount cs

theorem amount_append (xs ys : List Cell) : amount (xs ++ ys) = amount xs + amount ys := by
  induction xs with
  | nil => simp [amount]
  | cons x xs ih => simp [amount, ih, Nat.add_assoc]

-- A valid reservation carries forward its exact terms. Payment and
-- refund read those stored terms, including the original expiry.
inductive Change : Cell → List Cell → Prop
  | reserveAll (k o n successor since tick : Nat) (t : Terms) (positive : 0 < n)
      (ready : since ≤ tick) (live : tick < t.expiry) :
      Change ⟨k, o, n, since, none⟩ [⟨successor, o, n, tick, some t⟩]
  | reservePart (k o n price locked extra since tick : Nat) (t : Terms)
      (positive : 0 < price) (partialPrice : price < n) (ready : since ≤ tick) (live : tick < t.expiry) :
      Change ⟨k, o, n, since, none⟩
        [⟨locked, o, price, tick, some t⟩, ⟨extra, o, n-price, tick, none⟩]
  | pay (c : Cell) (r : Request) (successor : Nat) (eligible : mayPay c r) :
      Change c [⟨successor, r.provider, c.value, r.tick, none⟩]
  | refund (c : Cell) (successor actor tick : Nat) (due : mayRefund c actor tick) :
      Change c [⟨successor, c.owner, c.value, tick, none⟩]

theorem only_qualified_transfer (input output : Cell) (step : Change input [output])
    (moves : output.owner ≠ input.owner) :
    ∃ r, mayPay input r ∧ output.owner = r.provider ∧ output.value = input.value := by
  cases step with
  | reserveAll => exact False.elim (moves rfl)
  | pay c r k ok => exact ⟨r, ok, rfl, rfl⟩
  | refund => exact False.elim (moves rfl)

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
      (distinct : ((out ++ (before ++ after)).map Cell.key).Nodup)
      (successor : List Cell) (reorder : successor.Perm (out ++ (before ++ after))) :
      Commit ⟨before ++ (input :: after), used⟩ input.key ⟨successor, input.key :: used⟩

theorem amount_perm (xs ys : List Cell) (p : xs.Perm ys) : amount xs = amount ys := by
  induction p with
  | nil => rfl
  | cons x p ih => simp [amount, ih]
  | swap x y xs => simp [amount, Nat.add_left_comm]
  | trans _ _ left right => exact left.trans right

theorem distinct_after {s t : Ledger} {k : Nat} (step : Commit s k t) :
    (t.active.map Cell.key).Nodup := by
  cases step with
  | consume before after input out used transition unique fresh distinct successor reorder =>
    exact (reorder.map Cell.key).nodup_iff.mpr distinct

theorem commit_facts {s t : Ledger} {k : Nat} (step : Commit s k t) (safe : separated s) :
    amount t.active = amount s.active ∧ separated t ∧
    k ∉ s.retired ∧ t.retired = k :: s.retired := by
  cases step with
  | consume before after input out used transition unique fresh distinct successor reorder =>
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

theorem distinct_through_history {s t : Ledger} {keys : List Nat} (h : History s keys t) :
    (s.active.map Cell.key).Nodup → (t.active.map Cell.key).Nodup := by
  induction h with
  | empty => exact fun h => h
  | more first _ ih => exact fun _ => ih (distinct_after first)

theorem from_genesis {initial : List Cell} {endState : Ledger} {keys : List Nat}
    (h : History ⟨initial, []⟩ keys endState) :
    amount endState.active = amount initial ∧ keys.Nodup := by
  have facts := ledger_history h (by simp [separated])
  exact ⟨facts.1, facts.2.2.1⟩

end PeerCells
