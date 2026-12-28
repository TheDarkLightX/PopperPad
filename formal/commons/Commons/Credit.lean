import Mathlib

/-!
# Promises that can be passed on

One issuer's promises, as in `core/credit.py`. Every holder's feed lists what they gave away, in
order. An item counts only while what is known to have come in covers it, and the first item that is
not covered holds back everything after it. `accepted` is the smallest outcome that is closed under
this rule, which is what `_cover` computes.
-/
namespace Commons.Credit
open Finset

/-- Something a holder gives away: `hold` is set aside at once, `moves` of it has gone to `dest`.
`none` is the issuer: the promise was kept, handed back or cancelled in a circle. -/
structure Out (H : Type*) where
  dest : Option H
  hold : ℕ
  moves : ℕ

/-- What one reader knows: the promises the issuer made to each holder, and each holder's items. -/
structure Known (H : Type*) where
  issued : H → ℕ
  row : H → List (Out H)

section Rule
variable {H : Type*} [Fintype H] [DecidableEq H]

/-- How many items from the front are covered by `got`. -/
def covered : List (Out H) → ℕ → ℕ
  | [], _ => 0
  | o :: rest, got => if o.hold ≤ got then covered rest (got - o.hold) + 1 else 0

def into (h : H) (l : List (Out H)) : ℕ := ((l.filter fun o => o.dest = some h).map Out.moves).sum

/-- What has come in for `h` when the first `v g` items of every holder `g` are accepted. -/
def income (k : Known H) (v : H → ℕ) (h : H) : ℕ := k.issued h + ∑ g, into h ((k.row g).take (v g))

def step (k : Known H) (v : H → ℕ) (h : H) : ℕ := covered (k.row h) (income k v h)

/-- Start with nothing accepted and apply the rule once for every item there is. -/
def accepted (k : Known H) : H → ℕ := (step k)^[∑ h, (k.row h).length] fun _ => 0

/-! ## The rule is monotone -/

