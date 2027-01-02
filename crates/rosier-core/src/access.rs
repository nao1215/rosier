//! The HTTP adapter supplies credentials and receives only public session
//! handles and, on issuance, the credentials to return to this device.
use std::net::IpAddr;

#[derive(Clone)]
pub enum Credential {
    Browser { cookie: String, csrf: Option<String> },
    Native(String),
}

pub enum Action {
    Login { password: String, device: String, factor: Option<String>, native: bool, previous: Option<Credential> },
    Renew(String),
    Current(Credential),
    Logout(Credential),
    Revoke(Credential, String),
    RevokeAll(Credential),
}

pub enum Issued {
    Browser { cookie: String },
    Native { access: String, renewal: String },
}

pub struct Session {
    pub library: crate::LibraryId,
    pub id: String,
    pub csrf: Option<String>,
    pub issued: Option<Issued>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Refusal {
    Stale,
    Invalid,
    Unauthenticated,
    Unavailable,
    Limited,
    Busy,
    Internal,
}

pub trait Access: Send + Sync {
    fn session(&self, source: IpAddr, action: Action) -> Result<Session, Refusal>;
}
