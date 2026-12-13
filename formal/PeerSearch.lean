/- Models of the peer planner and catalog. Capacities and step requirements
   come from one validated snapshot. These lemmas do not model the transport,
   authentication, clocks, or the implementation of a hash table. -/
namespace PeerSearch

def peak : List Nat → Nat
  | [] => 0
  | n :: ns => max n (peak ns)

theorem reaches_peak (steps : Nat) (positive : 0 < steps) (ns : List Nat) :
    steps ≤ peak ns ↔ ∃ n ∈ ns, steps ≤ n := by
  induction ns with
  | nil => simp [peak, Nat.not_le.mpr positive]
  | cons n ns ih =>
    have split : steps ≤ peak (n :: ns) ↔ steps ≤ n ∨ steps ≤ peak ns := by
      simp only [peak]
      omega
    rw [split, ih]
    simp

-- The map contains precisely the uncovered workers. A missing worker is
-- distinct from a worker that cannot run this job.
def fits (free : Nat → Option Nat) (steps key : Nat) :=
  ∃ n, free key = some n ∧ steps ≤ n

theorem uncovered_edge (free : Nat → Option Nat) (ns : List Nat)
    (listed : ∀ n, n ∈ ns ↔ ∃ key, free key = some n)
    (target : Option Nat) (steps : Nat) (positive : 0 < steps) :
    (∃ key, (target = none ∨ target = some key) ∧ fits free steps key) ↔
      match target with
      | none => steps ≤ peak ns
      | some key => fits free steps key := by
  cases target with
  | some key => simp
  | none =>
    simp only [true_or, true_and, reaches_peak steps positive ns]
    constructor
    · rintro ⟨key, n, atKey, enough⟩
      exact ⟨n, (listed n).mpr ⟨key, atKey⟩, enough⟩
    · rintro ⟨n, mem, enough⟩
      obtain ⟨key, atKey⟩ := (listed n).mp mem
      exact ⟨key, n, atKey, enough⟩

-- Compare filtering the whole catalog then fetching against probing only
-- the requested keys. The order and any all-or-nothing refusal are observable.
theorem ordered_offers {α : Type} (active requests : List Nat)
    (visible : Nat → Bool) (payload : Nat → α) :
    requests.mapM (fun k => if k ∈ active.filter visible then some (payload k) else none) =
    requests.mapM (fun k => if k ∈ active ∧ visible k then some (payload k) else none) := by
  simp [List.mem_filter]

-- The old verifier counts matching edges while traversing the graph.
-- The new verifier visits assignments instead. The structural checks
-- already require unique worker IDs, job IDs and assignment endpoints.
abbrev Edge := Nat × Nat

def tally {α : Type} [DecidableEq α] (keys : List α) : List α → Nat
  | [] => 0
  | e :: es => (if e ∈ keys then 1 else 0) + tally keys es

theorem tally_le {α : Type} [DecidableEq α] (keys es : List α) : tally keys es ≤ es.length := by
  induction es with
  | nil => simp [tally]
  | cons e es ih =>
    rw [tally, List.length_cons]
    split <;> omega

theorem tally_full (keys es : List Edge) :
    tally keys es = es.length ↔ ∀ e ∈ es, e ∈ keys := by
  induction es with
  | nil => simp [tally]
  | cons e es ih =>
    rw [tally, List.length_cons, List.forall_mem_cons, ← ih]
    have bound := tally_le keys es
    by_cases h : e ∈ keys
    · rw [if_pos h]
      constructor
      · intro equal
        exact ⟨h, by omega⟩
      · rintro ⟨_, equal⟩
        omega
    · rw [if_neg h]
      constructor
      · intro equal
        omega
      · exact fun pair => (h pair.1).elim

theorem tally_insert {α : Type} [DecidableEq α] (e : α) (keys es : List α) (fresh : e ∉ keys)
    (distinct : es.Nodup) :
    tally (e :: keys) es = (if e ∈ es then 1 else 0) + tally keys es := by
  induction es with
  | nil => simp [tally]
  | cons x xs ih =>
    obtain ⟨hx, tail⟩ := List.nodup_cons.mp distinct
    have step := ih tail
    by_cases eq : e = x
    · subst x
      simp [tally, fresh, step, hx]
    · have rev : x ≠ e := Ne.symm eq
      simp only [tally, List.mem_cons, eq, rev, false_or, step]
      omega

