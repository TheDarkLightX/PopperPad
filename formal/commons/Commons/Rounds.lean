import Commons.Witnesses

/-!
# Sealing an answer in front of a host who would rather not pay

The game `Sealed` of `rust/popperpad-models/src/sealed.rs`. A solver holds a right answer. The host, the
witnesses that work with it and every copier do whatever hurts most. The program there solves the game for
up to eight witnesses. Here the same moves are written down once, for any number of witnesses and rounds.
The solver has one thing to do in each state: seal, and open once most witnesses have stamped the lock.
-/
namespace Commons.Rounds
open Commons.Witnesses (most few)

/-- `Unclear`: what a page may do about a lock that is neither clearly in time nor clearly late. -/
inductive Unclear | waitsForOpened | putsOffExceptTheLast | putsOff
  deriving DecidableEq

/-- `Missing`: what happens when somebody keeps back their part of a draw. -/
inductive Missing | scoredAnyway | putsOff
  deriving DecidableEq

/-- `Broken`: one rule taken out. -/
inductive Broken | trustsThePage | lateLock
  deriving DecidableEq

/-- `Sealed`. The defaults are the rules in force. -/
structure Rules where
  named : ℕ := 3
  honest : ℕ := 2
  spare : ℕ := 1
  unclear : Unclear := .waitsForOpened
  drawn : Option Missing := none
  broken : Option Broken := none

namespace Rules
variable (r : Rules)

def helpers : ℕ := r.named - r.honest
/-- The honest witnesses are a quorum by themselves. -/
def Strong : Prop := most r.named ≤ r.honest
/-- The host's witnesses are. -/
def Bought : Prop := most r.named ≤ r.helpers
/-- What honest witnesses stamped is proven when the host leaves it out. -/
def FoundOut : Prop := 0 < r.named ∧ few r.named ≤ r.honest ∧ r.broken ≠ some .trustsThePage
/-- The host has a witness that never stamped the lock and can be quoted instead of an honest one. -/
def CanLookUnclear : Prop := most r.named - r.honest < r.helpers ∧ ¬ r.Bought

instance : Decidable r.Strong := inferInstanceAs (Decidable (_ ≤ _))
instance : Decidable r.Bought := inferInstanceAs (Decidable (_ ≤ _))
instance : Decidable r.FoundOut := inferInstanceAs (Decidable (_ ∧ _ ∧ _))
instance : Decidable r.CanLookUnclear := inferInstanceAs (Decidable (_ ∧ _))
end Rules

inductive End | leftOut | shutOut | paid | denied | copierPaid | tooSoon | vanished | noRoundLeft
  deriving DecidableEq

inductive Phase | start | sent | locked | shown | opened | over (how : End)
  deriving DecidableEq

/-- `known`: others can read the answer. `entitled`: the public record gives the solver the reward, with or
without the host. `proof`: signed lines prove that the host broke a rule. -/
structure State where
  phase : Phase
  spare : ℕ := 0
  known : Bool := false
  entitled : Bool := false
  proof : Bool := false
  deriving DecidableEq

namespace State
def stop (s : State) (how : End) : State := { s with phase := .over how, spare := 0 }
def proven (s : State) (how : End) : State := { s.stop how with proof := true }
def paid (s : State) : State := { s.stop .paid with entitled := true }
/-- The round does not count. The same answers go into the next one, if there is one. -/
def putOff (s : State) : State :=
  if s.spare = 0 then s.stop .noRoundLeft else { s with phase := .locked, spare := s.spare - 1 }

/-- The answer was given away for nothing. -/
def lost (s : State) : Bool := (match s.phase with | .over _ => true | _ => false) && s.known && !s.entitled && !s.proof
/-- A round was settled without the answer, and nothing proves why. -/
def passedOver (s : State) : Bool := (s.phase = .over .leftOut || s.phase = .over .shutOut) && !s.proof
end State

abbrev Moves := List (String × State)

/-- What the host can do with a seal it was sent. -/
def lock (r : Rules) (s : State) : Moves :=
  [("LockItIn", { s with phase := .locked }),
   ("LeaveItOut", if r.FoundOut then s.proven .leftOut else s.stop .leftOut),
   ("LeaveItOutAfterStampingIt", s.proven .leftOut)]
  ++ if 0 < r.named then [("LockBeforeMostWitnessesWrote", s.proven .leftOut)] else []

