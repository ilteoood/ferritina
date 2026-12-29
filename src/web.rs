use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    response::{Html, IntoResponse},
};
use chrono::Utc;
use serde::{Deserialize, Serialize};

use crate::auth::Principal;
use crate::mcp;
use crate::store::{
    Category, ListParams, Memory, MemoryStore, NewMemory, SearchParams, SeedOutcome, Target,
};

pub const UI_HTML: &str = include_str!("../ui/index.html");

#[derive(Clone)]
pub struct AppState {
    pub store: Arc<MemoryStore>,
    pub version: String,
}

#[derive(Deserialize)]
pub struct ListQuery {
    pub target: Option<String>,
    pub category: Option<String>,
    pub project: Option<String>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

#[derive(Deserialize)]
pub struct CreateBody {
    pub target: Target,
    pub content: String,
    pub category: Option<Category>,
    pub project: Option<String>,
    pub failure_reason: Option<String>,
}

#[derive(Deserialize)]
pub struct SearchBody {
    pub query: String,
    pub target: Option<Target>,
    pub category: Option<Category>,
    pub project: Option<String>,
    pub limit: Option<i64>,
}

#[derive(Deserialize)]
pub struct UpdateBody {
    pub target: Option<Target>,
    pub category: Option<Category>,
    pub project: Option<String>,
    pub content: Option<String>,
    pub failure_reason: Option<String>,
}

#[derive(Serialize)]
pub struct SeedEntryResultBody {
    pub index: usize,
    pub outcome: &'static str,
    pub id: i64,
}

#[derive(Serialize)]
pub struct SeedResultBody {
    pub inserted: usize,
    pub duplicates: usize,
    pub results: Vec<SeedEntryResultBody>,
}

#[derive(Deserialize)]
pub struct SeedBody {
    pub entries: Vec<SeedEntryBody>,
}

#[derive(Deserialize)]
pub struct SeedEntryBody {
    pub target: Target,
    pub category: Option<Category>,
    pub project: Option<String>,
    pub content: String,
    pub failure_reason: Option<String>,
}

pub fn router(state: AppState, allowed_hosts: Vec<String>) -> Router {
    let mcp = mcp::streamable_http_service(state.store.clone(), allowed_hosts);

    let protected = Router::new()
        .route_service("/mcp", mcp)
        .route(
            "/api/memories",
            axum::routing::get(list_memories).post(create_memory),
        )
        .route("/api/memories/search", axum::routing::post(search_memories))
        .route("/api/memories/seed", axum::routing::post(seed_memories))
        .route(
            "/api/memories/{id}",
            axum::routing::patch(update_memory).delete(delete_memory),
        )
        .layer(axum::middleware::from_fn(mcp::require_bearer))
        .layer(axum::Extension(state.store.clone()));

    Router::new()
        .route("/health", axum::routing::get(health))
        .route("/", axum::routing::get(index))
        .merge(protected)
        .with_state(state)
}

pub async fn health(State(state): State<AppState>) -> impl IntoResponse {
    let db_ok = state.store.count().is_ok();
    let body = serde_json::json!({
        "version": state.version,
        "db_ok": db_ok,
        "time": Utc::now().to_rfc3339(),
    });
    (
        if db_ok {
            StatusCode::OK
        } else {
            StatusCode::SERVICE_UNAVAILABLE
        },
        Json(body),
    )
}

pub struct AuthenticatedPrincipal(Principal);

fn forbidden() -> StatusCode {
    StatusCode::FORBIDDEN
}

impl axum::extract::FromRequestParts<AppState> for AuthenticatedPrincipal {
    type Rejection = StatusCode;

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        _state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        parts
            .extensions
            .get::<Principal>()
            .cloned()
            .map(AuthenticatedPrincipal)
            .ok_or(StatusCode::UNAUTHORIZED)
    }
}

pub async fn index() -> Html<&'static str> {
    Html(UI_HTML)
}

pub async fn list_memories(
    AuthenticatedPrincipal(principal): AuthenticatedPrincipal,
    State(state): State<AppState>,
    Query(query): Query<ListQuery>,
) -> Result<Json<Vec<Memory>>, StatusCode> {
    let target = match query.target.as_deref() {
        Some(value) => Some(Target::parse(value).ok_or(StatusCode::BAD_REQUEST)?),
        None => None,
    };
    let category = match query.category.as_deref() {
        Some(value) => Some(Category::parse(value).ok_or(StatusCode::BAD_REQUEST)?),
        None => None,
    };
    if target.is_none() && !principal.targets.is_empty() {
        return Err(forbidden());
    }
    if let Some(target) = target
        && !principal.allows_read(target)
    {
        return Err(forbidden());
    }
    let memories = state
        .store
        .list(&ListParams {
            target,
            category,
            project: query.project,
            limit: Some(query.limit.unwrap_or(50)),
            offset: Some(query.offset.unwrap_or(0)),
        })
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(memories))
}

