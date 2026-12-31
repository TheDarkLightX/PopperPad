/-!
Replaying a bounty's events from a log, as `core/market_events.py` does it.

`decide book event` is the book after the event, or `none` when the rules refuse it.
The rules include that the event names the one before it, so an event that follows
another one is refused here like any other.
-/

namespace PopperPadMarketReplay

/-- From a book, take the first event in the log that the rules accept there, and go on
from the book it leads to. `fuel` bounds the number of steps. -/
def replay {Book Event : Type} (decide : Book → Event → Option Book) (log : List Event) :
    Nat → Book → List Event
  | 0, _ => []
  | fuel + 1, book =>
    match log.findSome? (fun event => (decide book event).map (fun next => (event, next))) with
    | none => []
    | some (event, next) => event :: replay decide log fuel next

/-- Whatever is added to the log later, the events already chosen stay, in the same order. -/
theorem later_events_only_extend {Book Event : Type} (decide : Book → Event → Option Book)
    (log more : List Event) (fuel extra : Nat) (book : Book) :
    replay decide log fuel book <+: replay decide (log ++ more) (fuel + extra) book := by
  induction fuel generalizing book with
  | zero => simp [replay]
  | succ fuel ih =>
    have h : fuel + 1 + extra = (fuel + extra) + 1 := by omega
    rw [h]
    unfold replay
    cases found : log.findSome? (fun event => (decide book event).map (fun next => (event, next))) with
    | none => simp
    | some pair =>
      obtain ⟨event, next⟩ := pair
      simp only [List.findSome?_append, found, Option.some_or]
      exact (List.cons_prefix_cons).2 ⟨rfl, ih next⟩

end PopperPadMarketReplay
