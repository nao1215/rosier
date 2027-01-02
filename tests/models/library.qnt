// What the library shows while its database is read, its folders are scanned and what the user
// marked is saved, in any order.
//
// Names 0 and 1 are in folder 0, name 2 is in folder 1. What is at a name has a version, another one
// each time it is written, and 0 when nothing is there. In the library it also has a number, a new
// one each time it comes in. One written over keeps its number. So does one deleted and made anew
// before a scan saw it gone, as nothing tells the two apart. Stars are of the number. A place, where
// the user stopped in a video, is of the version. It is 10 times that and 1 or 2.
module library {
  type File = { id: int, version: int }
  type Shown = { sources: Set[int], files: int -> File, stars: int -> int, places: int -> int, foreign: int -> int }
  // A read of the database, which looks at it once. `moment` is the number of that look, or 0 before
  // it. What it `saw` has the marks given here up to number `has`.
  type Read = { at: int, moment: int, saw: Shown, has: int }
  // A scan of the folders `of`. It writes what it finds to the database, and then looks at that.
  type Scan = { of: Set[int], moment: int, saw: Shown }
  // Something given here to the file `id`.
  type Save = { place: bool, file: int, id: int, value: int, version: int, foreign: int }
  type State = {
    disk: int -> int,
    // The last version written at each name.
    written: int -> int,
    db: Shown,
    screen: Shown,
    reads: Set[Read],
    begun: int,
    // How many reads and scans have looked, and which of them is on screen.
    looks: int,
    latest: int,
    // The last number given to a file.
    ids: int,
    // The last read failed. Rosier says so.
    failed: bool,
    // The scan under way.
    scan: Set[Scan],
    again: bool,
    // Folders added to the library and not scanned yet. They are scanned before the others.
    added: Set[int],
    // All that was given here, in order, and how much of it the database has. It takes none while
    // another program holds it.
    given: List[Save],
    saved: int,
    busy: bool,
    // What was given here last to each file, unless someone changed it since.
    mine: Set[Save],
    // The numbers of files that went with their folder.
    out: Set[int],
    // What must never be. A file that was on the disk all along, in a folder of the library, went from
    // the screen. Or what the user gave to a file went from it though nobody else changed it.
    lost: bool,
    undone: bool,
    // The user stops after some steps, and what is under way comes to its end.
    steps: int,
    op: str,
    arg: int
  }

  pure val FILES = Set(0, 1, 2)
  pure def folder(f: int): int = if (f == 2) 1 else 0
  pure def none: int -> int = FILES.mapBy(_ => 0)
  pure val NO_FILE: File = { id: 0, version: 0 }
  // The files of `sources` among `files`.
  pure def held(sources: Set[int], files: int -> File): int -> File =
    FILES.mapBy(f => if (sources.contains(folder(f))) files.get(f) else NO_FILE)
  // The files of `was` as they are on the disk now. New ones have numbers after `ids`.
  pure def found(was: int -> File, disk: int -> int, ids: int): int -> File =
    FILES.mapBy(f => {
      val v = disk.get(f)
      if (v == 0) NO_FILE else { id: if (was.get(f).id == 0) ids + f + 1 else was.get(f).id, version: v } })
  // What is kept of files that are gone from the library goes too, and places go with their version.
  pure def sound(l: Shown): Shown = { ...l,
    places: FILES.mapBy(f => if (l.places.get(f) / 10 == l.files.get(f).version) l.places.get(f) else 0),
    foreign: FILES.mapBy(f => if (l.files.get(f) != NO_FILE) l.foreign.get(f) else 0),
    stars: FILES.mapBy(f => if (l.files.get(f) != NO_FILE) l.stars.get(f) else 0) }

  pure def start(disk: int -> int): State = {
    val first = { sources: Set(0), files: held(Set(0), FILES.mapBy(_ => NO_FILE).found(disk, 0)), stars: none, places: none, foreign: none }
    { disk: disk, written: disk, db: first, screen: first, reads: Set(), begun: 0, looks: 0, latest: 0, ids: 3, failed: false, scan: Set(), again: false, added: Set(),
      given: [], saved: 0, busy: false, mine: Set(), out: Set(), lost: false, undone: false, steps: 0, op: "init", arg: 0 }
  }

