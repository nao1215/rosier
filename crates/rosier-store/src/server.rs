//! Persistence of the local owner's credentials. Only digests cross into SQL.
use anyhow::{Result, ensure};
use rusqlite::{OptionalExtension as _, params};

use crate::{Store, Transaction};

pub struct Owner {
    pub generation: [u8; 16],
    pub salt: [u8; 16],
    pub hash: [u8; 32],
    pub mfa: bool,
}

pub fn owner(db: &Store) -> Result<Option<Owner>> {
    Ok(db
        .sql
        .query_row("SELECT generation, salt, password_hash, mfa FROM server_owner WHERE one=1", [], |r| {
            Ok(Owner { generation: r.get(0)?, salt: r.get(1)?, hash: r.get(2)?, mfa: r.get(3)? })
        })
        .optional()?)
}

pub fn install(tx: &Transaction<'_>, new: &Owner, recovery: &[[u8; 32]]) -> Result<()> {
    tx.sql.execute(
        "INSERT OR REPLACE INTO server_owner(one,generation,salt,password_hash,mfa)
        VALUES (1,?1,?2,?3,?4)",
        params![new.generation, new.salt, new.hash, new.mfa],
    )?;
    tx.sql.execute("DELETE FROM server_recovery", [])?;
    for digest in recovery {
        tx.sql.execute("INSERT INTO server_recovery(digest) VALUES (?1)", [digest])?;
    }
    revoke(tx, None)?;
    audit(tx, Event::OwnerChanged)
}

pub enum Factor {
    PasswordOnly,
    Step(i64),
    Recovery([u8; 32]),
}

/// Recheck the password generation after hashing outside the transaction.
/// Both kinds of second factor can be spent only once.
pub fn consume(tx: &Transaction<'_>, generation: &[u8; 16], factor: Factor) -> Result<bool> {
    let Some(owner) = owner(tx)?.filter(|o| &o.generation == generation) else { return Ok(false) };
    Ok(match factor {
        Factor::PasswordOnly => !owner.mfa,
        Factor::Step(step) => {
            owner.mfa && tx.sql.execute("UPDATE server_owner SET last_step=?1 WHERE last_step < ?1", [step])? == 1
        }
        Factor::Recovery(digest) => {
            owner.mfa && tx.sql.execute("DELETE FROM server_recovery WHERE digest=?1", [digest])? == 1
        }
    })
}

pub enum Event {
    OwnerChanged,
    Login,
    Denied,
    Renew,
    Revoke,
}

pub fn audit(tx: &Transaction<'_>, event: Event) -> Result<()> {
    let name = match event {
        Event::OwnerChanged => "owner_changed",
        Event::Login => "login",
        Event::Denied => "denied",
        Event::Renew => "renew",
        Event::Revoke => "revoke",
    };
    tx.sql.execute("INSERT INTO server_audit(at,event) VALUES(unixepoch(),?1)", [name])?;
    tx.sql.execute("DELETE FROM server_audit WHERE id <= (SELECT MAX(id)-512 FROM server_audit)", [])?;
    Ok(())
}

pub struct Tokens {
    pub access: [u8; 32],
    pub renewal: Option<[u8; 32]>,
}

pub fn create(tx: &Transaction<'_>, id: &str, device: &str, tokens: &Tokens, at: i64) -> Result<()> {
    tx.sql.execute(
        "DELETE FROM server_session WHERE created <= ?1 OR touched <= ?2",
        params![at - ABSOLUTE, at - IDLE],
    )?;
    tx.sql.execute(
        "INSERT INTO server_session(id,device,access,renewal,created,touched,issued)
        VALUES(?1,?2,?3,?4,?5,?5,?5)",
        params![id, device, tokens.access, tokens.renewal, at],
    )?;
    audit(tx, Event::Login)
}

pub const ACCESS: i64 = 300;
const IDLE: i64 = 1800;
const ABSOLUTE: i64 = 86400;

pub fn authenticate(tx: &Transaction<'_>, digest: &[u8; 32], native: bool, at: i64) -> Result<Option<String>> {
    let id = active(tx, digest, native, at)?;
    if let Some(id) = &id {
        tx.sql.execute("UPDATE server_session SET touched=?1 WHERE id=?2 AND touched<>?1", params![at, id])?;
    }
    Ok(id)
}

