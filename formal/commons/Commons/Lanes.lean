import Commons.Pay

/-!
# Seats at the table

`level`, `fill` and `deal` are `level`, `_fill` and `deal` of `core/seats.py`, on natural numbers.
Units are dealt one per seat per pass. The seat counts, not the key.
-/
namespace Commons.Lanes
open Commons.Pay (firsts mem_firsts firsts_nodup total total_append total_flatMap)

/-- The loop in `level`: sorted asks, what is left of the pot, and the last full pass. -/
def levelFrom : List ℕ → ℕ → ℕ → ℕ
  | [], _, last => last
  | ask :: rest, left, last =>
    if (ask - last) * (rest.length + 1) > left then last + left / (rest.length + 1)
    else levelFrom rest (left - (ask - last) * (rest.length + 1)) ask

def level (asks : List ℕ) (pot : ℕ) : ℕ := levelFrom (asks.insertionSort (· ≤ ·)) pot 0

/-- What `c` full passes hand out. -/
def dealt (asks : List ℕ) (c : ℕ) : ℕ := (asks.map (min · c)).sum

/-- The loop after the level in `_fill`: one more each, in the given order, until nothing is left. -/
def topUp (base : ℕ) : List ℕ → ℕ → List ℕ
  | [], _ => []
  | ask :: rest, left =>
    if 0 < left ∧ base < ask then (base + 1) :: topUp base rest (left - 1) else min ask base :: topUp base rest left

def fill (asks : List ℕ) (pot : ℕ) : List ℕ :=
  topUp (level asks pot) asks (pot - dealt asks (level asks pot))

/-! ## The level -/

theorem dealt_low {l : List ℕ} {c : ℕ} (h : ∀ a ∈ l, c ≤ a) : dealt l c = l.length * c := by
  induction l with
  | nil => simp [dealt]
  | cons a rest ih =>
    have := ih fun x hx => h x (List.mem_cons_of_mem _ hx)
    unfold dealt at *
    simp only [List.map_cons, List.sum_cons, this, List.length_cons, Nat.min_eq_right (h a (List.mem_cons_self ..))]
    ring

theorem dealt_met {l : List ℕ} {c : ℕ} (h : ∀ a ∈ l, a ≤ c) : dealt l c = l.sum := by
  unfold dealt
  rw [List.map_congr_left (g := id) fun a ha => by simp [h a ha], List.map_id]

theorem dealt_le (l : List ℕ) (c : ℕ) : dealt l c ≤ l.length * c := by
  induction l with
  | nil => simp [dealt]
  | cons a rest ih =>
    unfold dealt at *
    simp only [List.map_cons, List.sum_cons, List.length_cons, Nat.succ_mul]
    have := min_le_right a c
    omega

theorem levelFrom_spec (l : List ℕ) (left last : ℕ) (sorted : l.Pairwise (· ≤ ·)) (low : ∀ a ∈ l, last ≤ a) :
    last ≤ levelFrom l left last ∧ dealt l (levelFrom l left last) ≤ left + l.length * last ∧
      ((∀ a ∈ l, a ≤ levelFrom l left last) ∨ left + l.length * last < dealt l (levelFrom l left last + 1)) := by
  induction l generalizing left last with
  | nil => simp [levelFrom, dealt]
  | cons a rest ih =>
    rw [List.pairwise_cons] at sorted
    have ha : last ≤ a := low a (List.mem_cons_self ..)
    obtain ⟨d, rfl⟩ := Nat.exists_eq_add_of_le ha
    have e : last + d - last = d := by omega
    unfold levelFrom
    rw [e]
    split_ifs with c
    · have small : left / (rest.length + 1) < d := Nat.div_lt_of_lt_mul (by rw [Nat.mul_comm]; exact c)
      have all : ∀ x ∈ (last + d) :: rest, last + d ≤ x := by
        intro x hx
        rcases List.mem_cons.mp hx with rfl | h
        · exact le_rfl
        · exact sorted.1 x h
      have q := Nat.div_add_mod left (rest.length + 1)
      have r : left % (rest.length + 1) < rest.length + 1 := Nat.mod_lt left (Nat.succ_pos rest.length)
      have low0 : last + left / (rest.length + 1) ≤ last + d := by omega
      have low1 : last + left / (rest.length + 1) + 1 ≤ last + d := by omega
      refine ⟨Nat.le_add_right _ _, ?_, Or.inr ?_⟩
      · rw [dealt_low fun x hx => low0.trans (all x hx), List.length_cons, Nat.mul_add]
        omega
      · rw [dealt_low fun x hx => low1.trans (all x hx), List.length_cons, Nat.mul_add, Nat.mul_add]
        omega
    · push Not at c
      obtain ⟨i1, i2, i3⟩ := ih (left - d * (rest.length + 1)) (last + d) sorted.2 sorted.1
      set L := levelFrom rest (left - d * (rest.length + 1)) (last + d)
      have s1 : dealt ((last + d) :: rest) L = last + d + dealt rest L := by simp [dealt, Nat.min_eq_left i1]
      have s2 : dealt ((last + d) :: rest) (L + 1) = last + d + dealt rest (L + 1) := by
        simp [dealt, Nat.min_eq_left (i1.trans (Nat.le_succ L))]
      have x1 : rest.length * (last + d) = rest.length * last + d * rest.length := by ring
      have x2 : d * (rest.length + 1) = d * rest.length + d := by ring
      have x3 : (rest.length + 1) * last = rest.length * last + last := by ring
      refine ⟨by omega, ?_, ?_⟩
      · rw [s1, List.length_cons, x3]; rw [x1] at i2; rw [x2] at i2 c; omega
      · rcases i3 with h | h
        · left; intro x hx
          rcases List.mem_cons.mp hx with rfl | h'
          · exact i1
          · exact h x h'
        · right; rw [s2, List.length_cons, x3]; rw [x1] at h; rw [x2] at h c; omega

