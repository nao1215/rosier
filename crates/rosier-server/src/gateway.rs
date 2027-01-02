//! A loopback HTTP listener. Only one explicitly authenticated local TLS
//! proxy can supply public request metadata. Do not trust a forwarded chain.
use std::collections::VecDeque;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, ensure};
use axum::body::{Body, to_bytes};
use axum::extract::{ConnectInfo, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, Uri, header};
use axum::middleware::Next;
use axum::response::{IntoResponse as _, Response};
use axum::{Extension, Router, middleware};
use hyper_util::{rt::TokioIo, service::TowerToHyperService};
use rosier_core::access::Refusal;
use rosier_server_handlers::{Https, problem};
use serde::{Deserialize, Serialize};
use subtle::ConstantTimeEq as _;
use tokio::net::TcpListener;
use tokio::sync::Semaphore;
use tokio::time::timeout;

use crate::local::Config;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Proxy {
    origin: String,
    peer: IpAddr,
}

struct Public {
    origin: String,
    peer: IpAddr,
    secret: String,
}

pub struct Gateway {
    public: Option<Public>,
    requests: Mutex<VecDeque<(Instant, IpAddr)>>,
}

impl Gateway {
    pub fn configured(config: &Config) -> Result<Self> {
        config.check_credentials()?;
        let mut public = None;
        if let Some(proxy) = &config.proxy {
            ensure!(proxy.peer.is_loopback(), "proxy must connect from loopback");
            let origin = &proxy.origin;
            let valid = origin.parse::<Uri>().ok().is_some_and(|uri| {
                let Some(authority) = uri.authority() else { return false };
                let host = authority.host();
                let port = authority.port_u16();
                let canonical = match port {
                    Some(443 | 0) => return false,
                    Some(n) => format!("https://{host}:{n}"),
                    None => format!("https://{host}"),
                };
                canonical == *origin
                    && !host.is_empty()
                    && host.split('.').all(|label| {
                        !label.is_empty()
                            && !label.starts_with('-')
                            && !label.ends_with('-')
                            && label.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
                    })
            });
            ensure!(valid, "configure one canonical HTTPS origin without path");
            let name = config.credential_env.as_ref().context("public access requires credential_env")?;
            let secret = std::env::var(name).context("missing proxy credential")?;
            ensure!(
                secret.len() >= 32 && secret.bytes().all(|c| c.is_ascii_graphic()),
                "use a random proxy credential of at least 32 ASCII characters"
            );
            public = Some(Public { origin: origin.clone(), peer: proxy.peer, secret });
        }
        Ok(Self { public, requests: Mutex::default() })
    }

    fn identify(&self, request: &mut Request, peer: IpAddr, bind: SocketAddr) -> Option<IpAddr> {
        let h = request.headers();
        let host = one(h, "host")?;
        if request.uri().authority().is_some() || h.contains_key("forwarded") || h.contains_key("x-real-ip") {
            return None;
        }
        // Local process monitors still use the empty probes in proxy mode.
        let probe = matches!(request.uri().path(), "/livez" | "/readyz");
        if let Some(public) = &self.public
            && !probe
        {
            if peer != public.peer
                || host != public.origin.strip_prefix("https://")?
                || one(h, "x-forwarded-proto")? != "https"
                || one(h, "x-forwarded-host")? != host
                || !bool::from(public.secret.as_bytes().ct_eq(one(h, "x-rosier-proxy")?.as_bytes()))
                || (h.contains_key("origin") && one(h, "origin")? != public.origin)
                || h.keys().any(|k| {
                    k.as_str().starts_with("x-forwarded-")
                        && !matches!(k.as_str(), "x-forwarded-proto" | "x-forwarded-host" | "x-forwarded-for")
                })
            {
                return None;
            }
            let source = one(h, "x-forwarded-for")?.parse::<IpAddr>().ok()?;
            request.headers_mut().remove("x-rosier-proxy");
            request.extensions_mut().insert(Https { origin: public.origin.clone(), source });
            Some(source)
        } else {
            if !peer.is_loopback()
                || h.contains_key("origin")
                || h.contains_key("x-rosier-proxy")
                || h.keys().any(|key| key.as_str().starts_with("x-forwarded-"))
                || !(host == bind.to_string()
                    || host == "localhost"
                    || host == format!("localhost:{}", bind.port())
                    || (bind.port() == 80 && host == bind.ip().to_string()))
            {
                return None;
            }
            Some(peer)
        }
    }

