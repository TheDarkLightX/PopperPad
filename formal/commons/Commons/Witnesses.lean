import Mathlib

/-!
# How many witnesses it takes

The counting behind `Terms::most`, `Terms::few`, and in `facts.rs` behind `quorum`, `witnesses_of`,
`may_be_wanted` and `shown`. `W` is the set of witnesses that a game names, of any size.
-/
namespace Commons.Witnesses
open Finset

/-- `Terms::most`: more than half of `n` witnesses. A set of so many is called a quorum. -/
def most (n : ℕ) : ℕ := n / 2 + 1

/-- `Terms::few`. -/
def few (n : ℕ) : ℕ := max (n + 1 - most n) 1

theorem few_le_most (n : ℕ) : few n ≤ most n := by unfold few most; omega

theorem few_and_most {n : ℕ} (some : 0 < n) : few n + most n = n + 1 := by unfold few most; omega

variable {W : Type*} [Fintype W] [DecidableEq W]

/-! ## Sets of witnesses -/

theorem meet {a b : Finset W} (big : Fintype.card W < a.card + b.card) : (a ∩ b).Nonempty := by
  by_contra none
  rw [not_nonempty_iff_eq_empty, ← disjoint_iff_inter_eq_empty] at none
  have := card_le_univ (a ∪ b)
  rw [card_union_of_disjoint none] at this
  omega

/-- Two quorums share a witness. -/
theorem quorums_meet {a b : Finset W} (ha : most (Fintype.card W) ≤ a.card) (hb : most (Fintype.card W) ≤ b.card) :
    (a ∩ b).Nonempty := by
  refine meet ?_
  unfold most at *; omega

/-- A quorum and any `few` witnesses share one. -/
theorem quorum_meets_few {a b : Finset W} (ha : most (Fintype.card W) ≤ a.card) (hb : few (Fintype.card W) ≤ b.card) :
    (a ∩ b).Nonempty := by
  refine meet ?_
  unfold few most at *; omega

theorem always_an_honest_one (honest : Finset W) (k : ℕ) :
    (∀ a : Finset W, k ≤ a.card → ∃ w ∈ a, w ∈ honest) ↔ honestᶜ.card < k := by
  constructor
  · intro all
    by_contra many
    obtain ⟨w, bad, good⟩ := all honestᶜ (by omega)
    exact (mem_compl.mp bad) good
  · intro small a ha
    by_contra none
    push Not at none
    have : a ⊆ honestᶜ := fun w hw => mem_compl.mpr (none w hw)
    exact absurd (card_le_card this) (by omega)

/-- Every `few` witnesses include an honest one exactly when the honest ones are a quorum. -/
theorem few_include_an_honest_one (some : 0 < Fintype.card W) (honest : Finset W) :
    (∀ a : Finset W, few (Fintype.card W) ≤ a.card → ∃ w ∈ a, w ∈ honest) ↔ most (Fintype.card W) ≤ honest.card := by
  rw [always_an_honest_one honest _, card_compl]
  have := card_le_univ honest
  unfold few most at *; omega

/-- Every quorum includes an honest witness exactly when there are at least `few` honest ones. -/
theorem quorums_include_an_honest_one (some : 0 < Fintype.card W) (honest : Finset W) :
    (∀ a : Finset W, most (Fintype.card W) ≤ a.card → ∃ w ∈ a, w ∈ honest) ↔ few (Fintype.card W) ≤ honest.card := by
  rw [always_an_honest_one honest _, card_compl]
  have := card_le_univ honest
  unfold few most at *; omega

/-- With an honest majority everything holds: the honest witnesses are a quorum without the others, they
are enough to prove something, and every `few` witnesses include one of them. -/
theorem honest_majority (some : 0 < Fintype.card W) (honest : Finset W) (majority : Fintype.card W < 2 * honest.card) :
    most (Fintype.card W) ≤ honest.card ∧ few (Fintype.card W) ≤ honest.card ∧ honestᶜ.card < few (Fintype.card W) := by
  rw [card_compl]
  have := card_le_univ honest
  unfold few most at *; omega

/-- **What exactly half is worth.** With an even number of witnesses and half of them honest, two things
still hold: every quorum includes an honest one, and the honest ones are enough to prove something. Two
fail: the dishonest ones are `few` by themselves, and the honest ones are no quorum. -/
theorem exactly_half (some : 0 < Fintype.card W) (honest : Finset W) (half : Fintype.card W = 2 * honest.card) :
    honestᶜ.card < most (Fintype.card W) ∧ few (Fintype.card W) ≤ honest.card ∧
    few (Fintype.card W) ≤ honestᶜ.card ∧ honest.card < most (Fintype.card W) := by
  rw [card_compl]
  unfold few most at *; omega

