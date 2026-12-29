use std::sync::Arc;

use axum::{
    body::Body,
    http::{Request, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
};
use rmcp::transport::streamable_http_server::{
    session::local::LocalSessionManager,
    StreamableHttpServerConfig, StreamableHttpService,
};

use crate::store::MemoryStore;
use crate::tools::FerritinaTools;
use crate::web;

pub fn streamable_http_service(
    store: Arc<MemoryStore>,
    allowed_hosts: Vec<String>,
) -> StreamableHttpService<FerritinaTools, LocalSessionManager> {
    StreamableHttpService::new(
        move || Ok(FerritinaTools::new(store.clone())),
        Arc::new(LocalSessionManager::default()),
        StreamableHttpServerConfig::default()
            .with_allowed_hosts(allowed_hosts)
            .with_json_response(true),
    )
}

pub async fn require_bearer(
    store: axum::Extension<Arc<MemoryStore>>,
    request: Request<Body>,
    next: Next,
) -> Response {
    let token = request
        .headers()
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .map(str::to_string);
    let Some(token) = token else {
        return unauthorized();
    };
    let Some(principal) = store.0.lookup_principal(&token) else {
        return unauthorized();
    };
    let mut request = request;
    request.extensions_mut().insert(principal);
    next.run(request).await
}

fn unauthorized() -> Response {
    (
        StatusCode::UNAUTHORIZED,
        [(
            axum::http::header::WWW_AUTHENTICATE,
            "Bearer realm=\"ferritina\"",
        )],
    )
        .into_response()
}

pub async fn serve(
    store: Arc<MemoryStore>,
    port: u16,
    allowed_hosts: Vec<String>,
    version: String,
) -> anyhow::Result<()> {
    let db_ok = store.count().is_ok();
    let state = web::AppState {
        store: store.clone(),
        version,
        db_ok,
    };
    let app = web::router(state, allowed_hosts);
    let listener = tokio::net::TcpListener::bind(("0.0.0.0", port)).await?;
    axum::serve(listener, app)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}
