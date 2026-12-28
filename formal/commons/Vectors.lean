import Commons

/-!
# Outputs of the model, for the program to be compared with

`tools/check_commons_proofs.py MATHLIB --write-vectors` runs this file and saves what it prints as
`vectors.json`. `rust/popperpad-commons/tests/lean.rs` and `rust/popperpad-models/tests/lean.rs` feed the
same inputs to the program and need no Lean. Small cases are listed in full. The others come from a fixed
sequence of numbers.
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

def placeName : Lanes.Place ℕ → String
  | .seat s => s!"s{s}"
  | .lobby i => s!"lobby:{i}"

/-- Who has which of three seats, or none and a place in the lobby. -/
def seating (count : ℕ) : Draw (List (Option ℕ)) := (List.range count).mapM fun _ => do
  let s ← below 5
  return if s < 3 then some s else none

def deals : Draw (List (List String)) := rows 300 do
  let order ← many 9 fun k => do return (k, ← below 8)
  let seats ← seating order.length
  let lobby := (← below 3) + 1
  let seatLast ← rows 3 (below 5)
  let lobbyLast ← rows 3 (below 5)
  let pot ← below 40
  let seat := fun k => (seats.getD k none)
  let last : Lanes.Place ℕ → ℕ := fun | .seat s => seatLast.getD s 0 | .lobby i => lobbyLast.getD i 0
  let sits := Lanes.place lobby seat 0 (order.filter (0 < ·.2))
  let place := fun k => ((sits.find? (·.2.1 = k)).map (placeName ·.1)).getD ""
  let dealt := (Lanes.deal lobby seat last pot order).map fun (k, units) => (k, place k, units)
  return [json lobby, json seats, json seatLast, json lobbyLast, json pot, json order, json dealt]

/-- Five rounds in a row, and what is remembered after each. Every round is worked out from a list, because a
function would work out the rounds before it again and again. -/
def waits : Draw (List (List String)) := rows 60 do
  let seats ← seating 6
  let lobby := (← below 3) + 1
  let pot := (← below 4) + 1
  let orders ← rows 5 do
    let order ← many 6 fun k => do return ((k * 5 + 3) % 6, ← below 4)
    return order
  let seat := fun k => (seats.getD k none)
  let all : List (Lanes.Place ℕ) := (List.range 3).map .seat ++ (List.range 3).map .lobby
  let mut served : List (Option ℕ) := all.map fun _ => none
  let mut out : List (List (Option ℕ)) := []
  let mut n := 0
  for order in orders do
    let before := served
    let now := Lanes.after (fun t => (before.getD (all.idxOf t) none)) n pot (Lanes.place lobby seat 0 (order.filter (0 < ·.2)))
    served := all.map now
    out := out ++ [served]
    n := n + 1
  return [json lobby, json seats, json pot, json orders, json out]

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

/-- `[holder or null for the issuer, amount, whether it was given or only set aside]`. -/
def credits : Draw (List (List String)) := rows 250 do
  let n := 4
  let issued ← (List.range n).mapM fun _ => below 12
  let items ← (List.range n).mapM fun h => many 4 fun _ => do
    let dest ← below (n + 1)
    let amount := (← below 8) + 1
    let given := (← below 3) ≠ 0
    return ((if dest = h ∨ dest = n then none else some dest : Option ℕ), amount, decide given)
  let k : Credit.Known (Fin 4) :=
    ⟨fun h => issued.getD h 0, fun h => (items.getD h []).map fun (dest, amount, given) =>
      ⟨if given then dest.bind fun d => if lt : d < 4 then some ⟨d, lt⟩ else none else none, amount, if given then amount else 0⟩⟩
  let done := acceptedList k
  let v := fun h : Fin 4 => done.getD h 0
  let all := List.finRange 4
  return [json issued, json items, json done, json (all.map (Credit.balance k v)), json (all.map (Credit.back k v))]

/-- One time in how many, rounded down, all questions of twenty pieces miss the damage. -/
def misses : Draw (List (List String)) := do
  let all ← rows 60 do
    let n := (← below 60) + 1
    let bad ← below (min n 7)
    let days ← below 4
    let k := min n 20
    let (hit, any) := ((n - bad).choose k ^ days, n.choose k ^ days)
    return ((n, bad, days), if hit = 0 then none else some (any / hit))
  -- Larger numbers do not fit into the numbers of JSON.
  return (all.filter fun (_, once) => once.getD 0 < 2 ^ 53).map fun ((n, bad, days), once) => [json n, json bad, json days, json once]

