//! HTTP translation for probes and owner use cases.
mod reads;
mod sessions;
pub use sessions::{Https, problem};

use axum::Router;
use axum::extract::Request;
use axum::http::{HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::Response;
use axum::routing::get;

/// The readiness snapshot belongs to the application. Probes never queue behind scans.
pub fn router<A: rosier_core::access::Access + rosier_core::browse::Browse + 'static>(
    ready: impl Fn() -> bool + Clone + Send + Sync + 'static,
    access: std::sync::Arc<A>,
) -> Router {
    Router::new()
        .route("/livez", get(|| async { StatusCode::OK }))
        .route(
            "/readyz",
            get(move || async move { if ready() { StatusCode::OK } else { StatusCode::SERVICE_UNAVAILABLE } }),
        )
        .merge(reads::routes(access.clone()))
        .merge(sessions::sessions(access))
        .layer(middleware::from_fn(request_id))
}

async fn request_id(request: Request, next: Next) -> Result<Response, StatusCode> {
    let request_id = uuid::Uuid::new_v4().to_string();
    // Even the method, path and incoming request ID can carry arbitrary text.
    let api = request.uri().path().starts_with("/api/v1/");
    let mut response = next.run(request).await;
    let value = HeaderValue::from_str(&request_id).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    response.headers_mut().insert("x-request-id", value);
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static(if api { "private, no-store" } else { "no-store" }));
    tracing::info!(request_id, status = response.status().as_u16(), "request");
    Ok(response)
}