/-- With fewer than half honest nothing is left: the dishonest ones are a quorum without the others. -/
theorem fewer_than_half (honest : Finset W) (less : 2 * honest.card < Fintype.card W) :
    most (Fintype.card W) ≤ honestᶜ.card ∧ honest.card < few (Fintype.card W) := by
  rw [card_compl]
  unfold few most at *; omega

/-! ## What feeds show

A feed is a list of dated lines, and a line can stamp others. Time never runs backwards in a feed. What a
page or a reader has of a feed is its beginning, up to some line. -/

section Feeds
variable {L : Type*} [DecidableEq L]

structure Line (L : Type*) where
  date : ℕ
  seen : Finset L

abbrev Feed (L : Type*) := List (Line L)

/-- The feed stamps `x` before a moment. -/
def Stamps (f : Feed L) (x : L) (before : ℕ) : Prop := ∃ l ∈ f, l.date < before ∧ x ∈ l.seen

/-- `Facts::past`: the last line is from that moment or later. -/
def Past (f : Feed L) (moment : ℕ) : Prop := ∃ l ∈ f.getLast?, moment ≤ l.date

/-- Dates in the order of the lines. -/
def InOrder (f : Feed L) : Prop := f.Pairwise fun a b => a.date ≤ b.date

instance (f : Feed L) (x : L) (before : ℕ) : Decidable (Stamps f x before) := inferInstanceAs (Decidable (∃ l ∈ f, _))
instance (f : Feed L) (moment : ℕ) : Decidable (Past f moment) := inferInstanceAs (Decidable (∃ l ∈ f.getLast?, _))

/-- Whoever has seen a feed past a moment has seen every stamp in it from before that moment. -/
theorem past_shows_all {seen whole : Feed L} (part : seen <+: whole) (order : InOrder whole) {x : L} {before : ℕ}
    (past : Past seen before) (stamp : Stamps whole x before) : Stamps seen x before := by
  obtain ⟨rest, rfl⟩ := part
  obtain ⟨last, hl, late⟩ := past
  obtain ⟨l, hm, early, hx⟩ := stamp
  rcases List.mem_append.mp hm with h | h
  · exact ⟨l, h, early, hx⟩
  · have := (List.pairwise_append.mp order).2.2 last (List.mem_of_getLast? hl) l h
    omega

omit [DecidableEq L] in
theorem stamps_grow {seen whole : Feed L} (part : seen <+: whole) {x : L} {before : ℕ} (stamp : Stamps seen x before) :
    Stamps whole x before := by
  obtain ⟨l, hm, rest⟩ := stamp
  exact ⟨l, part.subset hm, rest⟩

/-- The witnesses whose stamp from before a moment is among these lines. -/
def stampers (feeds : W → Feed L) (x : L) (before : ℕ) : Finset W := univ.filter fun w => Stamps (feeds w) x before

/-- The witnesses heard from since a moment. -/
def heard (feeds : W → Feed L) (moment : ℕ) : Finset W := univ.filter fun w => Past (feeds w) moment

/-- `Facts::quorum`. -/
def Quorum (feeds : W → Feed L) (moment : ℕ) : Prop := most (Fintype.card W) ≤ (heard feeds moment).card

/-- `Facts::may_be_wanted`: somebody stamped `x` in time, and together with the witnesses not heard from
since, that could be `few`. An honest host does not publish without such a line. -/
def MayBeWanted (feeds : W → Feed L) (x : L) (before : ℕ) : Prop :=
  (stampers feeds x before).Nonempty ∧ few (Fintype.card W) ≤ (stampers feeds x before ∪ (heard feeds before)ᶜ).card

instance (feeds : W → Feed L) (moment : ℕ) : Decidable (Quorum feeds moment) := inferInstanceAs (Decidable (_ ≤ _))
instance (feeds : W → Feed L) (x : L) (before : ℕ) : Decidable (MayBeWanted feeds x before) := inferInstanceAs (Decidable (_ ∧ _))