pub async fn create_memory(
    AuthenticatedPrincipal(principal): AuthenticatedPrincipal,
    State(state): State<AppState>,
    Json(body): Json<CreateBody>,
) -> Result<impl IntoResponse, StatusCode> {
    if !principal.allows_write(body.target) {
        return Err(forbidden());
    }
    let content = body.content.trim();
    if content.is_empty() {
        return Err(StatusCode::BAD_REQUEST);
    }
    let id = state
        .store
        .insert(&NewMemory {
            project: body.project,
            target: body.target,
            category: body.category,
            content: content.to_string(),
            failure_reason: body.failure_reason,
            tool_state: None,
            corrected_to: None,
        })
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok((StatusCode::CREATED, Json(serde_json::json!({ "id": id }))))
}

pub async fn search_memories(
    AuthenticatedPrincipal(principal): AuthenticatedPrincipal,
    State(state): State<AppState>,
    Json(body): Json<SearchBody>,
) -> Result<Json<Vec<Memory>>, StatusCode> {
    if body.target.is_none() && !principal.targets.is_empty() {
        return Err(forbidden());
    }
    if let Some(target) = body.target
        && !principal.allows_read(target)
    {
        return Err(forbidden());
    }
    let memories = state
        .store
        .search(&SearchParams {
            query: body.query,
            target: body.target,
            category: body.category,
            project: body.project,
            limit: Some(body.limit.unwrap_or(20)),
        })
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(memories))
}

pub async fn update_memory(
    AuthenticatedPrincipal(principal): AuthenticatedPrincipal,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<UpdateBody>,
) -> Result<Json<Memory>, StatusCode> {
    let existing = state
        .store
        .get(id)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::NOT_FOUND)?;
    if !principal.allows_write(existing.target) {
        return Err(forbidden());
    }
    if let Some(target) = body.target
        && !principal.allows_write(target)
    {
        return Err(forbidden());
    }
    let content = body.content.map(|content| {
        let trimmed = content.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    });
    let updated = NewMemory {
        project: body.project.or(existing.project),
        target: body.target.unwrap_or(existing.target),
        category: body.category.or(existing.category),
        content: content
            .flatten()
            .unwrap_or_else(|| existing.content.clone()),
        failure_reason: body.failure_reason.or(existing.failure_reason),
        tool_state: existing.tool_state,
        corrected_to: existing.corrected_to,
    };
    state
        .store
        .update(id, &updated)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    state
        .store
        .get(id)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::NOT_FOUND)
        .map(Json)
}

pub async fn seed_memories(
    AuthenticatedPrincipal(principal): AuthenticatedPrincipal,
    State(state): State<AppState>,
    Json(body): Json<SeedBody>,
) -> Result<Json<SeedResultBody>, StatusCode> {
    for entry in &body.entries {
        if !principal.allows_write(entry.target) {
            return Err(forbidden());
        }
        if entry.content.trim().is_empty() {
            return Err(StatusCode::BAD_REQUEST);
        }
    }
    let memories: Vec<NewMemory> = body
        .entries
        .iter()
        .map(|entry| NewMemory {
            project: entry.project.clone(),
            target: entry.target,
            category: entry.category,
            content: entry.content.trim().to_string(),
            failure_reason: entry.failure_reason.clone(),
            tool_state: None,
            corrected_to: None,
        })
        .collect();
    let outcomes = state
        .store
        .seed_entries(&memories)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let mut inserted = 0;
    let mut duplicates = 0;
    let results = outcomes
        .into_iter()
        .enumerate()
        .map(|(index, outcome)| match outcome {
            SeedOutcome::Inserted { id } => {
                inserted += 1;
                SeedEntryResultBody {
                    index,
                    outcome: "inserted",
                    id,
                }
            }
            SeedOutcome::Duplicate { id } => {
                duplicates += 1;
                SeedEntryResultBody {
                    index,
                    outcome: "duplicate",
                    id,
                }
            }
        })
        .collect();
    Ok(Json(SeedResultBody {
        inserted,
        duplicates,
        results,
    }))
}

pub async fn delete_memory(
    AuthenticatedPrincipal(principal): AuthenticatedPrincipal,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, StatusCode> {
    let existing = state
        .store
        .get(id)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::NOT_FOUND)?;
    if !principal.allows_write(existing.target) {
        return Err(forbidden());
    }
    state
        .store
        .delete(id)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::Request;
    use tower::ServiceExt;

    fn app_with_store() -> (Router, Arc<MemoryStore>) {
        let store = Arc::new(MemoryStore::open_in_memory().unwrap());
        let state = AppState {
            store: store.clone(),
            version: "test".to_string(),
        };
        let router = router(
            state,
            vec!["localhost".to_string(), "127.0.0.1".to_string()],
        );
        (router, store)
    }

    #[tokio::test]
    async fn health_reports_ok() {
        let (router, _store) = app_with_store();
        let response = router
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/health")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = axum::body::to_bytes(response.into_body(), 1024)
            .await
            .unwrap();
        let value: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(value["db_ok"], true);
        assert_eq!(value["version"], "test");
    }

    #[tokio::test]
    async fn mcp_requires_bearer() {
        let (router, _store) = app_with_store();
        let response = router
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/mcp")
                    .header("host", "localhost")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"test","version":"0"}}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }
}
