/-
How what was changed here goes together with what another rosier saved meanwhile.

`BookShift::changed` (crates/rosier/src/page_shift.rs) does it for the pages set alone, paired or
skipped, `with_changes_of_others` (session.rs) for the settings, `Snapshot::give` (library/pending.rs)
and `set_position` (db/places.rs) for places, and `most_watched` (db/places.rs) for watch profiles.
-/
namespace Merge

/-- One of several values by key, such as a setting or whether a page is skipped. `was` and `now` are
before and after the change made here, and `kept` is what is saved by now. -/
def merge {α : Type} [DecidableEq α] (kept was now : α) : α := if now = was then kept else now

section
variable {α : Type} [DecidableEq α] (kept was now a b : α)

/-- What was changed here stays, and so does what another changed and we did not. -/
theorem mine_stays (h : now ≠ was) : merge kept was now = now := by simp [merge, h]
theorem theirs_stays : merge kept was was = kept := by simp [merge]

/-- Saving the same change again changes nothing. -/
theorem merge_twice : merge (merge kept was now) was now = merge kept was now := by
  unfold merge; split <;> simp_all

/-- Two changes one after the other are as one from the first to the last, unless that is none and
another wrote in between. -/
theorem merge_after (h : b ≠ was) : merge (merge kept was a) a b = merge kept was b := by
  by_cases h1 : a = was <;> by_cases h2 : b = a <;> simp_all [merge]

/-- Two that change different things end with both, whoever saves first. -/
theorem either_first (h : a = was ∨ b = was) :
    merge (merge kept was a) was b = merge (merge kept was b) was a := by
  rcases h with rfl | rfl <;> simp [merge]
end

/-- `BookShift::changed` for one page. The pages kept and still set, or kept and not set before, and
those set now and not before. -/
def changed (kept was now : Bool) : Bool := (kept && (now || !was)) || (now && !was)

/-- It is that merge. -/
theorem changed_is_merge (kept was now : Bool) : changed kept was now = merge kept was now := by
  revert kept was now; decide

/-- Where the user is in a video. A number stands for `at` and `position`, larger for a place reached
later. -/
structure Watch where
  duration : Option Nat
  place : Nat
  finished : Bool
  deriving DecidableEq

inductive Mark where
  | watch (w : Watch)
  | unfinished

/-- What the database makes of it (`set_position`, `set_unfinished`). -/
def save (kept : Option Watch) : Mark → Option Watch
  | .unfinished => kept.map fun w => { w with finished := false }
  | .watch w => match kept with
    | none => some w
    | some k => some { duration := w.duration.or k.duration, place := if k.place ≤ w.place then w.place else k.place, finished := k.finished || w.finished }

/-- What `Snapshot::give` makes of it, which begins with an empty one. -/
def give (kept : Option Watch) : Mark → Option Watch
  | .unfinished => kept.map fun w => { w with finished := false }
  | .watch w =>
    let k := kept.getD ⟨none, 0, false⟩
    let later := if k.place ≤ w.place then w else k
    some { later with duration := w.duration.or k.duration, finished := w.finished || k.finished }

theorem give_is_save (kept : Option Watch) (m : Mark) : give kept m = save kept m := by
  cases m <;> cases kept <;> simp [give, save, Bool.or_comm]
  split <;> rfl

/-- A read of the database that has the first `has` marks shows, with the others given to it, what the
database has once all are saved. -/
theorem read_and_the_rest (marks : List Mark) (has : Nat) (kept : Option Watch) :
    (marks.drop has).foldl give ((marks.take has).foldl save kept) = marks.foldl save kept := by
  have : give = save := by funext k m; exact give_is_save k m
  rw [this, ← List.foldl_append, List.take_append_drop]

/-- A video finished in one rosier stays so whatever places come after, until its mark is taken off. -/
theorem finished_stays (k : Watch) (ws : List Watch) (h : k.finished = true) :
    ∃ w, (ws.map Mark.watch).foldl save (some k) = some w ∧ w.finished = true := by
  induction ws generalizing k with
  | nil => exact ⟨k, rfl, h⟩
  | cons w ws ih =>
    simpa [save] using ih ⟨w.duration.or k.duration, if k.place ≤ w.place then w.place else k.place, k.finished || w.finished⟩
      (by simp [h])

/-- The place of the user is the one reached last, whichever is saved first. -/
theorem last_place_stays (kept a b : Watch) :
    ((save (save (some kept) (.watch a)) (.watch b)).map (·.place)) =
      ((save (save (some kept) (.watch b)) (.watch a)).map (·.place)) := by
  simp only [save, Option.map_some]
  congr 1
  repeat' split
  all_goals omega

/-- The larger of two watch profiles in each part. -/
def most (a b : List Nat) : List Nat := List.zipWith max a b

/-- Two rosiers end with the same profile, whoever saves first and however often. -/
theorem most_comm (a b : List Nat) : most a b = most b a := by
  unfold most; exact List.zipWith_comm_of_comm (fun x y => Nat.max_comm x y)
theorem most_twice (a b : List Nat) (h : a.length = b.length) : most (most a b) b = most a b := by
  unfold most
  induction a generalizing b with
  | nil => simp
  | cons x a ih => cases b with
    | nil => simp at h
    | cons y b => simp at h; simp [ih b h]

/-- Every case there is, for a test to compare with. A page that is kept, was and is set, and whether
it is after `changed`. Values 0 to 2 of a setting. Places with their duration and whether the video
was finished, or -, before and after `save`. -/
def bit (b : Bool) : Nat := if b then 1 else 0
def told : Option Watch → String
  | none => "-"
  | some w => s!"{w.duration.getD 0}/{w.place}/{bit w.finished}"
def bools := [false, true]
def cases : List String :=
  (bools.flatMap fun k => bools.flatMap fun w => bools.map fun n =>
    s!"page {bit k} {bit w} {bit n} {bit (changed k w n)}") ++
  ([0, 1, 2].flatMap fun k => [0, 1, 2].flatMap fun w => [0, 1, 2].map fun n =>
    s!"setting {k} {w} {n} {merge k w n}") ++
  (let watches (place : Nat) := [none, some 7, some 9].flatMap fun d => bools.map fun f => Watch.mk d place f
   (none :: (watches 1 ++ watches 2).map some).flatMap fun k =>
     s!"unfinished {told k} {told (save k .unfinished)}" ::
     (watches 1 ++ watches 2).map fun w => s!"watch {told k} {told (some w)} {told (save k (.watch w))}")
#eval IO.println ("\n".intercalate cases)

end Merge
