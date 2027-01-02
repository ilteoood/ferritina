use std::sync::Arc;

use http::request::Parts;
use rmcp::ErrorData;
use rmcp::handler::server::tool::Extension;
use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::schemars::JsonSchema;
use rmcp::{tool, tool_handler, tool_router};
use serde::{Deserialize, Serialize};

use crate::auth::Principal;
use crate::store::{
    Category, ListParams, Memory, MemoryStore, NewMemory, SearchParams, SeedEntryOutcome,
    SeedError, SeedRequest, SeedRequestEntry, Target, deserialize_patch_field,
};

pub struct FerritinaTools {
    store: Arc<MemoryStore>,
}

impl FerritinaTools {
    pub fn new(store: Arc<MemoryStore>) -> Self {
        Self { store }
    }

    fn principal(parts: &Parts) -> Result<Principal, ErrorData> {
        parts
            .extensions
            .get::<Principal>()
            .cloned()
            .ok_or_else(|| ErrorData::invalid_params("missing authenticated principal", None))
    }

    fn require_write(principal: &Principal, target: Target) -> Result<(), ErrorData> {
        if principal.allows_write(target) {
            Ok(())
        } else {
            Err(ErrorData::invalid_params(
                format!(
                    "token is not allowed to write to target '{target}'",
                    target = target.as_str()
                ),
                None,
            ))
        }
    }

    fn require_read(principal: &Principal, target: Target) -> Result<(), ErrorData> {
        if principal.allows_read(target) {
            Ok(())
        } else {
            Err(ErrorData::invalid_params(
                format!(
                    "token is not allowed to read target '{target}'",
                    target = target.as_str()
                ),
                None,
            ))
        }
    }

