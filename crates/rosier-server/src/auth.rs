//! One owner. No connection, read snapshot or writer lock crosses a
//! password hash. A session is checked after queueing, on every operation.
use std::net::IpAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, ensure};
use data_encoding::BASE64URL_NOPAD;
use rosier_core::access::{Access, Action, Credential, Issued, Refusal, Session};
use rosier_store::server::{self as db, Event, Factor, Tokens};
use subtle::ConstantTimeEq as _;

use crate::library::Library;
use crate::owner::{digest, hash, keys, now, random, step, token};

#[derive(Default)]
struct Attempts(Vec<(IpAddr, Instant)>);

impl Attempts {
    fn admit(&mut self, source: IpAddr) -> bool {
        self.0.retain(|(_, at)| at.elapsed() < Duration::from_secs(60));
        if self.0.len() >= 20 || self.0.iter().filter(|(ip, _)| *ip == source).count() >= 5 {
            return false;
        }
        self.0.push((source, Instant::now()));
        true
    }
}

pub struct Auth {
    pub library: Arc<Library>,
    // Never restored with a backup. Restarting the service requires login.
    boot: [u8; 32],
    /// Hashed against when no owner is set up, so the answer takes as long as a wrong password.
    decoy: [u8; 16],
    attempts: Mutex<Attempts>,
    hashing: Mutex<()>,
    pub reading: Mutex<()>,
    public: bool,
}

pub(super) fn refusal(e: anyhow::Error) -> Refusal {
    if rosier_store::busy(&e) { Refusal::Busy } else { Refusal::Internal }
}

fn tokens(key: &[u8; 32], native: bool) -> Result<(Tokens, Issued)> {
    let access = token()?;
    let mut row = Tokens { access: digest(key, b"access", access.as_bytes()), renewal: None };
    let issued = if native {
        let renewal = token()?;
        row.renewal = Some(digest(key, b"renew", renewal.as_bytes()));
        Issued::Native { access, renewal }
    } else {
        Issued::Browser { cookie: access }
    };
    Ok((row, issued))
}

fn csrf(key: &[u8; 32], cookie: &str) -> String {
    BASE64URL_NOPAD.encode(&digest(key, b"csrf", cookie.as_bytes()))
}

fn authenticate(
    tx: &rosier_store::Transaction<'_>,
    key: &[u8; 32],
    credential: &Credential,
    write: bool,
    at: i64,
) -> Result<Option<String>> {
    let (value, native) = match credential {
        Credential::Native(value) => (value, true),
        Credential::Browser { cookie, csrf: value } => {
            if write && !value.as_ref().is_some_and(|s| bool::from(s.as_bytes().ct_eq(csrf(key, cookie).as_bytes()))) {
                return Ok(None);
            }
            (cookie, false)
        }
    };
    db::authenticate(tx, &digest(key, b"access", value.as_bytes()), native, at)
}

pub fn check(library: &Library, public: bool) -> Result<bool> {
    let conn = library.writer()?;
    let owner = db::owner(&conn)?;
    ensure!(!public || owner.as_ref().is_some_and(|o| o.mfa), "enroll MFA before public use");
    if let Some(owner) = &owner {
        keys(&library.path, owner)?;
    }
    Ok(owner.is_some())
}

impl Auth {
    pub fn active(&self, db: &rosier_store::Store, credential: &Credential, id: &str) -> Result<bool> {
        let (value, native) = match credential {
            Credential::Native(value) => (value, true),
            Credential::Browser { cookie, .. } => (cookie, false),
        };
        Ok(db::active(db, &digest(&self.boot, b"access", value.as_bytes()), native, now()?)?.as_deref() == Some(id))
    }

    pub fn start(library: Arc<Library>, public: bool) -> Result<Self> {
        if check(&library, public)? {
            let conn = library.writer()?;
            let tx = conn.immediate()?;
            db::revoke(&tx, None)?;
            tx.commit()?;
        }
        Ok(Self {
            library,
            boot: random()?,
            decoy: random()?,
            attempts: Mutex::default(),
            hashing: Mutex::new(()),
            reading: Mutex::new(()),
            public,
        })
    }

