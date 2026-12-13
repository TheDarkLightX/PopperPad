import Std

/- One layer per distinct hypothesis. A layer contains skip and at most
   one command per intent. The proof works even for arbitrary lists of
   nonnegative additive options. Words identify the labelled alternatives. -/
namespace NextChecks

structure Point where
  used : Nat
  challenged : Nat
  price : Nat
  word : List Nat

def add (a b : Point) : Point :=
  ⟨a.used + b.used, a.challenged + b.challenged, a.price + b.price, a.word ++ b.word⟩

def Cheaper (a b : Point) : Prop :=
  a.used = b.used ∧ a.challenged = b.challenged ∧ a.price < b.price

def fits (k budget : Nat) (x : Point) : Bool :=
  decide (x.used ≤ k ∧ x.price ≤ budget)

def grow (k budget : Nat) (xs row : List Point) : List Point :=
  (xs.flatMap fun x => row.map (add x)).filter (fits k budget)

-- Keep every labelled minimum, including ties, within each count pair.
def thin (xs : List Point) : List Point :=
  xs.filter fun x => !(xs.any fun y =>
    decide (y.used = x.used ∧ y.challenged = x.challenged ∧ y.price < x.price))

def Covers (small full : List Point) : Prop :=
  small ⊆ full ∧ ∀ x ∈ full, x ∈ small ∨ ∃ y ∈ small, Cheaper y x

theorem cheaper_trans {a b c : Point} (h : Cheaper a b) (g : Cheaper b c) : Cheaper a c :=
  ⟨h.1.trans g.1, h.2.1.trans g.2.1, Nat.lt_trans h.2.2 g.2.2⟩

theorem suffix (a b z : Point) (h : Cheaper a b) : Cheaper (add a z) (add b z) :=
  ⟨congrArg (· + z.used) h.1, congrArg (· + z.challenged) h.2.1,
    Nat.add_lt_add_right h.2.2 _⟩

theorem lower_fits {a b : Point} {k budget : Nat}
    (h : Cheaper a b) (hb : fits k budget b = true) : fits k budget a = true := by
  simp only [fits, decide_eq_true_eq] at hb ⊢
  exact ⟨h.1 ▸ hb.1, Nat.le_trans (Nat.le_of_lt h.2.2) hb.2⟩

theorem thin_covers (xs : List Point) : Covers (thin xs) xs := by
  refine ⟨fun _ hx => (List.mem_filter.mp hx).1, ?_⟩
  intro x hx
  induction e : x.price using Nat.strongRecOn generalizing x with
  | ind n ih =>
    by_cases q : ∃ y ∈ xs, Cheaper y x
    · obtain ⟨y, hy, h⟩ := q
      rcases ih y.price (e ▸ h.2.2) y hy rfl with here | ⟨z, hz, g⟩
      · exact .inr ⟨y, here, h⟩
      · exact .inr ⟨z, hz, cheaper_trans g h⟩
    · left
      simp [thin, hx, Cheaper] at q ⊢
      exact q

theorem trans {a b c : List Point} (h : Covers a b) (g : Covers b c) : Covers a c := by
  refine ⟨fun _ hx => g.1 (h.1 hx), ?_⟩
  intro x hx
  rcases g.2 x hx with here | ⟨y, hy, less⟩
  · exact h.2 x here
  · rcases h.2 y hy with there | ⟨z, hz, cheaper⟩
    · exact .inr ⟨y, there, less⟩
    · exact .inr ⟨z, hz, cheaper_trans cheaper less⟩

theorem grow_covers {xs ys : List Point} (h : Covers xs ys) (row : List Point)
    (k budget : Nat) : Covers (grow k budget xs row) (grow k budget ys row) := by
  constructor
  · intro x hx
    simp only [grow, List.mem_filter, List.mem_flatMap] at hx ⊢
    obtain ⟨⟨a, ha, hrow⟩, ok⟩ := hx
    exact ⟨⟨a, h.1 ha, hrow⟩, ok⟩
  · intro x hx
    simp only [grow, List.mem_filter, List.mem_flatMap, List.mem_map] at hx ⊢
    obtain ⟨⟨a, ha, z, hz, rfl⟩, ok⟩ := hx
    rcases h.2 a ha with here | ⟨b, hb, g⟩
    · exact .inl ⟨⟨a, here, z, hz, rfl⟩, ok⟩
    · have cheaper := suffix b a z g
      exact .inr ⟨add b z, ⟨⟨b, hb, z, hz, rfl⟩, lower_fits cheaper ok⟩, cheaper⟩

def run (reduce : List Point → List Point) (k budget : Nat) (start : List Point)
    (rows : List (List Point)) : List Point :=
  rows.foldl (fun xs row => reduce (grow k budget xs row)) start

theorem chart_covers (k budget : Nat) (rows : List (List Point))
    (xs ys : List Point) (h : Covers xs ys) :
    Covers (run thin k budget xs rows) (run id k budget ys rows) := by
  induction rows generalizing xs ys with
  | nil => exact h
  | cons row rows ih =>
    exact ih _ _ (trans (thin_covers _) (grow_covers h row k budget))

def start : List Point := [⟨0, 0, 0, []⟩]

theorem all_minimum_words (k budget : Nat) (rows : List (List Point)) (x : Point)
    (optimal : ∀ y ∈ run id k budget start rows, ¬ Cheaper y x) :
    x ∈ run thin k budget start rows ↔ x ∈ run id k budget start rows := by
  have h := chart_covers k budget rows start start ⟨fun _ hx => hx, fun _ hx => .inl hx⟩
  refine ⟨fun hx => h.1 hx, ?_⟩
  intro hx
  rcases h.2 x hx with here | ⟨y, hy, g⟩
  · exact here
  · exact (optimal y (h.1 hy) g).elim

-- The chart can answer a new budget query without rebuilding the layers.
-- In particular, the least cap at which the counts improve is preserved.
def canImprove (base : Point) (cap : Nat) (plans : List Point) : Prop :=
  ∃ p ∈ plans, p.price ≤ cap ∧
    (base.used < p.used ∨ (base.used = p.used ∧ base.challenged < p.challenged))

theorem same_upgrade_budgets (k ceiling cap : Nat) (rows : List (List Point)) (base : Point) :
    canImprove base cap (run thin k ceiling start rows) ↔
    canImprove base cap (run id k ceiling start rows) := by
  have h := chart_covers k ceiling rows start start ⟨fun _ hx => hx, fun _ hx => .inl hx⟩
  constructor
  · rintro ⟨x, hx, affordable, better⟩
    exact ⟨x, h.1 hx, affordable, better⟩
  · rintro ⟨x, hx, affordable, better⟩
    rcases h.2 x hx with here | ⟨y, hy, used, challenged, cheaper⟩
    · exact ⟨x, here, affordable, better⟩
    · refine ⟨y, hy, Nat.le_trans (Nat.le_of_lt cheaper) affordable, ?_⟩
      rw [used, challenged]
      exact better

end NextChecks
