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
    Category, ListParams, Memory, MemoryStore, NewMemory, SearchParams, SeedOutcome, Target,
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
    pub category: Option<Category>,
    pub project: Option<String>,
    pub content: Option<String>,
    pub failure_reason: Option<String>,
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
        description = "Store a new memory. target is one of memory|user|failure; category for failure target is one of failure|correction|insight|preference|convention|tool-quirk."
    )]
    async fn add(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(args): Parameters<AddArgs>,
    ) -> Result<Json<AddResult>, ErrorData> {
        let principal = Self::principal(&parts)?;
        Self::require_write(&principal, args.target)?;
        let content = require_content(&args.content)?;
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
            Some(content) => Some(require_content(content)?),
            None => None,
        };
        let updated = NewMemory {
            project: args.project.or(existing.project),
            target: args.target.unwrap_or(existing.target),
            category: args.category.or(existing.category),
            content: content.unwrap_or_else(|| existing.content.clone()),
            failure_reason: args.failure_reason.or(existing.failure_reason),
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
        let memories: Vec<NewMemory> = args
            .entries
            .iter()
            .map(|entry| {
                Self::require_write(&principal, entry.target)?;
                Ok(NewMemory {
                    project: entry.project.clone(),
                    target: entry.target,
                    category: entry.category,
                    content: require_content(&entry.content)?,
                    failure_reason: entry.failure_reason.clone(),
                    tool_state: None,
                    corrected_to: None,
                })
            })
            .collect::<Result<Vec<_>, ErrorData>>()?;
        let outcomes = self
            .store
            .seed_entries(&memories)
            .map_err(Self::map_store_error)?;
        let mut inserted = 0;
        let mut duplicates = 0;
        let results = outcomes
            .into_iter()
            .enumerate()
            .map(|(index, outcome)| match outcome {
                SeedOutcome::Inserted { id } => {
                    inserted += 1;
                    SeedEntryResult {
                        index,
                        outcome: "inserted",
                        id,
                    }
                }
                SeedOutcome::Duplicate { id } => {
                    duplicates += 1;
                    SeedEntryResult {
                        index,
                        outcome: "duplicate",
                        id,
                    }
                }
            })
            .collect();
        Ok(Json(SeedResult {
            inserted,
            duplicates,
            results,
        }))
    }
}

fn require_content(content: &str) -> Result<String, ErrorData> {
    let trimmed = content.trim();
    if trimmed.is_empty() {
        return Err(ErrorData::invalid_params("content must not be empty", None));
    }
    Ok(trimmed.to_string())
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
}
