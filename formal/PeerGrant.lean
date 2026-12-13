/- A provider and one grant/holder account. Facts about the original
   journal, checked inputs and a committed delivery come from the local
   shell. An event ID binds the holder, grant and exact request. -/
namespace PeerGrant

structure Entry where
  id : Nat
  price : Nat
  original : Bool
  verified : Bool

structure Account where
  spent : Nat
  records : List (Nat × Nat)

def keys (s : Account) := s.records.map Prod.fst

def valid (limit : Nat) (s : Account) :=
  (keys s).Nodup ∧ s.spent = (s.records.map Prod.snd).sum ∧ s.spent ≤ limit

def effect (limit used price : Nat) (original repeated verified : Bool) : Nat × Nat :=
  if original ∧ verified ∧ used ≤ limit then
    if repeated then (1, used)
    else if price = 0 ∨ price > limit - used then (0, used)
    else (2, used + price)
  else (0, used)

def observe (limit : Nat) (s : Account) (e : Entry) :=
  effect limit s.spent e.price e.original (decide (e.id ∈ keys s)) e.verified

def applyEntry (limit : Nat) (s : Account) (e : Entry) : Account :=
  if (observe limit s e).1 = 2 then
    ⟨(observe limit s e).2, (e.id, e.price) :: s.records⟩
  else s

theorem exact_commit (limit : Nat) (s : Account) (e : Entry) :
    (observe limit s e).1 = 2 ↔
    e.original = true ∧ e.verified = true ∧ e.id ∉ keys s ∧
    0 < e.price ∧ s.spent + e.price ≤ limit := by
  simp only [observe, effect, decide_eq_true_eq]
  split
  · next h =>
      split
      · next mem => simp [mem]
      · next fresh =>
          split
          · next bad =>
              have no : ¬ (0 < e.price ∧ s.spent + e.price ≤ limit) := by omega
              simp [no]
          · next ok =>
              exact iff_of_true rfl ⟨h.1, h.2.1, fresh, by omega, by omega⟩
  · next h =>
      constructor
      · intro no; contradiction
      · rintro ⟨a, b, _, _, enough⟩
        exact (h ⟨a, b, by omega⟩).elim

theorem charged (limit : Nat) (s : Account) (e : Entry)
    (commit : (observe limit s e).1 = 2) :
    (observe limit s e).2 = s.spent + e.price := by
  obtain ⟨a, b, c, pos, room⟩ := (exact_commit limit s e).mp commit
  have ok : s.spent ≤ limit := by omega
  have fits : ¬(e.price = 0 ∨ e.price > limit - s.spent) := by omega
  simp [observe, effect, a, b, c, ok, fits]

theorem repeated_no_effect (limit : Nat) (s : Account) (e : Entry)
    (old : e.id ∈ keys s) : applyEntry limit s e = s := by
  have no : (observe limit s e).1 ≠ 2 := fun ok => ((exact_commit limit s e).mp ok).2.2.1 old
  simp [applyEntry, no]

theorem step_valid (limit : Nat) (s : Account) (e : Entry) (ok : valid limit s) :
    valid limit (applyEntry limit s e) := by
  unfold applyEntry
  split
  · next commit =>
      obtain ⟨unique, accounted, _⟩ := ok
      obtain ⟨_, _, fresh, _, enough⟩ := (exact_commit limit s e).mp commit
      rw [charged limit s e commit]
      have uniq : (e.id :: keys s).Nodup := List.nodup_cons.mpr ⟨fresh, unique⟩
      refine ⟨uniq, ?_, enough⟩
      simp only [List.map_cons, List.sum_cons]
      omega
  · exact ok

theorem any_history (limit : Nat) (s : Account) (events : List Entry) (ok : valid limit s) :
    valid limit (events.foldl (applyEntry limit) s) := by
  induction events generalizing s with
  | nil => exact ok
  | cons e rest ih => exact ih _ (step_valid limit s e ok)

theorem from_empty (limit : Nat) (events : List Entry) :
    valid limit (events.foldl (applyEntry limit) ⟨0, []⟩) := by
  apply any_history
  simp [valid, keys]

theorem retains (limit : Nat) (s : Account) (events : List Entry)
    (id : Nat) (old : id ∈ keys s) :
    id ∈ keys (events.foldl (applyEntry limit) s) := by
  induction events generalizing s with
  | nil => exact old
  | cons e rest ih =>
    rw [List.foldl_cons]
    apply ih
    unfold applyEntry
    split
    · exact List.mem_cons_of_mem _ old
    · exact old

theorem no_repeat (limit : Nat) (s : Account) (e later : Entry)
    (events : List Entry) (same : later.id = e.id)
    (commit : (observe limit s e).1 = 2) :
    let t := events.foldl (applyEntry limit) (applyEntry limit s e)
    applyEntry limit t later = t := by
  apply repeated_no_effect
  rw [same]
  apply retains
  simp [keys, applyEntry, commit]

end PeerGrant
