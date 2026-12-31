// What the board shows and saves while a picture is put on it, renamed, and steps are undone and
// redone, in whatever order that ends.
//
// There is one picture. Its name is 0 or 1. On the board it is 10 plus the name it is there by, and
// a note is 2. A scan of this rosier finds it renamed, or one of another rosier on the same library
// does. Then this one knows the old name until it scans too. Putting the picture on the board reads
// the file first, and the user may go on meanwhile. What lies on the board is saved after each
// change, unless another program holds the database, and then once it is let go.
module board {
  type State = {
    // The name on the disk, and the one this rosier knows.
    name: int,
    known: int,
    board: List[int],
    // The steps to undo, the last at the end, and those to redo.
    undo: List[List[int]],
    redo: List[List[int]],
    // What the database has.
    db: List[int],
    // The picture is read to be put on the board.
    coming: bool,
    busy: bool,
    steps: int,
    op: str,
    arg: int
  }

  pure val NOTE = 2
  pure def picture(name: int): int = 10 + name
  pure def isPicture(i: int): bool = i >= 10

  pure val first: State =
    { name: 0, known: 0, board: [], undo: [], redo: [], db: [], coming: false, busy: false, steps: 0, op: "init", arg: 0 }

  pure def renamed(items: List[int], name: int): List[int] =
    items.foldl([], (l, i) => l.append(if (isPicture(i)) picture(name) else i))
  pure def renamedAll(steps: List[List[int]], name: int): List[List[int]] = steps.foldl([], (l, b) => l.append(renamed(b, name)))

  // Keeps what lies on the board, unless the database is held. The database has the name another
  // rosier found, though this one does not know it yet.
  pure def saved(s: State): State = if (s.busy) s else { ...s, db: renamed(s.board, s.name) }

  // A step the user can undo.
  pure def change(s: State, now: List[int]): State =
    if (now == s.board) s else saved({ ...s, board: now, undo: s.undo.append(s.board), redo: [] })

  // The picture is there by the name this rosier knows now. One that is on the board already stays
  // alone.
  pure def came(s: State): State = {
    val there = s.board.select(isPicture) != []
    val done = { ...s, coming: false }
    if (there) done else change(done, s.board.append(picture(s.known)))
  }

  // This rosier learns the name, and so does all it has on the board.
  pure def learn(s: State): State =
    { ...s, known: s.name, board: renamed(s.board, s.name), undo: renamedAll(s.undo, s.name), redo: renamedAll(s.redo, s.name) }

  var s: State

  action init = s' = first

  action does(now: State, op: str, arg: int): bool = s' = { ...now, op: op, arg: arg, steps: s.steps + 1 }

  val goes = s.steps < 12
  val knows = s.known == s.name

  action step = any {
    // One that is on the board already is only shown there.
    all { goes, knows, not(s.coming), s.board.select(isPicture) == [], does({ ...s, coming: true }, "put", 0) },
    all { s.coming, does(came(s), "comes", 0) },
    // The scan renames it in the database too, and the board follows.
    all { goes, knows, does(saved(learn({ ...s, name: 1 - s.name, db: renamed(s.db, 1 - s.name) })), "rename", 1 - s.name) },
    all { goes, knows, does({ ...s, name: 1 - s.name, db: renamed(s.db, 1 - s.name) }, "rename elsewhere", 1 - s.name) },
    all { not(knows), does(saved(learn(s)), "scan", s.name) },
    all { goes, s.board.length() < 3, does(change(s, s.board.append(NOTE)), "note", 0) },
    all { goes, s.undo != [],
      does(saved({ ...s, board: s.undo[s.undo.length() - 1], undo: s.undo.slice(0, s.undo.length() - 1),
        redo: s.redo.append(s.board) }), "undo", 0) },
    all { goes, s.redo != [],
      does(saved({ ...s, board: s.redo[s.redo.length() - 1], redo: s.redo.slice(0, s.redo.length() - 1),
        undo: s.undo.append(s.board) }), "redo", 0) },
    all { goes or s.busy, does(if (s.busy) saved({ ...s, busy: false }) else { ...s, busy: true }, "busy", 0) },
    // Rosier starts again with what was saved, and nothing to undo.
    all { goes, not(s.coming), not(s.busy), does({ ...s, known: s.name, board: s.db, undo: [], redo: [] }, "restart", 0) },
  }

  // Nothing is under way.
  val still = not(s.coming) and not(s.busy) and knows

  pure def ofName(items: List[int], name: int): bool =
    items.select(isPicture).foldl(true, (ok, i) => ok and i == picture(name))
  // The picture is on the board, and in the steps to undo and redo, by the name this rosier knows.
  // The database has the name on the disk.
  val correctFiles = ofName(s.board, s.known) and ofName(s.db, s.name)
  val correctHistory = s.undo.foldl(true, (ok, b) => ok and ofName(b, s.known)) and
    s.redo.foldl(true, (ok, b) => ok and ofName(b, s.known))
  // The picture is on the board once at most.
  val once = s.board.select(isPicture).length() <= 1
  // Once saved, the database has what lies on the board.
  val savedBoard = not(s.busy) implies s.db == renamed(s.board, s.name)
  val invariant = correctFiles and correctHistory and once and savedBoard
}
