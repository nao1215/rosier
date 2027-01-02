//! Authentication transport. Only a trusted TLS adapter may attach Https.
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;

use axum::body::to_bytes;
use axum::extract::{ConnectInfo, Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::response::{IntoResponse as _, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use rosier_api::{self as wire, ErrorCode};
use rosier_core::access::{Access, Action, Credential, Issued, Refusal, Session};

#[derive(Clone)]
pub struct Https {
    pub origin: String,
    pub source: IpAddr,
}

pub fn sessions(access: Arc<dyn Access>) -> Router {
    Router::new()
        .route("/api/v1/sessions", post(handle).delete(handle))
        .route("/api/v1/sessions/native", post(handle))
        .route("/api/v1/sessions/renew", post(handle))
        .route("/api/v1/sessions/current", get(handle).delete(handle))
        .route("/api/v1/sessions/{session_id}", delete(handle))
        .with_state(access)
}

pub fn problem(error: Refusal) -> Response {
    let (status, code, title) = match error {
        Refusal::Stale => (StatusCode::CONFLICT, ErrorCode::Stale, "Page expired"),
        Refusal::Invalid => (StatusCode::BAD_REQUEST, ErrorCode::Invalid, "Invalid request"),
        Refusal::Unauthenticated => (StatusCode::UNAUTHORIZED, ErrorCode::Unauthenticated, "Authentication required"),
        Refusal::Unavailable => (StatusCode::NOT_FOUND, ErrorCode::Unavailable, "Resource unavailable."),
        Refusal::Limited => (StatusCode::TOO_MANY_REQUESTS, ErrorCode::RateLimited, "Too many requests"),
        Refusal::Busy => (StatusCode::SERVICE_UNAVAILABLE, ErrorCode::Busy, "Service busy"),
        Refusal::Internal => (StatusCode::INTERNAL_SERVER_ERROR, ErrorCode::Internal, "Service error"),
    };
    let reason = serde_json::to_value(code).unwrap_or_default();
    let error = wire::ApiError {
        problem_type: format!("/api/v1/problems/{}", reason.as_str().unwrap_or("internal")),
        title: title.into(),
        status: status.as_u16(),
        detail: None,
        code,
    };
    let mut res = (status, Json(error)).into_response();
    res.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("application/problem+json"));
    if matches!(status, StatusCode::TOO_MANY_REQUESTS | StatusCode::SERVICE_UNAVAILABLE) {
        res.headers_mut().insert(header::RETRY_AFTER, HeaderValue::from_static("60"));
    }
    res
}

fn single<'a>(headers: &'a HeaderMap, name: &str) -> Result<Option<&'a str>, Refusal> {
    let mut values = headers.get_all(name).iter();
    let first = values.next().map(|v| v.to_str().map_err(|_| Refusal::Unauthenticated)).transpose()?;
    if values.next().is_some() {
        return Err(Refusal::Unauthenticated);
    }
    Ok(first)
}

pub(super) fn client(req: &Request) -> Result<(IpAddr, Option<Credential>), Refusal> {
    let headers = req.headers();
    let tls = req.extensions().get::<Https>();
    let source = tls
        .map(|h| h.source)
        .or_else(|| req.extensions().get::<ConnectInfo<SocketAddr>>().map(|c| c.0.ip()))
        .ok_or(Refusal::Unauthenticated)?;
    let origin = single(headers, "origin")?;
    let browser = origin.is_some()
        || headers.contains_key(header::COOKIE)
        || req.uri().path() == "/api/v1/sessions" && req.method() == Method::POST;
    let auth = single(headers, "authorization")?;
    if browser {
        let tls = tls.ok_or(Refusal::Unauthenticated)?;
        let write = !matches!(*req.method(), Method::GET | Method::HEAD);
        if auth.is_some() || (write || origin.is_some()) && origin != Some(tls.origin.as_str()) {
            return Err(Refusal::Unauthenticated);
        }
        let mut cookies = single(headers, "cookie")?
            .unwrap_or_default()
            .split(';')
            .filter_map(|v| v.trim().strip_prefix("rosier_session="));
        let cookie = cookies.next();
        if cookies.next().is_some() {
            return Err(Refusal::Unauthenticated);
        }
        let csrf = single(headers, "x-csrf-token")?.map(str::to_owned);
        Ok((source, cookie.map(|cookie| Credential::Browser { cookie: cookie.into(), csrf })))
    } else {
        let access = auth.map(|h| h.strip_prefix("Bearer ").ok_or(Refusal::Unauthenticated)).transpose()?;
        Ok((source, access.map(|t| Credential::Native(t.into()))))
    }
}

