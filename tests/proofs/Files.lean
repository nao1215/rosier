/-
Whose a mark is. A mark is given to a file by its number, which no other file ever gets. By the time it
is saved other contents may be in the file (`Marked::fits` in crates/rosier/src/library/marked.rs,
`Version::same_as` in crates/rosier-media/src/media.rs).
-/
namespace Files

/-- The size of a file and when it was written. `ns` is 0 where an older rosier did not keep it. -/
structure Version where
  size : Nat
  mtime : Nat
  ns : Nat
  deriving DecidableEq

def same (a b : Version) : Bool :=
  a.size == b.size && a.mtime == b.mtime && (a.ns == b.ns || a.ns == 0 || b.ns == 0)

theorem same_refl (a : Version) : same a a = true := by simp [same]
theorem same_comm (a b : Version) : same a b = same b a := by
  simp only [same]
  rw [Bool.eq_iff_iff]; simp; omega

/-- Through a version without `ns` two that differ pass for the same. So a version is compared with
the one a mark was given to, never with one that was compared before. -/
theorem same_is_not_transitive : ∃ a b c, same a b = true ∧ same b c = true ∧ same a c = false :=
  ⟨⟨1, 1, 1⟩, ⟨1, 1, 0⟩, ⟨1, 1, 2⟩, by decide⟩

/-- With `ns` known it is. -/
theorem same_trans (a b c : Version) (h : b.ns ≠ 0) : same a b = true → same b c = true → same a c = true := by
  simp only [same, Bool.and_eq_true, Bool.or_eq_true, beq_iff_eq]; omega

/-- Whether a mark still goes to its file, which had the version `was` when it was given and has `now`,
or is gone from the library. A mark is about the `content` or about the file. -/
def fits (content : Bool) (was : Version) : Option Version → Bool
  | none => false
  | some now => !content || same now was

/-- What is about the file stays with it whatever is written to it, under whatever name. -/
theorem about_the_file (was now : Version) : fits false was (some now) = true := by simp [fits]

/-- What is about the contents goes to a file with the same ones alone. -/
theorem about_the_contents (was now : Version) : fits true was (some now) = same now was := by simp [fits]

/-- A file that left the library takes nothing. -/
theorem gone (content : Bool) (was : Version) : fits content was none = false := rfl

/-- Every case there is, for a test to compare with. The size, time and `ns` of the version now and of
the one before, whether the mark is about the contents, and whether it fits. -/
def bit (b : Bool) : Nat := if b then 1 else 0
def versions : List Version :=
  [1, 2].flatMap fun s => [1, 2].flatMap fun m => [0, 1, 2].map fun n => ⟨s, m, n⟩
def cases : List String :=
  versions.flatMap fun a => versions.flatMap fun b => [false, true].map fun content =>
    s!"{a.size} {a.mtime} {a.ns} {b.size} {b.mtime} {b.ns} {bit content} {bit (fits content b (some a))}"
#eval IO.println ("\n".intercalate cases)

end Files