  pure def show(s: State, now: Shown): State = { ...s, screen: now,
    lost: s.lost or FILES.exists(f => and {
      s.screen.files.get(f) != NO_FILE, now.files.get(f) == NO_FILE,
      s.disk.get(f) == s.screen.files.get(f).version, not(s.out.contains(s.screen.files.get(f).id)) }),
    undone: s.undone or s.mine.exists(m => and {
      now.files.get(m.file).id == m.id, not(stale(s.db, m)),
      if (m.place) now.files.get(m.file).version == m.value / 10 and now.places.get(m.file) != m.value
      else now.stars.get(m.file) != m.value }) }

  // Scans the folders on screen, or later when something is being read.
  pure def rescan(s: State): State =
    if (s.reads != Set() or s.scan != Set()) { ...s, again: true }
    else {
      val new = s.added.intersect(s.screen.sources)
      val first = new != Set() and new != s.screen.sources
      // A folder taken out since is not in the database, and one put in since is not scanned.
      val scanned = (if (first) new else s.screen.sources).intersect(s.db.sources)
      val there = s.db.files.found(s.disk, s.ids)
      val files = FILES.mapBy(f => if (scanned.contains(folder(f))) there.get(f) else s.db.files.get(f))
      val db = sound({ ...s.db, files: files })
      { ...s, db: db, looks: s.looks + 1, scan: Set({ of: s.screen.sources, moment: s.looks + 1, saw: db }), again: first, added: Set(), ids: s.ids + 3 }
    }

  // A read asked for looks at once, or later than others that were asked for after it.
  pure def askRead(s: State): State = { ...s, begun: s.begun + 1,
    reads: s.reads.union(Set({ at: s.begun + 1, moment: 0, saw: s.db, has: 0 })) }
  pure def look(s: State, r: Read): State = { ...s, looks: s.looks + 1,
    reads: s.reads.exclude(Set(r)).union(Set({ ...r, moment: s.looks + 1, saw: s.db, has: s.saved })) }
  pure def beginRead(s: State): State =
    askRead(s).look({ at: s.begun + 1, moment: 0, saw: s.db, has: 0 })

  // Begins the scan that was asked for, once nothing else is under way.
  pure def goOn(s: State): State = if (s.again and s.reads == Set() and s.scan == Set()) rescan(s) else s

  // One that looked later is on screen.
  pure def tooEarly(s: State, r: Read): bool = r.moment < s.latest

  // What it lacks was not saved yet. That is added, as it will be in the database.
  pure def endRead(s: State, r: Read): State = {
    val left = { ...s, reads: s.reads.exclude(Set(r)) }
    // All is read once more.
    if (s.tooEarly(r)) beginRead(left)
    else rescan({ ...left.show(s.given.slice(r.has, s.given.length()).foldl(r.saw, (l, u) => overlay(l, u))), latest: r.moment, failed: false })
  }

  // The screen stays as it is, and what waited for the read goes on.
  pure def failRead(s: State, r: Read): State = goOn({ ...s, reads: s.reads.exclude(Set(r)), failed: true })

  pure def endScan(s: State, c: Scan): State = {
    val over = { ...s, scan: Set() }
    // Its list lacks the folders added since. The next one has them.
    if (c.of != s.screen.sources) goOn({ ...over, again: true })
    else {
      // Stars and places go with the number, and places with the version too. So those given
      // meanwhile to the version it found stay.
      val same = FILES.filter(f => c.saw.files.get(f).id == s.screen.files.get(f).id)
      val now = over.show(sound({ ...s.screen, files: held(c.of, c.saw.files),
        stars: FILES.mapBy(f => if (same.contains(f)) s.screen.stars.get(f) else 0),
        places: FILES.mapBy(f => if (same.contains(f)) s.screen.places.get(f) else 0) }))
      val new = c.moment > s.latest and held(c.of, c.saw.files) != s.screen.files
      val counted = if (new) { ...now, latest: c.moment } else over
      // Folders another rosier added or took out come with a read of the database.
      if (c.saw.sources != c.of) beginRead(counted) else goOn(counted)
    }
  }

  // Writes what was given here, unless the file is another by now or out of the library.
  pure def overlay(db: Shown, u: Save): Shown =
    if (db.files.get(u.file).id != u.id) db
    else if (not(u.place)) { ...db, stars: db.stars.set(u.file, u.value) }
    else if (db.files.get(u.file).version == u.value / 10) { ...db, places: db.places.set(u.file, u.value) }
    else db