/-- Up to six witnesses. Every line of a feed has a date and either stamps the one line in question or not. A page
rests on the first lines of each feed. -/
def witnesses : Draw (List (List String)) := rows 300 do
  let n := (← below 6) + 1
  let feeds ← rows n do
    let steps ← many 6 fun _ => do return (← below 4, decide ((← below 2) = 0))
    return (steps.foldl (fun (out, date) (step, stamp) => (out ++ [(date + step, stamp)], date + step)) ([], 0)).1
  let cuts ← feeds.mapM fun feed => do return feed.length - (← below 3)
  let moment := (← below 5) + 2
  let feed := fun l : List (ℕ × Bool) => l.map fun (date, stamp) => (⟨date, if stamp then {()} else ∅⟩ : Witnesses.Line Unit)
  let whole := fun w : Fin n => feed (feeds.getD w [])
  let page := fun w : Fin n => feed ((feeds.getD w []).take (cuts.getD w 0))
  let shown := if Witnesses.most (Fintype.card (Fin n)) ≤ (Witnesses.stampers page () moment).card then "InTime"
    else if Fintype.card (Fin n) < (Witnesses.heard page moment \ Witnesses.stampers page () moment).card + Witnesses.most (Fintype.card (Fin n))
    then "Late" else "Unclear"
  return [json moment, json feeds, json cuts, json (Witnesses.most n), json (Witnesses.few n), json (decide (Witnesses.Quorum page moment)),
    json (decide (Witnesses.MayBeWanted page () moment)), json shown, json (Witnesses.stampers whole () moment).card]

/-! The sealed game: every state that can come up, and where each move leads. -/

def endName : Rounds.End → String
  | .leftOut => "LeftOut" | .shutOut => "ShutOut" | .paid => "Paid" | .denied => "Denied" | .copierPaid => "CopierPaid"
  | .tooSoon => "TooSoon" | .vanished => "Vanished" | .noRoundLeft => "NoRoundLeft"

def phaseName : Rounds.Phase → String
  | .start => "Start" | .sent => "Sent" | .locked => "Locked" | .shown => "Shown" | .opened => "Opened"
  | .over how => s!"Over({endName how})"

instance : Shown Rounds.State where
  json s := "[" ++ ",".intercalate [json (phaseName s.phase), json s.spare, json s.known, json s.entitled, json s.proof] ++ "]"

def explore (r : Rounds.Rules) : ℕ → List Rounds.State → List Rounds.State → List Rounds.State
  | 0, _, seen => seen
  | _, [], seen => seen
  | n + 1, s :: todo, seen =>
    let fresh := (((Rounds.moves r s).map Prod.snd).filter (· ∉ seen)).dedup
    explore r n (todo ++ fresh) (seen ++ fresh)

/-- No case has more than a hundred states. A move is printed with the number of the state it leads to. -/
def arena (r : Rounds.Rules) : String :=
  let states := explore r 1000 [Rounds.start r] [Rounds.start r]
  json (states.map fun s => (s, (Rounds.moves r s).map fun (name, t) => (name, states.idxOf t)))

def unclearName : Rounds.Unclear → String
  | .waitsForOpened => "WaitsForOpened" | .putsOffExceptTheLast => "PutsOffExceptTheLast" | .putsOff => "PutsOff"
def missingName : Rounds.Missing → String
  | .scoredAnyway => "ScoredAnyway" | .putsOff => "PutsOff"
def brokenName : Rounds.Broken → String
  | .trustsThePage => "TrustsThePage" | .lateLock => "LateLock"

def ruleSets : List Rounds.Rules :=
  [{}, { named := 1, honest := 1 }, { named := 8, honest := 5 }, { named := 8, honest := 4 }, { honest := 1 }, { named := 0, honest := 0 },
   { broken := some .trustsThePage }, { unclear := .putsOff }, { unclear := .putsOffExceptTheLast }, { drawn := some .scoredAnyway },
   { drawn := some .putsOff }, { named := 8, honest := 3 }, { broken := some .lateLock }, { named := 5, honest := 3, spare := 2 },
   { named := 4, honest := 2, spare := 0, unclear := .putsOffExceptTheLast }]

def rounds : List (List String) := ruleSets.map fun r =>
  [json r.named, json r.honest, json r.spare, json (unclearName r.unclear), json (r.drawn.map missingName),
    json (r.broken.map brokenName), arena r]

def section' (name : String) (part : List (List String)) : String :=
  json name ++ ": [\n" ++ ",\n".intercalate (part.map fun row => "[" ++ ", ".intercalate row ++ "]") ++ "\n]"

def everything : Draw String := do
  let parts := [section' "fill" (← fills), section' "deal" (← deals), section' "wait" (← waits), section' "share" (← shares),
    section' "relay" (← relays), section' "per_unit" (← units), section' "cover" (← credits), section' "miss" (← misses),
    section' "witness" (← witnesses), section' "round" rounds]
  return "{\n" ++ ",\n".intercalate parts ++ "\n}"

/-- 20261228 only names the sequence. Any other start would do. -/
def main : IO Unit := IO.println (everything.run' 20261228)
