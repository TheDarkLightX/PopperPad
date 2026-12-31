import Commons.Pay

/-!
# Seats at the table

`level`, `fill` and `deal` are the functions of those names in `seats.rs`, on natural numbers. Units are
dealt one per seat per pass, and whoever was served longest ago comes first. The seat counts, not the key.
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

/-- The loop after the level in `fill`: one more each, in the given order, until nothing is left. -/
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

/-- The places that somebody asks from. Whoever was served longest ago comes first. Places that waited
equally long stay in the order of their first key. `last t` tells when `t` was last served. -/
def names (last : Place S → ℕ) (rows : List (Place S × K × ℕ)) : List (Place S) :=
  (firsts (rows.map Prod.fst)).insertionSort fun a b => last a ≤ last b

theorem mem_names {last : Place S → ℕ} {rows : List (Place S × K × ℕ)} {t : Place S} : t ∈ names last rows ↔ ∃ r ∈ rows, r.1 = t := by
  simp [names, List.mem_insertionSort, mem_firsts]

theorem names_nodup (last : Place S → ℕ) (rows : List (Place S × K × ℕ)) : (names last rows).Nodup :=
  (List.perm_insertionSort _ _).nodup_iff.mpr (firsts_nodup _)

def sitting (rows : List (Place S × K × ℕ)) (t : Place S) : List (K × ℕ) := (rows.filter (·.1 = t)).map Prod.snd

/-- What one place was dealt goes round between its keys in the same way. -/
def handOut (keys : List (K × ℕ)) (part : ℕ) : List (K × ℕ) := (keys.map Prod.fst).zip (fill (keys.map Prod.snd) part)

/-- `deal` in `seats.rs`. `order` holds the keys with their asks, in the round's order. -/
def deal (lobbySeats : ℕ) (seat : K → Option S) (last : Place S → ℕ) (pot : ℕ) (order : List (K × ℕ)) : List (K × ℕ) :=
  let rows := place lobbySeats seat 0 (order.filter (0 < ·.2))
  ((names last rows).zip (fill ((names last rows).map fun t => total (sitting rows t)) pot)).flatMap fun (t, part) => handOut (sitting rows t) part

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

theorem total_positive (l : List (K × ℕ)) : total (l.filter (0 < ·.2)) = total l := by
  induction l with
  | nil => rfl
  | cons a rest ih =>
    unfold total at *
    by_cases c : 0 < a.2
    · simp [c, ih]
    · simp [c, ih]; omega

/-- **Within the pot, and nothing wasted**, for the whole deal with its lobby and shared seats. -/
theorem deal_total (lobbySeats : ℕ) (seat : K → Option S) (last : Place S → ℕ) (pot : ℕ) (order : List (K × ℕ)) :
    total (deal lobbySeats seat last pot order) = min pot (total order) := by
  unfold deal
  set rows := place lobbySeats seat 0 (order.filter (0 < ·.2)) with hr
  have sums : ((names last rows).map fun t => total (sitting rows t)).sum = total order := by
    rw [total_by_place rows (names last rows) (names_nodup _ _) fun r h => mem_names.mpr ⟨r, h, rfl⟩, hr, place_rows, total_positive]
  rw [total_flatMap, ← sums, ← fill_sum]
  have part : ∀ (l : List (Place S)) (parts : List ℕ), List.Forall₂ (fun t part => part ≤ total (sitting rows t)) l parts →
      ((l.zip parts).map fun a => total (handOut (sitting rows a.1) a.2)).sum = parts.sum := by
    intro l parts h
    induction h with
    | nil => rfl
    | cons le _ ih => simp [total_handOut _ _ le, ih]
  refine part _ _ (List.forall₂_iff_get.mpr ⟨by simp [fill_length], fun i h1 h2 => ?_⟩)
  have := fill_le_ask ((names last rows).map fun t => total (sitting rows t)) pot i (by simpa using h1)
  simpa using this

-- Only the keys on earned seat `s` are paid from its own place.
theorem deal_on_seat (lobbySeats : ℕ) (seat : K → Option S) (last : Place S → ℕ) (pot : ℕ) (order : List (K × ℕ)) (s : S)
    (rows) (hr : rows = place lobbySeats seat 0 (order.filter (0 < ·.2))) (here : .seat s ∈ names last rows) :
    (deal lobbySeats seat last pot order).filter (fun r => seat r.1 = some s)
      = handOut (sitting rows (.seat s)) ((fill ((names last rows).map fun t => total (sitting rows t)) pot).getD ((names last rows).idxOf (.seat s)) 0) := by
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
  exact pick _ _ (names_nodup _ _) (by simp [fill_length]) here