/-- **What all honest witnesses had in time is under every page.** Whichever feeds a host quotes, and up
to whichever line: if the page rests on a quorum past the moment, it rests on an honest stamp for `x`.
For this, half of the witnesses are enough. The feeds of the others can be anything. -/
theorem under_every_page (some : 0 < Fintype.card W) (honest : Finset W) (enough : few (Fintype.card W) ≤ honest.card)
    (feeds page : W → Feed L) (x : L) (before : ℕ) (quoted : ∀ w ∈ honest, page w <+: feeds w ∧ InOrder (feeds w))
    (had : ∀ w ∈ honest, Stamps (feeds w) x before) (quorum : Quorum page before) :
    ∃ w ∈ honest, Stamps (page w) x before := by
  obtain ⟨w, hw, good⟩ := (quorums_include_an_honest_one some honest).mpr enough _ quorum
  exact ⟨w, good, past_shows_all (quoted w good).1 (quoted w good).2 (mem_filter.mp hw).2 (had w good)⟩

/-- **Passing it over is proven.** A reader who has the honest feeds counts at least `few` stamps, and the
page itself rests on one. That is what `replay.rs` asks for before it calls the host to account. -/
theorem passing_over_is_proven (some : 0 < Fintype.card W) (honest : Finset W) (enough : few (Fintype.card W) ≤ honest.card)
    (feeds page : W → Feed L) (x : L) (before : ℕ) (quoted : ∀ w ∈ honest, page w <+: feeds w ∧ InOrder (feeds w))
    (had : ∀ w ∈ honest, Stamps (feeds w) x before) (quorum : Quorum page before) :
    (stampers page x before).Nonempty ∧ few (Fintype.card W) ≤ (stampers feeds x before).card := by
  obtain ⟨w, _, stamp⟩ := under_every_page some honest enough feeds page x before quoted had quorum
  exact ⟨⟨w, by simp [stampers, stamp]⟩, enough.trans (card_le_card fun v hv => by simp [stampers, had v hv])⟩

/-- **Proof against the host is never made of lies alone.** With an honest majority, `few` stamps mean that
an honest witness really had the line in time. -/
theorem proof_has_an_honest_stamp (some : 0 < Fintype.card W) (honest : Finset W)
    (majority : most (Fintype.card W) ≤ honest.card) (feeds : W → Feed L) (x : L) (before : ℕ)
    (proof : few (Fintype.card W) ≤ (stampers feeds x before).card) : ∃ w ∈ honest, Stamps (feeds w) x before := by
  obtain ⟨w, hw, good⟩ := (few_include_an_honest_one some honest).mpr majority _ proof
  exact ⟨w, good, (mem_filter.mp hw).2⟩

/-- **An honest host is never blamed later.** It publishes when its feeds are a quorum past the moment and
`x` is not `MayBeWanted`. Whatever turns up afterwards, with whatever dates, no reader will ever count
`few` stamps for `x`. Witnesses in `split` told two stories and do not count. How many witnesses are
honest does not matter. -/
theorem never_blamed_later (some : 0 < Fintype.card W) (now later : W → Feed L) (split : Finset W) (x : L) (before : ℕ)
    (quorum : Quorum now before) (calm : ¬ MayBeWanted now x before)
    (grown : ∀ w ∉ split, now w <+: later w ∧ InOrder (later w)) :
    (stampers later x before \ split).card < few (Fintype.card W) := by
  have inside : stampers later x before \ split ⊆ stampers now x before ∪ (heard now before)ᶜ := by
    intro w hw
    obtain ⟨hs, hn⟩ := mem_sdiff.mp hw
    by_cases past : Past (now w) before
    · refine mem_union_left _ (mem_filter.mpr ⟨mem_univ w, ?_⟩)
      exact past_shows_all (grown w hn).1 (grown w hn).2 past (mem_filter.mp hs).2
    · exact mem_union_right _ (by simp [heard, past])
  refine lt_of_le_of_lt (card_le_card inside) ?_
  by_cases one : (stampers now x before).Nonempty
  · by_contra many
    exact calm ⟨one, not_lt.mp many⟩
  · rw [not_nonempty_iff_eq_empty.mp one, empty_union, card_compl]
    unfold Quorum at quorum
    have := few_and_most some
    have := card_le_univ (heard now before)
    omega