theorem dealt_perm {a b : List ℕ} (h : a.Perm b) (c : ℕ) : dealt a c = dealt b c := (h.map _).sum_eq

/-- `level` is the highest number of full passes that fits the pot: it fits, and unless every ask is
already met one pass more does not. -/
theorem level_is_highest (asks : List ℕ) (pot : ℕ) :
    dealt asks (level asks pot) ≤ pot ∧ ((∀ a ∈ asks, a ≤ level asks pot) ∨ pot < dealt asks (level asks pot + 1)) := by
  have p := List.perm_insertionSort (· ≤ ·) asks
  have s := levelFrom_spec (asks.insertionSort (· ≤ ·)) pot 0 (List.pairwise_insertionSort (· ≤ ·) asks) (by simp)
  simp only [Nat.mul_zero, Nat.add_zero, dealt_perm p] at s
  exact ⟨s.2.1, s.2.2.imp_left fun h a ha => h a (p.mem_iff.mpr ha)⟩

/-! ## One table -/

/-- How many asks are still open after `base` passes. -/
def wanting (base : ℕ) (asks : List ℕ) : ℕ := asks.countP (base < ·)

theorem dealt_succ (asks : List ℕ) (c : ℕ) : dealt asks (c + 1) = dealt asks c + wanting c asks := by
  induction asks with
  | nil => simp [dealt, wanting]
  | cons a rest ih =>
    unfold dealt wanting at *
    simp only [List.map_cons, List.sum_cons, ih, List.countP_cons, decide_eq_true_eq]
    split_ifs <;> omega

theorem topUp_sum (base : ℕ) (asks : List ℕ) (left : ℕ) :
    (topUp base asks left).sum = dealt asks base + min left (wanting base asks) := by
  induction asks generalizing left with
  | nil => simp [topUp, dealt, wanting]
  | cons a rest ih =>
    unfold topUp
    have d : dealt (a :: rest) base = min a base + dealt rest base := by simp [dealt]
    have w : wanting base (a :: rest) = wanting base rest + if base < a then 1 else 0 := by
      simp [wanting, List.countP_cons]
    rw [d, w]
    split_ifs with h h' h' <;> simp only [List.sum_cons, ih] <;> omega

theorem fill_length (asks : List ℕ) (pot : ℕ) : (fill asks pot).length = asks.length := by
  unfold fill
  generalize pot - dealt asks (level asks pot) = left
  generalize level asks pot = base
  induction asks generalizing left with
  | nil => simp [topUp]
  | cons a rest ih => unfold topUp; split_ifs <;> simp [ih]

/-- **Within the pot, and nothing wasted.** What is dealt is the pot or everything asked for,
whichever is less. -/
theorem fill_sum (asks : List ℕ) (pot : ℕ) : (fill asks pot).sum = min pot asks.sum := by
  unfold fill
  rw [topUp_sum]
  obtain ⟨fits, h | h⟩ := level_is_highest asks pot
  · have : wanting (level asks pot) asks = 0 := by
      simp only [wanting, List.countP_eq_zero, decide_eq_true_eq, not_lt]; exact h
    rw [dealt_met h] at fits ⊢
    omega
  · have more : dealt asks (level asks pot + 1) ≤ asks.sum := by
      unfold dealt
      calc (asks.map (min · (level asks pot + 1))).sum ≤ (asks.map id).sum :=
            List.sum_le_sum fun a _ => min_le_left _ _
        _ = asks.sum := by simp
    rw [dealt_succ] at h more
    omega

/-- The rule with the remainder written as a place in the order: the first `j` are dealt up to one
pass more than the others. -/
def upTo (c j : ℕ) (i a : ℕ) : ℕ := min a (if i < j then c + 1 else c)

theorem fill_form (asks : List ℕ) (pot : ℕ) :
    ∃ j, ∀ i (h : i < asks.length), (fill asks pot)[i]'(by rw [fill_length]; exact h) = upTo (level asks pot) j i asks[i] := by
  have key : ∀ (base : ℕ) (l : List ℕ) (left : ℕ), ∃ j, topUp base l left = l.mapIdx fun i a => upTo base j i a := by
    intro base l
    induction l with
    | nil => intro left; exact ⟨0, by simp [topUp]⟩
    | cons a rest ih =>
      intro left
      by_cases c : base < a
      · rcases Nat.eq_zero_or_pos left with rfl | pos
        · refine ⟨0, ?_⟩
          have all : ∀ l : List ℕ, topUp base l 0 = l.mapIdx fun i a => upTo base 0 i a := by
            intro l
            induction l with
            | nil => simp [topUp]
            | cons b more ih' => simp [topUp, ih', upTo, List.mapIdx_cons]
          exact all _
        · obtain ⟨j, hj⟩ := ih (left - 1)
          refine ⟨j + 1, ?_⟩
          simp only [topUp, pos, c, and_self, if_true, hj, List.mapIdx_cons, List.cons.injEq]
          refine ⟨by simp only [upTo, Nat.zero_lt_succ, if_true]; omega, ?_⟩
          simp [upTo]
      · obtain ⟨j, hj⟩ := ih left
        refine ⟨j + 1, ?_⟩
        simp only [topUp, c, and_false, if_false, hj, List.mapIdx_cons, List.cons.injEq]
        refine ⟨by simp only [upTo, Nat.zero_lt_succ, if_true]; omega, ?_⟩
        simp [upTo]
  obtain ⟨j, hj⟩ := key (level asks pot) asks (pot - dealt asks (level asks pot))
  refine ⟨j, fun i h => ?_⟩
  simp only [fill, hj, List.getElem_mapIdx]