theorem transpose {α : Type} [DecidableEq α] (keys es : List α) (unique : keys.Nodup) (distinct : es.Nodup) :
    tally keys es = tally es keys := by
  induction keys with
  | nil =>
    rw [tally]
    clear distinct
    induction es with
    | nil => rfl
    | cons x xs ih =>
      simp [tally, ih]
  | cons e keys ih =>
    obtain ⟨fresh, tail⟩ := List.nodup_cons.mp unique
    rw [tally_insert e keys es fresh distinct, ih tail, tally]

-- Enumerate the exact bipartite graph for one typed snapshot.
def graph (workers jobs : List Nat) (eligible : Nat → Nat → Bool) : List Edge :=
  workers.flatMap fun w => (jobs.filter (eligible w)).map fun j => (w, j)

theorem graph_mem (workers jobs : List Nat) (eligible : Nat → Nat → Bool) (w j : Nat) :
    (w, j) ∈ graph workers jobs eligible ↔
      w ∈ workers ∧ j ∈ jobs ∧ eligible w j = true := by
  simp [graph, List.mem_flatMap, List.mem_map]

theorem graph_unique (workers jobs : List Nat) (eligible : Nat → Nat → Bool)
    (dw : workers.Nodup) (dj : jobs.Nodup) : (graph workers jobs eligible).Nodup := by
  induction workers with
  | nil => simp [graph]
  | cons w ws ih =>
    obtain ⟨outside, tail⟩ := List.nodup_cons.mp dw
    change List.Pairwise (· ≠ ·)
      (((jobs.filter (eligible w)).map fun j => (w, j)) ++ graph ws jobs eligible)
    rw [List.pairwise_append]
    refine ⟨?_, ih tail, ?_⟩
    · rw [List.pairwise_map]
      have unique : (jobs.filter (eligible w)).Pairwise (· ≠ ·) := dj.filter _
      apply unique.imp
      intro x y ne eq
      exact ne (congrArg Prod.snd eq)
    · intro x hx y hy eq
      obtain ⟨j, _, rfl⟩ := List.mem_map.mp hx
      subst y
      exact outside ((graph_mem _ _ _ _ _).mp hy).1

theorem checked_assignments (workers jobs : List Nat) (eligible : Nat → Nat → Bool)
    (assignments : List Edge) (dw : workers.Nodup) (dj : jobs.Nodup)
    (da : assignments.Nodup) :
    tally assignments (graph workers jobs eligible) = assignments.length ↔
    ∀ e ∈ assignments, e.1 ∈ workers ∧ e.2 ∈ jobs ∧ eligible e.1 e.2 = true := by
  rw [transpose _ _ da (graph_unique _ _ _ dw dj), tally_full]
  simp only [← graph_mem]

def link (capacity : Nat → Nat) (target : Nat → Option Nat) (steps : Nat → Nat)
    (worker job : Nat) : Bool :=
  decide ((target job = none ∨ target job = some worker) ∧ steps job ≤ capacity worker)

def available (workers covered : List Nat) (capacity : Nat → Nat) (w : Nat) :=
  if w ∈ workers ∧ w ∉ covered then some (capacity w) else none

def heights (workers covered : List Nat) (capacity : Nat → Nat) :=
  (workers.filter fun w => decide (w ∉ covered)).map capacity

theorem height_list (workers covered : List Nat) (capacity : Nat → Nat) (c : Nat) :
    c ∈ heights workers covered capacity ↔ ∃ w, available workers covered capacity w = some c := by
  simp only [heights, List.mem_map, List.mem_filter, decide_eq_true_eq]
  constructor
  · rintro ⟨w, valid, eq⟩
    exact ⟨w, by rw [available, if_pos valid, eq]⟩
  · rintro ⟨w, h⟩
    unfold available at h
    split at h
    · next valid => exact ⟨w, valid, Option.some.inj h⟩
    · contradiction

def fullGap (workers jobs left right : List Nat) (capacity : Nat → Nat)
    (target : Nat → Option Nat) (steps : Nat → Nat) : Prop :=
  ∃ w j, (w,j) ∈ graph workers jobs (link capacity target steps) ∧ w ∉ left ∧ j ∉ right