/// Check admitted work at completion without extending its idle deadline.
pub fn active(tx: &Store, digest: &[u8; 32], native: bool, at: i64) -> Result<Option<String>> {
    Ok(tx
        .sql
        .query_row(
            "SELECT id FROM server_session WHERE access=?2 AND (renewal IS NOT NULL)=?3
         AND created > ?4 AND touched > ?5 AND touched <= ?1 AND (?3=0 OR issued > ?6)",
            params![at, digest, native, at - ABSOLUTE, at - IDLE, at - ACCESS],
            |r| r.get(0),
        )
        .optional()?)
}

pub fn renew(tx: &Transaction<'_>, old: &[u8; 32], new: &Tokens, at: i64) -> Result<Option<String>> {
    ensure!(new.renewal.is_some(), "native credentials required");
    let id = tx
        .sql
        .query_row(
            "UPDATE server_session SET access=?1,renewal=?2,issued=?3,touched=?3 WHERE renewal=?4
         AND created > ?5 AND touched > ?6 AND touched <= ?3 RETURNING id",
            params![new.access, new.renewal, at, old, at - ABSOLUTE, at - IDLE],
            |r| r.get(0),
        )
        .optional()?;
    if id.is_some() {
        audit(tx, Event::Renew)?;
    }
    Ok(id)
}

pub fn revoke(tx: &Transaction<'_>, id: Option<&str>) -> Result<bool> {
    let n = tx.sql.execute("DELETE FROM server_session WHERE ?1 IS NULL OR id=?1", [id])?;
    audit(tx, Event::Revoke)?;
    Ok(n != 0)
}

pub fn devices(db: &Store) -> Result<Vec<(String, String)>> {
    let mut st = db.sql.prepare("SELECT id,device FROM server_session ORDER BY touched DESC")?;
    Ok(st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expiry_and_rotation_are_atomic_on_the_database_clock_supplied_by_the_server() {
        let (_dir, db) = crate::tests::tmpdb();
        let tx = db.immediate().unwrap();
        let old = Tokens { access: [1; 32], renewal: Some([2; 32]) };
        let new = Tokens { access: [3; 32], renewal: Some([4; 32]) };
        create(&tx, "phone", "test", &old, 0).unwrap();
        assert!(authenticate(&tx, &[1; 32], false, 1).unwrap().is_none());
        assert!(authenticate(&tx, &[1; 32], true, ACCESS - 1).unwrap().is_some());
        assert!(authenticate(&tx, &[1; 32], true, ACCESS).unwrap().is_none());
        assert!(renew(&tx, &[2; 32], &new, ACCESS).unwrap().is_some());
        assert!(renew(&tx, &[2; 32], &old, ACCESS).unwrap().is_none());
        assert!(authenticate(&tx, &[1; 32], true, ACCESS).unwrap().is_none());
        assert!(authenticate(&tx, &[3; 32], true, ACCESS).unwrap().is_some());
        assert!(renew(&tx, &[4; 32], &old, ACCESS + IDLE).unwrap().is_none());
        let browser = Tokens { access: [5; 32], renewal: None };
        create(&tx, "browser", "test", &browser, 0).unwrap();
        for at in (0..ABSOLUTE).step_by(900) {
            assert!(authenticate(&tx, &[5; 32], false, at).unwrap().is_some());
        }
        assert!(authenticate(&tx, &[5; 32], false, ABSOLUTE).unwrap().is_none());
        tx.commit().unwrap();
    }

    #[test]
    fn recovery_and_totp_are_single_use_and_audit_is_bounded() {
        let (_dir, db) = crate::tests::tmpdb();
        let tx = db.immediate().unwrap();
        let profile = Owner { generation: [1; 16], salt: [2; 16], hash: [3; 32], mfa: true };
        install(&tx, &profile, &[[4; 32]]).unwrap();
        assert!(!consume(&tx, &[0; 16], Factor::Step(30)).unwrap());
        assert!(!consume(&tx, &[1; 16], Factor::PasswordOnly).unwrap());
        assert!(consume(&tx, &[1; 16], Factor::Step(30)).unwrap());
        assert!(!consume(&tx, &[1; 16], Factor::Step(30)).unwrap());
        assert!(consume(&tx, &[1; 16], Factor::Recovery([4; 32])).unwrap());
        assert!(!consume(&tx, &[1; 16], Factor::Recovery([4; 32])).unwrap());
        for _ in 0..520 {
            audit(&tx, Event::Denied).unwrap();
        }
        assert_eq!(tx.sql.query_row("SELECT count(*) FROM server_audit", [], |r| r.get::<_, i64>(0)).unwrap(), 512);
        tx.commit().unwrap();
    }
}