    fn map_store_error(error: rusqlite::Error) -> ErrorData {
        ErrorData::internal_error(error.to_string(), None)
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub struct AddArgs {
    pub target: Target,
    pub content: String,
    pub category: Option<Category>,
    pub project: Option<String>,
    pub failure_reason: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct AddResult {
    pub id: i64,
    pub target: Target,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub struct SearchArgs {
    pub query: String,
    pub target: Option<Target>,
    pub category: Option<Category>,
    pub project: Option<String>,
    pub limit: Option<i64>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub struct ListArgs {
    pub target: Option<Target>,
    pub category: Option<Category>,
    pub project: Option<String>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub struct UpdateArgs {
    pub id: i64,
    pub target: Option<Target>,
    #[serde(default, deserialize_with = "deserialize_patch_field")]
    pub category: Option<Option<Category>>,
    #[serde(default, deserialize_with = "deserialize_patch_field")]
    pub project: Option<Option<String>>,
    pub content: Option<String>,
    #[serde(default, deserialize_with = "deserialize_patch_field")]
    pub failure_reason: Option<Option<String>>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub struct IdArgs {
    pub id: i64,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub struct SeedEntry {
    pub target: Target,
    pub content: String,
    pub category: Option<Category>,
    pub project: Option<String>,
    pub failure_reason: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub struct SeedArgs {
    pub entries: Vec<SeedEntry>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct SeedEntryResult {
    pub index: usize,
    pub outcome: &'static str,
    pub id: i64,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct SeedResult {
    pub inserted: usize,
    pub duplicates: usize,
    pub results: Vec<SeedEntryResult>,
}

#[tool_router]
impl FerritinaTools {
    #[tool(
        name = "memory_add",
        description = "Store a new memory. target is one of memory|user|project|failure; category for failure target is one of failure|correction|insight|preference|convention|tool-quirk."
    )]
    async fn add(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(args): Parameters<AddArgs>,
    ) -> Result<Json<AddResult>, ErrorData> {
        let principal = Self::principal(&parts)?;
        Self::require_write(&principal, args.target)?;
        let content = args.content.trim().to_string();
        if content.is_empty() {
            return Err(ErrorData::invalid_params("content must not be empty", None));
        }
        let id = self
            .store
            .insert(&NewMemory {
                project: args.project,
                target: args.target,
                category: args.category,
                content,
                failure_reason: args.failure_reason,
                tool_state: None,
                corrected_to: None,
            })
            .map_err(Self::map_store_error)?;
        Ok(Json(AddResult {
            id,
            target: args.target,
        }))
    }

    #[tool(
        name = "memory_search",
        description = "Substring-search memories (FTS5 trigram). Results are ranked by usage. Returns matching entries with ids."
    )]
    async fn search(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(args): Parameters<SearchArgs>,
    ) -> Result<Json<Vec<Memory>>, ErrorData> {
        let principal = Self::principal(&parts)?;
        if args.target.is_none() && !principal.targets.is_empty() {
            return Err(ErrorData::invalid_params(
                "restricted tokens must specify a target",
                None,
            ));
        }
        if let Some(target) = args.target {
            Self::require_read(&principal, target)?;
        }
        let memories = self
            .store
            .search(&SearchParams {
                query: args.query,
                target: args.target,
                category: args.category,
                project: args.project,
                limit: args.limit,
            })
            .map_err(Self::map_store_error)?;
        Ok(Json(memories))
    }

    #[tool(
        name = "memory_list",
        description = "List memories newest first with filters. Supports pagination via limit/offset."
    )]
    async fn list(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(args): Parameters<ListArgs>,
    ) -> Result<Json<Vec<Memory>>, ErrorData> {
        let principal = Self::principal(&parts)?;
        if args.target.is_none() && !principal.targets.is_empty() {
            return Err(ErrorData::invalid_params(
                "restricted tokens must specify a target",
                None,
            ));
        }
        if let Some(target) = args.target {
            Self::require_read(&principal, target)?;
        }
        let memories = self
            .store
            .list(&ListParams {
                target: args.target,
                category: args.category,
                project: args.project,
                limit: args.limit,
                offset: args.offset,
            })
            .map_err(Self::map_store_error)?;
        Ok(Json(memories))
    }

    #[tool(
        name = "memory_update",
        description = "Update an existing memory by id. Only provided fields are changed."
    )]
    async fn update(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(args): Parameters<UpdateArgs>,
    ) -> Result<Json<Memory>, ErrorData> {
        let principal = Self::principal(&parts)?;
        let existing = self
            .store
            .get(args.id)
            .map_err(Self::map_store_error)?
            .ok_or_else(|| {
                ErrorData::invalid_params(format!("memory {} not found", args.id), None)
            })?;
        Self::require_write(&principal, existing.target)?;
        if let Some(target) = args.target {
            Self::require_write(&principal, target)?;
        }
        let content = match &args.content {
            Some(content) => {
                let trimmed = content.trim().to_string();
                if trimmed.is_empty() {
                    return Err(ErrorData::invalid_params("content must not be empty", None));
                }
                Some(trimmed)
            }
            None => None,
        };
        let project = args.project.unwrap_or_else(|| existing.project.clone());
        let category = args.category.unwrap_or(existing.category);
        let failure_reason = args
            .failure_reason
            .unwrap_or_else(|| existing.failure_reason.clone());
        let updated = NewMemory {
            project,
            target: args.target.unwrap_or(existing.target),
            category,
            content: content.unwrap_or(existing.content),
            failure_reason,
            tool_state: existing.tool_state,
            corrected_to: existing.corrected_to,
        };
        self.store
            .update(args.id, &updated)
            .map_err(Self::map_store_error)?;
        self.store
            .get(args.id)
            .map_err(Self::map_store_error)?
            .ok_or_else(|| ErrorData::internal_error(format!("memory {} vanished", args.id), None))
            .map(Json)
    }

    #[tool(
        name = "memory_delete",
        description = "Delete a memory by id. Returns true when a row was removed."
    )]
    async fn delete(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(args): Parameters<IdArgs>,
    ) -> Result<Json<bool>, ErrorData> {
        let principal = Self::principal(&parts)?;
        let existing = self
            .store
            .get(args.id)
            .map_err(Self::map_store_error)?
            .ok_or_else(|| {
                ErrorData::invalid_params(format!("memory {} not found", args.id), None)
            })?;
        Self::require_write(&principal, existing.target)?;
        self.store
            .delete(args.id)
            .map_err(Self::map_store_error)
            .map(Json)
    }

    #[tool(
        name = "memory_seed",
        description = "Bulk-insert memories with per-entry dedupe on (target, category, project, content). Returns per-entry outcomes."
    )]
    async fn seed(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(args): Parameters<SeedArgs>,
    ) -> Result<Json<SeedResult>, ErrorData> {
        let principal = Self::principal(&parts)?;
        let summary = self
            .store
            .seed(SeedRequest {
                principal: &principal,
                entries: args
                    .entries
                    .iter()
                    .map(|entry| SeedRequestEntry {
                        target: entry.target,
                        content: &entry.content,
                        category: entry.category,
                        project: entry.project.as_deref(),
                        failure_reason: entry.failure_reason.as_deref(),
                    })
                    .collect(),
            })
            .map_err(|error| match error {
                SeedError::Forbidden => ErrorData::invalid_params(
                    "token is not allowed to write to a requested target",
                    None,
                ),
                SeedError::EmptyContent => {
                    ErrorData::invalid_params("content must not be empty", None)
                }
                SeedError::Store(error) => Self::map_store_error(error),
            })?;
        Ok(Json(SeedResult {
            inserted: summary.inserted,
            duplicates: summary.duplicates,
            results: summary
                .results
                .into_iter()
                .map(|outcome| match outcome {
                    SeedEntryOutcome::Inserted { index, id } => SeedEntryResult {
                        index,
                        outcome: "inserted",
                        id,
                    },
                    SeedEntryOutcome::Duplicate { index, id } => SeedEntryResult {
                        index,
                        outcome: "duplicate",
                        id,
                    },
                })
                .collect(),
        }))
    }
}

#[tool_handler]
impl rmcp::ServerHandler for FerritinaTools {}

#[cfg(test)]
mod tests {
    use super::*;

    fn full_access_principal() -> Principal {
        Principal {
            name: "test".to_string(),
            read_access: true,
            write_access: true,
            targets: Vec::new(),
        }
    }