  // A scan can keep stars already saved, but a delayed edit needs the
  // content and the last foreign revision observed by its writer.
  pure def stale(db: Shown, u: Save): bool = not(u.place) and
    (db.files.get(u.file).version != u.version or db.foreign.get(u.file) != u.foreign)
  pure def write(db: Shown, u: Save): Shown = if (stale(db, u)) db else overlay(db, u)

  pure def save(s: State, u: Save): State = {
    val now = { ...s, mine: s.mine.filter(m => (m.place, m.file) != (u.place, u.file)).union(Set(u)), given: s.given.append(u) }
    if (s.busy) now else { ...now, db: write(s.db, u), saved: now.given.length() }
  }

  pure def star(s: State, f: int, stars: int): State =
    save({ ...s, screen: { ...s.screen, stars: s.screen.stars.set(f, stars) } },
      { place: false, file: f, id: s.screen.files.get(f).id, version: s.screen.files.get(f).version, foreign: s.screen.foreign.get(f), value: stars })
  pure def watch(s: State, f: int, k: int): State = {
    val at = 10 * s.screen.files.get(f).version + k
    save({ ...s, screen: { ...s.screen, places: s.screen.places.set(f, at) } }, { place: true, file: f, id: s.screen.files.get(f).id, version: s.screen.files.get(f).version, foreign: s.screen.foreign.get(f), value: at })
  }
  pure def free(s: State): State =
    { ...s, busy: false, saved: s.given.length(), db: s.given.slice(s.saved, s.given.length()).foldl(s.db, (db, u) => write(db, u)) }

  var s: State

  action init = {
    nondet there = FILES.powerset().oneOf()
    s' = start(FILES.mapBy(f => if (there.contains(f)) 1 else 0))
  }

  action does(now: State, op: str, arg: int): bool = s' = { ...now, op: op, arg: arg, steps: s.steps + 1 }

  // The user and other programs go on.
  val goes = s.steps < 12
  val canRead = goes and s.reads.size() < 2 and s.begun < 5

  action step = any {
    // Two stars are what another rosier gives.
    { nondet f = FILES.oneOf() nondet stars = Set(0, 1, 3).oneOf()
      all { goes, s.screen.files.get(f) != NO_FILE, s.screen.stars.get(f) != stars, does(star(s, f, stars), "star", 10 * f + stars) } },
    { nondet f = FILES.oneOf() nondet k = Set(1, 2).oneOf()
      all { goes, s.screen.files.get(f) != NO_FILE, s.screen.places.get(f) != 10 * s.screen.files.get(f).version + k,
        does(watch(s, f, k), "watch", 10 * f + k) } },
    { nondet f = FILES.oneOf()
      all { goes, not(s.busy), s.db.files.get(f) != NO_FILE, s.db.stars.get(f) != 2,
        does({ ...s, db: { ...s.db, stars: s.db.stars.set(f, 2), foreign: s.db.foreign.set(f, s.db.foreign.get(f) + 1) }, mine: s.mine.filter(m => m.place or m.file != f) }, "another stars", f) } },
    { nondet f = FILES.oneOf()
      val v = s.written.get(f) + 1
      all { goes, v <= 4, does(rescan({ ...s, disk: s.disk.set(f, v), written: s.written.set(f, v) }), "write", f) } },
    { nondet f = FILES.oneOf()
      all { goes, s.disk.get(f) != 0, does(rescan({ ...s, disk: s.disk.set(f, 0) }), "delete", f) } },
    all { canRead, does(beginRead(s), "read", 0) },
    all { canRead, does(askRead(s), "read later", 0) },
    { nondet r = s.reads.oneOf() all { r.moment == 0, does(look(s, r), "read looks", r.at) } },
    all { canRead, not(s.busy), not(s.db.sources.contains(1)),
      does(beginRead({ ...s, db: { ...s.db, sources: Set(0, 1) }, added: Set(1), again: true }), "add folder", 1) },
    all { canRead, not(s.busy), s.db.sources.contains(1), s.screen.sources.contains(1),
      does(beginRead({ ...s, db: sound({ ...s.db, sources: Set(0), files: held(Set(0), s.db.files) }),
        out: s.out.union(Set(s.db.files.get(2).id)) }), "remove folder", 1) },
    all { goes or s.busy, does(if (s.busy) free(s) else { ...s, busy: true }, "busy", 0) },
    { nondet r = s.reads.oneOf() all { r.moment > 0, does(endRead(s, r), "read ends", r.at) } },
    { nondet r = s.reads.oneOf() all { goes, r.moment > 0, does(failRead(s, r), "read fails", r.at) } },
    { nondet c = s.scan.oneOf() does(endScan(s, c), "scan ends", 0) },
  }

