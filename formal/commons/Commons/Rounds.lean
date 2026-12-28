import Mathlib

/-!
# Handing in an answer to somebody who may be hostile

The two protocols of `models/commons_round/game.py`. A solver holds a right answer. The host, the
witnesses that work with the host, and every copier do whatever hurts most. The finite games there are
solved case by case. Here the same moves are written down once, for any number of witnesses.
-/
namespace Commons.Rounds

inductive Phase
  | start | read | sent | locked | shown | waiting | opened
  | kept | paid | cancelled | copied | leftOut | putOff | witnessBlamed | roundOver | stopped | vanished | beaten | tooEarly | denied
  deriving DecidableEq

/-- Who keeps a draw back in this round. -/
inductive Hid | nobody | host | witness
  deriving DecidableEq

inductive Side | solver | others
  deriving DecidableEq

/-- `Rules` in the Python model. The last four switch on a defect. -/
structure Rules where
  named : ℕ := 1
  honest : ℕ := 1
  drawn : Bool := false
  oldCopies : Bool := false
  lateLock : Bool := false
  waits : Bool := false
  newEntries : Bool := false

def Rules.most (r : Rules) : ℕ := if r.named = 0 then 0 else r.named / 2 + 1
def Rules.helpers (r : Rules) : ℕ := r.named - r.honest

/-- `Sealed` in the Python model. `known` is its `public`: somebody else can read the answer. -/
structure State where
  phase : Phase
  hostDraws : Bool := false
  helpers : ℕ := 0
  hid : Hid := .nobody
  known : Bool := false
  entitled : Bool := false
  fault : Bool := false
  passed : Bool := false
  done : Bool := false
  deriving DecidableEq

/-- The answer is out, and the solver has neither a right to the reward nor proof against anybody. -/
def State.lost (s : State) : Bool := s.done && s.known && !(s.entitled || s.fault)

/-- The round went on without the answer, and nothing shows that a rule was broken. -/
def State.passedOver (s : State) : Bool := s.done && s.passed && !(s.entitled || s.fault)

/-- `end` in the Python model. -/
def State.stop (s : State) (phase : Phase) : State :=
  { s with phase := phase, done := true, hostDraws := false, helpers := 0, hid := .nobody }

abbrev Moves := Side × List (String × State)

/-- The usual bounty: hand the answer in, then the sponsor decides. -/
def openSubmission (s : State) : Moves :=
  if s.done then (.solver, []) else
  match s.phase with
  | .start => (.solver, [("hand-in", { s with phase := .read, known := true }), ("walk-away", s.stop .kept)])
  | _ => (.others, [("accept", { s.stop .paid with entitled := true }), ("cancel", s.stop .cancelled),
                    ("copy-under-another-key", s.stop .copied)])

/-- The answer is open, or a draw is missing. The lock already names the solver, so a copy under another
key is worthless. After a missing draw the same entries are drawn again. -/
def settling (r : Rules) (s : State) : Moves :=
  if s.hid ≠ .nobody then (.others,
    [("void-the-round",
      if r.most ≤ r.honest + s.helpers then { s with phase := .locked, hid := .nobody, fault := true }
      else { s.stop .stopped with fault := true }),
     ("vanish", { s.stop .vanished with fault := true }),
     ("show-the-draw-late",
      if s.known then { s.stop .paid with entitled := true } else { s.stop .roundOver with passed := true })]
    ++ if r.newEntries then [("let-a-copier-into-the-next-draw", s.stop .beaten)] else [])
  else (.others,
    [("settle", { s.stop .paid with entitled := true }),
     ("settle-before-time", { s.stop .tooEarly with entitled := decide (0 < r.honest), fault := true }),
     ("vanish", { s.stop .vanished with entitled := decide (0 < r.honest) }),
     ("pay-a-copier-instead", { s.stop .copied with entitled := decide (0 < r.honest), fault := true })]
    ++ (List.range (r.honest + 1)).flatMap fun h => (List.range (r.helpers + 1)).map fun d =>
      let proof := decide (0 < r.honest) && (decide (0 < h) || !r.oldCopies)
      (s!"deny-it-quoting-{h}-honest-and-{d}-other", { s.stop .denied with entitled := proof, fault := s.fault || proof }))