    fn parts_with(principal: Principal) -> Parts {
        let (mut parts, _body) = http::Request::builder()
            .method(http::Method::POST)
            .uri("http://localhost/mcp")
            .body(())
            .unwrap()
            .into_parts();
        parts.extensions.insert(principal);
        parts
    }

    #[tokio::test]
    async fn add_rejects_empty_content() {
        let store = Arc::new(MemoryStore::open_in_memory().unwrap());
        let tools = FerritinaTools::new(store);
        let parts = parts_with(full_access_principal());
        let result = tools
            .add(
                Extension(parts),
                Parameters(AddArgs {
                    target: Target::Memory,
                    content: "   ".to_string(),
                    category: None,
                    project: None,
                    failure_reason: None,
                }),
            )
            .await;
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn add_and_search_round_trip() {
        let store = Arc::new(MemoryStore::open_in_memory().unwrap());
        let tools = FerritinaTools::new(store.clone());
        let parts = parts_with(full_access_principal());
        let added = tools
            .add(
                Extension(parts.clone()),
                Parameters(AddArgs {
                    target: Target::Memory,
                    content: "Ferritina uses a single SQLite file".to_string(),
                    category: Some(Category::Insight),
                    project: None,
                    failure_reason: None,
                }),
            )
            .await
            .unwrap();
        assert!(added.0.id > 0);
        let found = tools
            .search(
                Extension(parts),
                Parameters(SearchArgs {
                    query: "single SQLite file".to_string(),
                    target: None,
                    category: None,
                    project: None,
                    limit: None,
                }),
            )
            .await
            .unwrap();
        assert_eq!(found.0.len(), 1);
    }

    #[tokio::test]
    async fn write_denied_for_restricted_token() {
        let store = Arc::new(MemoryStore::open_in_memory().unwrap());
        let tools = FerritinaTools::new(store.clone());
        let principal = Principal {
            name: "read-only".to_string(),
            read_access: true,
            write_access: false,
            targets: vec![Target::Memory],
        };
        let parts = parts_with(principal);
        let result = tools
            .add(
                Extension(parts),
                Parameters(AddArgs {
                    target: Target::Memory,
                    content: "should not be stored".to_string(),
                    category: None,
                    project: None,
                    failure_reason: None,
                }),
            )
            .await;
        assert!(result.is_err());
        assert_eq!(store.count().unwrap(), 0);
    }

    #[tokio::test]
    async fn seed_dedupes_and_reports_outcomes() {
        let store = Arc::new(MemoryStore::open_in_memory().unwrap());
        let tools = FerritinaTools::new(store);
        let parts = parts_with(full_access_principal());
        let entries = vec![
            SeedEntry {
                target: Target::Failure,
                content: "rmcp 3.17 Extension extractor".to_string(),
                category: Some(Category::ToolQuirk),
                project: None,
                failure_reason: None,
            },
            SeedEntry {
                target: Target::Failure,
                content: "rmcp 3.17 Extension extractor".to_string(),
                category: Some(Category::ToolQuirk),
                project: None,
                failure_reason: None,
            },
        ];
        let result = tools
            .seed(Extension(parts), Parameters(SeedArgs { entries }))
            .await
            .unwrap();
        assert_eq!(result.0.inserted, 1);
        assert_eq!(result.0.duplicates, 1);
        assert_eq!(result.0.results.len(), 2);
    }

    #[tokio::test]
    async fn seed_is_atomic_when_an_entry_is_invalid() {
        let store = Arc::new(MemoryStore::open_in_memory().unwrap());
        let tools = FerritinaTools::new(store.clone());
        let principal = Principal {
            name: "memory-only".to_string(),
            read_access: true,
            write_access: true,
            targets: vec![Target::Memory],
        };
        let parts = parts_with(principal);
        let entries = vec![
            SeedEntry {
                target: Target::Memory,
                content: "valid memory entry".to_string(),
                category: None,
                project: None,
                failure_reason: None,
            },
            SeedEntry {
                target: Target::Failure,
                content: "not permitted for this token".to_string(),
                category: None,
                project: None,
                failure_reason: None,
            },
        ];
        let result = tools
            .seed(Extension(parts), Parameters(SeedArgs { entries }))
            .await;
        assert!(result.is_err());
        assert_eq!(store.count().unwrap(), 0);
    }

    #[test]
    fn update_args_distinguishes_omitted_and_null_fields() {
        let omitted: UpdateArgs = serde_json::from_str(r#"{"id": 1}"#).unwrap();
        assert_eq!(omitted.project, None);
        let cleared: UpdateArgs =
            serde_json::from_str(r#"{"id": 1, "project": null, "category": null}"#).unwrap();
        assert_eq!(cleared.project, Some(None));
        assert_eq!(cleared.category, Some(None));
        let set: UpdateArgs = serde_json::from_str(r#"{"id": 1, "project": "ferritina"}"#).unwrap();
        assert_eq!(set.project, Some(Some("ferritina".to_string())));
    }
}
