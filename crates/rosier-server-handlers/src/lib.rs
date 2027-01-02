//! Transport-only probes. Nothing under /api/v1 is mounted before authentication.

use axum::Router;
use axum::extract::Request;
use axum::http::{HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::Response;
use axum::routing::get;

/// The readiness snapshot belongs to the application. Probes never queue behind scans.
pub fn probes(ready: impl Fn() -> bool + Clone + Send + Sync + 'static) -> Router {
    Router::new()
        .route("/livez", get(|| async { StatusCode::OK }))
        .route(
            "/readyz",
            get(move || async move { if ready() { StatusCode::OK } else { StatusCode::SERVICE_UNAVAILABLE } }),
        )
        .layer(middleware::from_fn(request_id))
}

async fn request_id(request: Request, next: Next) -> Result<Response, StatusCode> {
    let request_id = uuid::Uuid::new_v4().to_string();
    // Even the method, path and incoming request ID can carry arbitrary text.
    let mut response = next.run(request).await;
    let value = HeaderValue::from_str(&request_id).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    response.headers_mut().insert("x-request-id", value);
    response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    tracing::info!(request_id, status = response.status().as_u16(), "request");
    Ok(response)
}
