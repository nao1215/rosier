//! Local enrollment. The desktop window lock has no role here.
use std::io::IsTerminal as _;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context as _, Result, ensure};
use argon2::{Algorithm, Argon2, Params, Version};
use data_encoding::{BASE32_NOPAD, BASE64URL_NOPAD};
use hmac::{Hmac, KeyInit as _, Mac as _};
use rosier_store::server::{self as db, Owner};
use serde::{Deserialize, Serialize};
use subtle::ConstantTimeEq as _;

use crate::{library::Library, local};

#[derive(clap::Subcommand)]
pub enum Command {
    /// Create the only owner. Supply the password twice at the prompt.
    Provision,
    /// Replace the password, reset MFA and revoke all sessions.
    Recover,
    /// Enroll an authenticator, replace recovery codes and revoke all sessions.
    Enroll,
    /// Remove MFA and revoke all sessions. Public access stops.
    ResetMfa,
    /// List local device handles and names.
    Devices,
    /// Revoke a device by its public handle.
    Revoke { id: String },
    /// End every session.
    RevokeAll,
}

#[derive(Serialize, Deserialize)]
pub struct Keys {
    generation: [u8; 16],
    pub key: [u8; 32],
    pub totp: Option<[u8; 20]>,
}

pub fn keys(path: &Path, owner: &Owner) -> Result<Keys> {
    let path = local::beside(path, ".owner.json");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        ensure!(std::fs::symlink_metadata(&path)?.permissions().mode() & 0o777 == 0o600, "use chmod 600 on owner keys");
    }
    let keys: Keys = local::read_json(&path)?.context("owner keys missing, recover locally")?;
    ensure!(
        keys.generation == owner.generation && keys.totp.is_some() == owner.mfa,
        "owner keys changed, recover locally"
    );
    Ok(keys)
}

pub fn now() -> Result<i64> {
    Ok(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs().try_into()?)
}

pub fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).context("OS randomness unavailable")?;
    Ok(bytes)
}

pub fn token() -> Result<String> {
    Ok(BASE64URL_NOPAD.encode(&random::<32>()?))
}

pub fn digest(key: &[u8; 32], purpose: &[u8], value: &[u8]) -> [u8; 32] {
    #[expect(clippy::expect_used, reason = "HMAC accepts any key length, always 32 here")]
    let mut mac = Hmac::<sha2::Sha256>::new_from_slice(key).expect("HMAC accepts 32 bytes");
    mac.update(purpose);
    mac.update(value);
    mac.finalize().into_bytes().into()
}

pub fn hash(password: &str, salt: &[u8; 16]) -> Result<[u8; 32]> {
    let params = Params::new(65536, 3, 1, None).map_err(|e| anyhow::anyhow!("{e}"))?;
    let mut hash = [0; 32];
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(password.as_bytes(), salt, &mut hash)
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    Ok(hash)
}

// RFC 6238, six digits, SHA-1 for authenticator interoperability.
fn code(secret: &[u8; 20], step: i64) -> Result<String> {
    let mut mac = Hmac::<sha1::Sha1>::new_from_slice(secret).map_err(|_| anyhow::anyhow!("invalid key"))?;
    mac.update(&step.to_be_bytes());
    let bytes = mac.finalize().into_bytes();
    let start = usize::from(bytes[19] & 15);
    let value = u32::from_be_bytes(bytes[start..start + 4].try_into()?) & 0x7fff_ffff;
    Ok(format!("{:06}", value % 1_000_000))
}

pub fn step(secret: &[u8; 20], given: &str, at: i64) -> Result<Option<i64>> {
    let n = at / 30;
    for counter in [n, n - 1, n + 1] {
        if bool::from(code(secret, counter)?.as_bytes().ct_eq(given.as_bytes())) {
            return Ok(Some(counter));
        }
    }
    Ok(None)
}

fn hidden(prompt: &str) -> Result<String> {
    if std::io::stdin().is_terminal() {
        return Ok(rpassword::prompt_password(prompt)?);
    }
    // A pipe for local unattended provisioning. Never accept secrets on argv.
    let mut line = String::new();
    ensure!(std::io::stdin().read_line(&mut line)? > 0, "missing input");
    Ok(line.trim_end_matches(['\r', '\n']).to_owned())
}

pub fn run(library: &Library, command: Command) -> Result<()> {
    let conn = library.writer()?;
    let previous = db::owner(&conn)?;
    let generation = previous.as_ref().map(|o| o.generation);
    let mut keys = Keys { generation: random()?, key: random()?, totp: None };
    let mut codes = Vec::new();
    let mut owner = match command {
        Command::Devices => {
            for (id, name) in db::devices(&conn)? {
                println!("{id} {name:?}");
            }
            return Ok(());
        }
        Command::Revoke { .. } | Command::RevokeAll => {
            let id = if let Command::Revoke { id } = &command { Some(id.as_str()) } else { None };
            let tx = conn.immediate()?;
            ensure!(db::revoke(&tx, id)? || id.is_none(), "unknown device");
            return tx.commit();
        }
        Command::Provision | Command::Recover => {
            ensure!(previous.is_none() == matches!(command, Command::Provision), "check owner provisioning state");
            let password = hidden("New password: ")?;
            ensure!((15..=1024).contains(&password.chars().count()), "use 15 to 1024 characters");
            ensure!(hidden("Confirm password: ")? == password, "passwords differ");
            let salt = random()?;
            Owner { generation: keys.generation, salt, hash: hash(&password, &salt)?, mfa: false }
        }
        Command::Enroll | Command::ResetMfa => {
            let owner = previous.context("provision the owner first")?;
            if matches!(command, Command::Enroll) {
                let secret = random()?;
                println!("TOTP secret (SHA1, 6 digits, 30 seconds) {}", BASE32_NOPAD.encode(&secret));
                std::io::Write::flush(&mut std::io::stdout())?;
                let supplied = hidden("Authenticator code: ")?;
                ensure!(step(&secret, &supplied, now()?)?.is_some(), "invalid authenticator code");
                keys.totp = Some(secret);
                for _ in 0..8 {
                    codes.push(BASE32_NOPAD.encode(&random::<16>()?));
                }
            }
            owner
        }
    };
    owner.generation = keys.generation;
    owner.mfa = keys.totp.is_some();
    let digests: Vec<_> = codes.iter().map(|c| digest(&keys.key, b"recovery", c.as_bytes())).collect();
    let tx = conn.immediate()?;
    ensure!(db::owner(&tx)?.map(|o| o.generation) == generation, "owner changed, retry");
    db::install(&tx, &owner, &digests)?;
    // A crash between publication and commit fails closed on generation mismatch.
    local::publish(&local::beside(&library.path, ".owner.json"), &keys, true)?;
    tx.commit()?;
    for code in codes {
        println!("Recovery code {code}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn totp_matches_the_last_six_digits_of_rfc6238() {
        let key = b"12345678901234567890";
        assert_eq!(super::step(key, "287082", 59).unwrap(), Some(1));
        assert_eq!(super::step(key, "287082", 90).unwrap(), None);
    }
}