    fn admit(&self, ip: IpAddr) -> bool {
        let mut seen = self.requests.lock().unwrap_or_else(|e| e.into_inner());
        while seen.front().is_some_and(|(at, _)| at.elapsed() >= Duration::from_secs(60)) {
            seen.pop_front();
        }
        if seen.len() >= 600 || seen.iter().filter(|(_, v)| *v == ip).count() >= 120 {
            return false;
        }
        seen.push_back((Instant::now(), ip));
        true
    }
}

fn one<'a>(h: &'a HeaderMap, name: &str) -> Option<&'a str> {
    let mut values = h.get_all(name).iter();
    let first = values.next()?.to_str().ok()?;
    if values.next().is_some() { None } else { Some(first) }
}

async fn filter(
    State((gateway, bind)): State<(Arc<Gateway>, SocketAddr)>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    mut req: Request,
    next: Next,
) -> Response {
    let mut res = match gateway.identify(&mut req, peer.ip(), bind) {
        None => problem(Refusal::Unauthenticated),
        Some(ip) if req.uri().path().starts_with("/api/") && !gateway.admit(ip) => problem(Refusal::Limited),
        Some(_) if req.uri().to_string().len() > 4096 => problem(Refusal::Invalid),
        Some(_) => {
            let (parts, body) = req.into_parts();
            match timeout(Duration::from_secs(5), to_bytes(body, 8192)).await {
                Ok(Ok(bytes)) => {
                    timeout(Duration::from_secs(10), next.run(Request::from_parts(parts, Body::from(bytes))))
                        .await
                        .unwrap_or_else(|_| problem(Refusal::Busy))
                }
                Ok(Err(_)) => problem(Refusal::Invalid),
                Err(_) => StatusCode::REQUEST_TIMEOUT.into_response(),
            }
        }
    };
    let h = res.headers_mut();
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, no-store"));
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("default-src 'none'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'"),
    );
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    h.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    res
}

pub async fn serve(listener: TcpListener, app: Router, gateway: Gateway) -> std::io::Result<()> {
    let state = (Arc::new(gateway), listener.local_addr()?);
    let app = app.layer(middleware::from_fn_with_state(state, filter));
    let slots = Arc::new(Semaphore::new(32));
    loop {
        let (socket, peer) = match listener.accept().await {
            Ok(accepted) => accepted,
            // A client gone before it was taken in is no reason to stop. Out of file descriptors
            // or memory, the next try waits a second, as axum's own loop does.
            Err(e) if is_connection_error(&e) => continue,
            Err(e) => {
                tracing::warn!(error = %e, "cannot accept a connection, trying again in a second");
                tokio::time::sleep(Duration::from_secs(1)).await;
                continue;
            }
        };
        let Ok(slot) = slots.clone().try_acquire_owned() else { continue };
        let service = TowerToHyperService::new(app.clone().layer(Extension(ConnectInfo(peer))));
        tokio::spawn(async move {
            let _slot = slot;
            let mut builder = hyper::server::conn::http1::Builder::new();
            builder.keep_alive(false).max_headers(64).max_buf_size(16384);
            let connection = builder.serve_connection(TokioIo::new(socket), service);
            let _ = timeout(Duration::from_secs(15), connection).await;
        });
    }
}

fn is_connection_error(e: &std::io::Error) -> bool {
    use std::io::ErrorKind::{ConnectionAborted, ConnectionRefused, ConnectionReset};
    matches!(e.kind(), ConnectionRefused | ConnectionAborted | ConnectionReset)
}