/-- A seat's keys together get exactly what `fill` deals to one ask of the sum of their asks. -/
theorem seat_total (lobbySeats : ℕ) (seat : K → Option S) (last : Place S → ℕ) (pot : ℕ) (order : List (K × ℕ)) (s : S)
    (rows) (hr : rows = place lobbySeats seat 0 (order.filter (0 < ·.2))) (here : .seat s ∈ names last rows) :
    total ((deal lobbySeats seat last pot order).filter fun r => seat r.1 = some s)
      = (fill ((names last rows).map fun t => total (sitting rows t)) pot).getD ((names last rows).idxOf (.seat s)) 0 := by
  rw [deal_on_seat lobbySeats seat last pot order s rows hr here]
  refine total_handOut _ _ ?_
  have lt := List.idxOf_lt_length_iff.mpr here
  rw [List.getD_eq_getElem _ _ (by simpa [fill_length] using lt)]
  have := fill_le_ask ((names last rows).map fun t => total (sitting rows t)) pot ((names last rows).idxOf (.seat s)) (by simpa using lt)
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
of earned seats and lobby seats. The number of keys, in the lobby or anywhere, does not appear. With more
seats than shards that part is zero, and `nobody_waits_for_ever` takes over. -/
theorem earned_seat_keeps_its_place (lobbySeats : ℕ) (pos : 0 < lobbySeats) (seat : K → Option S) (last : Place S → ℕ) (pot : ℕ)
    (order : List (K × ℕ)) (earned : Finset S) (known : ∀ r ∈ order, ∀ s, seat r.1 = some s → s ∈ earned) (s : S) :
    min (total (order.filter fun r => seat r.1 = some s)) (pot / (earned.card + lobbySeats))
      ≤ total ((deal lobbySeats seat last pot order).filter fun r => seat r.1 = some s) := by
  set rows := place lobbySeats seat 0 (order.filter (0 < ·.2)) with hr
  have wants : total (sitting rows (.seat s)) = total (order.filter fun r => seat r.1 = some s) := by
    rw [hr, sitting_seat, ← total_positive (order.filter fun r => seat r.1 = some s), List.filter_filter, List.filter_filter]
    congr 1
    refine List.filter_congr fun r _ => ?_
    simp [Bool.and_comm]
  by_cases here : .seat s ∈ names last rows
  · rw [seat_total lobbySeats seat last pot order s rows hr here, ← wants]
    have lt := List.idxOf_lt_length_iff.mpr here
    rw [List.getD_eq_getElem _ _ (by simpa [fill_length] using lt)]
    have kept := place_kept ((names last rows).map fun t => total (sitting rows t)) pot ((names last rows).idxOf (.seat s)) (by simpa using lt)
    simp only [List.getElem_map, List.length_map, List.getElem_idxOf] at kept
    refine le_trans (min_le_min_left _ (Nat.div_le_div_left ?_ (by omega))) kept
    have sub : (names last rows).toFinset ⊆ earned.map ⟨Place.seat, fun _ _ e => Place.seat.inj e⟩
        ∪ (Finset.range lobbySeats).map ⟨Place.lobby, fun _ _ e => Place.lobby.inj e⟩ := by
      intro t ht
      rw [List.mem_toFinset, mem_names] at ht
      obtain ⟨r, h, rfl⟩ := ht
      obtain ⟨m, low⟩ := place_lobby pos (hr ▸ h)
      have seated := place_seat (hr ▸ h)
      cases c : r.1 with
      | seat u => simp [known r.2 (List.mem_filter.mp m).1 u ((seated u).mp c)]
      | lobby i => simp [low i c]
    have := Finset.card_le_card sub
    rw [List.toFinset_card_of_nodup (names_nodup last rows)] at this
    refine this.trans ((Finset.card_union_le _ _).trans ?_)
    simp
  · have none : total (sitting rows (.seat s)) = 0 := by
      have : rows.filter (·.1 = .seat s) = [] := by
        rw [List.filter_eq_nil_iff]
        intro r h e
        exact here ((by simpa using e : r.1 = .seat s) ▸ mem_names.mpr ⟨r, h, rfl⟩)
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
theorem splitting_on_a_seat_changes_nothing (lobbySeats : ℕ) (seat : K → Option S) (last : Place S → ℕ) (pot : ℕ)
    (before after parts : List (K × ℕ)) (k : K) (s : S) (own : seat k = some s) (same : ∀ r ∈ parts, seat r.1 = some s) :
    let whole := deal lobbySeats seat last pot (before ++ [(k, total parts)] ++ after)
    let split := deal lobbySeats seat last pot (before ++ parts ++ after)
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
    have n : names last rs = names last rw' := by
      rw [rowsS, rowsW]
      simp only [names, List.map_append, List.map_map]
      rw [firsts_repeat _ _ (.seat s) _ (by simpa using ne) (by simp)]
      rfl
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
    have parts' : (names last rs).map (fun t => total (sitting rs t)) = (names last rw').map fun t => total (sitting rw' t) := by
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
    · have hs : .seat s ∈ names last rw' := by
        rw [rowsW]; exact mem_names.mpr ⟨(.seat s, (k, total parts)), by simp, rfl⟩
      rw [seat_total lobbySeats seat last pot _ s rs hrs (n ▸ hs), seat_total lobbySeats seat last pot _ s rw' hrw hs, parts', n]

/-- Inside the lobby there is no such protection. One newcomer who wants four gets three beside one
other key, and one beside five others. -/
theorem the_lobby_can_be_crowded :
    deal 1 (fun _ => (none : Option ℕ)) (fun _ => 0) 6 [((0 : ℕ), 4), (1, 3)] = [(0, 3), (1, 3)] ∧
    deal 1 (fun _ => (none : Option ℕ)) (fun _ => 0) 6 [((0 : ℕ), 4), (1, 3), (2, 3), (3, 3), (4, 3), (5, 3)]
      = [(0, 1), (1, 1), (2, 1), (3, 1), (4, 1), (5, 1)] := by decide

/-! ## Nobody waits for ever -/

/-- What the keys at a place get together. -/
def partOf (last : Place S → ℕ) (pot : ℕ) (rows : List (Place S × K × ℕ)) (t : Place S) : ℕ :=
  (fill ((names last rows).map fun t => total (sitting rows t)) pot).getD ((names last rows).idxOf t) 0

theorem topUp_first (asks : List ℕ) (left i : ℕ) (want : ∀ a ∈ asks, 0 < a) (h : i < asks.length) (early : i < left) :
    0 < (topUp 0 asks left).getD i 0 := by
  induction asks generalizing left i with
  | nil => simp at h
  | cons a rest ih =>
    have ha : 0 < a := want a (List.mem_cons_self ..)
    have : 0 < left ∧ 0 < a := ⟨by omega, ha⟩
    unfold topUp
    rw [if_pos this]
    cases i with
    | zero => simp
    | succ i =>
      have := ih (left - 1) i (fun x hx => want x (List.mem_cons_of_mem _ hx)) (by simpa using h) (by omega)
      simpa using this

/-- With `pot` units, the first `pot` asks in the order get something. -/
theorem first_are_served (asks : List ℕ) (pot i : ℕ) (want : ∀ a ∈ asks, 0 < a) (h : i < asks.length) (early : i < pot) :
    0 < (fill asks pot).getD i 0 := by
  by_cases z : level asks pot = 0
  · have none : dealt asks 0 = 0 := by simp [dealt]
    unfold fill
    rw [z, none]
    exact topUp_first asks _ i want h (by omega)
  · obtain ⟨j, hj⟩ := fill_form asks pot
    rw [List.getD_eq_getElem _ _ (by rw [fill_length]; exact h), hj i h]
    have := want _ (List.getElem_mem h)
    unfold upTo
    split_ifs <;> omega

theorem filter_is_front {T : Type*} (f : T → ℕ) (v : ℕ) (l : List T) (sorted : l.Pairwise fun a b => f a ≤ f b) :
    (l.filter fun t => f t ≤ v) <+: l := by
  induction l with
  | nil => simp
  | cons a rest ih =>
    rw [List.pairwise_cons] at sorted
    by_cases c : f a ≤ v
    · simpa [c] using ih sorted.2
    · have : rest.filter (fun t => f t ≤ v) = [] := by
        rw [List.filter_eq_nil_iff]
        intro b hb
        have := sorted.1 b hb
        simp; omega
      simp [c, this]

theorem names_sorted (last : Place S → ℕ) (rows : List (Place S × K × ℕ)) : (names last rows).Pairwise fun a b => last a ≤ last b := by
  haveI : Std.Total (fun a b : Place S => last a ≤ last b) := ⟨fun a b => le_total _ _⟩
  haveI : IsTrans (Place S) (fun a b => last a ≤ last b) := ⟨fun _ _ _ => le_trans⟩
  exact List.pairwise_insertionSort _ _

theorem sitting_positive {rows : List (Place S × K × ℕ)} (want : ∀ r ∈ rows, 0 < r.2.2) {t : Place S} {last : Place S → ℕ}
    (h : t ∈ names last rows) : 0 < total (sitting rows t) := by
  obtain ⟨r, hr, rfl⟩ := mem_names.mp h
  have : r.2 ∈ sitting rows r.1 := List.mem_map_of_mem (List.mem_filter.mpr ⟨hr, by simp⟩)
  exact lt_of_lt_of_le (want r hr) (List.single_le_sum (by simp) _ (List.mem_map_of_mem this))

/-- If `k` places on a page have waited since `v` or longer, `k` such places are served. -/
theorem longest_waiting_first (last : Place S → ℕ) (pot k v : ℕ) (rows : List (Place S × K × ℕ)) (want : ∀ r ∈ rows, 0 < r.2.2)
    (fits : k ≤ pot) (many : k ≤ ((names last rows).filter fun t => last t ≤ v).length) :
    ∃ d : Finset (Place S), d.card = k ∧ ∀ t ∈ d, t ∈ names last rows ∧ last t ≤ v ∧ 0 < partOf last pot rows t := by
  set l := names last rows with hl
  obtain ⟨more, front⟩ := filter_is_front last v l (names_sorted last rows)
  set old := l.filter fun t => last t ≤ v
  have nd : l.Nodup := names_nodup last rows
  have nd' : (old.take k).Nodup := (nd.filter _).sublist (List.take_sublist _ _)
  refine ⟨(old.take k).toFinset, by rw [List.toFinset_card_of_nodup nd', List.length_take]; omega, fun t ht => ?_⟩
  rw [List.mem_toFinset] at ht
  obtain ⟨i, hi, rfl⟩ := List.mem_iff_getElem.mp ht
  rw [List.length_take] at hi
  have hio : i < old.length := by omega
  have hil : i < l.length := by rw [← front, List.length_append]; omega
  have same : (old.take k)[i] = l[i] := by
    rw [List.getElem_take]
    simp only [← front, List.getElem_append_left hio]
  have mem := List.mem_filter.mp (List.mem_of_mem_take ht)
  refine ⟨mem.1, by simpa using mem.2, ?_⟩
  unfold partOf
  rw [← hl, same, nd.idxOf_getElem i hil]
  refine first_are_served _ pot i ?_ (by simpa using hil) (by omega)
  intro a ha
  obtain ⟨t, ht, rfl⟩ := List.mem_map.mp ha
  exact sitting_positive want ht

/-- Whoever is not served had `pot` others before them who waited at least as long. -/
theorem unserved_has_many_before (last : Place S → ℕ) (pot : ℕ) (rows : List (Place S × K × ℕ)) (want : ∀ r ∈ rows, 0 < r.2.2)
    (s : Place S) (here : s ∈ names last rows) (none : partOf last pot rows s = 0) :
    pot ≤ ((names last rows).filter fun t => last t ≤ last s).length := by
  set l := names last rows with hl
  have lt := List.idxOf_lt_length_iff.mpr here
  have late : pot ≤ l.idxOf s := by
    by_contra early
    have := first_are_served (l.map fun t => total (sitting rows t)) pot (l.idxOf s) (by
      intro a ha
      obtain ⟨t, ht, rfl⟩ := List.mem_map.mp ha
      exact sitting_positive want ht) (by simpa using lt) (by omega)
    unfold partOf at none
    rw [← hl] at none
    omega
  have front : (l.take (l.idxOf s)).filter (fun t => last t ≤ last s) = l.take (l.idxOf s) := by
    rw [List.filter_eq_self]
    intro t ht
    obtain ⟨i, hi, rfl⟩ := List.mem_iff_getElem.mp ht
    have hi' : i < l.idxOf s := by rw [List.length_take] at hi; exact lt_of_lt_of_le hi (min_le_left _ _)
    have := List.pairwise_iff_getElem.mp (names_sorted last rows) i (l.idxOf s) (hi'.trans lt) lt hi'
    simp only [← hl, List.getElem_idxOf] at this
    simpa using this
  calc pot ≤ (l.take (l.idxOf s)).length := by rw [List.length_take]; omega
    _ = ((l.take (l.idxOf s)).filter fun t => last t ≤ last s).length := by rw [front]
    _ ≤ _ := ((List.take_sublist _ _).filter _).length_le

/-- `History::served`: for each place the number of the last round, counted from 1, in which it got work.
A place that got none yet waits from the round before its first request. -/
abbrev Served (S : Type*) := Place S → Option ℕ

/-- `History::last`. -/
def lastAt (served : Served S) (n : ℕ) (t : Place S) : ℕ := (served t).getD n

/-- `History::dealt`, when there are free shards for everything that is granted. -/
def after (served : Served S) (n pot : ℕ) (page : List (Place S × K × ℕ)) : Served S := fun t =>
  if ∃ r ∈ page, r.1 = t then
    if 0 < partOf (lastAt served n) pot page t then some (n + 1) else some (lastAt served n t)
  else served t

/-- What is remembered before round `n`. `pages n` holds who takes part in round `n`, from which place, and
how much they ask for. All of it can be chosen by people who want to keep somebody waiting. -/
def history (pot : ℕ) (pages : ℕ → List (Place S × K × ℕ)) : ℕ → Served S
  | 0 => fun _ => none
  | n + 1 => after (history pot pages n) n pot (pages n)

/-- The places that took part before round `n`. -/
def known (pages : ℕ → List (Place S × K × ℕ)) (n : ℕ) : Finset (Place S) :=
  (Finset.range n).biUnion fun i => ((pages i).map Prod.fst).toFinset

theorem history_known (pot : ℕ) (pages : ℕ → List (Place S × K × ℕ)) (n : ℕ) (t : Place S) :
    (∃ u, history pot pages n t = some u) → t ∈ known pages n := by
  induction n with
  | zero => rintro ⟨u, h⟩; simp [history] at h
  | succ n ih =>
    rintro ⟨u, h⟩
    simp only [known, Finset.mem_biUnion, Finset.mem_range, List.mem_toFinset, List.mem_map] at ih ⊢
    unfold history after at h
    split_ifs at h with c
    · obtain ⟨r, hr, e⟩ := c; exact ⟨n, by omega, r, hr, e⟩
    · obtain ⟨r, hr, e⟩ := c; exact ⟨n, by omega, r, hr, e⟩
    · obtain ⟨i, hi, rest⟩ := ih ⟨u, h⟩; exact ⟨i, by omega, rest⟩

theorem history_le (pot : ℕ) (pages : ℕ → List (Place S × K × ℕ)) (n : ℕ) (t : Place S) (u : ℕ) (h : history pot pages n t = some u) :
    u ≤ n := by
  induction n generalizing u with
  | zero => simp [history] at h
  | succ n ih =>
    unfold history after at h
    split_ifs at h with c
    · simp at h; omega
    · simp only [Option.some.injEq, lastAt] at h
      cases e : history pot pages n t with
      | none => rw [e] at h; simp at h; omega
      | some w => rw [e] at h; have := ih w e; simp at h; omega
    · have := ih u h; omega

-- Somebody who first asked after round `r` never counts as waiting since `r` or longer.
theorem history_old (pot : ℕ) (pages : ℕ → List (Place S × K × ℕ)) (r n : ℕ) (later : r < n) (t : Place S) (u : ℕ)
    (h : history pot pages n t = some u) (old : u ≤ r) : t ∈ known pages (r + 1) := by
  induction n, later using Nat.le_induction generalizing u with
  | base => exact history_known pot pages _ t ⟨u, h⟩
  | succ n le ih =>
    unfold history after at h
    split_ifs at h with c
    · simp at h; omega
    · simp only [Option.some.injEq, lastAt] at h
      cases e : history pot pages n t with
      | none => rw [e] at h; simp at h; omega
      | some w => rw [e] at h; simp at h; exact ih w e (by omega)
    · exact ih u h old

/-- **Nobody waits for ever.** `s` takes part in round `r`. Count the places that have taken part by then.
If `rounds` times `k` is at least that number, `s` is served in one of the next `rounds` rounds, `r`
included. Places that come later do not count, and neither does what anybody asks for or in which order
they stand. `k` is the number of shards in a round.

`s` need not even get onto every page: a page that is full of others who have waited at least as long
serves those, and that brings `s` nearer too. Then `k` is the smaller of the shards and the places. -/
theorem nobody_waits_for_ever (pot k r rounds : ℕ) (fits : k ≤ pot) (pages : ℕ → List (Place S × K × ℕ))
    (want : ∀ n, ∀ x ∈ pages n, 0 < x.2.2) (s : Place S) (first : ∃ x ∈ pages r, x.1 = s)
    (stays : ∀ n, r < n → n < r + rounds → (∃ x ∈ pages n, x.1 = s) ∨
      k ≤ ((names (lastAt (history pot pages n) n) (pages n)).filter fun t =>
        lastAt (history pot pages n) n t ≤ lastAt (history pot pages n) n s).length)
    (enough : (known pages (r + 1)).card ≤ rounds * k) :
    ∃ n, r ≤ n ∧ n < r + rounds ∧ 0 < partOf (lastAt (history pot pages n) n) pot (pages n) s := by
  by_contra never
  push Not at never
  set v := lastAt (history pot pages r) r s with hv
  have vr : v ≤ r := by
    rw [hv]; unfold lastAt
    cases e : history pot pages r s with
    | none => simp
    | some u => simpa using history_le pot pages r s u e
  have sk : s ∈ known pages (r + 1) := by
    obtain ⟨x, hx, e⟩ := first
    simp only [known, Finset.mem_biUnion, Finset.mem_range, List.mem_toFinset, List.mem_map]
    exact ⟨r, by omega, x, hx, e⟩
  -- One more round without `s`: it still waits since `v`, and `k` others who did no longer do.
  have round : ∀ n, r ≤ n → n < r + rounds → lastAt (history pot pages n) n s = v →
      history pot pages (n + 1) s = some v ∨ (n ≠ r ∧ history pot pages (n + 1) s = history pot pages n s) := by
    intro n h1 h2 h3
    have zero := Nat.le_zero.mp (never n h1 h2)
    by_cases c : ∃ x ∈ pages n, x.1 = s
    · left; show after _ _ _ _ s = _
      unfold after
      rw [if_pos c, if_neg (by omega), h3]
    · right
      refine ⟨fun e => c (e ▸ first), ?_⟩
      show after _ _ _ _ s = _
      unfold after
      rw [if_neg c]
  have waits : ∀ j, 1 ≤ j → j ≤ rounds → history pot pages (r + j) s = some v := by
    intro j one
    induction j, one using Nat.le_induction with
    | base =>
      intro h
      rcases round r le_rfl (by omega) rfl with a | a
      · exact a
      · exact absurd rfl a.1
    | succ j le ih =>
      intro h
      have now := ih (by omega)
      rcases round (r + j) (by omega) (by omega) (by simp [lastAt, now]) with a | a
      · exact a
      · rw [← now]; exact a.2
  have served : ∀ n, r ≤ n → n < r + rounds → lastAt (history pot pages n) n s = v →
      ∃ d : Finset (Place S), d.card = k ∧ ∀ t ∈ d, (∃ x ∈ pages n, x.1 = t) ∧ lastAt (history pot pages n) n t ≤ v ∧ t ≠ s ∧
        history pot pages (n + 1) t = some (n + 1) := by
    intro n h1 h2 h3
    have zero := Nat.le_zero.mp (never n h1 h2)
    have many : k ≤ ((names (lastAt (history pot pages n) n) (pages n)).filter fun t =>
        lastAt (history pot pages n) n t ≤ v).length := by
      by_cases c : ∃ x ∈ pages n, x.1 = s
      · have := unserved_has_many_before _ pot (pages n) (want n) s (mem_names.mpr c) zero
        rw [h3] at this; omega
      · rcases Nat.eq_or_lt_of_le h1 with e | e
        · exact absurd (e ▸ first) c
        · have := (stays n e h2).resolve_left c
          rwa [h3] at this
    obtain ⟨d, card, all⟩ := longest_waiting_first _ pot k v (pages n) (want n) fits many
    refine ⟨d, card, fun t ht => ?_⟩
    obtain ⟨a, b, c⟩ := all t ht
    have a' := mem_names.mp a
    refine ⟨a', b, fun e => by rw [e] at c; omega, ?_⟩
    show after _ _ _ _ t = _
    unfold after
    rw [if_pos a', if_pos c]
  let ahead : ℕ → Finset (Place S) := fun j => (known pages (r + 1)).filter fun t =>
    t ≠ s ∧ ∃ u ≤ v, history pot pages (r + j) t = some u
  have count : ∀ j, 1 ≤ j → j ≤ rounds → (ahead j).card + j * k + 1 ≤ (known pages (r + 1)).card := by
    intro j one
    induction j, one using Nat.le_induction with
    | base =>
      intro h
      obtain ⟨d, card, all⟩ := served r le_rfl (by omega) rfl
      have apart : Disjoint (ahead 1) d := by
        rw [Finset.disjoint_left]
        intro t ht hd
        obtain ⟨_, _, u, hu, e⟩ := Finset.mem_filter.mp ht
        rw [(all t hd).2.2.2] at e
        simp at e; omega
      have out : s ∉ ahead 1 ∪ d := by
        rw [Finset.mem_union]
        rintro (a | a)
        · exact (Finset.mem_filter.mp a).2.1 rfl
        · exact (all s a).2.2.1 rfl
      have sub : insert s (ahead 1 ∪ d) ⊆ known pages (r + 1) := by
        intro t ht
        rcases Finset.mem_insert.mp ht with rfl | a
        · exact sk
        · rcases Finset.mem_union.mp a with a | a
          · exact (Finset.mem_filter.mp a).1
          · exact history_known pot pages (r + 1) t ⟨_, (all t a).2.2.2⟩
      have := Finset.card_le_card sub
      rw [Finset.card_insert_of_notMem out, Finset.card_union_of_disjoint apart, card] at this
      omega
    | succ j le ih =>
      intro h
      have before := ih (by omega)
      have now := waits j le (by omega)
      obtain ⟨d, card, all⟩ := served (r + j) (by omega) (by omega) (by simp [lastAt, now])
      have inside : d ⊆ ahead j := by
        intro t ht
        obtain ⟨_, b, c, _⟩ := all t ht
        unfold lastAt at b
        cases e : history pot pages (r + j) t with
        | none => rw [e] at b; simp at b; omega
        | some u =>
          rw [e] at b
          simp only [Option.getD_some] at b
          exact Finset.mem_filter.mpr ⟨history_old pot pages r (r + j) (by omega) t u e (by omega), c, u, b, e⟩
      have shrink : ahead (j + 1) ⊆ ahead j \ d := by
        intro t ht
        obtain ⟨a, b, u, hu, e⟩ := Finset.mem_filter.mp ht
        have notd : t ∉ d := fun hd => by
          have := (all t hd).2.2.2
          rw [show r + (j + 1) = r + j + 1 from rfl, this] at e
          simp at e; omega
        refine Finset.mem_sdiff.mpr ⟨Finset.mem_filter.mpr ⟨a, b, ?_⟩, notd⟩
        have e' : after (history pot pages (r + j)) (r + j) pot (pages (r + j)) t = some u := e
        unfold after at e'
        split_ifs at e' with c1 c2
        · simp at e'; omega
        · unfold lastAt at e'
          cases e2 : history pot pages (r + j) t with
          | none => rw [e2] at e'; simp at e'; omega
          | some w => rw [e2] at e'; simp at e'; exact ⟨w, by omega, rfl⟩
        · exact ⟨u, hu, e'⟩
      have := Finset.card_le_card shrink
      rw [Finset.card_sdiff_of_subset inside, card] at this
      have := Finset.card_le_card inside
      rw [Nat.succ_mul]
      omega
  rcases Nat.eq_zero_or_pos rounds with z | z
  · subst z
    have := Finset.card_pos.mpr ⟨s, sk⟩
    omega
  · have := count rounds z le_rfl
    omega

/-- In the words of a player: with `n` seats and `pot` shards in a round, whoever keeps asking is served at
least once in every `n / pot` rounds, rounded up. -/
theorem a_turn_in_every_cycle (pot r : ℕ) (pos : 0 < pot) (pages : ℕ → List (Place S × K × ℕ)) (want : ∀ n, ∀ x ∈ pages n, 0 < x.2.2)
    (s : Place S) (asks : ∀ n, r ≤ n → ∃ x ∈ pages n, x.1 = s) :
    ∃ n, r ≤ n ∧ n < r + ((known pages (r + 1)).card + pot - 1) / pot ∧
      0 < partOf (lastAt (history pot pages n) n) pot (pages n) s := by
  refine nobody_waits_for_ever pot pot r _ le_rfl pages want s (asks r le_rfl) (fun n h _ => Or.inl (asks n h.le)) ?_
  have a := Nat.div_add_mod ((known pages (r + 1)).card + pot - 1) pot
  have b := Nat.mod_lt ((known pages (r + 1)).card + pot - 1) pos
  rw [Nat.mul_comm] at a
  omega

omit [DecidableEq S] in
/-- When a page is full. `queue` in `seats.rs` puts the people with a seat in a row: each seat brings its first
person before any seat brings a second, and between them the seat that was served longest ago goes first.
The page takes the first `room` of them. A seat that brings somebody and has nobody among those is behind
`room` other seats that have waited at least as long. -/
theorem left_out_behind_others (last : Place S → ℕ) (queue : List (ℕ × Place S)) (room : ℕ)
    (sorted : queue.Pairwise fun a b => a.1 < b.1 ∨ a.1 = b.1 ∧ last a.2 ≤ last b.2) (once : queue.Nodup) (s : Place S)
    (here : (0, s) ∈ queue) (out : ∀ a ∈ queue.take room, a.2 ≠ s) :
    ((queue.take room).map Prod.snd).Nodup ∧ ((queue.take room).map Prod.snd).length = room ∧
      ∀ t ∈ (queue.take room).map Prod.snd, last t ≤ last s := by
  obtain ⟨i, hi, e⟩ := List.mem_iff_getElem.mp here
  have late : room ≤ i := by
    by_contra early
    refine out (0, s) ?_ rfl
    rw [← e]
    exact List.mem_iff_getElem.mpr ⟨i, by rw [List.length_take]; omega, List.getElem_take ..⟩
  have before : ∀ a ∈ queue.take room, a.1 = 0 ∧ last a.2 ≤ last s := by
    intro a ha
    obtain ⟨j, hj, rfl⟩ := List.mem_iff_getElem.mp ha
    rw [List.length_take] at hj
    have := List.pairwise_iff_getElem.mp sorted j i (by omega) hi (by omega)
    rw [e] at this
    rw [List.getElem_take]
    rcases this with a | a
    · exact absurd a (Nat.not_lt_zero _)
    · exact a
  refine ⟨?_, by rw [List.length_map, List.length_take]; omega, fun t ht => ?_⟩
  · refine (once.sublist (List.take_sublist _ _)).map_on fun a ha b hb same => ?_
    exact Prod.ext ((before a ha).1.trans (before b hb).1.symm) same
  · obtain ⟨a, ha, rfl⟩ := List.mem_map.mp ht
    exact (before a ha).2

/-- **Nobody waits for ever, even when pages are full.** Now `s` only has to bring somebody to every round.
Whoever is in the front of the queue is on the page, and `k` is at most the number of shards and at most the
number of people with a seat that fit on a page. -/
theorem nobody_waits_for_ever_on_full_pages (pot room k r rounds : ℕ) (fits : k ≤ pot) (fits' : k ≤ room)
    (pages : ℕ → List (Place S × K × ℕ)) (want : ∀ n, ∀ x ∈ pages n, 0 < x.2.2) (s : Place S) (first : ∃ x ∈ pages r, x.1 = s)
    (queue : ℕ → List (ℕ × Place S)) (once : ∀ n, (queue n).Nodup) (comes : ∀ n, (0, s) ∈ queue n)
    (sorted : ∀ n, (queue n).Pairwise fun a b =>
      a.1 < b.1 ∨ a.1 = b.1 ∧ lastAt (history pot pages n) n a.2 ≤ lastAt (history pot pages n) n b.2)
    (front : ∀ n, ∀ a ∈ (queue n).take room, ∃ x ∈ pages n, x.1 = a.2)
    (enough : (known pages (r + 1)).card ≤ rounds * k) :
    ∃ n, r ≤ n ∧ n < r + rounds ∧ 0 < partOf (lastAt (history pot pages n) n) pot (pages n) s := by
  refine nobody_waits_for_ever pot k r rounds fits pages want s first (fun n _ _ => ?_) enough
  by_cases on : ∃ a ∈ (queue n).take room, a.2 = s
  · obtain ⟨a, ha, rfl⟩ := on
    exact Or.inl (front n a ha)
  · push Not at on
    obtain ⟨nd, len, old⟩ := left_out_behind_others _ (queue n) room (sorted n) (once n) s (comes n) on
    right
    refine fits'.trans (len ▸ List.Subperm.length_le (nd.subperm fun t ht => ?_))
    refine List.mem_filter.mpr ⟨mem_names.mpr ?_, by simpa using old t ht⟩
    obtain ⟨a, ha, rfl⟩ := List.mem_map.mp ht
    exact front n a ha

/-- **Somebody who never got onto a page can be kept out for ever.** Only people on a page are remembered. With
twice as many known seats as there is room for, here two for one place, the two take turns, and from round 2
on whoever's turn it is has waited strictly longer than the newcomer, seat 2, who asks every time. -/
theorem a_full_house_can_keep_a_newcomer_out (n : ℕ) (later : 2 ≤ n) :
    let pages : ℕ → List (Place ℕ × ℕ × ℕ) := fun n => [(.seat (n % 2), 0, 1)]
    lastAt (history 1 pages n) n (.seat (n % 2)) < lastAt (history 1 pages n) n (.seat 2) := by
  intro pages
  have served : ∀ n t, after (history 1 pages n) n 1 (pages n) t = if t = .seat (n % 2) then some (n + 1) else history 1 pages n t := by
    intro n t
    unfold after
    by_cases c : t = .seat (n % 2)
    · have here : ∃ r ∈ pages n, r.1 = t := ⟨(.seat (n % 2), 0, 1), by simp [pages], c.symm⟩
      have some : 0 < partOf (lastAt (history 1 pages n) n) 1 (pages n) t := by
        subst c
        simp [partOf, names, pages, firsts, sitting, total, fill, level, levelFrom, dealt, topUp]
      rw [if_pos here, if_pos some, if_pos c]
    · have away : ¬ ∃ r ∈ pages n, r.1 = t := by
        rintro ⟨r, hr, e⟩
        simp only [pages, List.mem_singleton] at hr
        exact c (by rw [← e, hr])
      rw [if_neg away, if_neg c]
  have state : ∀ n, 2 ≤ n → history 1 pages n (.seat (n % 2)) = some (n - 1) ∧ history 1 pages n (.seat ((n + 1) % 2)) = some n ∧
      history 1 pages n (.seat 2) = none := by
    intro n h
    induction n, h using Nat.le_induction with
    | base =>
      have one : ∀ t, history 1 pages 1 t = if t = .seat 0 then some 1 else none := served 0
      have two : ∀ t, history 1 pages 2 t = if t = .seat 1 then some 2 else history 1 pages 1 t := served 1
      simp [one, two]
    | succ n h ih =>
      obtain ⟨a, b, c⟩ := ih
      have turn : (n + 1 + 1) % 2 = n % 2 := by omega
      have other : (n + 1) % 2 ≠ n % 2 := by omega
      have two : 2 ≠ n % 2 := by omega
      have step : ∀ t, history 1 pages (n + 1) t = if t = .seat (n % 2) then some (n + 1) else history 1 pages n t := served n
      simp only [step, turn]
      refine ⟨by simp [other, b], by simp, by simp [two, c]⟩
  obtain ⟨a, _, c⟩ := state n later
  simp only [lastAt, a, c, Option.getD_some, Option.getD_none]
  omega

/-- The bound is exact. Three seats, one shard, everybody asks every time: the third is served in the third
round and not before. -/
theorem the_wait_can_be_that_long :
    let page : List (Place ℕ × ℕ × ℕ) := [(.seat 0, 0, 5), (.seat 1, 1, 5), (.seat 2, 2, 5)]
    let got := fun n => partOf (lastAt (history 1 (fun _ => page) n) n) 1 page (.seat 2)
    got 0 = 0 ∧ got 1 = 0 ∧ got 2 = 1 := by decide

/-- Without a memory somebody can wait for ever: if the order alone decides and always puts the same seat
last, it never gets anything. -/
theorem order_alone_can_starve :
    partOf (fun _ => 0) 1 [((.seat 0 : Place ℕ), 0, 5), (.seat 1, 1, 5)] (.seat 1) = 0 := by decide

end Deal

end Commons.Lanes