/-- Seal, lock, draw, open, settle. An honest witness stamps whatever reaches it in time. -/
def sealed (r : Rules) (s : State) : Moves :=
  if s.done then (.solver, []) else
  match s.phase with
  | .start => (.solver, [("seal-it", { s with phase := .sent }), ("walk-away", s.stop .kept)])
  | .sent => (.others,
      [("lock-it-in", { s with phase := .locked }),
       ("leave-it-out", { s.stop .leftOut with fault := decide (0 < r.honest), passed := true }),
       ("leave-it-out-after-stamping-it", { s.stop .leftOut with fault := true, passed := true })])
  | .locked => (.others,
      [("show-the-lock", { s with phase := .shown }),
       ("show-the-lock-late",
        if r.lateLock = false ∧ r.helpers < r.most then { s.stop .putOff with fault := true }
        else if r.drawn = true ∧ 0 < r.honest then { s.stop .witnessBlamed with passed := true }
        else { s.stop .roundOver with passed := true })])
  | .shown =>
      if r.drawn then (.others,
        ("draw", { s with phase := .waiting })
        :: ((if s.hostDraws then [("the-host-hides-its-draw", { s with phase := .waiting, hostDraws := false, hid := .host })] else [])
          ++ if 0 < s.helpers then
              [("a-witness-hides-its-draw", { s with phase := .waiting, helpers := s.helpers - 1, hid := .witness })] else []))
      else (.others, [("no-draw-needed", { s with phase := .waiting })])
  | .waiting =>
      if s.known then (.solver, [("already-open", { s with phase := .opened })])
      else if r.waits = true ∧ s.hid ≠ .nobody then (.solver, [("stay-sealed", { s with phase := .opened })])
      else (.solver, [("open", { s with phase := .opened, known := true }), ("stay-silent", s.stop .kept)])
  | _ => settling r s

def start (r : Rules) : State := { phase := .start, hostDraws := r.drawn, helpers := if r.drawn then r.helpers else 0 }

/-- Everything that can happen when the solver follows the strategy `plan` and the others do as they
like. `plan` names the solver's move in every state. -/
inductive Reach (moves : State → Moves) (plan : State → String) (first : State) : State → Prop
  | start : Reach moves plan first first
  | solver {s t : State} (before : Reach moves plan first s) (turn : (moves s).1 = .solver) (move : (plan s, t) ∈ (moves s).2) :
      Reach moves plan first t
  | others {s t : State} {name : String} (before : Reach moves plan first s) (turn : (moves s).1 = .others)
      (move : (name, t) ∈ (moves s).2) : Reach moves plan first t

/-- **The strategy: seal the answer, wait for the lock, then open it.** -/
def takePart (r : Rules) (s : State) : String :=
  match s.phase with
  | .start => "seal-it"
  | _ => if s.known then "already-open" else if r.waits = true ∧ s.hid ≠ .nobody then "stay-sealed" else "open"

-- What holds at the start and survives every move of either side holds in every state that can come
-- up, whatever the solver's strategy is.
theorem always {moves : State → Moves} {plan : State → String} {first : State} {Good : State → Prop} (begin : Good first)
    (keep : ∀ s, Good s → ∀ m ∈ (moves s).2, Good m.2) {s : State} (r : Reach moves plan first s) : Good s := by
  induction r with
  | start => exact begin
  | solver _ _ move ih => exact keep _ ih _ move
  | others _ _ move ih => exact keep _ ih _ move

/-! ## With one honest witness nobody gives an answer away for nothing -/

/-- While a round is under way, a known answer is either being settled or there is proof already. -/
def Safe (s : State) : Prop :=
  s.known = true → if s.done then s.entitled = true ∨ s.fault = true else s.phase = .opened ∨ s.fault = true