theorem fill_le_ask (asks : List ℕ) (pot i : ℕ) (h : i < asks.length) :
    (fill asks pot)[i]'(by rw [fill_length]; exact h) ≤ asks[i] := by
  obtain ⟨j, hj⟩ := fill_form asks pot
  rw [hj i h]; exact min_le_left _ _

/-- **Your place is yours.** Every ask is met, or gets at least an equal part of the pot. What the
others ask for does not appear in the bound. -/
theorem place_kept (asks : List ℕ) (pot i : ℕ) (h : i < asks.length) :
    min asks[i] (pot / asks.length) ≤ (fill asks pot)[i]'(by rw [fill_length]; exact h) := by
  obtain ⟨j, hj⟩ := fill_form asks pot
  rw [hj i h]
  unfold upTo
  obtain ⟨_, a | b⟩ := level_is_highest asks pot
  · have := a _ (List.getElem_mem h)
    split_ifs <;> omega
  · have c := lt_of_lt_of_le b (dealt_le asks _)
    have : pot / asks.length < level asks pot + 1 := Nat.div_lt_of_lt_mul c
    split_ifs <;> omega

/-- An ask no larger than an equal part is met in full, however large the others are. -/
theorem small_asks_are_met (asks : List ℕ) (pot i : ℕ) (h : i < asks.length) (small : asks[i] ≤ pot / asks.length) :
    (fill asks pot)[i]'(by rw [fill_length]; exact h) = asks[i] :=
  le_antisymm (fill_le_ask asks pot i h) (by have := place_kept asks pot i h; rwa [Nat.min_eq_left small] at this)

