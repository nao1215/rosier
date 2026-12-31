/-
The pages of a book two by two (`Layout` in crates/rosier-media/src/book/layout.rs).

Whichever pages stand alone, going through a book shows each page once and in order, and a step back
undoes a step forward. This holds for the views of a spread and for the rows of vertical scroll, as
both pair pages by `pairs`.
-/
namespace Pages

variable (cover : Bool) (alone : Nat → Bool)

/-- Whether page `s`, the first of a view, has the next beside it among `n` (`Layout::pairs`). -/
def pairs (n s : Nat) : Bool :=
  (!cover || decide (0 < s)) && decide (s + 1 < n) && !alone s && !alone (s + 1)

/-- How many pages the view that starts at `s` has. -/
def len (n s : Nat) : Nat := if pairs cover alone n s then 2 else 1

theorem len_pos (n s : Nat) : 0 < len cover alone n s := by unfold len; split <;> omega

theorem len_le (n s : Nat) (h : s < n) : s + len cover alone n s ≤ n := by
  unfold len pairs; split
  · rename_i h2; simp at h2; omega
  · omega

/-- The first page of the view that has page `p`, looked for from `s` on (`Layout::start_of`). It
counts the pages up to `p` alone. -/
def startFrom (p s : Nat) : Nat :=
  if s + len cover alone (p + 1) s > p then s else startFrom p (s + len cover alone (p + 1) s)
termination_by p - s
decreasing_by have := len_pos cover alone (p + 1) s; omega

def startOf (p : Nat) : Nat := startFrom cover alone p 0

/-- The next view, if there is one, and the one before (`Layout::step_in`). -/
def next (n s : Nat) : Option Nat :=
  let t := s + len cover alone n s
  if t < n then some t else none
def back (s : Nat) : Option Nat := if 0 < s then some (startOf cover alone (s - 1)) else none

/-- Where the `k`th view starts, going forward from the first page. -/
def nth (n : Nat) : Nat → Nat
  | 0 => 0
  | k + 1 => nth n k + len cover alone n (nth n k)

/-- A view starts at page `s` of `n`. -/
def Start (n s : Nat) : Prop := s < n ∧ ∃ k, s = nth cover alone n k

/-- Later views start after the earlier ones end. -/
theorem nth_mono (n i j : Nat) (h : i < j) : nth cover alone n (i + 1) ≤ nth cover alone n j := by
  induction j with
  | zero => omega
  | succ j ih =>
    by_cases e : i = j
    · subst e; exact Nat.le_refl _
    · have := ih (by omega)
      have := len_pos cover alone n (nth cover alone n j)
      simp only [nth] at *; omega

/-- A page is in one view alone. -/
theorem one_view (n s t p : Nat) (hs : Start cover alone n s) (ht : Start cover alone n t)
    (s1 : s ≤ p) (s2 : p < s + len cover alone n s) (t1 : t ≤ p) (t2 : p < t + len cover alone n t) : s = t := by
  obtain ⟨_, i, rfl⟩ := hs
  obtain ⟨_, j, rfl⟩ := ht
  rcases Nat.lt_trichotomy i j with h | h | h
  · have := nth_mono cover alone n i j h; simp only [nth] at this; omega
  · rw [h]
  · have := nth_mono cover alone n j i h; simp only [nth] at this; omega

/-- The pages after `p` do not matter for the view before it. -/
theorem len_upto (n p s : Nat) (hp : p < n) (h : s + len cover alone n s ≤ p) :
    len cover alone (p + 1) s = len cover alone n s := by
  have pos := len_pos cover alone n s
  have same : pairs cover alone (p + 1) s = pairs cover alone n s := by
    by_cases e : s + 1 < p + 1
    · simp [pairs, e, show s + 1 < n by omega]
    · omega
  simp [len, same]

/-- From the start `s` of a view on, the one with page `p` is found. -/
theorem startFrom_holds (n p s : Nat) (hp : p < n) (hs : Start cover alone n s) (le : s ≤ p) :
    let t := startFrom cover alone p s
    Start cover alone n t ∧ t ≤ p ∧ p < t + len cover alone n t := by
  by_cases h : s + len cover alone n s ≤ p
  · have e := len_upto cover alone n p s hp h
    rw [startFrom, ite_eq_right (by omega), e]
    have := len_pos cover alone n s
    refine startFrom_holds n p _ hp ⟨by omega, ?_⟩ h
    obtain ⟨_, k, rfl⟩ := hs
    exact ⟨k + 1, rfl⟩
  · have : s + len cover alone (p + 1) s > p := by
      by_cases two : s + 1 ≤ p
      · have : pairs cover alone (p + 1) s = pairs cover alone n s := by
          simp [pairs, show s < p by omega, show s + 1 < n by omega]
        simp only [len, this] at h ⊢; omega
      · have := len_pos cover alone (p + 1) s; omega
    rw [startFrom, ite_eq_left this]
    exact ⟨hs, le, by omega⟩
