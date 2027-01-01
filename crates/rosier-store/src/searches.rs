//! Named searches. Filter codes are interpreted by the desktop.
use anyhow::Result;
use rusqlite::params;

use super::Store;

pub struct Search<S> {
    pub name: S,
    pub text: S,
    pub kind: u32,
    pub orientation: u32,
    pub used: i64,
}

pub enum SearchChange<'a> {
    New(Search<&'a str>),
    Rename { search: Search<&'a str>, to: &'a str },
    Used(Search<&'a str>, i64),
    Delete(Search<&'a str>),
}

/// Read all searches, skipping filters the caller does not recognize.
pub fn searches<T>(conn: &Store, decode: impl Fn(Search<String>) -> Option<T>) -> Result<Vec<T>> {
    let mut st = conn.sql.prepare("SELECT name, text, kind, orientation, used FROM search")?;
    let rows = st.query_map([], |r| {
        Ok(Search { name: r.get(0)?, text: r.get(1)?, kind: r.get(2)?, orientation: r.get(3)?, used: r.get(4)? })
    })?;
    Ok(rows.filter_map(|row| row.map(&decode).transpose()).collect::<rusqlite::Result<_>>()?)
}

/// Makes `change` to the searches. Another rosier can have kept another search under the
/// name meanwhile. Both stay, as nobody was asked, and the later one has a number after its
/// name.
pub fn change_searches(conn: &Store, change: SearchChange<'_>) -> Result<()> {
    use SearchChange as Change;
    // The one row `s` is, by its name or the one with a number.
    let row = |s: &Search<&str>| -> Result<Option<i64>> {
        let (text, kind, orientation) = (s.text, s.kind, s.orientation);
        let mut st = conn.sql.prepare(
            "SELECT rowid, name FROM search WHERE text = ?1 AND kind = ?2 AND orientation = ?3 ORDER BY name <> ?4, rowid",
        )?;
        let rows =
            st.query_map(params![text, kind, orientation, s.name], |r| Ok((r.get(0)?, r.get::<_, String>(1)?)))?;
        for row in rows {
            let (id, name) = row?;
            let number = name.strip_prefix(s.name);
            let numbered = |n: &str| n.strip_prefix(' ').is_some_and(|n| n.parse::<u32>().is_ok());
            if number.is_some_and(|n| n.is_empty() || numbered(n)) {
                return Ok(Some(id));
            }
        }
        Ok(None)
    };
    // `name`, with a number if another has it.
    let free = |name: &str, but: Option<i64>| -> Result<String> {
        let mut st = conn.sql.prepare("SELECT 1 FROM search WHERE name = ?1 AND rowid IS NOT ?2")?;
        let mut new = name.to_string();
        for n in 2.. {
            if !st.exists(params![new, but])? {
                break;
            }
            new = format!("{name} {n}");
        }
        Ok(new)
    };
    match change {
        Change::New(s) => {
            if row(&s)?.is_none() {
                let (text, kind, orientation) = (s.text, s.kind, s.orientation);
                conn.sql.execute(
                    "INSERT INTO search (name, text, kind, orientation, used) VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![free(s.name, None)?, text, kind, orientation, s.used],
                )?;
            }
        }
        Change::Rename { search, to } => {
            if let Some(id) = row(&search)? {
                conn.sql.execute("UPDATE search SET name = ?2 WHERE rowid = ?1", params![id, free(to, Some(id))?])?;
            }
        }
        Change::Used(s, at) => {
            if let Some(id) = row(&s)? {
                conn.sql.execute("UPDATE search SET used = ?2 WHERE rowid = ?1", params![id, at])?;
            }
        }
        Change::Delete(s) => {
            if let Some(id) = row(&s)? {
                conn.sql.execute("DELETE FROM search WHERE rowid = ?1", [id])?;
            }
        }
    }
    Ok(())
}