  // Nothing is under way.
  val still = s.reads == Set() and s.scan == Set() and not(s.busy)

  // What was on the disk all along stays on screen, and so does what the user gave to a file.
  val stays = not(s.lost) and not(s.undone)
  // A place is only ever in the version it was given to, and no mark is of a file that is out.
  val ofItsFile = Set(s.db, s.screen).forall(l => l == sound(l))
  // A scan asked for while something else ran is done after it, even if that failed.
  val scanned = still implies FILES.forall(f =>
    s.screen.sources.intersect(s.db.sources).contains(folder(f)) implies s.db.files.get(f).version == s.disk.get(f))
  // In the end the database has all the user gave, and the screen shows it. Folders and files that a
  // failed read was to bring come with the next one, and rosier says so. Stars another rosier gives
  // show with the next read too.
  val saved = still implies s.mine.forall(m => s.db.files.get(m.file).id == m.id and not(stale(s.db, m)) implies
    if (m.place) s.db.files.get(m.file).version == m.value / 10 implies s.db.places.get(m.file) == m.value
    else s.db.stars.get(m.file) == m.value)
  val upToDate = still and not(s.failed) implies and {
    s.screen.sources == s.db.sources, s.screen.files == s.db.files, s.screen.places == s.db.places,
    FILES.forall(f => s.screen.stars.get(f) == s.db.stars.get(f) or s.db.stars.get(f) == 2 or
      s.mine.exists(m => m.file == f and stale(s.db, m))) }
  val invariant = stays and ofItsFile and scanned and saved and upToDate
}

// Two rosiers on one library, A (0) and B (1), with one video in it. Each scans the folder in two
// steps: it looks at the disk, and later writes what it saw to the database. In between the other one
// may write first. Each also keeps where the user stopped in the video until its writer saves that,
// and saves stars at once.
//
// What is on the disk has a version, a new one each time it is written, and 0 when nothing is there.
// It is of a life, a new one each time a file is made where none was. The database has the file by
// a number. A scan that finds another version keeps the number but not the place, which was in the
// old version. One that finds another file where it saw the old one deleted gives it a new number,
// without stars or place. Places carry the time the user stopped there, which is a count of steps.
module scans {
  type Look = { gen: int, version: int, life: int, before: int }
  type Place = { pos: int, at: int, id: int, version: int }
  // `life` is of the version the database has, and `gen` of the look that wrote it last.
  // `starsLife` is the life of the file the stars were given to.
  type Db = { id: int, version: int, missing: bool, stars: int, starsLife: int, place: Place,
              changes: int, life: int, gen: int }
  type State = {
    disk: { version: int, life: int },
    // How often the disk changed, and the last version written.
    gen: int,
    written: int,
    db: Db,
    ids: int,
    // What each rosier saw of the disk and not written yet. `before` is -1 when it saw nothing.
    looks: int -> Look,
    // Where the user stopped in each rosier, not saved yet. `pos` is 0 when there is none.
    pending: int -> Place,
    clock: int,
    // The last place the user stopped at, in either rosier.
    latest: Place,
    // The lives of files that a scan written to the database saw deleted.
    gone: Set[int],
    // A scan wrote what it saw over what a later one had written.
    badScan: bool,
    steps: int,
    op: str,
    arg: int
  }

  pure val ROSIERS = Set(0, 1)
  pure val NO_LOOK: Look = { gen: 0, version: 0, life: 0, before: -1 }
  pure val NO_PLACE: Place = { pos: 0, at: 0, id: 0, version: 0 }

  pure val first: State = {
    disk: { version: 1, life: 1 }, gen: 1, written: 1,
    db: { id: 1, version: 1, missing: false, stars: 0, starsLife: 0, place: NO_PLACE, changes: 1, life: 1, gen: 1 },
    ids: 1, looks: ROSIERS.mapBy(_ => NO_LOOK), pending: ROSIERS.mapBy(_ => NO_PLACE), clock: 0,
    latest: NO_PLACE, gone: Set(), badScan: false, steps: 0, op: "init", arg: 0
  }

