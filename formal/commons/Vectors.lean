import Commons

/-!
# Outputs of the model, for the Python code to be compared with

`tools/check_commons_proofs.py --write-vectors` runs this file and saves what it prints as
`vectors.json`. `tests/commons/test_lean_vectors.py` feeds the same inputs to `popperpad.commons` and
needs no Lean. Small cases are listed in full. The others come from a fixed sequence of numbers.
-/
open Commons

/-- Anything printed as JSON. -/
class Shown (α : Type) where
  json : α → String

export Shown (json)

instance : Shown ℕ := ⟨toString⟩
instance : Shown String := ⟨String.quote⟩
instance : Shown Bool := ⟨toString⟩
instance {α} [Shown α] : Shown (List α) := ⟨fun l => "[" ++ ",".intercalate (l.map json) ++ "]"⟩
instance {α} [Shown α] : Shown (Option α) := ⟨fun | none => "null" | some a => json a⟩
instance {α β} [Shown α] [Shown β] : Shown (α × β) := ⟨fun (a, b) => "[" ++ json a ++ "," ++ json b ++ "]"⟩

/-- A fixed sequence of numbers: Knuth's linear congruential generator, of which the upper half is used. -/
abbrev Draw := StateM ℕ

def below (n : ℕ) : Draw ℕ := do
  let s := ((← get) * 6364136223846793005 + 1442695040888963407) % 2 ^ 64
  set s
  return s / 2 ^ 32 % n

def many {α} (most : ℕ) (one : ℕ → Draw α) : Draw (List α) := do
  (List.range (← below (most + 1))).mapM one

def rows {α} (count : ℕ) (one : Draw α) : Draw (List α) := (List.range count).mapM fun _ => one

/-- All lists of `n` numbers from 1 to `top`. -/
def grids (top : ℕ) : ℕ → List (List ℕ)
  | 0 => [[]]
  | n + 1 => (List.range top).flatMap fun a => (grids top n).map ((a + 1) :: ·)

/-! Each row is a list of printed parts: the inputs first, then what the model says. -/

def fillRow (asks : List ℕ) (pot : ℕ) : List String :=
  [json asks, json pot, json (Lanes.level asks pot), json (Lanes.fill asks pot)]

def fills : Draw (List (List String)) := do
  let small := (List.range 4).flatMap fun n => (grids 4 n).flatMap fun asks => (List.range 14).map (fillRow asks)
  let large ← rows 100 do
    let asks ← many 9 fun _ => do return (← below 1000000) + 1
    return fillRow asks (← below 3000000)
  return small ++ large

def deals : Draw (List (List String)) := rows 300 do
  let order ← many 9 fun k => do return (k, ← below 8)
  let seats ← order.mapM fun _ => do
    let s ← below 5
    return if s < 3 then some s else none
  let lobby ← below 3
  let pot ← below 40
  let seat := fun k => (seats.getD k none)
  return [json (lobby + 1), json seats, json pot, json order, json (Lanes.deal (lobby + 1) seat pot order)]

def shares : Draw (List (List String)) := rows 150 do
  let claims ← many 7 fun k => do return (k, ← below 4)
  let amount ← below 60
  return [json amount, json claims, json (Pay.share amount claims)]

def relays : Draw (List (List String)) := rows 300 do
  let start ← below 5
  let rise := (← below 9) + 1
  let big ← below 2
  let pot ← below (if big = 0 then 50 else 4000000000)
  let record := start + (← below (rise + 1))
  let entries ← many 6 fun k => do return (k, ← below 3, ← below (start + rise + 3))
  let p : Relay.Prices := ⟨start, start + (rise - 1) + 1, pot, by omega⟩
  let (pay, best) := Relay.relay p record entries
  return [json [p.start, p.target, pot], json record, json entries, json (p.at record), json pay, json best]

def units : Draw (List (List String)) := rows 40 do
  let results ← many 8 fun _ => do return (← below 4, ← below 6)
  let rate ← below 4
  let done : Finset ℕ := Finset.range results.length
  let owed := (List.range 4).map fun k =>
    Pay.perUnit (Pay.checked done (fun r => (results.getD r (0, 0)).2) (fun r => (results.getD r (0, 0)).1) k) rate
  return [json results, json rate, json owed]

/-- `Credit.accepted` with every round written down as a list. Read as a function it works out the same
values again and again. -/
def acceptedList {n : ℕ} (k : Credit.Known (Fin n)) : List ℕ :=
  (fun l => List.ofFn (Credit.step k fun h => l.getD h 0))^[∑ h, (k.row h).length] (List.replicate n 0)