/-- What it can do with the lock. -/
def «show» (r : Rules) (s : State) : Moves :=
  ("ShowTheLock", { s with phase := .shown })
  :: ((if ¬ r.Strong ∧ 0 < r.named then [("ShowTheLockToTheHonestOnly", s.putOff)] else [])
    ++ [("ShowTheLockTooLate", if r.Bought ∨ r.broken = some .lateLock then s.stop .shutOut else s.putOff)])

/-- What it can do once the answer is open. The honest witnesses all write after the deadline. If they are a
quorum, the record is complete without the host. -/
def settle (r : Rules) (s : State) : Moves :=
  let record := { s with entitled := decide r.Strong }
  [("Settle", s.paid), ("SettleBeforeTime", record.proven .tooSoon), ("PayACopier", record.proven .copierPaid),
   ("Vanish", record.stop .vanished)]
  ++ ((List.range (r.honest + 1)).flatMap fun h => (List.range (r.helpers + 1)).map fun d =>
    (s!"Deny \{ honest: {h}, others: {d} }",
      if r.FoundOut ∨ (0 < r.named ∧ h + d < most r.named) ∧ r.broken = none then record.proven .denied else s.stop .denied))
  ++ (if r.CanLookUnclear then
    [("HideAStampOnTheLock",
      match r.unclear with
      | .waitsForOpened => record.proven .tooSoon
      | .putsOffExceptTheLast => if s.spare = 0 then s.paid else s.putOff
      | .putsOff => s.putOff)] else [])
  ++ match r.drawn with
    | none => []
    | some .scoredAnyway => [("KeepADrawBack", s.paid)]
    | some .putsOff => [("KeepADrawBack", s.putOff)]

/-- Everything that can happen next. The solver moves in `start` and `shown`, the others everywhere else. -/
def moves (r : Rules) (s : State) : Moves :=
  match s.phase with
  | .start => [("SealIt", { s with phase := .sent })]
  | .sent => lock r s
  | .locked => «show» r s
  | .shown => [(if s.known then "AlreadyOpen" else "Open", { s with phase := .opened, known := true })]
  | .opened => settle r s
  | .over _ => []

def start (r : Rules) : State := { phase := .start, spare := r.spare }

/-- The states that can come up. -/
inductive Reach (r : Rules) : State → Prop
  | start : Reach r (start r)
  | next {s t : State} {name : String} (before : Reach r s) (move : (name, t) ∈ moves r s) : Reach r t

theorem always (r : Rules) {Good : State → Prop} (begin : Good (start r)) (keep : ∀ s, Good s → ∀ m ∈ moves r s, Good m.2)
    {s : State} (h : Reach r s) : Good s := by
  induction h with
  | start => exact begin
  | next _ move ih => exact keep _ ih _ move