def fastGap (workers jobs left right : List Nat) (capacity : Nat → Nat)
    (target : Nat → Option Nat) (steps : Nat → Nat) : Prop :=
  ∃ j ∈ jobs, j ∉ right ∧
    match target j with
    | none => steps j ≤ peak (heights workers left capacity)
    | some w => fits (available workers left capacity) (steps j) w

theorem same_gap (workers jobs left right : List Nat) (capacity : Nat → Nat)
    (target : Nat → Option Nat) (steps : Nat → Nat) (positive : ∀ j ∈ jobs, 0 < steps j) :
    fullGap workers jobs left right capacity target steps ↔
    fastGap workers jobs left right capacity target steps := by
  have reduce (j : Nat) (hj : j ∈ jobs) :=
    uncovered_edge _ _ (height_list workers left capacity) (target j) (steps j) (positive j hj)
  constructor
  · rintro ⟨w, j, edge, hw, hj⟩
    obtain ⟨present, listed, ok⟩ := (graph_mem _ _ _ _ _).mp edge
    simp only [link, decide_eq_true_eq] at ok
    obtain ⟨named, enough⟩ := ok
    exact ⟨j, listed, hj, (reduce j listed).mp
      ⟨w, named, capacity w, by rw [available, if_pos ⟨present, hw⟩], enough⟩⟩
  · rintro ⟨j, listed, hj, test⟩
    obtain ⟨w, named, c, atKey, enough⟩ := (reduce j listed).mpr test
    unfold available at atKey
    split at atKey
    · next valid =>
        obtain ⟨present, hw⟩ := valid
        have eq := Option.some.inj atKey
        subst c
        exact ⟨w, j, (graph_mem _ _ _ _ _).mpr
          ⟨present, listed, by simp only [link, decide_eq_true_eq]; exact ⟨named, enough⟩⟩, hw, hj⟩
    · contradiction

-- Ordered rejection matters. Even when both premises fail, the same
-- uncovered-edge rejection is returned before the assignment check.
inductive Verdict where
  | uncovered
  | ineligible
  | accepted

def check (gap complete : Prop) (outcome : Verdict) : Prop :=
  match outcome with
  | .uncovered => gap
  | .ineligible => ¬gap ∧ ¬complete
  | .accepted => ¬gap ∧ complete

theorem same_verdict (workers jobs left right : List Nat) (capacity : Nat → Nat)
    (target : Nat → Option Nat) (steps : Nat → Nat) (positive : ∀ j ∈ jobs, 0 < steps j)
    (assignments : List Edge) (dw : workers.Nodup) (dj : jobs.Nodup)
    (da : assignments.Nodup) (outcome : Verdict) :
    check (fullGap workers jobs left right capacity target steps)
      (tally assignments (graph workers jobs (link capacity target steps)) = assignments.length)
      outcome ↔
    check (fastGap workers jobs left right capacity target steps)
      (∀ e ∈ assignments, e.1 ∈ workers ∧ e.2 ∈ jobs ∧ link capacity target steps e.1 e.2 = true)
      outcome := by
  rw [same_gap workers jobs left right capacity target steps positive,
      checked_assignments _ _ _ _ dw dj da]

-- Each edge of any competing matching must spend at least one of the
-- cover vertices. Counting both endpoints may overestimate this cost.
theorem charge (left right : List Nat) (xs : List Edge)
    (covered : ∀ e ∈ xs, e.1 ∈ left ∨ e.2 ∈ right) :
    xs.length ≤ tally left (xs.map Prod.fst) + tally right (xs.map Prod.snd) := by
  induction xs with
  | nil => simp
  | cons e xs ih =>
    have rest := ih (fun x hx => covered x (List.mem_cons_of_mem _ hx))
    simp only [List.length_cons, List.map_cons, tally]
    rcases covered e List.mem_cons_self with h | h
    · rw [if_pos h]
      omega
    · rw [if_pos h]
      omega

def Matching (edges chosen : List Edge) : Prop :=
  (chosen.map Prod.fst).Nodup ∧ (chosen.map Prod.snd).Nodup ∧
  ∀ e ∈ chosen, e ∈ edges