    fn perform(&self, source: IpAddr, action: Action) -> Result<Result<Session, Refusal>> {
        let denied = Err(Refusal::Unauthenticated);
        let mut login = None;
        if let Action::Login { password, device, factor, native, .. } = &action {
            if !(1..=1024).contains(&password.chars().count())
                || !(1..=128).contains(&device.chars().count())
                || device.chars().any(char::is_control)
                || factor.as_ref().is_some_and(|s| s.len() > 64)
            {
                return Ok(Err(Refusal::Invalid));
            }
            if !self.attempts.lock().unwrap_or_else(|e| e.into_inner()).admit(source) {
                return Ok(Err(Refusal::Limited));
            }
            let Ok(_slot) = self.hashing.try_lock() else { return Ok(Err(Refusal::Busy)) };
            let profile = db::owner(&self.library.writer()?)?;
            let result = hash(password, profile.as_ref().map_or(&self.decoy, |p| &p.salt))?;
            if let Some(p) = profile.filter(|p| bool::from(result.ct_eq(&p.hash))) {
                let keys = keys(&self.library.path, &p)?;
                let proof = if let Some(secret) = keys.totp {
                    let value = factor.as_deref().unwrap_or_default();
                    match step(&secret, value, now()?)? {
                        Some(counter) => Factor::Step(counter),
                        None => Factor::Recovery(digest(&keys.key, b"recovery", value.as_bytes())),
                    }
                } else {
                    Factor::PasswordOnly
                };
                login = Some((p.generation, proof, tokens(&self.boot, *native)?));
            }
        }
        let _guard = self.library.write_lock()?;
        let conn = self.library.writer()?;
        let tx = conn.immediate()?;
        let Some(owner) = db::owner(&tx)? else { return Ok(denied) };
        if (self.public || !source.is_loopback()) && !owner.mfa {
            return Ok(denied);
        }
        let at = now()?;
        let mut session = Session {
            library: conn.library_id().context("missing library identity")?,
            id: String::new(),
            csrf: None,
            issued: None,
        };
        match action {
            Action::Login { device, previous, .. } => {
                let Some((generation, proof, (credentials, issued))) = login else {
                    db::audit(&tx, Event::Denied)?;
                    tx.commit()?;
                    return Ok(denied);
                };
                if !db::consume(&tx, &generation, proof)? {
                    db::audit(&tx, Event::Denied)?;
                    tx.commit()?;
                    return Ok(denied);
                }
                if let Some(previous) = previous
                    && let Some(id) = authenticate(&tx, &self.boot, &previous, false, at)?
                {
                    db::revoke(&tx, Some(&id))?;
                }
                session.id = token()?;
                db::create(&tx, &session.id, &device, &credentials, at)?;
                if let Issued::Browser { cookie } = &issued {
                    session.csrf = Some(csrf(&self.boot, cookie));
                }
                session.issued = Some(issued);
            }
            Action::Renew(old) => {
                let (credentials, issued) = tokens(&self.boot, true)?;
                let old = digest(&self.boot, b"renew", old.as_bytes());
                let Some(id) = db::renew(&tx, &old, &credentials, at)? else { return Ok(denied) };
                session.id = id;
                session.issued = Some(issued);
            }
            Action::Current(ref credential)
            | Action::Logout(ref credential)
            | Action::Revoke(ref credential, _)
            | Action::RevokeAll(ref credential) => {
                let write = !matches!(action, Action::Current(_));
                let Some(id) = authenticate(&tx, &self.boot, credential, write, at)? else { return Ok(denied) };
                if let Credential::Browser { cookie, .. } = credential {
                    session.csrf = Some(csrf(&self.boot, cookie));
                }
                if write {
                    let target = match &action {
                        Action::RevokeAll(_) => None,
                        Action::Revoke(_, target) => Some(target.as_str()),
                        _ => Some(id.as_str()),
                    };
                    if !db::revoke(&tx, target)? {
                        return Ok(Err(Refusal::Unavailable));
                    }
                }
                session.id = id;
            }
        }
        tx.commit()?;
        Ok(Ok(session))
    }
}

impl Access for Auth {
    fn session(&self, source: IpAddr, action: Action) -> Result<Session, Refusal> {
        self.perform(source, action).map_err(refusal)?
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attempts_share_the_account_limit_across_sources() {
        let mut rates = Attempts::default();
        for ip in 1..=4 {
            let source = IpAddr::from([192, 0, 2, ip]);
            for _ in 0..5 {
                assert!(rates.admit(source));
            }
            assert!(!rates.admit(source));
        }
        assert!(!rates.admit(IpAddr::from([192, 0, 2, 5])));
        rates.0[0].1 -= Duration::from_secs(60);
        assert!(rates.admit(IpAddr::from([192, 0, 2, 5])));
    }

    #[test]
    fn public_start_requires_mfa_and_concurrent_login_does_not_allocate_another_hash() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.db");
        crate::library::initialize(&path).unwrap();
        let library = Arc::new(Library::open(&path, &path).unwrap());
        assert!(Auth::start(library.clone(), true).is_err());
        let auth = Auth::start(library, false).unwrap();
        let _slot = auth.hashing.lock().unwrap();
        let login = Action::Login {
            password: "attempt".into(),
            device: "test".into(),
            native: true,
            previous: None,
            factor: None,
        };
        assert!(matches!(auth.session(IpAddr::from([127, 0, 0, 1]), login), Err(Refusal::Busy)));
    }
}
