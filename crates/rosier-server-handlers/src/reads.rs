//! Translate library reads. Validators are inspected only after the use case succeeds.
use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse as _, Response};
use axum::routing::get;
use axum::{Json, Router};
use rosier_api as wire;
use rosier_core::access::Refusal;
use rosier_core::browse::{Browse, Filter, Item, Kind, Read};

use super::sessions::{client, problem};

pub fn routes(access: Arc<dyn Browse>) -> Router {
    Router::new()
        .route("/api/v1/library", get(read))
        .route("/api/v1/search", get(read))
        .route("/api/v1/items/{item_id}", get(read))
        .with_state(access)
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    source_id: Option<String>,
    kind: Option<wire::Kind>,
    favorite: Option<bool>,
    min_stars: Option<u8>,
    tag: Option<String>,
    q: Option<String>,
    limit: Option<usize>,
    cursor: Option<String>,
}

fn operation(req: &Request) -> Read {
    if let Some(id) = req.uri().path().strip_prefix("/api/v1/items/") {
        return Read::Detail(id.to_owned());
    }
    let Ok(p) = serde_urlencoded::from_str::<Params>(req.uri().query().unwrap_or_default()) else {
        return Read::Invalid;
    };
    let text = |s: &str, max| s.is_empty() || s.chars().count() > max || s.chars().any(char::is_control);
    let limit = p.limit.unwrap_or(50);
    if !(1..=100).contains(&limit)
        || p.q.is_some() != (req.uri().path() == "/api/v1/search")
        || p.q.as_deref().is_some_and(|v| text(v, 256))
        || p.tag.as_deref().is_some_and(|v| text(v, 60))
        || p.min_stars.is_some_and(|v| v > 5)
        || p.cursor.as_ref().is_some_and(|v| v.len() > 1024)
        || p.source_id.as_ref().is_some_and(|v| v.len() > 128)
    {
        return Read::Invalid;
    }
    let kind = p.kind.map(|v| match v {
        wire::Kind::Image => Kind::Image,
        wire::Kind::Book => Kind::Book,
        wire::Kind::Video => Kind::Video,
    });
    Read::Items {
        filter: Filter {
            source: p.source_id,
            kind,
            favorite: p.favorite,
            min_stars: p.min_stars,
            tag: p.tag,
            query: p.q,
            limit,
        },
        cursor: p.cursor,
    }
}

fn item(i: Item) -> Result<wire::Item, Refusal> {
    let kind = match i.kind {
        Kind::Image => wire::Kind::Image,
        Kind::Book => wire::Kind::Book,
        Kind::Video => wire::Kind::Video,
    };
    Ok(wire::Item {
        id: i.id,
        source_id: i.source,
        title: i.title,
        kind,
        item_version: i.version,
        etag: i.etag,
        favorite: i.favorite,
        stars: i.stars.try_into().map_err(|_| Refusal::Internal)?,
        tags: i.tags,
        position: None,
        duration_ms: None,
    })
}

async fn read(State(access): State<Arc<dyn Browse>>, req: Request) -> Response {
    dispatch(access, req).await.unwrap_or_else(problem)
}

async fn dispatch(access: Arc<dyn Browse>, req: Request) -> Result<Response, Refusal> {
    let (source, credential) = client(&req)?;
    let credential = credential.ok_or(Refusal::Unauthenticated)?;
    let op = operation(&req);
    let detail = matches!(op, Read::Detail(_));
    let mut page = tokio::task::spawn_blocking(move || access.read(source, credential, op))
        .await
        .map_err(|_| Refusal::Internal)??;
    if !detail {
        let items = page.items.into_iter().map(item).collect::<Result<_, _>>()?;
        return Ok(Json(wire::ItemPage { items, next_cursor: page.next }).into_response());
    }
    let item = item(page.items.pop().ok_or(Refusal::Unavailable)?)?;
    let etag = HeaderValue::from_str(&item.etag).map_err(|_| Refusal::Internal)?;
    let matched = req
        .headers()
        .get_all(header::IF_NONE_MATCH)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .map(str::trim)
        .any(|v| v == "*" || v.strip_prefix("W/").unwrap_or(v) == item.etag);
    let mut res = if matched { StatusCode::NOT_MODIFIED.into_response() } else { Json(item).into_response() };
    res.headers_mut().insert(header::ETAG, etag);
    Ok(res)
}