  pure def lookAt(s: State): Look = { gen: s.gen, version: s.disk.version, life: s.disk.life, before: s.db.changes }

  // The database as it is after `l` was written to it.
  pure def written(s: State, l: Look): (Db, int) = {
    val d = s.db
    val changed = { ...d, changes: d.changes + 1, gen: l.gen, life: l.life }
    val new = { ...changed, id: s.ids + 1, version: l.version, missing: false, stars: 0, starsLife: 0, place: NO_PLACE }
    if (l.version == 0) (if (d.missing) d else { ...changed, missing: true, life: d.life }, s.ids)
    else if (d.missing and l.version == d.version) ({ ...changed, missing: false }, s.ids)
    else if (d.missing) (new, s.ids + 1)
    else if (l.version == d.version) (d, s.ids)
    else ({ ...changed, version: l.version, place: NO_PLACE }, s.ids)
  }

  // Rosier `r` writes what it saw. Another rosier wrote since, so it looks again.
  pure def commit(s: State, r: int): State = {
    val l = s.looks.get(r)
    if (l.before != s.db.changes) { ...s, looks: s.looks.set(r, lookAt(s)) }
    else {
      val (db, ids) = written(s, l)
      { ...s, db: db, ids: ids, looks: s.looks.set(r, NO_LOOK),
        gone: if (l.version == 0) s.gone.union(Set(l.life)) else s.gone,
        badScan: s.badScan or (db != s.db and l.gen < s.db.gen) }
    }
  }

  // The writer of `r` saves the place, unless the file is another or another version by now. A place
  // saved before in the other rosier stays when the user stopped there later.
  pure def flush(s: State, r: int): State = {
    val p = s.pending.get(r)
    val d = s.db
    val fits = p.pos != 0 and d.id == p.id and d.version == p.version
    val db = if (fits and p.at >= d.place.at) { ...d, place: p } else d
    { ...s, db: db, pending: s.pending.set(r, NO_PLACE) }
  }

  var s: State

  action init = s' = first

  action does(now: State, op: str, arg: int): bool = s' = { ...now, op: op, arg: arg, steps: s.steps + 1 }

  val goes = s.steps < 12
  val shown = s.db.id != 0 and not(s.db.missing)

  action step = any {
    all { goes, s.written < 3, does({ ...s, gen: s.gen + 1, written: s.written + 1,
      disk: { version: s.written + 1, life: if (s.disk.version == 0) s.disk.life + 1 else s.disk.life } }, "write", s.written + 1) },
    all { goes, s.disk.version != 0, does({ ...s, gen: s.gen + 1, disk: { ...s.disk, version: 0 } }, "delete", 0) },
    { nondet r = ROSIERS.oneOf()
      all { goes, s.looks.get(r).before == -1, does({ ...s, looks: s.looks.set(r, lookAt(s)) }, "look", r) } },
    { nondet r = ROSIERS.oneOf()
      all { s.looks.get(r).before != -1,
        does(commit(s, r), if (s.looks.get(r).before == s.db.changes) "commit" else "overtaken", r) } },
    { nondet r = ROSIERS.oneOf() nondet k = Set(1, 2).oneOf()
      val p = { pos: k, at: s.clock + 1, id: s.db.id, version: s.db.version }
      all { goes, shown, s.pending.get(r).pos == 0,
        does({ ...s, pending: s.pending.set(r, p), clock: s.clock + 1, latest: p }, "note", 10 * r + k) } },
    { nondet r = ROSIERS.oneOf()
      all { s.pending.get(r).pos != 0, does(flush(s, r), "flush", r) } },
    // Stars are saved at once, after the place that waits in the same writer.
    { nondet r = ROSIERS.oneOf() nondet n = Set(1, 3).oneOf()
      val f = flush(s, r)
      all { goes, shown, s.db.stars != n,
        does({ ...f, db: { ...f.db, stars: n, starsLife: f.db.life } }, "star", 10 * r + n) } },
  }

  // Nothing is under way.
  val still = ROSIERS.forall(r => s.looks.get(r).before == -1 and s.pending.get(r).pos == 0)