termination_by p - s

/-- The view found for a page starts where one does and has that page. -/
theorem startOf_holds (n p : Nat) (hp : p < n) :
    let t := startOf cover alone p
    Start cover alone n t ∧ t ≤ p ∧ p < t + len cover alone n t :=
  startFrom_holds cover alone n p 0 hp ⟨by omega, 0, rfl⟩ (Nat.zero_le _)

/-- A step forward and one back end where they began. -/
theorem forward_and_back (n s t : Nat) (hs : Start cover alone n s) (h : next cover alone n s = some t) :
    Start cover alone n t ∧ back cover alone t = some s := by
  have pos := len_pos cover alone n s
  simp only [next] at h
  split at h
  · rename_i lt
    injection h with h; subst h
    refine ⟨⟨lt, ?_⟩, ?_⟩
    · obtain ⟨_, k, rfl⟩ := hs; exact ⟨k + 1, rfl⟩
    · rw [back, ite_eq_left (by omega)]
      have ⟨a, b, c⟩ := startOf_holds cover alone n (s + len cover alone n s - 1) (by omega)
      exact congrArg some (one_view cover alone n s _ _ hs a (by omega) (by omega) b c).symm
  · contradiction

/-- And so do a step back and one forward. -/
theorem back_and_forward (n s t : Nat) (hs : Start cover alone n s) (h : back cover alone s = some t) :
    Start cover alone n t ∧ next cover alone n t = some s := by
  obtain ⟨lt, k, rfl⟩ := hs
  cases k with
  | zero => simp [back, nth] at h
  | succ k =>
    have pos := len_pos cover alone n (nth cover alone n k)
    have here : nth cover alone n (k + 1) = nth cover alone n k + len cover alone n (nth cover alone n k) := rfl
    have before : Start cover alone n (nth cover alone n k) := ⟨by omega, k, rfl⟩
    rw [back, ite_eq_left (by omega)] at h
    injection h with h
    have ⟨a, b, c⟩ := startOf_holds cover alone n (nth cover alone n (k + 1) - 1) (by omega)
    have e := one_view cover alone n _ _ _ before a (by omega) (by omega) b c
    rw [← h, ← e]
    exact ⟨before, by simp [next, ← here, lt]⟩

/-- The pages of each view from `s` on, one view after another. -/
def walk (n s : Nat) : List Nat :=
  if s < n then List.range' s (len cover alone n s) ++ walk n (s + len cover alone n s) else []
termination_by n - s
decreasing_by have := len_pos cover alone n s; omega

theorem walk_from (n s : Nat) (h : s ≤ n) : walk cover alone n s = List.range' s (n - s) := by
  rw [walk]
  split
  · rename_i lt
    have pos := len_pos cover alone n s
    have le := len_le cover alone n s lt
    rw [walk_from n _ le, List.range'_append_1]
    congr 1; omega
  · rw [show n - s = 0 by omega]; rfl
termination_by n - s
decreasing_by omega

/-- Going through the book shows each of its pages once, in order. -/
theorem every_page_once (n : Nat) : walk cover alone n 0 = List.range n := by
  rw [walk_from cover alone n 0 (Nat.zero_le _), List.range_eq_range']; rfl

/-- Every book of up to 7 pages, for a test to compare with. How many pages it has, whether it has a
cover, which pages stand alone as bits, where each view starts, and the first page of the view that
has each page. -/
def starts (n s : Nat) : List Nat :=
  if s < n then s :: starts n (s + len cover alone n s) else []
termination_by n - s
decreasing_by have := len_pos cover alone n s; omega
def cases : List String :=
  (List.range 8).flatMap fun n => [false, true].flatMap fun cover => (List.range (2 ^ n)).map fun bits =>
    let alone := fun k => bits.testBit k
    let list := fun (l : List Nat) => if l.isEmpty then "-" else ",".intercalate (l.map toString)
    s!"{n} {if cover then 1 else 0} {bits} {list (starts cover alone n 0)} {list ((List.range n).map (startOf cover alone))}"
#eval IO.println ("\n".intercalate cases)

end Pages