/-- Take a list of moves apart. -/
local macro "each_move" : tactic => `(tactic|
  (simp only [List.cons_append, List.nil_append, List.forall_mem_cons, List.forall_mem_append, List.forall_mem_flatMap,
    List.forall_mem_map, List.not_mem_nil, false_imp_iff, implies_true, and_true]
   and_intros))

theorem safe_settling (r : Rules) (one : 0 < r.honest) (fresh : r.oldCopies = false) (closed : r.newEntries = false) (s : State) :
    ∀ m ∈ (settling r s).2, Safe m.2 := by
  unfold settling
  simp only [closed, fresh, Bool.false_eq_true, if_false]
  split_ifs <;> each_move <;> intros <;> simp_all [Safe, State.stop]

theorem safe_step (r : Rules) (one : 0 < r.honest) (fresh : r.oldCopies = false) (closed : r.newEntries = false)
    (s : State) (safe : Safe s) : ∀ m ∈ (sealed r s).2, Safe m.2 := by
  by_cases d : s.done = true
  · simp [sealed, d]
  have proof : s.known = true → s.phase = .opened ∨ s.fault = true := by simpa [Safe, d] using safe
  unfold sealed
  rw [if_neg d]
  split
  case h_6 => exact safe_settling r one fresh closed s
  all_goals
    rename_i phase
    simp only [phase, reduceCtorEq, false_or] at proof
    (try split_ifs) <;> each_move <;> intro k <;> simp_all [State.stop]

/-- **Never lost.** With at least one honest witness among those named, whatever the solver, the host,
the other witnesses and all copiers do: when the answer has become known at the end, the solver has a
right to the reward or proof that somebody broke the rules. -/
theorem never_given_away (r : Rules) (one : 0 < r.honest) (fresh : r.oldCopies = false) (closed : r.newEntries = false)
    (plan : State → String) (s : State) (h : Reach (sealed r) plan (start r) s) : s.lost = false := by
  have := always (Good := Safe) (by simp [Safe, start]) (fun s g => safe_step r one fresh closed s g) h
  unfold Safe at this
  unfold State.lost
  cases d : s.done <;> cases k : s.known <;> cases e : s.entitled <;> simp_all

/-! ## With half of the witnesses honest nobody is passed over without proof -/

def early : Phase → Bool
  | .start | .sent | .locked | .shown | .waiting => true
  | _ => false

def InTurn (s : State) : Prop :=
  if s.done then s.passed = true → s.entitled = true ∨ s.fault = true else s.passed = false ∧ (early s.phase = false → s.known = true)

theorem in_turn_settling (r : Rules) (one : 0 < r.honest) (s : State) (d : s.done = false) (quiet : s.passed = false) (k : s.known = true) :
    ∀ m ∈ (settling r s).2, InTurn m.2 := by
  unfold settling
  split_ifs <;> each_move <;> intros <;> simp_all [InTurn, State.stop, early]

theorem in_turn_step (r : Rules) (one : 0 < r.honest) (half : r.helpers < r.most) (strict : r.lateLock = false) (prompt : r.waits = false)
    (s : State) (good : InTurn s) : ∀ m ∈ (sealed r s).2, InTurn m.2 := by
  by_cases d : s.done = true
  · simp [sealed, d]
  simp only [InTurn, d, Bool.false_eq_true, if_false] at good
  obtain ⟨quiet, open_⟩ := good
  unfold sealed
  rw [if_neg d]
  split
  case h_6 => exact in_turn_settling r one s (by simpa using d) quiet (open_ (by unfold early; split <;> simp_all))
  all_goals
    rename_i phase
    clear open_
    (try split_ifs) <;> each_move <;> simp_all [InTurn, State.stop, early]

/-- **Never passed over.** When the witnesses that work with the host are no majority, a round never
goes on without the solver's answer unless there is proof that somebody broke a rule. -/
theorem never_passed_over (r : Rules) (one : 0 < r.honest) (half : r.helpers < r.most) (strict : r.lateLock = false)
    (prompt : r.waits = false) (plan : State → String) (s : State) (h : Reach (sealed r) plan (start r) s) : s.passedOver = false := by
  have := always (Good := InTurn) (by simp [InTurn, start, early]) (fun s g => in_turn_step r one half strict prompt s g) h
  unfold InTurn at this
  unfold State.passedOver
  cases d : s.done <;> cases k : s.passed <;> cases e : s.entitled <;> simp_all

/-! ## What goes wrong otherwise -/

/-- The six states on the way to an opened answer when no draw is needed. -/
def here (phase : Phase) (known : Bool := false) : State := { phase := phase, known := known }

theorem start_undrawn (r : Rules) (undrawn : r.drawn = false) : start r = here .start := by simp [start, undrawn, here]

theorem to_waiting (r : Rules) (undrawn : r.drawn = false) (plan : State → String) (seals : plan (here .start) = "seal-it") :
    Reach (sealed r) plan (here .start) (here .waiting) := by
  have s1 : Reach (sealed r) plan (here .start) (here .sent) := .solver .start rfl (by rw [seals]; simp [sealed, here])
  have s2 : Reach (sealed r) plan (here .start) (here .locked) := .others s1 rfl (name := "lock-it-in") (by simp [sealed, here])
  have s3 : Reach (sealed r) plan (here .start) (here .shown) := .others s2 rfl (name := "show-the-lock") (by simp [sealed, here])
  exact .others s3 (by simp [sealed, here, undrawn]) (name := "no-draw-needed") (by simp [sealed, here, undrawn])

/-- A strategy that is ever paid seals the answer and opens it. -/
theorem paid_means_opened (r : Rules) (undrawn : r.drawn = false) (plan : State → String) (s : State)
    (h : Reach (sealed r) plan (start r) s) (paid : s.entitled = true) : plan (here .start) = "seal-it" ∧ plan (here .waiting) = "open" := by
  rw [start_undrawn r undrawn] at h
  by_contra other
  have stuck : s.entitled = false ∧ (s.done = true ∨ s = here .start ∨
      plan (here .start) = "seal-it" ∧ (s = here .sent ∨ s = here .locked ∨ s = here .shown ∨ s = here .waiting)) := by
    clear paid
    induction h with
    | start => exact ⟨rfl, by simp⟩
    | solver _ _ move ih =>
      obtain ⟨_, d | rfl | ⟨seals, rfl | rfl | rfl | rfl⟩⟩ := ih
      · simp [sealed, d] at move
      · simp only [sealed, here, List.mem_cons, Prod.mk.injEq, List.not_mem_nil, or_false, Bool.false_eq_true, if_false] at move
        rcases move with ⟨a, rfl⟩ | ⟨_, rfl⟩
        · exact ⟨rfl, Or.inr (Or.inr ⟨a, by simp [here]⟩)⟩
        · exact ⟨rfl, Or.inl rfl⟩
      · simp_all [sealed, here]
      · simp_all [sealed, here]
      · simp_all [sealed, here]
      · have : plan (here .waiting) ≠ "open" := fun e => other ⟨seals, e⟩
        simp only [sealed, here, ne_eq, not_true_eq_false, and_false, if_false, List.mem_cons, Prod.mk.injEq, List.not_mem_nil,
          or_false, Bool.false_eq_true] at move
        rcases move with ⟨a, _⟩ | ⟨_, rfl⟩
        · exact absurd a this
        · exact ⟨rfl, Or.inl rfl⟩
    | others _ turn move ih =>
      obtain ⟨_, d | rfl | ⟨seals, rfl | rfl | rfl | rfl⟩⟩ := ih
      · simp [sealed, d] at move
      · simp [sealed, here] at turn
      · simp only [sealed, here, List.mem_cons, Prod.mk.injEq, List.not_mem_nil, or_false, Bool.false_eq_true, if_false] at move
        rcases move with ⟨_, rfl⟩ | ⟨_, rfl⟩ | ⟨_, rfl⟩
        · exact ⟨rfl, Or.inr (Or.inr ⟨seals, by simp [here]⟩)⟩
        · exact ⟨rfl, Or.inl rfl⟩
        · exact ⟨rfl, Or.inl rfl⟩
      · simp only [sealed, here, List.mem_cons, Prod.mk.injEq, List.not_mem_nil, or_false, Bool.false_eq_true, if_false] at move
        rcases move with ⟨_, rfl⟩ | ⟨_, rfl⟩
        · exact ⟨rfl, Or.inr (Or.inr ⟨seals, by simp [here]⟩)⟩
        · split_ifs <;> exact ⟨rfl, Or.inl rfl⟩
      · simp only [sealed, here, undrawn, List.mem_cons, Prod.mk.injEq, List.not_mem_nil, or_false, Bool.false_eq_true, if_false] at move
        obtain ⟨_, rfl⟩ := move
        exact ⟨rfl, Or.inr (Or.inr ⟨seals, by simp [here]⟩)⟩
      · simp [sealed, here] at turn
  rw [stuck.1] at paid
  exact absurd paid (by simp)

/-- **Without an honest witness, whoever can be paid can also be robbed.** The same is true when a host
may quote an old copy of a witness feed. No strategy of the solver changes that. -/
theorem no_honest_witness (r : Rules) (undrawn : r.drawn = false) (weak : r.honest = 0 ∨ r.oldCopies = true) (plan : State → String)
    (paid : ∃ s, Reach (sealed r) plan (start r) s ∧ s.entitled = true) : ∃ s, Reach (sealed r) plan (start r) s ∧ s.lost = true := by
  obtain ⟨s, h, e⟩ := paid
  obtain ⟨seals, opens⟩ := paid_means_opened r undrawn plan s h e
  rw [start_undrawn r undrawn]
  have s5 : Reach (sealed r) plan (here .start) (here .opened true) :=
    .solver (to_waiting r undrawn plan seals) (by simp [sealed, here]) (by rw [opens]; simp [sealed, here])
  refine ⟨{ phase := .denied, known := true, done := true }, .others s5 (by simp [sealed, settling, here])
    (name := s!"deny-it-quoting-{0}-honest-and-{0}-other") ?_, rfl⟩
  simp only [sealed, settling, here, State.stop, Bool.false_eq_true, if_false, ne_eq, not_true_eq_false]
  refine List.mem_append_right _ (List.mem_flatMap.mpr ⟨0, by simp, List.mem_map.mpr ⟨0, by simp, ?_⟩⟩)
  rcases weak with w | w <;> simp [w]

/-- **Handing the answer in openly.** Whoever can be paid can also be robbed. -/
theorem open_submission_loses (plan : State → String) (paid : ∃ s, Reach openSubmission plan (here .start) s ∧ s.entitled = true) :
    ∃ s, Reach openSubmission plan (here .start) s ∧ s.lost = true := by
  by_cases hands : plan (here .start) = "hand-in"
  · have s1 : Reach openSubmission plan (here .start) (here .read true) :=
      .solver .start rfl (by rw [hands]; simp [openSubmission, here])
    exact ⟨{ phase := .cancelled, known := true, done := true }, .others s1 rfl (name := "cancel")
      (by simp [openSubmission, here, State.stop]), rfl⟩
  · obtain ⟨s, h, e⟩ := paid
    have stuck : s.entitled = false ∧ (s.done = true ∨ s = here .start) := by
      clear e
      induction h with
      | start => exact ⟨rfl, Or.inr rfl⟩
      | solver _ _ move ih =>
        obtain ⟨_, d | rfl⟩ := ih
        · simp [openSubmission, d] at move
        · simp only [openSubmission, here, List.mem_cons, Prod.mk.injEq, List.not_mem_nil, or_false, Bool.false_eq_true, if_false] at move
          rcases move with ⟨a, _⟩ | ⟨_, rfl⟩
          · exact absurd a hands
          · exact ⟨rfl, Or.inl rfl⟩
      | others _ turn move ih =>
        obtain ⟨_, d | rfl⟩ := ih
        · simp [openSubmission, d] at move
        · simp [openSubmission, here] at turn
    rw [stuck.1] at e
    exact absurd e (by simp)

/-- **Half is the limit.** When the host's witnesses are a majority, or a late lock counts, everybody who
seals an answer can be passed over without proof: the lock is shown too late. -/
theorem a_majority_can_pass_over (r : Rules) (weak : r.lateLock = true ∨ r.most ≤ r.helpers) (plan : State → String)
    (seals : plan (start r) = "seal-it") : ∃ s, Reach (sealed r) plan (start r) s ∧ s.passedOver = true := by
  have s1 : Reach (sealed r) plan (start r) { start r with phase := .sent } :=
    .solver .start (by simp [sealed, start]) (by rw [seals]; simp [sealed, start])
  have s2 : Reach (sealed r) plan (start r) { start r with phase := .locked } :=
    .others s1 (by simp [sealed, start]) (name := "lock-it-in") (by simp [sealed, start])
  have late : ¬ (r.lateLock = false ∧ r.helpers < r.most) := by
    rintro ⟨a, b⟩; rcases weak with w | w
    · simp [a] at w
    · omega
  by_cases blamed : r.drawn = true ∧ 0 < r.honest
  · exact ⟨{ phase := .witnessBlamed, passed := true, done := true }, .others s2 (by simp [sealed, start]) (name := "show-the-lock-late")
      (by simp [sealed, start, State.stop, late, blamed]), rfl⟩
  · exact ⟨{ phase := .roundOver, passed := true, done := true }, .others s2 (by simp [sealed, start]) (name := "show-the-lock-late")
      (by simp [sealed, start, State.stop, late, blamed]), rfl⟩

-- Up to the moment when the host keeps its draw back.
theorem to_hidden (r : Rules) (drawn : r.drawn = true) :
    Reach (sealed r) (takePart r) (start r) { start r with phase := .waiting, hostDraws := false, hid := .host } := by
  have s1 : Reach (sealed r) (takePart r) (start r) { start r with phase := .sent } :=
    .solver .start (by simp [sealed, start]) (by simp [sealed, start, takePart])
  have s2 : Reach (sealed r) (takePart r) (start r) { start r with phase := .locked } :=
    .others s1 (by simp [sealed, start]) (name := "lock-it-in") (by simp [sealed, start])
  have s3 : Reach (sealed r) (takePart r) (start r) { start r with phase := .shown } :=
    .others s2 (by simp [sealed, start]) (name := "show-the-lock") (by simp [sealed, start])
  exact .others s3 (by simp [sealed, start, drawn]) (name := "the-host-hides-its-draw") (by simp [sealed, start, drawn])

/-- New entries must stay out when a round is drawn again. Otherwise a copier joins with the opened answer. -/
theorem new_entries_lose (r : Rules) (drawn : r.drawn = true) (defect : r.newEntries = true) (prompt : r.waits = false) :
    ∃ s, Reach (sealed r) (takePart r) (start r) s ∧ s.lost = true := by
  have s5 : Reach (sealed r) (takePart r) (start r) { start r with phase := .opened, hostDraws := false, hid := .host, known := true } :=
    .solver (to_hidden r drawn) (by simp [sealed, start, prompt]) (by simp [sealed, start, takePart, prompt])
  exact ⟨{ phase := .beaten, known := true, done := true }, .others s5 (by simp [sealed, settling, start])
    (name := "let-a-copier-into-the-next-draw") (by simp [sealed, settling, start, State.stop, defect]), rfl⟩

/-- A solver who waits for every draw can be passed over: the draw is shown when it is too late to open. -/
theorem waiting_for_draws_loses_the_turn (r : Rules) (drawn : r.drawn = true) (defect : r.waits = true) :
    ∃ s, Reach (sealed r) (takePart r) (start r) s ∧ s.passedOver = true := by
  have s5 : Reach (sealed r) (takePart r) (start r) { start r with phase := .opened, hostDraws := false, hid := .host } :=
    .solver (to_hidden r drawn) (by simp [sealed, start, defect]) (by simp [sealed, start, takePart, defect])
  exact ⟨{ phase := .roundOver, passed := true, done := true }, .others s5 (by simp [sealed, settling, start])
    (name := "show-the-draw-late") (by simp [sealed, settling, start, State.stop]), rfl⟩

/-! ## The cases of the Python model -/

/-- The solver takes part and nothing the others do ends in a bad state. -/
def TakesPartSafely (r : Rules) (bad : State → Bool) : Prop := ∀ s, Reach (sealed r) (takePart r) (start r) s → bad s = false

theorem unsafe_of {r : Rules} {bad : State → Bool} (h : ∃ s, Reach (sealed r) (takePart r) (start r) s ∧ bad s = true) :
    ¬ TakesPartSafely r bad := by
  obtain ⟨s, a, b⟩ := h
  exact fun safe => by simp [safe s a] at b

/-- With everybody honest the solver is paid, so the safe protocols are not safe by never paying. -/
theorem the_solver_can_be_paid (r : Rules) (undrawn : r.drawn = false) :
    ∃ s, Reach (sealed r) (takePart r) (start r) s ∧ s.entitled = true ∧ s.fault = false := by
  rw [start_undrawn r undrawn]
  have s5 : Reach (sealed r) (takePart r) (here .start) (here .opened true) :=
    .solver (to_waiting r undrawn _ (by simp [takePart, here])) (by simp [sealed, here]) (by simp [sealed, here, takePart])
  exact ⟨{ phase := .paid, known := true, entitled := true, done := true }, .others s5 (by simp [sealed, settling, here]) (name := "settle")
    (by simp [sealed, settling, here, State.stop]), rfl, rfl⟩

/-- The same answers as `CASES` in `models/commons_round/game.py`, for the games between solver and host. -/
theorem same_verdicts :
    TakesPartSafely {} State.lost ∧ TakesPartSafely { drawn := true } State.lost ∧ TakesPartSafely { named := 8 } State.lost ∧
    TakesPartSafely { named := 8, drawn := true } State.lost ∧ ¬ TakesPartSafely { named := 0, honest := 0 } State.lost ∧
    ¬ TakesPartSafely { oldCopies := true } State.lost ∧ ¬ TakesPartSafely { named := 8, honest := 0 } State.lost ∧
    ¬ TakesPartSafely { drawn := true, newEntries := true } State.lost ∧
    TakesPartSafely {} State.passedOver ∧ TakesPartSafely { named := 3, honest := 2, drawn := true } State.passedOver ∧
    TakesPartSafely { named := 8, honest := 4 } State.passedOver ∧ ¬ TakesPartSafely { named := 8, honest := 3 } State.passedOver ∧
    ¬ TakesPartSafely { lateLock := true } State.passedOver ∧ ¬ TakesPartSafely { drawn := true, waits := true } State.passedOver := by
  have robbed : ∀ r : Rules, r.drawn = false → r.honest = 0 ∨ r.oldCopies = true → ¬ TakesPartSafely r State.lost := by
    intro r u w
    obtain ⟨s, h, e, _⟩ := the_solver_can_be_paid r u
    exact unsafe_of (no_honest_witness r u w _ ⟨s, h, e⟩)
  refine ⟨never_given_away _ (by decide) rfl rfl _, never_given_away _ (by decide) rfl rfl _, never_given_away _ (by decide) rfl rfl _,
    never_given_away _ (by decide) rfl rfl _, robbed _ rfl (Or.inl rfl), robbed _ rfl (Or.inr rfl), robbed _ rfl (Or.inl rfl),
    unsafe_of (new_entries_lose _ rfl rfl rfl), never_passed_over _ (by decide) (by decide) rfl rfl _,
    never_passed_over _ (by decide) (by decide) rfl rfl _, never_passed_over _ (by decide) (by decide) rfl rfl _,
    unsafe_of (a_majority_can_pass_over _ (Or.inr (by decide)) _ rfl), unsafe_of (a_majority_can_pass_over _ (Or.inl rfl) _ rfl),
    unsafe_of (waiting_for_draws_loses_the_turn _ rfl rfl)⟩

end Commons.Rounds