  // What a scan wrote is not taken back by one that saw the disk before it.
  val noOldScan = not(s.badScan)
  // A place in the database is of the version it has.
  val placeForItsVersion = s.db.place.pos != 0 implies (s.db.place.id == s.db.id and s.db.place.version == s.db.version)
  // Once saved, the database has the last place the user stopped at in the version it has, from
  // whichever rosier.
  val latestPlace = still and s.latest.id == s.db.id and s.latest.version == s.db.version implies
    (s.db.place.pos == s.latest.pos and s.db.place.at == s.latest.at)
  // Stars stay with the file they were given to. Another file made after a scan saw that one
  // deleted does not get them.
  val starsOfItsFile = s.db.stars != 0 implies not(s.gone.exists(k => s.db.starsLife <= k and k < s.db.life))
  val invariant = noOldScan and placeForItsVersion and latestPlace and starsOfItsFile
}

// The desktop (0) and the server (1) share one file. A scan may be
// interrupted, and the next one may find a new version. A mark is either
// stars (0) or a position (1). Both writers may edit from the same read.
module writers {
  type Mark = { value: int, rev: int }
  type Db = { version: int, marks: int -> Mark }
  type Edit = { kind: int, version: int, rev: int, value: int }
  type State = {
    db: Db, pending: int -> Edit, scanning: int -> int,
    reply: int -> Db, seen: int -> Db,
    steps: int, op: str, arg: int, conflict: bool, lost: bool
  }
  pure val peers = Set(0, 1)
  pure val none = { kind: 0, version: 0, rev: 0, value: 0 }
  pure val empty = { version: 0, marks: peers.mapBy(_ => { value: 0, rev: 0 }) }
  pure val first = { ...empty, version: 1 }
  var s: State
  action init = s' = {
    db: first, pending: peers.mapBy(_ => none), scanning: peers.mapBy(_ => 0),
    reply: peers.mapBy(_ => empty), seen: peers.mapBy(_ => first),
    steps: 0, op: "init", arg: 0, conflict: false, lost: false
  }
  action doStep(t: State, op: str, arg: int): bool =
    s' = { ...t, steps: s.steps + 1, op: op, arg: arg }
  val goes = s.steps < 14
  action step = {
    nondet r = peers.oneOf()
    val p = s.pending.get(r)
    val d = s.db
    val seen = s.seen.get(r)
    val reply = s.reply.get(r)
    val scan = s.scanning.get(r)
    any {
      { nondet k = peers.oneOf()
        nondet n = Set(1, 3).oneOf()
        val edit = { kind: k, version: seen.version, rev: seen.marks.get(k).rev, value: n }
        all { goes, p == none, seen.marks.get(k).value != n,
          doStep({ ...s, pending: s.pending.set(r, edit) }, "edit", r) } },
      { val old = d.marks.get(p.kind)
        val stale = p.version != d.version or p.rev != old.rev
        val now = { value: p.value, rev: old.rev + 1 }
        val db = if (stale) d else { ...d, marks: d.marks.set(p.kind, now) }
        all { p != none, doStep({ ...s, db: db, pending: s.pending.set(r, none),
          conflict: stale, lost: s.lost or (stale and db != d) or
            (db.marks.get(1 - p.kind) != d.marks.get(1 - p.kind)) }, "save", r) } },
      all { goes, scan == 0, doStep({ ...s, scanning: s.scanning.set(r, d.version) }, "scan", r) },
      { val db = if (scan == d.version) { ...d, version: d.version + 1,
          marks: d.marks.set(1, { ...d.marks.get(1), value: 0 }) } else d
        all { scan != 0, doStep({ ...s, db: db, scanning: s.scanning.set(r, 0) }, "commit", r) } },
      all { goes, reply == empty, doStep({ ...s, reply: s.reply.set(r, d) }, "read", r) },
      all { reply != empty, doStep({ ...s, reply: s.reply.set(r, empty),
        seen: s.seen.set(r, if (reply == d) reply else seen) }, "reply", r) },
      all { goes, doStep({ ...s, reply: s.reply.set(r, empty), pending: s.pending.set(r, none),
        scanning: s.scanning.set(r, 0), seen: s.seen.set(r, d) }, "restart", r) }
    }
  }
  val invariant = not(s.lost) and peers.forall(r => s.seen.get(r).version <= s.db.version and
    peers.forall(k => s.seen.get(r).marks.get(k).rev <= s.db.marks.get(k).rev))
}