/-- No envy beyond one unit: nobody holds two more than somebody who still wanted more. -/
theorem no_envy (asks : List ℕ) (pot a b : ℕ) (ha : a < asks.length) (hb : b < asks.length)
    (short : (fill asks pot)[b]'(by rw [fill_length]; exact hb) < asks[b]) :
    (fill asks pot)[a]'(by rw [fill_length]; exact ha) ≤ (fill asks pot)[b]'(by rw [fill_length]; exact hb) + 1 := by
  obtain ⟨j, hj⟩ := fill_form asks pot
  rw [hj b hb] at short
  rw [hj a ha, hj b hb]
  unfold upTo at *
  split_ifs at * <;> omega

/-- The one unit is real: three units for two people who each want two. -/
theorem the_odd_unit_goes_somewhere : fill [2, 2] 3 = [2, 1] := by decide

theorem sum_lt_of_le_of_lt {a b : List ℕ} (len : a.length = b.length)
    (le : ∀ k (h : k < a.length), a[k] ≤ b[k]) (i : ℕ) (hi : i < a.length) (lt : a[i] < b[i]) : a.sum < b.sum := by
  induction a generalizing b i with
  | nil => simp at hi
  | cons x xs ih =>
    cases b with
    | nil => simp at len
    | cons y ys =>
      have len' : xs.length = ys.length := by simpa using len
      have le' : ∀ k (h : k < xs.length), xs[k] ≤ ys[k] := fun k h => by
        simpa using le (k + 1) (by simpa using h)
      have h0 : x ≤ y := by simpa using le 0 (by simp)
      simp only [List.sum_cons]
      cases i with
      | zero =>
        have : x < y := by simpa using lt
        have : xs.sum ≤ ys.sum := List.Forall₂.sum_le_sum (List.forall₂_iff_get.mpr ⟨len', fun i h1 h2 => by simpa using le' i h1⟩)
        omega
      | succ i =>
        have := ih len' le' i (by simpa using hi) (by simpa using lt)
        omega

/-- If you were dealt less than you asked for, neither a different ask of yours nor larger asks of
others get you another unit, as long as the order stays the same. -/
theorem short_stays_short (asks other : List ℕ) (pot i : ℕ) (len : asks.length = other.length) (h : i < asks.length)
    (grow : ∀ k (hk : k < asks.length), k ≠ i → asks[k] ≤ other[k])
    (short : (fill asks pot)[i]'(by rw [fill_length]; exact h) < asks[i]) :
    (fill other pot)[i]'(by rw [fill_length, ← len]; exact h) ≤ (fill asks pot)[i]'(by rw [fill_length]; exact h) := by
  by_contra more
  push Not at more
  obtain ⟨j, hj⟩ := fill_form asks pot
  obtain ⟨j', hj'⟩ := fill_form other pot
  have full : (fill asks pot).sum = pot := by
    rw [fill_sum]
    have := sum_lt_of_le_of_lt (fill_length asks pot) (fun k hk => fill_le_ask asks pot k (by rwa [fill_length] at hk)) i
      (by rw [fill_length]; exact h) short
    rw [fill_sum] at this
    omega
  have less : (fill other pot).sum ≤ pot := by rw [fill_sum]; exact min_le_left _ _
  refine absurd (sum_lt_of_le_of_lt (by rw [fill_length, fill_length, len]) (fun k hk => ?_) i (by rw [fill_length]; exact h) more)
    (by omega)
  have hk' : k < asks.length := by rwa [fill_length] at hk
  by_cases e : k = i
  · subst e; exact more.le
  · have g := grow k hk' e
    rw [hj i h] at short more
    rw [hj' i (len ▸ h)] at more
    rw [hj k hk', hj' k (len ▸ hk')]
    unfold upTo at *
    split_ifs at * <;> omega

/-- **Ask for what you want.** Asking for some other amount never gets you more of what you wanted. -/
theorem honest_asks_are_best (asks : List ℕ) (pot i x : ℕ) (h : i < asks.length) :
    min asks[i] ((fill (asks.set i x) pot)[i]'(by rw [fill_length, List.length_set]; exact h))
      ≤ (fill asks pot)[i]'(by rw [fill_length]; exact h) := by
  rcases (fill_le_ask asks pot i h).lt_or_eq with short | met
  · refine (min_le_right _ _).trans (short_stays_short asks _ pot i (by simp) h (fun k hk ne => ?_) short)
    rw [List.getElem_set_ne (Ne.symm ne)]
  · rw [met]; exact min_le_left _ _

/-- **A growing rival.** When another seat asks for more you never get more, and never less than your
ask or an equal part. -/
theorem a_growing_rival (asks : List ℕ) (pot i k x : ℕ) (h : i < asks.length) (hk : k < asks.length) (ne : k ≠ i) (more : asks[k] ≤ x) :
    min asks[i] (pot / asks.length) ≤ (fill (asks.set k x) pot)[i]'(by rw [fill_length, List.length_set]; exact h) ∧
    (fill (asks.set k x) pot)[i]'(by rw [fill_length, List.length_set]; exact h) ≤ (fill asks pot)[i]'(by rw [fill_length]; exact h) := by
  constructor
  · have := place_kept (asks.set k x) pot i (by simpa using h)
    simpa [List.getElem_set_ne ne] using this
  · rcases (fill_le_ask asks pot i h).lt_or_eq with short | met
    · refine short_stays_short asks _ pot i (by simp) h (fun m hm _ => ?_) short
      by_cases e : k = m
      · subst e; simpa using more
      · rw [List.getElem_set_ne e]
    · rw [met]
      have := fill_le_ask (asks.set k x) pot i (by simpa using h)
      simpa [List.getElem_set_ne ne] using this

/-- An equal part is one over the number of seats that ask, so more seats do make it smaller. -/
theorem more_seats_make_parts_smaller : fill [4, 4] 8 = [4, 4] ∧ fill [4, 4, 4, 4] 8 = [2, 2, 2, 2] := by decide

/-! ## The whole deal

`seat k` is `none` for a key that shares the lobby. -/

section Deal

/-- A place at the table: an earned seat, or lobby seat number `i`. -/
inductive Place (S : Type*)
  | seat (s : S)
  | lobby (i : ℕ)
  deriving DecidableEq

variable {K S : Type*}

/-- Newcomers fill the lobby seats in turn. -/
def place (lobbySeats : ℕ) (seat : K → Option S) : ℕ → List (K × ℕ) → List (Place S × K × ℕ)
  | _, [] => []
  | n, r :: rest =>
    match seat r.1 with
    | some s => (.seat s, r) :: place lobbySeats seat n rest
    | none => (.lobby (n % lobbySeats), r) :: place lobbySeats seat (n + 1) rest

theorem place_seat {lobbySeats n : ℕ} {seat : K → Option S} {l : List (K × ℕ)} {r : Place S × K × ℕ}
    (h : r ∈ place lobbySeats seat n l) : ∀ s, r.1 = .seat s ↔ seat r.2.1 = some s := by
  induction l generalizing n with
  | nil => simp [place] at h
  | cons a rest ih =>
    unfold place at h
    cases c : seat a.1 with
    | none =>
      rw [c] at h; simp only [List.mem_cons] at h
      rcases h with rfl | h
      · simp [c]
      · exact ih h
    | some t =>
      rw [c] at h; simp only [List.mem_cons] at h
      rcases h with rfl | h
      · simp [c]
      · exact ih h

theorem place_lobby {lobbySeats n : ℕ} (pos : 0 < lobbySeats) {seat : K → Option S} {l : List (K × ℕ)} {r : Place S × K × ℕ}
    (h : r ∈ place lobbySeats seat n l) : r.2 ∈ l ∧ ∀ i, r.1 = .lobby i → i < lobbySeats := by
  induction l generalizing n with
  | nil => simp [place] at h
  | cons a rest ih =>
    unfold place at h
    cases c : seat a.1 with
    | none =>
      rw [c] at h; simp only [List.mem_cons] at h
      rcases h with rfl | h
      · exact ⟨List.mem_cons_self .., fun i e => by simp only [Place.lobby.injEq] at e; exact e ▸ Nat.mod_lt _ pos⟩
      · exact ⟨List.mem_cons_of_mem _ (ih h).1, (ih h).2⟩
    | some t =>
      rw [c] at h; simp only [List.mem_cons] at h
      rcases h with rfl | h
      · exact ⟨List.mem_cons_self .., fun i e => by simp at e⟩
      · exact ⟨List.mem_cons_of_mem _ (ih h).1, (ih h).2⟩

theorem place_rows (lobbySeats n : ℕ) (seat : K → Option S) (l : List (K × ℕ)) :
    (place lobbySeats seat n l).map Prod.snd = l := by
  induction l generalizing n with
  | nil => rfl
  | cons a rest ih => unfold place; cases seat a.1 <;> simp [ih]

theorem place_append (lobbySeats n : ℕ) (seat : K → Option S) (a : List (K × ℕ)) :
    ∃ m, ∀ c, place lobbySeats seat n (a ++ c) = place lobbySeats seat n a ++ place lobbySeats seat m c := by
  induction a generalizing n with
  | nil => exact ⟨n, fun c => by simp [place]⟩
  | cons r rest ih =>
    cases c : seat r.1 with
    | none => obtain ⟨m, h⟩ := ih (n + 1); exact ⟨m, fun x => by simp [place, c, h]⟩
    | some s => obtain ⟨m, h⟩ := ih n; exact ⟨m, fun x => by simp [place, c, h]⟩

theorem place_seated {lobbySeats n : ℕ} {seat : K → Option S} {l : List (K × ℕ)} {s : S} (h : ∀ r ∈ l, seat r.1 = some s)
    (c : List (K × ℕ)) :
    place lobbySeats seat n (l ++ c) = l.map (fun r => (.seat s, r)) ++ place lobbySeats seat n c := by
  induction l with
  | nil => rfl
  | cons r rest ih =>
    simp [place, h r (List.mem_cons_self ..), ih fun x hx => h x (List.mem_cons_of_mem _ hx)]

variable [DecidableEq S]

def names (rows : List (Place S × K × ℕ)) : List (Place S) := firsts (rows.map Prod.fst)

def sitting (rows : List (Place S × K × ℕ)) (t : Place S) : List (K × ℕ) := (rows.filter (·.1 = t)).map Prod.snd

/-- What one place was dealt goes round between its keys in the same way. -/
def handOut (keys : List (K × ℕ)) (part : ℕ) : List (K × ℕ) := (keys.map Prod.fst).zip (fill (keys.map Prod.snd) part)

/-- `deal` in `core/seats.py`. `order` holds the keys with their asks, in the round's order. -/
def deal (lobbySeats : ℕ) (seat : K → Option S) (pot : ℕ) (order : List (K × ℕ)) : List (K × ℕ) :=
  let rows := place lobbySeats seat 0 (order.filter (0 < ·.2))
  ((names rows).zip (fill ((names rows).map fun t => total (sitting rows t)) pot)).flatMap fun (t, part) => handOut (sitting rows t) part

theorem total_handOut (keys : List (K × ℕ)) (part : ℕ) (h : part ≤ total keys) : total (handOut keys part) = part := by
  have len : (keys.map Prod.fst).length = (fill (keys.map Prod.snd) part).length := by simp [fill_length]
  unfold total handOut at *
  rw [List.map_snd_zip len.ge, fill_sum]
  exact Nat.min_eq_left h

theorem handOut_keys {keys : List (K × ℕ)} {part : ℕ} {r : K × ℕ} (h : r ∈ handOut keys part) : ∃ x ∈ keys, x.1 = r.1 := by
  have := (List.of_mem_zip h).1
  simpa using this

-- The rows of one table add up, table by table, to all the rows.
theorem total_by_place (rows : List (Place S × K × ℕ)) (l : List (Place S)) (nd : l.Nodup) (all : ∀ r ∈ rows, r.1 ∈ l) :
    (l.map fun t => total (sitting rows t)).sum = total (rows.map Prod.snd) := by
  induction rows with
  | nil => simp [sitting, total]
  | cons r rest ih =>
    classical
    have now := ih fun x hx => all x (List.mem_cons_of_mem _ hx)
    have one : ∀ l : List (Place S), l.Nodup → (l.map fun t => total (sitting (r :: rest) t)).sum
        = (if r.1 ∈ l then r.2.2 else 0) + (l.map fun t => total (sitting rest t)).sum := by
      intro l nd
      induction l with
      | nil => simp
      | cons t more ih' =>
        rw [List.nodup_cons] at nd
        simp only [List.map_cons, List.sum_cons, ih' nd.2]
        by_cases e : r.1 = t
        · subst e
          simp [sitting, total, nd.1]; omega
        · by_cases m : r.1 ∈ more <;> simp [sitting, total, e, m]; omega
    rw [one l nd, if_pos (all r (List.mem_cons_self ..)), now]
    simp [total]

theorem mem_names {rows : List (Place S × K × ℕ)} {r : Place S × K × ℕ} (h : r ∈ rows) : r.1 ∈ names rows :=
  mem_firsts.mpr (List.mem_map_of_mem h)

theorem total_positive (l : List (K × ℕ)) : total (l.filter (0 < ·.2)) = total l := by
  induction l with
  | nil => rfl
  | cons a rest ih =>
    unfold total at *
    by_cases c : 0 < a.2
    · simp [c, ih]
    · simp [c, ih]; omega

/-- **Within the pot, and nothing wasted**, for the whole deal with its lobby and shared seats. -/
theorem deal_total (lobbySeats : ℕ) (seat : K → Option S) (pot : ℕ) (order : List (K × ℕ)) :
    total (deal lobbySeats seat pot order) = min pot (total order) := by
  unfold deal
  set rows := place lobbySeats seat 0 (order.filter (0 < ·.2)) with hr
  have sums : ((names rows).map fun t => total (sitting rows t)).sum = total order := by
    rw [total_by_place rows (names rows) (firsts_nodup _) fun r h => mem_names h, hr, place_rows, total_positive]
  rw [total_flatMap, ← sums, ← fill_sum]
  have part : ∀ (l : List (Place S)) (parts : List ℕ), List.Forall₂ (fun t part => part ≤ total (sitting rows t)) l parts →
      ((l.zip parts).map fun a => total (handOut (sitting rows a.1) a.2)).sum = parts.sum := by
    intro l parts h
    induction h with
    | nil => rfl
    | cons le _ ih => simp [total_handOut _ _ le, ih]
  refine part _ _ (List.forall₂_iff_get.mpr ⟨by simp [fill_length], fun i h1 h2 => ?_⟩)
  have := fill_le_ask ((names rows).map fun t => total (sitting rows t)) pot i (by simpa using h1)
  simpa using this

-- Only the keys on earned seat `s` are paid from its own place.
theorem deal_on_seat (lobbySeats : ℕ) (seat : K → Option S) (pot : ℕ) (order : List (K × ℕ)) (s : S)
    (rows) (hr : rows = place lobbySeats seat 0 (order.filter (0 < ·.2))) (here : .seat s ∈ names rows) :
    (deal lobbySeats seat pot order).filter (fun r => seat r.1 = some s)
      = handOut (sitting rows (.seat s)) ((fill ((names rows).map fun t => total (sitting rows t)) pot).getD ((names rows).idxOf (.seat s)) 0) := by
  have own : ∀ t part, (handOut (sitting rows t) part).filter (fun r => seat r.1 = some s)
      = if t = .seat s then handOut (sitting rows t) part else [] := by
    intro t part
    have inside : ∀ r ∈ handOut (sitting rows t) part, (seat r.1 = some s ↔ t = .seat s) := by
      intro r h
      obtain ⟨x, hx, e⟩ := handOut_keys h
      simp only [sitting, List.mem_map, List.mem_filter, decide_eq_true_eq] at hx
      obtain ⟨y, ⟨hy, rfl⟩, rfl⟩ := hx
      rw [← e]; exact (place_seat (hr ▸ hy) s).symm
    split_ifs with c
    · exact List.filter_eq_self.mpr fun r h => by simpa using (inside r h).mpr c
    · exact List.filter_eq_nil_iff.mpr fun r h => by simpa using fun d => c ((inside r h).mp d)
  have pick : ∀ (l : List (Place S)) (parts : List ℕ), l.Nodup → l.length = parts.length → .seat s ∈ l →
      ((l.zip parts).flatMap fun a => if a.1 = .seat s then handOut (sitting rows a.1) a.2 else [])
        = handOut (sitting rows (.seat s)) (parts.getD (l.idxOf (.seat s)) 0) := by
    intro l
    induction l with
    | nil => intro _ _ _ h; simp at h
    | cons t more ih =>
      intro parts nd len h
      cases parts with
      | nil => simp at len
      | cons q parts =>
        rw [List.nodup_cons] at nd
        by_cases e : t = .seat s
        · subst e
          have none : ((more.zip parts).flatMap fun a => if a.1 = .seat s then handOut (sitting rows a.1) a.2 else []) = [] := by
            rw [List.flatMap_eq_nil_iff]
            intro a ha
            rw [if_neg]
            rintro e
            exact nd.1 (e ▸ (List.of_mem_zip ha).1)
          simp [none]
        · have h' : .seat s ∈ more := by simpa [Ne.symm e] using h
          have := ih parts nd.2 (by simpa using len) h'
          simp [e, this, List.idxOf_cons_ne _ e]
  unfold deal
  simp only [← hr, List.filter_flatMap, own]
  exact pick _ _ (firsts_nodup _) (by simp [fill_length]) here

/-- A seat's keys together get exactly what `fill` deals to one ask of the sum of their asks. -/
theorem seat_total (lobbySeats : ℕ) (seat : K → Option S) (pot : ℕ) (order : List (K × ℕ)) (s : S)
    (rows) (hr : rows = place lobbySeats seat 0 (order.filter (0 < ·.2))) (here : .seat s ∈ names rows) :
    total ((deal lobbySeats seat pot order).filter fun r => seat r.1 = some s)
      = (fill ((names rows).map fun t => total (sitting rows t)) pot).getD ((names rows).idxOf (.seat s)) 0 := by
  rw [deal_on_seat lobbySeats seat pot order s rows hr here]
  refine total_handOut _ _ ?_
  have lt := List.idxOf_lt_length_iff.mpr here
  rw [List.getD_eq_getElem _ _ (by simpa [fill_length] using lt)]
  have := fill_le_ask ((names rows).map fun t => total (sitting rows t)) pot ((names rows).idxOf (.seat s)) (by simpa using lt)
  simpa using this

theorem sitting_seat (lobbySeats n : ℕ) (seat : K → Option S) (l : List (K × ℕ)) (s : S) :
    sitting (place lobbySeats seat n l) (.seat s) = l.filter fun r => seat r.1 = some s := by
  induction l generalizing n with
  | nil => rfl
  | cons a rest ih =>
    have := fun n => ih n
    unfold sitting at this ⊢
    unfold place
    cases c : seat a.1 with
    | none => simp [c, this]
    | some t => by_cases e : t = s <;> simp [c, e, this]

/-- **A crowd of new keys only crowds the lobby.** `earned` is any set that contains the earned seats
asking in this round. The keys on seat `s` together get all they ask for, or the pot over the number
of earned seats and lobby seats. The number of keys, in the lobby or anywhere, does not appear. -/
theorem earned_seat_keeps_its_place (lobbySeats : ℕ) (pos : 0 < lobbySeats) (seat : K → Option S) (pot : ℕ)
    (order : List (K × ℕ)) (earned : Finset S) (known : ∀ r ∈ order, ∀ s, seat r.1 = some s → s ∈ earned) (s : S) :
    min (total (order.filter fun r => seat r.1 = some s)) (pot / (earned.card + lobbySeats))
      ≤ total ((deal lobbySeats seat pot order).filter fun r => seat r.1 = some s) := by
  set rows := place lobbySeats seat 0 (order.filter (0 < ·.2)) with hr
  have wants : total (sitting rows (.seat s)) = total (order.filter fun r => seat r.1 = some s) := by
    rw [hr, sitting_seat, ← total_positive (order.filter fun r => seat r.1 = some s), List.filter_filter, List.filter_filter]
    congr 1
    refine List.filter_congr fun r _ => ?_
    simp [Bool.and_comm]
  by_cases here : .seat s ∈ names rows
  · rw [seat_total lobbySeats seat pot order s rows hr here, ← wants]
    have lt := List.idxOf_lt_length_iff.mpr here
    rw [List.getD_eq_getElem _ _ (by simpa [fill_length] using lt)]
    have kept := place_kept ((names rows).map fun t => total (sitting rows t)) pot ((names rows).idxOf (.seat s)) (by simpa using lt)
    simp only [List.getElem_map, List.length_map, List.getElem_idxOf] at kept
    refine le_trans (min_le_min_left _ (Nat.div_le_div_left ?_ (by omega))) kept
    have sub : (names rows).toFinset ⊆ earned.map ⟨Place.seat, fun _ _ e => Place.seat.inj e⟩
        ∪ (Finset.range lobbySeats).map ⟨Place.lobby, fun _ _ e => Place.lobby.inj e⟩ := by
      intro t ht
      simp only [names, List.mem_toFinset, mem_firsts, List.mem_map] at ht
      obtain ⟨r, h, rfl⟩ := ht
      obtain ⟨m, low⟩ := place_lobby pos (hr ▸ h)
      have seated := place_seat (hr ▸ h)
      cases c : r.1 with
      | seat u => simp [known r.2 (List.mem_filter.mp m).1 u ((seated u).mp c)]
      | lobby i => simp [low i c]
    have := Finset.card_le_card sub
    rw [List.toFinset_card_of_nodup (show (names rows).Nodup from firsts_nodup _)] at this
    refine this.trans ((Finset.card_union_le _ _).trans ?_)
    simp
  · have none : total (sitting rows (.seat s)) = 0 := by
      have : rows.filter (·.1 = .seat s) = [] := by
        rw [List.filter_eq_nil_iff]
        intro r h e
        exact here ((by simpa using e : r.1 = .seat s) ▸ mem_names h)
      simp [sitting, this, total]
    rw [← wants, none]; simp

theorem firsts_repeat {T : Type*} [DecidableEq T] (a c : List T) (t : T) (b : List T) (ne : b ≠ []) (all : ∀ x ∈ b, x = t) :
    firsts (a ++ b ++ c) = firsts (a ++ [t] ++ c) := by
  induction a with
  | cons x rest ih => simp only [List.cons_append, firsts, ih]
  | nil =>
    simp only [List.nil_append]
    induction b with
    | nil => exact absurd rfl ne
    | cons x more ih =>
      have e : x = t := all x (List.mem_cons_self ..)
      subst e
      cases more with
      | nil => rfl
      | cons y more =>
        rw [List.cons_append, firsts, ih (by simp) fun z hz => all z (List.mem_cons_of_mem _ hz)]
        simp [firsts, List.filter_filter]

/-- **Keys on one seat only divide that seat's part.** Replace one ask by any number of asks with the
same sum under other keys of the same seat. Everybody else is dealt the same units, key by key, and
the seat's keys together get the same. -/
theorem splitting_on_a_seat_changes_nothing (lobbySeats : ℕ) (seat : K → Option S) (pot : ℕ)
    (before after parts : List (K × ℕ)) (k : K) (s : S) (own : seat k = some s) (same : ∀ r ∈ parts, seat r.1 = some s) :
    let whole := deal lobbySeats seat pot (before ++ [(k, total parts)] ++ after)
    let split := deal lobbySeats seat pot (before ++ parts ++ after)
    split.filter (fun r => seat r.1 ≠ some s) = whole.filter (fun r => seat r.1 ≠ some s) ∧
    total (split.filter fun r => seat r.1 = some s) = total (whole.filter fun r => seat r.1 = some s) := by
  intro whole split
  rcases Nat.eq_zero_or_pos (total parts) with zero | pos
  · have none : parts.filter (0 < ·.2) = [] := by
      rw [List.filter_eq_nil_iff]
      intro r hr
      have : r.2 ≤ total parts := List.single_le_sum (by simp) _ (List.mem_map_of_mem hr)
      simp; omega
    have : split = whole := by
      simp only [split, whole, deal, List.filter_append, none, zero]
      simp
    rw [this]; exact ⟨rfl, rfl⟩
  · obtain ⟨m, hm⟩ := place_append lobbySeats 0 seat (before.filter (0 < ·.2))
    have ne : parts.filter (0 < ·.2) ≠ [] := by
      intro e
      have := total_positive parts
      rw [e] at this
      simp [total] at this pos; omega
    have one : ([(k, total parts)] : List (K × ℕ)).filter (0 < ·.2) = [(k, total parts)] := by simp [pos]
    have rowsS : place lobbySeats seat 0 ((before ++ parts ++ after).filter (0 < ·.2))
        = place lobbySeats seat 0 (before.filter (0 < ·.2)) ++ (parts.filter (0 < ·.2)).map (fun r => (.seat s, r))
          ++ place lobbySeats seat m (after.filter (0 < ·.2)) := by
      rw [List.filter_append, List.filter_append, List.append_assoc, hm,
        place_seated fun r hr => same r (List.mem_filter.mp hr).1, List.append_assoc]
    have rowsW : place lobbySeats seat 0 ((before ++ [(k, total parts)] ++ after).filter (0 < ·.2))
        = place lobbySeats seat 0 (before.filter (0 < ·.2)) ++ [(.seat s, (k, total parts))]
          ++ place lobbySeats seat m (after.filter (0 < ·.2)) := by
      rw [List.filter_append, List.filter_append, one, List.append_assoc, hm,
        place_seated (s := s) (by simpa using own), List.append_assoc]
      rfl
    set rs := place lobbySeats seat 0 ((before ++ parts ++ after).filter (0 < ·.2)) with hrs
    set rw' := place lobbySeats seat 0 ((before ++ [(k, total parts)] ++ after).filter (0 < ·.2)) with hrw
    have n : names rs = names rw' := by
      rw [rowsS, rowsW]
      simp only [names, List.map_append, List.map_map]
      exact firsts_repeat _ _ _ _ (by simpa using ne) (by simp)
    have others : ∀ t, t ≠ .seat s → sitting rs t = sitting rw' t := by
      intro t ht
      rw [rowsS, rowsW]
      have gone : ((parts.filter (0 < ·.2)).map fun r => ((.seat s : Place S), r)).filter (·.1 = t) = [] := by
        rw [List.filter_eq_nil_iff]; intro r hr
        obtain ⟨x, _, rfl⟩ := List.mem_map.mp hr
        simpa using ht.symm
      simp only [sitting, List.filter_append, gone]
      simp [ht.symm]
    have sums : ∀ t, total (sitting rs t) = total (sitting rw' t) := by
      intro t
      by_cases e : t = .seat s
      · subst e
        rw [rowsS, rowsW]
        have all : ((parts.filter (0 < ·.2)).map fun r => ((.seat s : Place S), r)).filter (·.1 = .seat s)
            = (parts.filter (0 < ·.2)).map fun r => ((.seat s : Place S), r) := by
          rw [List.filter_eq_self]; intro r hr
          obtain ⟨x, _, rfl⟩ := List.mem_map.mp hr
          simp
        simp only [sitting, List.filter_append, all, List.map_append, total_append, List.map_map]
        have : (parts.filter (0 < ·.2)).map (Prod.snd ∘ fun r => ((.seat s : Place S), r)) = parts.filter (0 < ·.2) := by
          simp [Function.comp_def]
        rw [this, total_positive]
        simp [total]
      · rw [others t e]
    have parts' : (names rs).map (fun t => total (sitting rs t)) = (names rw').map fun t => total (sitting rw' t) := by
      rw [n]; exact List.map_congr_left fun t _ => sums t
    constructor
    · have parts'' := parts'
      rw [n] at parts''
      simp only [split, whole, deal, ← hrs, ← hrw, List.filter_flatMap, n]
      rw [parts'']
      refine List.flatMap_congr fun a ha => ?_
      by_cases e : a.1 = .seat s
      · have gone : ∀ rows, (∀ r ∈ rows, r.1 = .seat s ↔ seat r.2.1 = some s) →
            (handOut (sitting rows a.1) a.2).filter (fun r => seat r.1 ≠ some s) = [] := by
          intro rows hrows
          rw [List.filter_eq_nil_iff]
          intro r hr
          obtain ⟨x, hx, ex⟩ := handOut_keys hr
          simp only [sitting, List.mem_map, List.mem_filter, decide_eq_true_eq] at hx
          obtain ⟨y, ⟨hy, hy'⟩, rfl⟩ := hx
          simpa [← ex] using (hrows y hy).mp (hy'.trans e)
        rw [gone rs fun r hr => place_seat (hrs ▸ hr) s, gone rw' fun r hr => place_seat (hrw ▸ hr) s]
      · rw [others _ e]
    · have hs : .seat s ∈ names rw' := by
        rw [rowsW]; simp [names, mem_firsts]
      rw [seat_total lobbySeats seat pot _ s rs hrs (n ▸ hs), seat_total lobbySeats seat pot _ s rw' hrw hs, parts', n]

/-- Inside the lobby there is no such protection. One newcomer who wants four gets three beside one
other key, and one beside five others. -/
theorem the_lobby_can_be_crowded :
    deal 1 (fun _ => (none : Option ℕ)) 6 [((0 : ℕ), 4), (1, 3)] = [(0, 3), (1, 3)] ∧
    deal 1 (fun _ => (none : Option ℕ)) 6 [((0 : ℕ), 4), (1, 3), (2, 3), (3, 3), (4, 3), (5, 3)]
      = [(0, 1), (1, 1), (2, 1), (3, 1), (4, 1), (5, 1)] := by decide

end Deal

end Commons.Lanes
