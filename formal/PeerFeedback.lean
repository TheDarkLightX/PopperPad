/- Advisory feedback. All observations are mathematical hypotheses. No
   assumption on the quality of a proposal is needed for local actuation. -/
namespace PeerFeedback

-- Only actual completions in the same interval may be subtracted.
theorem queue_window (reported old error arrivals age done now : Nat)
    (a : reported ≤ old + error) (b : old ≤ reported + error)
    (rate : arrivals ≤ 8 * age) (balance : now + done = old + arrivals) :
    reported - done - error ≤ now ∧ now ≤ reported + error + 8 * age - done := by
  omega

structure Frame where
  cap : Nat
  age : Nat
  hold : Bool
  proposal : Nat

def applyFrame (p : Nat) (f : Frame) : Nat :=
  if f.hold ∨ f.age > 2 then 0
  else min f.cap (min (p+2) (max (p-2) f.proposal))

theorem veto (p : Nat) (f : Frame) (v : f.hold ∨ f.age > 2) :
    applyFrame p f = 0 := by
  simp [applyFrame, v]

theorem limited (p : Nat) (f : Frame) :
    applyFrame p f ≤ f.cap ∧ applyFrame p f ≤ p + 2 := by
  unfold applyFrame
  split <;> omega

theorem history (p : Nat) (fs : List Frame) :
    fs.foldl applyFrame p ≤ p + 2 * fs.length := by
  induction fs generalizing p with
  | nil => simp
  | cons f fs ih =>
    have := (limited p f).2
    have bound := ih (applyFrame p f)
    simp only [List.foldl_cons, List.length_cons]
    omega

-- The oracle pays four per waiting job, two per idle slot, one per change.
def move (p x : Int) := max (p-x) (x-p)
def cost (p x d : Int) := 4 * max (d-x) 0 + 2 * max (x-d) 0 + move p x
def project (a b d : Int) := min b (max a d)
def gap (p x d : Int) := cost p x d - move p d

theorem lipschitz (p x y : Int) (xy : x ≤ y) :
    move p y - move p x ≤ y - x ∧ move p x - move p y ≤ y - x := by
  unfold move
  omega

theorem ordered (a b l r : Int) (ab : a ≤ b) (lr : l ≤ r) :
    a ≤ project a b l ∧ project a b l ≤ project a b r ∧ project a b r ≤ b := by
  unfold project
  omega

-- Moving demand outside the feasible range adds the same cost to every choice.
theorem project_gap (a b p d x : Int) (ax : a ≤ x) (xb : x ≤ b) :
    cost p x d - cost p (project a b d) d = gap p x (project a b d) := by
  unfold gap cost
  unfold project
  omega

theorem oracle (a b p d x : Int) (ax : a ≤ x) (xb : x ≤ b) :
    cost p (project a b d) d ≤ cost p x d := by
  have hg := project_gap a b p d x ax xb
  generalize project a b d = y at *
  unfold gap cost at hg
  by_cases h : x ≤ y
  · have := lipschitz p x y h
    unfold cost
    omega
  · have := lipschitz p y x (by omega)
    unfold cost
    omega

def worst (p x l r : Int) :=
  move p x + max (2 * (x-l) - move p l) (4 * (r-x) - move p r)

theorem endpoints (p x l r : Int) (lr : l ≤ r) :
    worst p x l r = max (gap p x l) (gap p x r) := by
  have := lipschitz p l r lr
  unfold worst gap cost
  omega

theorem dominates (p x l d r : Int) (ld : l ≤ d) (dr : d ≤ r) :
    gap p x d ≤ worst p x l r := by
  have := lipschitz p l d ld
  have other := lipschitz p d r dr
  unfold worst gap cost
  omega

-- Thus the maximum over an arbitrary input interval is attained at an endpoint.
def regret (a b p x d : Int) := cost p x d - cost p (project a b d) d

theorem exact_range (a b p x low high : Int) (ax : a ≤ x) (xb : x ≤ b) (lh : low ≤ high) :
    let w := worst p x (project a b low) (project a b high)
    w = max (regret a b p x low) (regret a b p x high) ∧
    ∀ d, low ≤ d → d ≤ high → regret a b p x d ≤ w := by
  dsimp only [regret]
  simp only [project_gap a b p _ x ax xb]
  constructor
  · exact endpoints p x _ _ (ordered a b _ _ (by omega) lh).2.1
  · intro d ld dh
    exact dominates p x _ _ _ (ordered a b _ _ (by omega) ld).2.1
      (ordered a b _ _ (by omega) dh).2.1

def cross (p l r : Int) := 2*l + 4*r + move p l - move p r
def floorX (p l r : Int) := cross p l r / 6
def ceilX (p l r : Int) := min r (floorX p l r + 1)

theorem bracket (p l r : Int) (lr : l ≤ r) :
    l ≤ floorX p l r ∧ floorX p l r ≤ ceilX p l r ∧ ceilX p l r ≤ r ∧
    6 * floorX p l r ≤ cross p l r ∧ cross p l r ≤ 6 * ceilX p l r := by
  have := lipschitz p l r lr
  unfold ceilX floorX cross
  omega

theorem two_candidates (p l r x : Int) (lr : l ≤ r) :
    x = floorX p l r ∨ x = ceilX p l r ∨
    worst p (floorX p l r) l r < worst p x l r ∨
    worst p (ceilX p l r) l r < worst p x l r := by
  have bounds := bracket p l r lr
  have near : ceilX p l r ≤ floorX p l r + 1 := by unfold ceilX; omega
  unfold cross at bounds
  by_cases h : x ≤ floorX p l r
  · have := lipschitz p x _ h
    unfold worst
    omega
  · have := lipschitz p (ceilX p l r) x (by omega)
    unfold worst
    omega

-- The secondary objective minimizes changes. Break remaining ties downwards.
def better (p l r x y : Int) : Prop :=
  worst p x l r < worst p y l r ∨
  (worst p x l r = worst p y l r ∧
    (move p x < move p y ∨ (move p x = move p y ∧ x ≤ y)))

def choose (p l r : Int) : Int :=
  let x := floorX p l r
  let y := ceilX p l r
  if worst p x l r < worst p y l r ∨
      (worst p x l r = worst p y l r ∧ move p x ≤ move p y) then x else y

theorem optimal (p l r : Int) (lr : l ≤ r) :
    l ≤ choose p l r ∧ choose p l r ≤ r ∧ ∀ x, better p l r (choose p l r) x := by
  have bounds := bracket p l r lr
  unfold choose
  dsimp only
  split
  · refine ⟨by omega, by omega, ?_⟩
    intro x
    unfold better
    rcases two_candidates p l r x lr with h | h | h | h
    · rw [h]; omega
    · rw [h]; omega
    · omega
    · omega
  · refine ⟨by omega, by omega, ?_⟩
    intro x
    unfold better
    rcases two_candidates p l r x lr with h | h | h | h
    · rw [h]; omega
    · rw [h]; omega
    · omega
    · omega

theorem translated (p x l r : Int) :
    worst p x l r = worst 0 (x-p) (l-p) (r-p) := by
  unfold worst move
  omega

end PeerFeedback