/-- Waiting for the count is needed. Two of three witnesses are heard from and one of them has stamped `x`.
A host that goes on without `x` can be shown a second stamp later, with an old date. -/
theorem impatience_can_be_blamed :
    let now : Fin 3 → Feed Unit := ![[⟨1, {()}⟩, ⟨10, ∅⟩], [⟨10, ∅⟩], []]
    let later : Fin 3 → Feed Unit := ![[⟨1, {()}⟩, ⟨10, ∅⟩], [⟨10, ∅⟩], [⟨1, {()}⟩]]
    Quorum now 5 ∧ MayBeWanted now () 5 ∧ few 3 ≤ (stampers later () 5).card := by decide

/-- With two of four honest, the two others can prove something against a host that no honest witness saw.
`never_blamed_later` still protects a host that waits, but an honest witness cannot vouch for the proof. -/
theorem half_can_make_up_a_stamp :
    let feeds : Fin 4 → Feed Unit := ![[⟨10, ∅⟩], [⟨10, ∅⟩], [⟨1, {()}⟩, ⟨10, ∅⟩], [⟨1, {()}⟩, ⟨10, ∅⟩]]
    few 4 ≤ (stampers feeds () 5).card ∧ ∀ w ∈ ({0, 1} : Finset (Fin 4)), ¬ Stamps (feeds w) () 5 := by decide

/-- With two of four honest, the two others can keep every page from resting on a quorum by saying nothing. -/
theorem half_can_hold_up_a_round :
    let feeds : Fin 4 → Feed Unit := ![[⟨10, ∅⟩], [⟨10, ∅⟩], [], []]
    ¬ Quorum feeds 5 := by decide

/-! ## Was the lock seen in time -/

/-- `Shown::InTime`. -/
def InTime (feeds : W → Feed L) (lock : L) (before : ℕ) : Prop := most (Fintype.card W) ≤ (stampers feeds lock before).card

/-- `Shown::Late`: so many witnesses are past the moment without a stamp that it was never a quorum. -/
def Late (feeds : W → Feed L) (lock : L) (before : ℕ) : Prop :=
  Fintype.card W < (heard feeds before \ stampers feeds lock before).card + most (Fintype.card W)

/-- **No lock is both.** If one page can say that the lock was in time and another that it was late, some
witness told two stories. -/
theorem never_both (feeds one other : W → Feed L) (lock : L) (before : ℕ)
    (quoted : ∀ w, one w <+: feeds w ∧ other w <+: feeds w ∧ InOrder (feeds w)) (yes : InTime one lock before) :
    ¬ Late other lock before := by
  intro no
  obtain ⟨w, hw⟩ := meet (a := heard other before \ stampers other lock before) (b := stampers one lock before)
    (lt_of_lt_of_le no (Nat.add_le_add_left yes _))
  obtain ⟨h1, h2⟩ := mem_inter.mp hw
  obtain ⟨h3, h4⟩ := mem_sdiff.mp h1
  refine h4 (mem_filter.mpr ⟨mem_univ w, ?_⟩)
  exact past_shows_all (quoted w).2.1 (quoted w).2.2 (mem_filter.mp h3).2 (stamps_grow (quoted w).1 (mem_filter.mp h2).2)

/-- **A lock that every honest witness saw in time can never be called late**, if they are a majority. -/
theorem a_lock_that_was_seen_is_never_late (honest : Finset W) (majority : most (Fintype.card W) ≤ honest.card)
    (feeds page : W → Feed L) (lock : L) (before : ℕ) (quoted : ∀ w ∈ honest, page w <+: feeds w ∧ InOrder (feeds w))
    (had : ∀ w ∈ honest, Stamps (feeds w) lock before) : ¬ Late page lock before := by
  intro late
  have : heard page before \ stampers page lock before ⊆ honestᶜ := by
    intro w hw
    obtain ⟨h1, h2⟩ := mem_sdiff.mp hw
    refine mem_compl.mpr fun good => h2 (mem_filter.mpr ⟨mem_univ w, ?_⟩)
    exact past_shows_all (quoted w good).1 (quoted w good).2 (mem_filter.mp h1).2 (had w good)
  have := card_le_card this
  rw [card_compl] at this
  have := card_le_univ honest
  unfold Late at late
  omega

/-- With two of four honest, a lock that both saw in time can be called late. -/
theorem half_can_call_a_lock_late :
    let feeds : Fin 4 → Feed Unit := ![[⟨1, {()}⟩, ⟨10, ∅⟩], [⟨1, {()}⟩, ⟨10, ∅⟩], [⟨10, ∅⟩], [⟨10, ∅⟩]]
    Late feeds () 5 := by unfold Late; decide

end Feeds
end Commons.Witnesses