async fn handle(State(access): State<Arc<dyn Access>>, req: Request) -> Response {
    dispatch(access, req).await.unwrap_or_else(problem)
}

async fn dispatch(access: Arc<dyn Access>, req: Request) -> Result<Response, Refusal> {
    let (source, credentials) = client(&req)?;
    if req.uri().query().is_some() {
        return Err(Refusal::Invalid);
    }
    let path = req.uri().path().trim_start_matches("/api/v1/sessions");
    let login = req.method() == Method::POST && matches!(path, "" | "/native");
    let delete = req.method() == Method::DELETE;
    let clear = delete && matches!(path, "" | "/current");
    let action = if login {
        let native = path == "/native";
        if native && (req.headers().contains_key(header::ORIGIN) || req.headers().contains_key(header::COOKIE)) {
            return Err(Refusal::Unauthenticated);
        }
        if single(req.headers(), "content-type")?.and_then(|s| s.split(';').next()) != Some("application/json") {
            return Err(Refusal::Invalid);
        }
        let bytes = to_bytes(req.into_body(), 8192).await.map_err(|_| Refusal::Invalid)?;
        let body: wire::Login = serde_json::from_slice(&bytes).map_err(|_| Refusal::Invalid)?;
        Action::Login {
            password: body.password,
            factor: body.factor,
            device: body.device_name,
            native,
            previous: credentials,
        }
    } else {
        let credential = credentials.ok_or(Refusal::Unauthenticated)?;
        match (delete, path) {
            (false, "/renew") => {
                let Credential::Native(token) = credential else { return Err(Refusal::Unauthenticated) };
                Action::Renew(token)
            }
            (false, _) => Action::Current(credential),
            (true, "/current") => Action::Logout(credential),
            (true, "") => Action::RevokeAll(credential),
            (true, path) => Action::Revoke(credential, path[1..].into()),
        }
    };
    let session =
        tokio::task::spawn_blocking(move || access.session(source, action)).await.map_err(|_| Refusal::Internal)??;
    if delete {
        let mut res = StatusCode::NO_CONTENT.into_response();
        if clear {
            res.headers_mut().insert(
                header::SET_COOKIE,
                HeaderValue::from_static("rosier_session=; Max-Age=0; Path=/api/v1; Secure; HttpOnly; SameSite=Strict"),
            );
        }
        Ok(res)
    } else {
        response(session, login)
    }
}

fn response(session: Session, login: bool) -> Result<Response, Refusal> {
    let mut body = wire::Session {
        api_version: wire::API_VERSION,
        capability_version: wire::CAPABILITY_VERSION,
        library_id: session.library.to_string(),
        session_id: session.id,
        csrf_token: session.csrf,
        access_token: None,
        renewal_token: None,
        expires_in: None,
        allowed_operations: [
            "currentSession",
            "logout",
            "revokeSession",
            "revokeAll",
            "listItems",
            "search",
            "getItem",
        ]
        .map(String::from)
        .into(),
        max_page_size: 100,
        max_search_chars: 256,
        media: wire::MediaSupport {
            thumbnail_sizes: vec![],
            image_types: vec![],
            video_types: vec![],
            byte_ranges: false,
        },
    };
    let mut headers = HeaderMap::new();
    match session.issued {
        Some(Issued::Browser { cookie }) => {
            let value = format!("rosier_session={cookie}; Path=/api/v1; Secure; HttpOnly; SameSite=Strict");
            headers.insert(header::SET_COOKIE, HeaderValue::from_str(&value).map_err(|_| Refusal::Internal)?);
        }
        Some(Issued::Native { access, renewal }) => {
            body.access_token = Some(access);
            body.renewal_token = Some(renewal);
            body.expires_in = Some(300);
        }
        None => {}
    }
    if body.csrf_token.is_none() {
        body.allowed_operations.push("renew".into());
    }
    let status = if login { StatusCode::CREATED } else { StatusCode::OK };
    Ok((status, headers, Json(body)).into_response())
}