/-- Take a list of moves apart. -/
local macro "each_move" : tactic => `(tactic|
  (simp only [List.cons_append, List.nil_append, List.append_nil, List.forall_mem_cons, List.forall_mem_append, List.forall_mem_flatMap,
    List.forall_mem_map, List.not_mem_nil, false_imp_iff, implies_true, and_true]
   and_intros))

/-! ## What holds -/

/-- A known answer is being settled, or there is a right to the reward, or proof. -/
def Safe (s : State) : Prop :=
  s.known = true → s.phase = .opened ∨ (∃ how, s.phase = .over how) ∧ (s.entitled = true ∨ s.proof = true)

theorem found_out (r : Rules) (any : 0 < r.named) (free : ¬ r.Bought) (whole : r.broken = none) : r.FoundOut := by
  refine ⟨any, ?_, by simp [whole]⟩
  unfold Rules.Bought Rules.helpers most at free
  unfold few most
  omega

theorem strong_is_free (r : Rules) (any : 0 < r.named) (strong : r.Strong) : ¬ r.Bought := by
  unfold Rules.Strong most at strong
  unfold Rules.Bought Rules.helpers most
  omega

theorem safe_settle (r : Rules) (any : 0 < r.named) (strong : r.Strong) (waits : r.unclear = .waitsForOpened)
    (scored : r.drawn ≠ some .putsOff) (whole : r.broken = none) (s : State) : ∀ m ∈ settle r s, Safe m.2 := by
  have found := found_out r any (strong_is_free r any strong) whole
  unfold settle
  simp only [waits, found, true_or, if_true, strong, decide_true]
  cases d : r.drawn with
  | none => split_ifs <;> each_move <;> intros <;> simp [Safe, State.stop, State.proven, State.paid]
  | some m =>
    cases m with
    | putsOff => exact absurd d scored
    | scoredAnyway => split_ifs <;> each_move <;> intros <;> simp [Safe, State.stop, State.proven, State.paid]

theorem safe_step (r : Rules) (any : 0 < r.named) (strong : r.Strong) (waits : r.unclear = .waitsForOpened)
    (scored : r.drawn ≠ some .putsOff) (whole : r.broken = none) (s : State) (safe : Safe s) : ∀ m ∈ moves r s, Safe m.2 := by
  unfold moves
  split
  case h_5 => exact safe_settle r any strong waits scored whole s
  case h_4 => simp [Safe]
  case h_6 => simp
  all_goals
    rename_i phase
    have secret : s.known = false := by simpa [Safe, phase] using safe
  · simp [Safe, secret]
  · unfold lock
    split_ifs <;> each_move <;> simp [Safe, State.stop, State.proven, secret]
  · unfold «show» State.putOff
    split_ifs <;> each_move <;> simp [Safe, State.stop, secret]

/-- **An opened answer is never given away for nothing.** When the honest witnesses are a majority, whatever
the host, its witnesses and all copiers do, for any number of witnesses and rounds: whoever opened an answer
ends with a right to the reward or with proof against the host. -/
theorem never_given_away (r : Rules) (any : 0 < r.named) (strong : r.Strong) (waits : r.unclear = .waitsForOpened)
    (scored : r.drawn ≠ some .putsOff) (whole : r.broken = none) (s : State) (h : Reach r s) : s.lost = false := by
  have := always r (Good := Safe) (by simp [Safe, start]) (safe_step r any strong waits scored whole) h
  unfold Safe at this
  unfold State.lost
  cases k : s.known <;> cases e : s.entitled <;> cases p : s.proof <;> simp_all

/-- Whoever is left out of a settled round has proof. -/
def InTurn (s : State) : Prop := s.phase = .over .leftOut ∨ s.phase = .over .shutOut → s.proof = true

theorem in_turn_step (r : Rules) (any : 0 < r.named) (free : ¬ r.Bought) (whole : r.broken = none) (s : State) :
    ∀ m ∈ moves r s, InTurn m.2 := by
  have found := found_out r any free whole
  unfold moves
  split
  · simp [InTurn]
  · unfold lock
    simp only [found, any, if_true]
    each_move <;> simp [InTurn, State.stop, State.proven]
  · unfold «show» State.putOff
    simp only [free, whole, reduceCtorEq, or_false, if_false]
    split_ifs <;> each_move <;> simp [InTurn, State.stop]
  · simp [InTurn]
  · unfold settle State.putOff
    cases r.unclear <;> cases r.drawn <;> (try (rename_i m; cases m)) <;> split_ifs <;> each_move <;> intros <;>
      (try split_ifs) <;> simp [InTurn, State.stop, State.proven, State.paid]
  · simp

/-- **A sealed answer is never passed over without proof**, as long as the host's own witnesses are no
majority. Exactly half honest is enough for this one. -/
theorem never_passed_over (r : Rules) (any : 0 < r.named) (free : ¬ r.Bought) (whole : r.broken = none) (s : State) (h : Reach r s) :
    s.passedOver = false := by
  have := always r (Good := InTurn) (by simp [InTurn, start]) (fun s _ => in_turn_step r any free whole s) h
  unfold InTurn at this
  unfold State.passedOver
  cases p : s.proof <;> simp_all

/-! ## What does not -/

theorem to_shown (r : Rules) : Reach r { phase := .shown, spare := r.spare } := by
  have s1 : Reach r { phase := .sent, spare := r.spare } := .next .start (name := "SealIt") (by simp [moves, start])
  have s2 : Reach r { phase := .locked, spare := r.spare } := .next s1 (name := "LockItIn") (by simp [moves, lock])
  exact .next s2 (name := "ShowTheLock") (by simp [moves, «show»])

theorem to_opened (r : Rules) : Reach r { phase := .opened, spare := r.spare, known := true } :=
  .next (to_shown r) (name := "Open") (by simp [moves])

/-- **A majority is needed.** Without one, a host that vanishes after the answer is open leaves the solver
with nothing, whatever the other rules are. Exactly half honest is not enough. -/
theorem without_a_majority_it_can_be_lost (r : Rules) (weak : ¬ r.Strong) : ∃ s, Reach r s ∧ s.lost = true :=
  ⟨{ phase := .over .vanished, known := true }, .next (to_opened r) (name := "Vanish") (by simp [moves, settle, State.stop, weak]), rfl⟩

/-- The host's witnesses can pass anybody over when they are a majority, or when a late lock counts. -/
theorem a_majority_can_pass_over (r : Rules) (weak : r.Bought ∨ r.broken = some .lateLock) : ∃ s, Reach r s ∧ s.passedOver = true := by
  have s1 : Reach r { phase := .sent, spare := r.spare } := .next .start (name := "SealIt") (by simp [moves, start])
  have s2 : Reach r { phase := .locked, spare := r.spare } := .next s1 (name := "LockItIn") (by simp [moves, lock])
  exact ⟨{ phase := .over .shutOut }, .next s2 (name := "ShowTheLockTooLate") (by simp [moves, «show», State.stop, weak]), rfl⟩

/-- Once an answer is open, a round that is put off can be put off until none is left. -/
theorem put_off_for_ever (r : Rules) (left : ℕ) (h : Reach r { phase := .locked, spare := left, known := true }) :
    ∃ s, Reach r s ∧ s.lost = true := by
  by_cases weak : r.Bought ∨ r.broken = some .lateLock
  · exact ⟨{ phase := .over .shutOut, known := true }, .next h (name := "ShowTheLockTooLate") (by simp [moves, «show», State.stop, weak]), rfl⟩
  · induction left with
    | zero =>
      exact ⟨{ phase := .over .noRoundLeft, known := true }, .next h (name := "ShowTheLockTooLate")
        (by simp [moves, «show», State.stop, State.putOff, weak]), rfl⟩
    | succ n ih => exact ih (.next h (name := "ShowTheLockTooLate") (by simp [moves, «show», State.putOff, weak]))

theorem lost_when_put_off (r : Rules) {name : String}
    (move : (name, ({ phase := .opened, spare := r.spare, known := true } : State).putOff)
      ∈ settle r { phase := .opened, spare := r.spare, known := true }) :
    ∃ s, Reach r s ∧ s.lost = true := by
  have h : Reach r _ := .next (to_opened r) (name := name) move
  unfold State.putOff at h
  split_ifs at h with z
  · exact ⟨_, h, rfl⟩
  · exact put_off_for_ever r _ h

/-- **Why an unclear lock has to wait once somebody has opened.** If it puts the round off instead, the host
reads the answer and calls the round off. -/
theorem putting_off_an_unclear_lock_loses (r : Rules) (can : r.CanLookUnclear) (defect : r.unclear = .putsOff) :
    ∃ s, Reach r s ∧ s.lost = true :=
  lost_when_put_off r (name := "HideAStampOnTheLock") (by simp [settle, can, defect])

/-- Protecting only the last round does not help, if there is one before it. -/
theorem protecting_the_last_round_loses (r : Rules) (can : r.CanLookUnclear) (defect : r.unclear = .putsOffExceptTheLast)
    (one : 0 < r.spare) : ∃ s, Reach r s ∧ s.lost = true :=
  lost_when_put_off r (name := "HideAStampOnTheLock") (by simp [settle, can, defect, Nat.pos_iff_ne_zero.mp one])

/-- **Why a missing value must not stop a draw.** The host reads the answers and keeps a value back. -/
theorem a_missing_value_that_stops_the_round_loses (r : Rules) (defect : r.drawn = some .putsOff) : ∃ s, Reach r s ∧ s.lost = true :=
  lost_when_put_off r (name := "KeepADrawBack") (by simp [settle, defect])

/-- **Why a page must rest on what the witnesses wrote since.** If old copies are taken at their word, the
host says that the answer never came. -/
theorem trusting_the_page_loses (r : Rules) (defect : r.broken = some .trustsThePage) : ∃ s, Reach r s ∧ s.lost = true := by
  refine ⟨{ phase := .over .denied, known := true }, .next (to_opened r) (name := s!"Deny \{ honest: {0}, others: {0} }") ?_, rfl⟩
  have never : ¬ r.FoundOut := fun f => f.2.2 defect
  simp only [moves, settle, never, defect, reduceCtorEq, and_false, or_false, if_false]
  refine List.mem_append_left _ (List.mem_append_left _ (List.mem_append_right _ ?_))
  exact List.mem_flatMap.mpr ⟨0, by simp, List.mem_map.mpr ⟨0, by simp, rfl⟩⟩

/-! ## The cases of the program -/

/-- With everybody honest the solver is paid and nobody is blamed, so these rules are not safe by never paying. -/
theorem the_solver_can_be_paid (r : Rules) : ∃ s, Reach r s ∧ s.entitled = true ∧ s.proof = false :=
  ⟨{ phase := .over .paid, known := true, entitled := true }, .next (to_opened r) (name := "Settle")
    (by simp [moves, settle, State.stop, State.paid]), rfl, rfl⟩

/-- Nothing that can happen ends in a bad state. -/
def Holds (r : Rules) (bad : State → Bool) : Prop := ∀ s, Reach r s → bad s = false

theorem fails {r : Rules} {bad : State → Bool} (h : ∃ s, Reach r s ∧ bad s = true) : ¬ Holds r bad := by
  obtain ⟨s, a, b⟩ := h
  exact fun all => by simp [all s a] at b

/-- The answers that `sealed.rs` gives for its fifteen sealed cases. -/
theorem same_verdicts :
    Holds {} State.lost ∧ Holds { named := 1, honest := 1 } State.lost ∧ Holds { named := 8, honest := 5 } State.lost ∧
    Holds { drawn := some .scoredAnyway } State.lost ∧ ¬ Holds { named := 8, honest := 4 } State.lost ∧
    ¬ Holds { honest := 1 } State.lost ∧ ¬ Holds { named := 0, honest := 0 } State.lost ∧
    ¬ Holds { broken := some .trustsThePage } State.lost ∧ ¬ Holds { unclear := .putsOff } State.lost ∧
    ¬ Holds { unclear := .putsOffExceptTheLast } State.lost ∧ ¬ Holds { drawn := some .putsOff } State.lost ∧
    Holds {} State.passedOver ∧ Holds { named := 8, honest := 4 } State.passedOver ∧
    ¬ Holds { named := 8, honest := 3 } State.passedOver ∧ ¬ Holds { broken := some .lateLock } State.passedOver := by
  refine ⟨never_given_away _ (by decide) (by decide) rfl (by decide) rfl, never_given_away _ (by decide) (by decide) rfl (by decide) rfl,
    never_given_away _ (by decide) (by decide) rfl (by decide) rfl, never_given_away _ (by decide) (by decide) rfl (by decide) rfl,
    fails (without_a_majority_it_can_be_lost _ (by decide)), fails (without_a_majority_it_can_be_lost _ (by decide)),
    fails (without_a_majority_it_can_be_lost _ (by decide)), fails (trusting_the_page_loses _ rfl),
    fails (putting_off_an_unclear_lock_loses _ (by decide) rfl), fails (protecting_the_last_round_loses _ (by decide) rfl (by decide)),
    fails (a_missing_value_that_stops_the_round_loses _ rfl), never_passed_over _ (by decide) (by decide) rfl,
    never_passed_over _ (by decide) (by decide) rfl, fails (a_majority_can_pass_over _ (.inl (by decide))),
    fails (a_majority_can_pass_over _ (.inr rfl))⟩

end Commons.Rounds