-- left and right are the two sets after removing duplicate cover entries.
-- There is no assumption about the order in which the allocator chose jobs.
theorem maximum_plan (workers jobs left right : List Nat) (capacity : Nat → Nat)
    (target : Nat → Option Nat) (steps : Nat → Nat) (positive : ∀ j ∈ jobs, 0 < steps j)
    (plan : List Edge) (uniqueLeft : left.Nodup) (uniqueRight : right.Nodup)
    (onceW : (plan.map Prod.fst).Nodup) (onceJ : (plan.map Prod.snd).Nodup)
    (size : left.length + right.length = plan.length)
    (passed : check (fastGap workers jobs left right capacity target steps)
      (∀ e ∈ plan, e.1 ∈ workers ∧ e.2 ∈ jobs ∧ link capacity target steps e.1 e.2 = true)
      .accepted) :
    Matching (graph workers jobs (link capacity target steps)) plan ∧
    ∀ other, Matching (graph workers jobs (link capacity target steps)) other →
      other.length ≤ plan.length := by
  obtain ⟨noGap, fitsPlan⟩ := passed
  refine ⟨⟨onceW, onceJ, fun e he => (graph_mem _ _ _ e.1 e.2).mpr (fitsPlan e he)⟩, ?_⟩
  rintro other ⟨uniqueW, uniqueJ, legal⟩
  have cover : ∀ e ∈ other, e.1 ∈ left ∨ e.2 ∈ right := by
    intro e he
    by_cases l : e.1 ∈ left
    · exact Or.inl l
    apply Or.inr
    apply Classical.byContradiction
    intro r
    exact noGap ((same_gap workers jobs left right capacity target steps positive).mp ⟨e.1, e.2, legal e he, l, r⟩)
  have bound := charge left right other cover
  rw [transpose _ _ uniqueLeft uniqueW, transpose _ _ uniqueRight uniqueJ] at bound
  rw [← size]
  exact Nat.le_trans bound (Nat.add_le_add (tally_le _ _) (tally_le _ _))

-- A rank scan records the physical predicate calls as well as the retained
-- answer. In particular, a match in a prior chunk does not skip the suffix.
structure Scan where
  calls : List (Nat × Bool)
  witness : Option Nat

def scan (hit : Nat → Bool) : Option Nat → List Nat → Scan
  | prior, [] => ⟨[], prior⟩
  | prior, x :: xs =>
    let matched := hit x
    let next := if matched && prior.isNone then some x else prior
    let rest := scan hit next xs
    ⟨(x, matched) :: rest.calls, rest.witness⟩

theorem full_scan (hit : Nat → Bool) (prior : Option Nat) (xs : List Nat) :
    (scan hit prior xs).calls = xs.map (fun x => (x, hit x)) ∧
    (scan hit prior xs).witness = prior.or (xs.find? hit) := by
  induction xs generalizing prior with
  | nil => cases prior <;> simp [scan, Option.or]
  | cons x xs ih =>
    cases prior <;> cases hx : hit x <;>
      simp [scan, hx, List.find?, Option.or, ih]

def literal (modular : Bool) (target modulus : Nat) :=
  scan fun x => (if modular then x % modulus else x) == target

def dispatch (modular : Bool) (target modulus : Nat) :=
  if modular then scan (fun x => x % modulus == target)
  else scan (fun x => x == target)

theorem rank_dispatch (modular : Bool) (target modulus : Nat) :
    dispatch modular target modulus = literal modular target modulus := by
  cases modular <;> rfl

inductive Poll where
  | permit
  | hold
  | stop

structure Progress where
  calls : List (Nat × Bool)
  cursor : Nat
  done : Bool
  output : Option Nat

def rankTrace (chunk : Option Nat → List Nat → Scan) (hi : Nat) :
    List Poll → Nat → Option Nat → List Progress
  | [], _, _ => []
  | .stop :: _, _, _ => []
  | .hold :: rest, lo, prior => rankTrace chunk hi rest lo prior
  | .permit :: rest, lo, prior =>
    if lo < hi then
      let last := min (lo + 16384) hi
      let seen := chunk prior (List.range' lo (last-lo))
      if last = hi then [⟨seen.calls, hi, true, seen.witness⟩]
      else ⟨seen.calls, last, false, none⟩ :: rankTrace chunk hi rest last seen.witness
    else []

theorem all_rank_traces (modular : Bool) (target modulus lo hi : Nat)
    (prior : Option Nat) (controls : List Poll) :
    rankTrace (dispatch modular target modulus) hi controls lo prior =
    rankTrace (literal modular target modulus) hi controls lo prior := by
  rw [rank_dispatch]

end PeerSearch