/-- One reader's row of items against a better informed reader's: the same items first, of which more
may have been delivered and less may still be set aside, and then perhaps some more items. -/
inductive Learned : List (Out H) → List (Out H) → Prop
  | nothing (later) : Learned [] later
  | item {o o' : Out H} {rest rest'} (dest : o.dest = o'.dest) (hold : o'.hold ≤ o.hold) (moves : o.moves ≤ o'.moves)
      (more : Learned rest rest') : Learned (o :: rest) (o' :: rest')

/-- `later` knows everything `now` knows. -/
def Extends (now later : Known H) : Prop :=
  (∀ h, now.issued h ≤ later.issued h) ∧ ∀ h, Learned (now.row h) (later.row h)

omit [Fintype H] [DecidableEq H] in
theorem covered_mono {r r' : List (Out H)} (l : Learned r r') {got got' : ℕ} (h : got ≤ got') : covered r got ≤ covered r' got' := by
  induction l generalizing got got' with
  | nothing => simp [covered]
  | item _ hold _ _ ih =>
    unfold covered
    split_ifs with a b
    · exact Nat.succ_le_succ (ih (by omega))
    · omega
    · exact Nat.zero_le _
    · exact le_rfl

omit [Fintype H] in
theorem into_mono (h : H) {r r' : List (Out H)} (l : Learned r r') {n n' : ℕ} (le : n ≤ n') : into h (r.take n) ≤ into h (r'.take n') := by
  induction l generalizing n n' with
  | nothing => simp [into]
  | item dest _ moves _ ih =>
    cases n with
    | zero => simp [into]
    | succ n =>
      obtain ⟨m, rfl⟩ : ∃ m, n' = m + 1 := ⟨n' - 1, by omega⟩
      have := ih (n := n) (n' := m) (by omega)
      unfold into at *
      simp only [List.take_succ_cons, List.filter_cons, ← dest]
      split_ifs
      · simp only [List.map_cons, List.sum_cons]; omega
      · exact this

theorem step_mono {k k' : Known H} (e : Extends k k') {v v' : H → ℕ} (le : v ≤ v') : step k v ≤ step k' v' :=
  fun h => covered_mono (e.2 h) (Nat.add_le_add (e.1 h) (Finset.sum_le_sum fun g _ => into_mono h (e.2 g) (le g)))

omit [Fintype H] [DecidableEq H] in
theorem learned_self (r : List (Out H)) : Learned r r := by
  induction r with
  | nil => exact .nothing _
  | cons o rest ih => exact .item rfl le_rfl le_rfl ih

omit [Fintype H] [DecidableEq H] in
theorem covered_le (r : List (Out H)) (got : ℕ) : covered r got ≤ r.length := by
  induction r generalizing got with
  | nil => simp [covered]
  | cons o rest ih =>
    unfold covered
    split_ifs
    · exact Nat.succ_le_succ (ih _)
    · exact Nat.zero_le _

/-- The number of rounds in `accepted` is enough: nothing changes after it. -/
theorem accepted_is_settled (k : Known H) : step k (accepted k) = accepted k := by
  set x : ℕ → H → ℕ := fun n => (step k)^[n] fun _ => 0 with hx
  have next : ∀ n, x (n + 1) = step k (x n) := fun n => Function.iterate_succ_apply' _ _ _
  have up : ∀ n, x n ≤ x (n + 1) := by
    intro n
    induction n with
    | zero => intro h; exact Nat.zero_le _
    | succ n ih => rw [next, next (n + 1)]; exact step_mono ⟨fun _ => le_rfl, fun h => learned_self _⟩ ih
  have grow : ∀ n, x (n + 1) = x n ∨ n + 1 ≤ ∑ h, x (n + 1) h := by
    intro n
    induction n with
    | zero =>
      by_cases c : x 1 = x 0
      · exact Or.inl c
      · right
        obtain ⟨h, hh⟩ := Function.ne_iff.mp c
        have : 0 < x 1 h := lt_of_le_of_ne (Nat.zero_le _) (Ne.symm hh)
        exact le_trans this (Finset.single_le_sum (f := x 1) (fun _ _ => Nat.zero_le _) (Finset.mem_univ h))
    | succ n ih =>
      rcases ih with same | more
      · left; rw [next (n + 1), same]; exact (next n).symm.trans same
      · by_cases c : x (n + 1 + 1) = x (n + 1)
        · exact Or.inl c
        · right
          obtain ⟨h, hh⟩ := Function.ne_iff.mp c
          have := Finset.sum_lt_sum (fun g _ => up (n + 1) g) ⟨h, Finset.mem_univ h, lt_of_le_of_ne (up (n + 1) h) (Ne.symm hh)⟩
          omega
  have cap : ∀ n, ∑ h, x (n + 1) h ≤ ∑ h, (k.row h).length :=
    fun n => Finset.sum_le_sum fun h _ => by rw [next]; exact covered_le _ _
  have last := grow (∑ h, (k.row h).length)
  have := cap (∑ h, (k.row h).length)
  show step k (x _) = x _
  rw [← next]
  rcases last with e | e
  · exact e
  · omega

/-- Whatever else is closed under the rule accepts at least as much, so `accepted` leaves out exactly
the items that nothing ever covered. -/
theorem accepted_is_least (k : Known H) (v : H → ℕ) (closed : step k v ≤ v) : accepted k ≤ v := by
  have : ∀ n, (step k)^[n] (fun _ => 0) ≤ v := by
    intro n
    induction n with
    | zero => intro h; exact Nat.zero_le _
    | succ n ih =>
      rw [Function.iterate_succ_apply']
      exact (step_mono ⟨fun _ => le_rfl, fun h => learned_self _⟩ ih).trans closed
  exact this _

/-- **News only adds.** What one reader accepts, every reader who knows more accepts too. -/
theorem news_only_adds {now later : Known H} (e : Extends now later) (h : H) : accepted now h ≤ accepted later h :=
  accepted_is_least now (accepted later) ((step_mono e le_rfl).trans (accepted_is_settled later).le) h

/-! ## Nothing is made up and nothing is lost -/

omit [Fintype H] [DecidableEq H] in
theorem covered_fits (r : List (Out H)) (got : ℕ) : ((r.take (covered r got)).map Out.hold).sum ≤ got := by
  induction r generalizing got with
  | nil => simp
  | cons o rest ih =>
    unfold covered
    split_ifs with c
    · have := ih (got - o.hold)
      simp only [List.take_succ_cons, List.map_cons, List.sum_cons]; omega
    · simp

/-- What holder `h` has given away in the first `v h` items. -/
def gone (k : Known H) (v : H → ℕ) (h : H) : ℕ := (((k.row h).take (v h)).map Out.moves).sum

/-- The part of it that went back to the issuer. -/
def back (k : Known H) (v : H → ℕ) (h : H) : ℕ :=
  ((((k.row h).take (v h)).filter fun o => o.dest = none).map Out.moves).sum

/-- `owes` in `core/credit.py`: what the issuer still owes `h`. -/
def balance (k : Known H) (v : H → ℕ) (h : H) : ℕ := income k v h - gone k v h

/-- Nobody gives away more than came in, so the subtraction in `balance` is a real one. -/
theorem gone_le_income (k : Known H) (ok : ∀ h, ∀ o ∈ k.row h, o.moves ≤ o.hold) (h : H) :
    gone k (accepted k) h ≤ income k (accepted k) h := by
  have fits := covered_fits (k.row h) (income k (accepted k) h)
  have same : covered (k.row h) (income k (accepted k) h) = accepted k h := congrFun (accepted_is_settled k) h
  rw [same] at fits
  exact (List.sum_le_sum fun o ho => ok h o (List.mem_of_mem_take ho)).trans fits

/-- **Conservation.** Everything the issuer ever promised is either still owed to somebody or has come
back. Passing promises on changes who holds them and nothing else. -/
theorem conservation (k : Known H) (ok : ∀ h, ∀ o ∈ k.row h, o.moves ≤ o.hold) :
    ∑ h, balance k (accepted k) h + ∑ h, back k (accepted k) h = ∑ h, k.issued h := by
  have split : ∀ l : List (Out H), (l.map Out.moves).sum = ∑ h, into h l + ((l.filter fun o => o.dest = none).map Out.moves).sum := by
    intro l
    induction l with
    | nil => simp [into]
    | cons o rest ih =>
      have one : ∑ h, into h (o :: rest) = (if o.dest = none then 0 else o.moves) + ∑ h, into h rest := by
        have : ∀ h, into h (o :: rest) = (if o.dest = some h then o.moves else 0) + into h rest := by
          intro h; by_cases c : o.dest = some h <;> simp [into, c]
        simp only [this, Finset.sum_add_distrib]
        congr 1
        cases c : o.dest with
        | none => simp
        | some g => simp
      rw [one, List.map_cons, List.sum_cons, ih]
      by_cases c : o.dest = none <;> simp [c] <;> omega
  have total : ∑ h, income k (accepted k) h = ∑ h, k.issued h + ∑ g, ∑ h, into h ((k.row g).take (accepted k g)) := by
    unfold income
    rw [Finset.sum_add_distrib, Finset.sum_comm]
  have all : ∑ h, gone k (accepted k) h = ∑ g, ∑ h, into h ((k.row g).take (accepted k g)) + ∑ h, back k (accepted k) h := by
    rw [← Finset.sum_add_distrib]
    exact Finset.sum_congr rfl fun h _ => split _
  have rest : ∑ h, balance k (accepted k) h + ∑ h, gone k (accepted k) h = ∑ h, income k (accepted k) h := by
    rw [← Finset.sum_add_distrib]
    exact Finset.sum_congr rfl fun h _ => Nat.sub_add_cancel (gone_le_income k ok h)
  omega

/-! ## Why the rule is this one -/

/-- The rule that looks kinder: leave out an item that is not covered and take the next one. -/
def skipping : List (Out H) → ℕ → List Bool
  | [], _ => []
  | o :: rest, got => if o.hold ≤ got then true :: skipping rest (got - o.hold) else false :: skipping rest got

/-- **Skipping is not monotone.** Somebody gave away five and then three. A reader who knows of three
accepts the second gift. News of two more makes the same reader refuse it. -/
theorem skipping_takes_back :
    let gifts : List (Out (Fin 2)) := [⟨some 0, 5, 5⟩, ⟨some 1, 3, 3⟩]
    skipping gifts 3 = [false, true] ∧ skipping gifts 5 = [true, false] := by decide

/-- Two people who were never promised anything pay each other five. -/
def ring : Known (Fin 2) := ⟨fun _ => 0, fun h => [⟨some (1 - h), 5, 5⟩]⟩

/-- **The smallest outcome matters.** Accepting both payments of the ring satisfies the rule as well,
each covering the other, although nothing was ever issued. `accepted` takes neither. -/
theorem a_ring_makes_nothing : step ring (fun _ => 1) = (fun _ => 1) ∧ accepted ring = fun _ => 0 := by
  constructor <;> decide

/-- An item must set aside all that it moves. Here one moves five while setting nothing aside, and five
units are owed although only one was issued. -/
theorem moves_must_be_set_aside :
    let k : Known (Fin 2) := ⟨![1, 0], ![[⟨some 1, 0, 5⟩], []]⟩
    ∑ h, k.issued h = 1 ∧ balance k (accepted k) 1 = 5 := by decide

end Rule

/-! ## What can be lost -/

section Loss
variable {P : Type*} [DecidableEq P]

/-- What I know about every key: the agreed price of the checked work it did for me, and how many of
its promises I took in return for something and still hold. -/
structure Book (P : Type*) where
  worked : P → ℕ
  held : P → ℕ

/-- `line` in `core/credit.py`: how many of a key's promises I am willing to hold. -/
def line (limit : P → ℕ) (share : ℕ) (b : Book P) (p : P) : ℕ := min (limit p) (b.worked p * share / 100)

/-- What can happen. I take new promises only while they fit the line. -/
inductive Next (limit : P → ℕ) (share : ℕ) : Book P → Book P → Prop
  | work (b) (p : P) (n : ℕ) : Next limit share b ⟨Function.update b.worked p (b.worked p + n), b.held⟩
  | take (b) (p : P) (n : ℕ) (fits : b.held p + n ≤ line limit share b p) :
      Next limit share b ⟨b.worked, Function.update b.held p (b.held p + n)⟩
  | kept (b) (p : P) (n : ℕ) : Next limit share b ⟨b.worked, Function.update b.held p (b.held p - n)⟩

/-- Every key's promises stay inside its line, whatever happens and in whatever order. -/
theorem always_inside_the_line (limit : P → ℕ) (share : ℕ) {b : Book P}
    (h : Relation.ReflTransGen (Next limit share) ⟨fun _ => 0, fun _ => 0⟩ b) (p : P) : b.held p ≤ line limit share b p := by
  induction h with
  | refl => simp
  | tail _ e ih =>
    cases e with
    | work q n =>
      refine ih.trans (min_le_min_left _ (Nat.div_le_div_right (Nat.mul_le_mul_right _ ?_)))
      by_cases c : p = q
      · subst c; simp
      · simp [Function.update_of_ne c]
    | take q n fits =>
      by_cases c : p = q
      · subst c; simpa [line] using fits
      · simpa [Function.update_of_ne c, line] using ih
    | kept q n =>
      by_cases c : p = q
      · subst c; simpa [line] using (Nat.sub_le _ _).trans ih
      · simpa [Function.update_of_ne c, line] using ih

/-- **The most that anybody can cost me.** Take any set of keys, all run by one person perhaps, who
stop keeping their promises at the worst moment. What I lose is at most `share` percent of the work
they did for me. The number of keys does not appear. -/
theorem loss_bound (limit : P → ℕ) (share : ℕ) {b : Book P}
    (h : Relation.ReflTransGen (Next limit share) ⟨fun _ => 0, fun _ => 0⟩ b) (gang : Finset P) :
    100 * ∑ p ∈ gang, b.held p ≤ share * ∑ p ∈ gang, b.worked p := by
  rw [Finset.mul_sum, Finset.mul_sum]
  refine Finset.sum_le_sum fun p _ => ?_
  have := (always_inside_the_line limit share h p).trans (min_le_right _ _)
  calc 100 * b.held p ≤ 100 * (b.worked p * share / 100) := Nat.mul_le_mul_left _ this
    _ ≤ b.worked p * share := Nat.mul_div_le _ _
    _ = share * b.worked p := Nat.mul_comm _ _

/-- The line has to start at zero. Trusting every new key with a single promise has no bound at all. -/
theorem a_welcome_line_has_no_bound (most : ℕ) :
    ∃ (gang : Finset ℕ) (held : ℕ → ℕ), (∀ p, held p ≤ 1) ∧ most < ∑ p ∈ gang, held p :=
  ⟨Finset.range (most + 1), fun _ => 1, fun _ => le_rfl, by simp⟩

end Loss
end Commons.Credit
