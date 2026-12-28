import Mathlib

/-!
# Sealed answers

`commitment` in `core/rounds.py` puts the game, the round, the player, the answer and a random salt
through a hash. A seal shows only the hash. To open it a player shows answer and salt, and everybody
computes the hash again with that player's own name in it.

Not proved here: that the hash hides the answer until it is opened.
-/
namespace Commons.Commit

variable {G P A Salt C : Type*}

/-- `player` opens the seal `c` of round `n` with `answer` and `salt`. -/
def Opens (commit : G × ℕ × P × A × Salt → C) (game : G) (n : ℕ) (player : P) (c : C) (answer : A) (salt : Salt) : Prop :=
  commit (game, n, player, answer, salt) = c

/-- **A copied seal is useless.** Somebody who opens another player's seal under a name of their own
has found two different inputs with the same hash. No assumption about the hash is made. -/
theorem opening_a_copy_is_a_collision (commit : G × ℕ × P × A × Salt → C) {game game' : G} {n n' : ℕ} {ana eve : P}
    {answer answer' : A} {salt salt' : Salt} (other : ana ≠ eve) {c : C}
    (sealed : Opens commit game n ana c answer salt) (copied : Opens commit game' n' eve c answer' salt') :
    ∃ x y, x ≠ y ∧ commit x = commit y :=
  ⟨_, _, fun e => other (by simp only [Prod.mk.injEq] at e; exact e.2.2.1), sealed.trans copied.symm⟩

/-- So where no two inputs share a hash, a seal opens for the player who made it, in the game and round
it was made for, to the one answer it was made with, and never otherwise. -/
theorem a_seal_opens_one_way (commit : G × ℕ × P × A × Salt → C) (different : Function.Injective commit) {game game' : G}
    {n n' : ℕ} {ana who : P} {answer answer' : A} {salt salt' : Salt} {c : C}
    (sealed : Opens commit game n ana c answer salt) (opened : Opens commit game' n' who c answer' salt') :
    game' = game ∧ n' = n ∧ who = ana ∧ answer' = answer ∧ salt' = salt := by
  have := different (opened.trans sealed.symm)
  simpa using this

/-- The name has to be inside. Without it, whoever copies the seal and waits for the original to be
opened can open the copy as well. -/
theorem without_the_name_a_copy_opens (commit : G × ℕ × A × Salt → C) (game : G) (n : ℕ) (answer : A) (salt : Salt) (c : C)
    (sealed : commit (game, n, answer, salt) = c) :
    ∀ _eve : P, ∃ answer' salt', commit (game, n, answer', salt') = c :=
  fun _ => ⟨answer, salt, sealed⟩

/-- The salt has to be there. Without it anybody can find an answer from a short list by trying each. -/
theorem without_salt_guessing_works [DecidableEq C] (commit : G × ℕ × P × A → C) (different : Function.Injective commit)
    (game : G) (n : ℕ) (ana : P) (answer : A) (guesses : List A) (listed : answer ∈ guesses) :
    guesses.find? (fun a => commit (game, n, ana, a) = commit (game, n, ana, answer)) = some answer := by
  cases e : guesses.find? fun a => commit (game, n, ana, a) = commit (game, n, ana, answer) with
  | none => simpa using List.find?_eq_none.mp e answer listed
  | some a =>
    have same : commit (game, n, ana, a) = commit (game, n, ana, answer) := by simpa using List.find?_some e
    have := different same
    simp only [Prod.mk.injEq, true_and] at this
    rw [this]

end Commons.Commit
