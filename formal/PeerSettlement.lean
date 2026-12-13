import PeerCells

/- The state and verification conditions below model the effects after
   successful service replay. Acceptance is atomic against one canonical
   state. This is not an implementation of a prover or consensus protocol. -/
namespace PeerSettlement
open PeerCells

theorem append_trace {s t u : Ledger} {xs ys : List Nat}
    (a : History s xs t) (b : History t ys u) : History s (xs ++ ys) u := by
  induction a with
  | empty => exact b
  | more first _ ih => exact .more first (ih b)

-- In particular, two children independently valid from s cannot be joined
-- merely by committing to their bytes. The intermediate states must match.
inductive Batch : Ledger → List Nat → Ledger → Prop
  | leaf {s t : Ledger} {k : Nat} (step : Commit s k t) : Batch s [k] t
  | join {s t u : Ledger} {x y : List Nat}
      (l : Batch s x t) (r : Batch t y u) : Batch s (x ++ y) u

theorem flatten {s t : Ledger} {xs : List Nat} (tree : Batch s xs t) : History s xs t := by
  induction tree with
  | leaf step => exact .more step (.empty _)
  | join _ _ l r => exact append_trace l r

theorem batch_safety {s t : Ledger} {xs : List Nat} (tree : Batch s xs t) (ok : separated s) :
    amount t.active = amount s.active ∧ separated t ∧ xs.Nodup ∧ (∀ x ∈ xs, x ∉ s.retired) :=
  ledger_history (flatten tree) ok

theorem retain {s t : Ledger} {xs : List Nat} (trace : History s xs t) (safe : separated s) :
    ∀ x, x ∈ s.retired ∨ x ∈ xs → x ∈ t.retired := by
  induction trace with
  | empty => simp
  | @more a b c k ks first rest ih =>
    obtain ⟨_, sep, _, retired⟩ := commit_facts first safe
    intro x mem
    apply ih sep
    rw [retired]
    simp only [List.mem_cons] at mem ⊢
    rcases mem with old | eq | tail
    · exact Or.inl (Or.inr old)
    · exact Or.inl (Or.inl eq)
    · exact Or.inr tail

-- Both batches may be individually admissible from the old head. Once
-- canonical inclusion happens, even later intervening work cannot revive a key.
theorem once_across_batches {s a b t : Ledger} {xs ys zs : List Nat} {key : Nat}
    (one : Batch s xs a) (other : History a zs b) (two : Batch b ys t)
    (safe : separated s) (spent : key ∈ xs) : key ∉ ys := by
  have old := retain (flatten one) safe key (Or.inr spent)
  have sep := (batch_safety one safe).2.1
  have carried := retain other sep key (Or.inl old)
  have stillSafe := (ledger_history other sep).2.1
  intro again
  exact (batch_safety two stillSafe).2.2.2 key again carried

theorem snapshot_stale {s t : Ledger} {xs : List Nat} {key : Nat}
    (batch : Batch s xs t) (safe : separated s) (spent : key ∈ xs) : s ≠ t := by
  intro same
  have old := retain (flatten batch) safe key (Or.inr spent)
  rw [← same] at old
  exact (batch_safety batch safe).2.2.2 key spent old

-- The alternative model stores each credit position at its own key.
-- Unused and retired are distinct. Service programs must expose *all*
-- their dependencies including absence of proposed fresh output keys.
inductive Position
  | fresh
  | live (cell : Cell)
  | retired

abbrev Store := Nat → Position

structure Patch where
  touches : Nat → Bool
  before : Store
  after : Store

def Ready (p : Patch) (s : Store) : Prop :=
  ∀ key, p.touches key = true → s key = p.before key

def write (p : Patch) (s : Store) : Store :=
  fun key => if p.touches key then p.after key else s key

def independent (p q : Patch) : Prop :=
  ∀ key, p.touches key = true → q.touches key = false

theorem rebase (s : Store) (p q : Patch) (apart : independent p q) (openQ : Ready q s) :
    Ready q (write p s) := by
  intro key qReads
  have away : p.touches key = false := by
    cases hp : p.touches key with
    | false => rfl
    | true =>
      have no := apart key hp
      rw [qReads] at no
      contradiction
  simp [write, away, openQ key qReads]

theorem commute (s : Store) (p q : Patch) (apart : independent p q) :
    write q (write p s) = write p (write q s) := by
  funext key
  cases hp : p.touches key with
  | false => simp [write, hp]
  | true => simp [write, hp, apart key hp]

theorem scoped_conflict (s : Store) (p q : Patch) (k : Nat) (c : Cell)
    (consume : p.touches k = true) (closed : p.after k = .retired)
    (required : q.touches k = true) (live : q.before k = .live c) :
    ¬ Ready q (write p s) := by
  intro ok
  have bad := ok k required
  simp [write, consume, closed, live] at bad

-- Counterexample to choosing a winner by local validity. There is no
-- contradiction in two checks on the SAME old input with different results.
theorem fork_example (c : Cell) :
    ∃ (s : Store) (p q : Patch), Ready p s ∧ Ready q s ∧
      write p s ≠ write q s ∧ ¬ Ready q (write p s) ∧ ¬ Ready p (write q s) := by
  let s : Store := fun i => if i = 0 then .live c else .fresh
  let branch (j : Nat) : Patch :=
    ⟨fun i => decide (i = 0 ∨ i = j), s,
     fun i => if i = 0 then .retired else .live { c with key := j }⟩
  refine ⟨s, branch 1, branch 2, fun _ _ => rfl, fun _ _ => rfl, ?_, ?_, ?_⟩
  · intro eq
    have atOne := congrFun eq 1
    simp [write, branch, s] at atOne
  · exact scoped_conflict s (branch 1) (branch 2) 0 c rfl rfl rfl rfl
  · exact scoped_conflict s (branch 2) (branch 1) 0 c rfl rfl rfl rfl

end PeerSettlement