theorem acceptedList_same {n : ℕ} (k : Credit.Known (Fin n)) : (fun h : Fin n => (acceptedList k).getD h 0) = Credit.accepted k := by
  unfold acceptedList Credit.accepted
  generalize ∑ h, (k.row h).length = rounds
  induction rounds with
  | zero => funext h; simp [List.getD_eq_getElem?_getD]
  | succ m ih =>
    rw [Function.iterate_succ_apply', Function.iterate_succ_apply', ← ih]
    funext h
    simp [List.getD_eq_getElem?_getD]

def credits : Draw (List (List String)) := rows 250 do
  let n := 4
  let issued ← (List.range n).mapM fun _ => below 12
  let items ← (List.range n).mapM fun h => many 4 fun _ => do
    let dest ← below (n + 1)
    let hold ← below 9
    let moves ← below (hold + 1)
    return ((if dest = h ∨ dest = n then none else some dest : Option ℕ), hold, moves)
  let k : Credit.Known (Fin 4) :=
    ⟨fun h => issued.getD h 0, fun h => (items.getD h []).map fun (dest, hold, moves) =>
      ⟨dest.bind fun d => if lt : d < 4 then some ⟨d, lt⟩ else none, hold, moves⟩⟩
  let done := acceptedList k
  let v := fun h : Fin 4 => done.getD h 0
  let all := List.finRange 4
  return [json issued, json items, json done, json (all.map (Credit.balance k v)), json (all.map (Credit.back k v))]

def misses : Draw (List (List String)) := rows 40 do
  let n := (← below 40) + 1
  let bad ← below (n + 1)
  let k ← below 8
  let days ← below 4
  return [json n, json bad, json days, json k, json ((n - bad).choose (min k n) ^ days), json (n.choose (min k n) ^ days)]

/-! The two protocols: every state that can come up, whose move it is, and where each move leads. -/

def phaseName : Rounds.Phase → String
  | .start => "start" | .read => "read" | .sent => "sent" | .locked => "locked" | .shown => "shown" | .waiting => "waiting"
  | .opened => "opened" | .kept => "kept" | .paid => "paid" | .cancelled => "cancelled" | .copied => "copied"
  | .leftOut => "left-out" | .putOff => "put-off" | .witnessBlamed => "witness-blamed" | .roundOver => "round-over"
  | .stopped => "stopped" | .vanished => "vanished" | .beaten => "beaten" | .tooEarly => "too-early" | .denied => "denied"

def hidName : Rounds.Hid → String
  | .nobody => "" | .host => "host" | .witness => "witness"

instance : Shown Rounds.State where
  json s := "[" ++ ",".intercalate [json (phaseName s.phase), json s.hostDraws, json s.helpers, json (hidName s.hid), json s.known,
    json s.entitled, json s.fault, json s.passed, json s.done] ++ "]"

def explore (moves : Rounds.State → Rounds.Moves) : ℕ → List Rounds.State → List Rounds.State → List Rounds.State
  | 0, _, seen => seen
  | _, [], seen => seen
  | n + 1, s :: todo, seen =>
    let fresh := (((moves s).2.map Prod.snd).filter (· ∉ seen)).dedup
    explore moves n (todo ++ fresh) (seen ++ fresh)

/-- No case has more than a hundred states. A move is printed with the number of the state it leads to. -/
def arena (moves : Rounds.State → Rounds.Moves) (first : Rounds.State) : String :=
  let states := explore moves 1000 [first] [first]
  json (states.map fun s => (s, decide ((moves s).1 = .solver), (moves s).2.map fun (name, t) => (name, states.idxOf t)))

def ruleSets : List Rounds.Rules :=
  [{}, { drawn := true }, { named := 0, honest := 0 }, { oldCopies := true }, { named := 8 }, { named := 8, drawn := true },
   { named := 8, honest := 0 }, { drawn := true, newEntries := true }, { named := 3, honest := 2, drawn := true },
   { named := 8, honest := 4 }, { named := 8, honest := 3 }, { lateLock := true }, { drawn := true, waits := true }]

def rounds : List (List String) :=
  [json "open-submission", arena Rounds.openSubmission (Rounds.here .start)] ::
  ruleSets.map fun r => [json (r.named, r.honest, r.drawn, r.oldCopies, r.lateLock, r.waits, r.newEntries), arena (Rounds.sealed r) (Rounds.start r)]

def section' (name : String) (part : List (List String)) : String :=
  json name ++ ": [\n" ++ ",\n".intercalate (part.map fun row => "[" ++ ", ".intercalate row ++ "]") ++ "\n]"

def everything : Draw String := do
  let parts := [section' "fill" (← fills), section' "deal" (← deals), section' "share" (← shares), section' "relay" (← relays),
    section' "per_unit" (← units), section' "cover" (← credits), section' "miss" (← misses), section' "round" rounds]
  return "{\n" ++ ",\n".intercalate parts ++ "\n}"

/-- 20261228 only names the sequence. Any other start would do. -/
def main : IO Unit := IO.println (everything.run' 20261228)
