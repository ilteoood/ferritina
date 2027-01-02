use std::sync::{Arc, Mutex};

use chrono::Utc;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::auth::Principal;

pub const SCHEMA: &str = r#"
  CREATE TABLE IF NOT EXISTS memories (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    project TEXT,
    target TEXT NOT NULL CHECK (target IN ('memory', 'user', 'project', 'failure')),
    category TEXT CHECK (category IN ('failure', 'correction', 'insight', 'preference', 'convention', 'tool-quirk')),
    content TEXT NOT NULL,
    failure_reason TEXT,
    tool_state TEXT,
    corrected_to TEXT,
    created DATE NOT NULL,
    last_referenced DATE NOT NULL,
    hit_count INTEGER NOT NULL DEFAULT 0,
    last_hit_at DATE
  );

  CREATE VIRTUAL TABLE IF NOT EXISTS memory_fts USING fts5(
    content,
    content='memories',
    content_rowid='id',
    tokenize='trigram'
  );

  CREATE TRIGGER IF NOT EXISTS memories_ai AFTER INSERT ON memories BEGIN
    INSERT INTO memory_fts(rowid, content) VALUES (new.id, new.content);
  END;

  CREATE TRIGGER IF NOT EXISTS memories_ad AFTER DELETE ON memories BEGIN
    INSERT INTO memory_fts(memory_fts, rowid, content) VALUES ('delete', old.id, old.content);
  END;

  CREATE TRIGGER IF NOT EXISTS memories_au AFTER UPDATE OF content ON memories BEGIN
    INSERT INTO memory_fts(memory_fts, rowid, content) VALUES ('delete', old.id, old.content);
    INSERT INTO memory_fts(rowid, content) VALUES (new.id, new.content);
  END;

  CREATE INDEX IF NOT EXISTS idx_memories_project ON memories(project);
  CREATE INDEX IF NOT EXISTS idx_memories_target ON memories(target);
  CREATE INDEX IF NOT EXISTS idx_memories_category ON memories(category);
  CREATE INDEX IF NOT EXISTS idx_memories_scope_content ON memories(target, project, category, content);

  CREATE TABLE IF NOT EXISTS tokens (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL UNIQUE,
    token_hash TEXT NOT NULL UNIQUE,
    read_access INTEGER NOT NULL DEFAULT 1,
    write_access INTEGER NOT NULL DEFAULT 1,
    targets TEXT NOT NULL DEFAULT '',
    created DATE NOT NULL
  );
"#;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Target {
    Memory,
    User,
    Project,
    Failure,
}

impl Target {
    pub fn as_str(self) -> &'static str {
        match self {
            Target::Memory => "memory",
            Target::User => "user",
            Target::Project => "project",
            Target::Failure => "failure",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "memory" => Some(Target::Memory),
            "user" => Some(Target::User),
            "project" => Some(Target::Project),
            "failure" => Some(Target::Failure),
            _ => None,
        }
    }
}

pub fn deserialize_patch_field<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Category {
    Failure,
    Correction,
    Insight,
    Preference,
    Convention,
    ToolQuirk,
}

impl Category {
    pub fn as_str(self) -> &'static str {
        match self {
            Category::Failure => "failure",
            Category::Correction => "correction",
            Category::Insight => "insight",
            Category::Preference => "preference",
            Category::Convention => "convention",
            Category::ToolQuirk => "tool-quirk",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "failure" => Some(Category::Failure),
            "correction" => Some(Category::Correction),
            "insight" => Some(Category::Insight),
            "preference" => Some(Category::Preference),
            "convention" => Some(Category::Convention),
            "tool-quirk" => Some(Category::ToolQuirk),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
pub struct Memory {
    pub id: i64,
    pub project: Option<String>,
    pub target: Target,
    pub category: Option<Category>,
    pub content: String,
    pub failure_reason: Option<String>,
    pub tool_state: Option<String>,
    pub corrected_to: Option<String>,
    pub created: String,
    pub last_referenced: String,
    pub hit_count: i64,
    pub last_hit_at: Option<String>,
}

#[derive(Debug, Clone)]
pub struct NewMemory {
    pub project: Option<String>,
    pub target: Target,
    pub category: Option<Category>,
    pub content: String,
    pub failure_reason: Option<String>,
    pub tool_state: Option<String>,
    pub corrected_to: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SearchParams {
    pub query: String,
    pub target: Option<Target>,
    pub category: Option<Category>,
    pub project: Option<String>,
    pub limit: Option<i64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ListParams {
    pub target: Option<Target>,
    pub category: Option<Category>,
    pub project: Option<String>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

pub struct MemoryStore {
    connection: Arc<Mutex<Connection>>,
}

impl MemoryStore {
    pub fn open(path: &str) -> rusqlite::Result<Self> {
        let connection = Connection::open(path)?;
        connection.pragma_update(None, "journal_mode", "WAL")?;
        connection.pragma_update(None, "foreign_keys", "ON")?;
        let legacy_target_check = connection
            .query_row(
                "SELECT sql FROM sqlite_master WHERE type = 'table' AND name = 'memories'",
                [],
                |row| row.get::<_, String>(0),
            )
            .optional()?
            .is_some_and(|sql| !sql.contains("'project'"));
        connection.execute_batch(SCHEMA)?;
        if legacy_target_check {
            Self::migrate_project_target(&connection)?;
        }
        Ok(Self {
            connection: Arc::new(Mutex::new(connection)),
        })
    }

    pub fn open_in_memory() -> rusqlite::Result<Self> {
        Self::open(":memory:")
    }

    fn migrate_project_target(connection: &Connection) -> rusqlite::Result<()> {
        let transaction = connection.unchecked_transaction()?;
        transaction.execute_batch(
            "DROP TRIGGER IF EXISTS memories_ai;
             DROP TRIGGER IF EXISTS memories_ad;
             DROP TRIGGER IF EXISTS memories_au;
             DROP TABLE IF EXISTS memory_fts;
             DROP INDEX IF EXISTS idx_memories_project;
             DROP INDEX IF EXISTS idx_memories_target;
             DROP INDEX IF EXISTS idx_memories_category;
             DROP INDEX IF EXISTS idx_memories_scope_content;
             ALTER TABLE memories RENAME TO memories_legacy;",
        )?;
        transaction.execute_batch(SCHEMA)?;
        transaction.execute_batch(
            "INSERT INTO memories (id, project, target, category, content, failure_reason, tool_state, corrected_to, created, last_referenced, hit_count, last_hit_at)
             SELECT id, project, target, category, content, failure_reason, tool_state, corrected_to, created, last_referenced, hit_count, last_hit_at
             FROM memories_legacy;
             DROP TABLE memories_legacy;
             INSERT INTO memory_fts(memory_fts) VALUES ('rebuild');",
        )?;
        transaction.commit()
    }

    fn connection(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.connection.lock().unwrap()
    }

    pub fn lookup_principal(&self, token: &str) -> Option<crate::auth::Principal> {
        crate::auth::lookup_principal(&self.connection(), token)
    }

    pub fn issue_token(
        &self,
        name: &str,
        read_access: bool,
        write_access: bool,
        targets: &[Target],
    ) -> anyhow::Result<String> {
        crate::auth::issue_token(&self.connection(), name, read_access, write_access, targets)
    }

    pub fn revoke_token(&self, name: &str) -> anyhow::Result<bool> {
        crate::auth::revoke_token(&self.connection(), name)
    }

    pub fn list_tokens(&self) -> anyhow::Result<Vec<crate::auth::TokenRecord>> {
        crate::auth::list_tokens(&self.connection())
    }

    fn row_to_memory(row: &rusqlite::Row) -> rusqlite::Result<Memory> {
        Ok(Memory {
            id: row.get("id")?,
            project: row.get("project")?,
            target: Target::parse(&row.get::<_, String>("target")?).unwrap_or(Target::Memory),
            category: row
                .get::<_, Option<String>>("category")?
                .as_deref()
                .and_then(Category::parse),
            content: row.get("content")?,
            failure_reason: row.get("failure_reason")?,
            tool_state: row.get("tool_state")?,
            corrected_to: row.get("corrected_to")?,
            created: row.get("created")?,
            last_referenced: row.get("last_referenced")?,
            hit_count: row.get("hit_count")?,
            last_hit_at: row.get("last_hit_at")?,
        })
    }

    pub fn insert(&self, memory: &NewMemory) -> rusqlite::Result<i64> {
        let now = Utc::now().to_rfc3339();
        let connection = self.connection();
        connection.execute(
            "INSERT INTO memories (project, target, category, content, failure_reason, tool_state, corrected_to, created, last_referenced)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8)",
            params![
                memory.project,
                memory.target.as_str(),
                memory.category.map(|c| c.as_str().to_string()),
                memory.content,
                memory.failure_reason,
                memory.tool_state,
                memory.corrected_to,
                now,
            ],
        )?;
        Ok(connection.last_insert_rowid())
    }

    pub fn seed_entries(&self, entries: &[NewMemory]) -> rusqlite::Result<Vec<SeedOutcome>> {
        let connection = self.connection();
        let transaction = connection.unchecked_transaction()?;
        let mut outcomes = Vec::with_capacity(entries.len());
        for entry in entries {
            let existing: Option<i64> = transaction
                .query_row(
                    "SELECT id FROM memories WHERE target = ?1
                     AND ((category IS NULL AND ?2 IS NULL) OR category = ?2)
                     AND ((project IS NULL AND ?3 IS NULL) OR project = ?3)
                     AND content = ?4",
                    params![
                        entry.target.as_str(),
                        entry.category.map(|c| c.as_str().to_string()),
                        entry.project,
                        entry.content
                    ],
                    |row| row.get(0),
                )
                .ok();
            match existing {
                Some(id) => outcomes.push(SeedOutcome::Duplicate { id }),
                None => {
                    let now = Utc::now().to_rfc3339();
                    transaction.execute(
                        "INSERT INTO memories (project, target, category, content, failure_reason, tool_state, corrected_to, created, last_referenced)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8)",
                        params![
                            entry.project,
                            entry.target.as_str(),
                            entry.category.map(|c| c.as_str().to_string()),
                            entry.content,
                            entry.failure_reason,
                            entry.tool_state,
                            entry.corrected_to,
                            now,
                        ],
                    )?;
                    outcomes.push(SeedOutcome::Inserted {
                        id: transaction.last_insert_rowid(),
                    });
                }
            }
        }
        transaction.commit()?;
        Ok(outcomes)
    }
    pub fn search(&self, params: &SearchParams) -> rusqlite::Result<Vec<Memory>> {
        let limit = params.limit.unwrap_or(20).clamp(1, 200);
        let query = params.query.trim();
        if query.is_empty() {
            return Ok(Vec::new());
        }
        let connection = self.connection();
        let (sql, first) = if query.chars().count() < 3 {
            let escaped = query
                .replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_");
            (
                "SELECT id, project, target, category, content, failure_reason, tool_state,
                        corrected_to, created, last_referenced, hit_count, last_hit_at
                 FROM memories
                 WHERE content LIKE ?1 ESCAPE '\\'
                   AND (?2 IS NULL OR target = ?2)
                   AND (?3 IS NULL OR category = ?3)
                   AND (?4 IS NULL OR project = ?4)
                 ORDER BY hit_count DESC, last_hit_at DESC, id DESC
                 LIMIT ?5",
                format!("%{escaped}%"),
            )
        } else {
            let escaped = query.replace('"', "\"\"");
            (
                "SELECT m.id, m.project, m.target, m.category, m.content, m.failure_reason, m.tool_state,
                        m.corrected_to, m.created, m.last_referenced, m.hit_count, m.last_hit_at
                 FROM memory_fts
                 JOIN memories m ON m.id = memory_fts.rowid
                 WHERE memory_fts MATCH ?1
                   AND (?2 IS NULL OR m.target = ?2)
                   AND (?3 IS NULL OR m.category = ?3)
                   AND (?4 IS NULL OR m.project = ?4)
                 ORDER BY m.hit_count DESC, m.last_hit_at DESC, m.id DESC
                 LIMIT ?5",
                format!("\"{escaped}\""),
            )
        };
        let memories = connection
            .prepare(sql)?
            .query_map(
                params![
                    first,
                    params.target.map(|t| t.as_str().to_string()),
                    params.category.map(|c| c.as_str().to_string()),
                    params.project,
                    limit,
                ],
                Self::row_to_memory,
            )?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for memory in &memories {
            connection.execute(
                "UPDATE memories SET hit_count = hit_count + 1, last_hit_at = ?1 WHERE id = ?2",
                params![Utc::now().to_rfc3339(), memory.id],
            )?;
        }
        Ok(memories)
    }

    pub fn list(&self, params: &ListParams) -> rusqlite::Result<Vec<Memory>> {
        let limit = params.limit.unwrap_or(50).clamp(1, 200);
        let offset = params.offset.unwrap_or(0).max(0);
        let connection = self.connection();
        let mut statement = connection.prepare(
            "SELECT id, project, target, category, content, failure_reason, tool_state,
                    corrected_to, created, last_referenced, hit_count, last_hit_at
             FROM memories
             WHERE (?1 IS NULL OR target = ?1)
               AND (?2 IS NULL OR category = ?2)
               AND (?3 IS NULL OR project = ?3)
             ORDER BY created DESC, id DESC
             LIMIT ?4 OFFSET ?5",
        )?;
        statement
            .query_map(
                params![
                    params.target.map(|t| t.as_str().to_string()),
                    params.category.map(|c| c.as_str().to_string()),
                    params.project,
                    limit,
                    offset,
                ],
                Self::row_to_memory,
            )?
            .collect::<rusqlite::Result<Vec<_>>>()
    }

    pub fn get(&self, id: i64) -> rusqlite::Result<Option<Memory>> {
        let connection = self.connection();
        connection
            .query_row(
                "SELECT id, project, target, category, content, failure_reason, tool_state,
                        corrected_to, created, last_referenced, hit_count, last_hit_at
                 FROM memories WHERE id = ?1",
                params![id],
                Self::row_to_memory,
            )
            .optional()
    }

    pub fn update(&self, id: i64, memory: &NewMemory) -> rusqlite::Result<bool> {
        let connection = self.connection();
        let changed = connection.execute(
            "UPDATE memories SET project = ?1, target = ?2, category = ?3, content = ?4,
                    failure_reason = ?5, tool_state = ?6, corrected_to = ?7
             WHERE id = ?8",
            params![
                memory.project,
                memory.target.as_str(),
                memory.category.map(|c| c.as_str().to_string()),
                memory.content,
                memory.failure_reason,
                memory.tool_state,
                memory.corrected_to,
                id,
            ],
        )?;
        Ok(changed > 0)
    }

    pub fn delete(&self, id: i64) -> rusqlite::Result<bool> {
        let connection = self.connection();
        let changed = connection.execute("DELETE FROM memories WHERE id = ?1", params![id])?;
        Ok(changed > 0)
    }

    pub fn count(&self) -> rusqlite::Result<i64> {
        let connection = self.connection();
        connection.query_row("SELECT COUNT(*) FROM memories", [], |row| row.get(0))
    }

    pub fn seed(&self, request: SeedRequest<'_>) -> Result<SeedSummary, SeedError> {
        let entries: Vec<NewMemory> = request
            .entries
            .iter()
            .map(|entry| {
                if !request.principal.allows_write(entry.target) {
                    return Err(SeedError::Forbidden);
                }
                let content = entry.content.trim();
                if content.is_empty() {
                    return Err(SeedError::EmptyContent);
                }
                Ok(NewMemory {
                    project: entry.project.map(String::from),
                    target: entry.target,
                    category: entry.category,
                    content: content.to_string(),
                    failure_reason: entry.failure_reason.map(String::from),
                    tool_state: None,
                    corrected_to: None,
                })
            })
            .collect::<Result<Vec<_>, SeedError>>()?;
        Ok(SeedSummary::from_outcomes(
            self.seed_entries(&entries).map_err(SeedError::Store)?,
        ))
    }
}

pub struct SeedRequest<'a> {
    pub principal: &'a Principal,
    pub entries: Vec<SeedRequestEntry<'a>>,
}

pub struct SeedRequestEntry<'a> {
    pub target: Target,
    pub content: &'a str,
    pub category: Option<Category>,
    pub project: Option<&'a str>,
    pub failure_reason: Option<&'a str>,
}

#[derive(Debug)]
pub enum SeedError {
    Forbidden,
    EmptyContent,
    Store(rusqlite::Error),
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "outcome", rename_all = "lowercase")]
pub enum SeedOutcome {
    Inserted { id: i64 },
    Duplicate { id: i64 },
}

pub struct SeedSummary {
    pub inserted: usize,
    pub duplicates: usize,
    pub results: Vec<SeedEntryOutcome>,
}

pub enum SeedEntryOutcome {
    Inserted { index: usize, id: i64 },
    Duplicate { index: usize, id: i64 },
}

impl SeedSummary {
    pub fn from_outcomes(outcomes: Vec<SeedOutcome>) -> Self {
        let mut inserted = 0;
        let mut duplicates = 0;
        let results = outcomes
            .into_iter()
            .enumerate()
            .map(|(index, outcome)| match outcome {
                SeedOutcome::Inserted { id } => {
                    inserted += 1;
                    SeedEntryOutcome::Inserted { index, id }
                }
                SeedOutcome::Duplicate { id } => {
                    duplicates += 1;
                    SeedEntryOutcome::Duplicate { index, id }
                }
            })
            .collect();
        Self {
            inserted,
            duplicates,
            results,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> NewMemory {
        NewMemory {
            project: None,
            target: Target::Memory,
            category: Some(Category::Insight),
            content: "Ferritina uses trigram FTS for substring search".to_string(),
            failure_reason: None,
            tool_state: None,
            corrected_to: None,
        }
    }

    #[test]
    fn insert_and_get_round_trip() {
        let store = MemoryStore::open_in_memory().unwrap();
        let id = store.insert(&sample()).unwrap();
        let fetched = store.get(id).unwrap().unwrap();
        assert_eq!(fetched.content, sample().content);
        assert_eq!(fetched.target, Target::Memory);
        assert_eq!(fetched.category, Some(Category::Insight));
        assert_eq!(fetched.hit_count, 0);
    }

    #[test]
    fn search_finds_substring_and_records_hit() {
        let store = MemoryStore::open_in_memory().unwrap();
        store.insert(&sample()).unwrap();
        let params = SearchParams {
            query: "trigram FTS".to_string(),
            target: None,
            category: None,
            project: None,
            limit: None,
        };
        let hits = store.search(&params).unwrap();
        assert_eq!(hits.len(), 1);
        let after = store.get(hits[0].id).unwrap().unwrap();
        assert_eq!(after.hit_count, 1);
        assert!(after.last_hit_at.is_some());
    }

    #[test]
    fn search_respects_target_filter() {
        let store = MemoryStore::open_in_memory().unwrap();
        store.insert(&sample()).unwrap();
        let mut user_memory = sample();
        user_memory.target = Target::User;
        user_memory.content = "trigram FTS for user memories too".to_string();
        store.insert(&user_memory).unwrap();
        let params = SearchParams {
            query: "trigram".to_string(),
            target: Some(Target::Memory),
            category: None,
            project: None,
            limit: None,
        };
        let hits = store.search(&params).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].target, Target::Memory);
    }

    #[test]
    fn seed_dedupes_identical_entries() {
        let store = MemoryStore::open_in_memory().unwrap();
        let first = store.seed_entries(&[sample()]).unwrap();
        let second = store.seed_entries(&[sample()]).unwrap();
        assert!(matches!(first[0], SeedOutcome::Inserted { .. }));
        match &second[0] {
            SeedOutcome::Duplicate { id } => {
                assert!(
                    matches!(first[0], SeedOutcome::Inserted { id: first_id } if first_id == *id)
                );
            }
            other => panic!("expected duplicate, got {other:?}"),
        }
        assert_eq!(store.count().unwrap(), 1);
    }

    #[test]
    fn update_and_delete_by_id() {
        let store = MemoryStore::open_in_memory().unwrap();
        let id = store.insert(&sample()).unwrap();
        let mut changed = sample();
        changed.content = "updated content".to_string();
        assert!(store.update(id, &changed).unwrap());
        let fetched = store.get(id).unwrap().unwrap();
        assert_eq!(fetched.content, "updated content");
        assert!(store.delete(id).unwrap());
        assert!(store.get(id).unwrap().is_none());
    }

    #[test]
    fn list_orders_newest_first_and_paginates() {
        let store = MemoryStore::open_in_memory().unwrap();
        for index in 0..5 {
            let mut memory = sample();
            memory.content = format!("entry {index}");
            store.insert(&memory).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let page = store
            .list(&ListParams {
                target: None,
                category: None,
                project: None,
                limit: Some(2),
                offset: Some(0),
            })
            .unwrap();
        assert_eq!(page.len(), 2);
        assert_eq!(page[0].content, "entry 4");
    }

    #[test]
    fn open_migrates_legacy_target_check_for_project_target() {
        let path = std::env::temp_dir().join(format!(
            "ferritina-migration-{}-{}.db",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        {
            let connection = Connection::open(&path).unwrap();
            connection
                .execute_batch(
                    "CREATE TABLE memories (
                        id INTEGER PRIMARY KEY AUTOINCREMENT,
                        project TEXT,
                        target TEXT NOT NULL CHECK (target IN ('memory', 'user', 'failure')),
                        category TEXT CHECK (category IN ('failure', 'correction', 'insight', 'preference', 'convention', 'tool-quirk')),
                        content TEXT NOT NULL,
                        failure_reason TEXT,
                        tool_state TEXT,
                        corrected_to TEXT,
                        created DATE NOT NULL,
                        last_referenced DATE NOT NULL,
                        hit_count INTEGER NOT NULL DEFAULT 0,
                        last_hit_at DATE
                    );
                    CREATE VIRTUAL TABLE memory_fts USING fts5(content, content='memories', content_rowid='id', tokenize='trigram');
                    CREATE TRIGGER memories_ai AFTER INSERT ON memories BEGIN
                        INSERT INTO memory_fts(rowid, content) VALUES (new.id, new.content);
                    END;
                    INSERT INTO memories (target, content, created, last_referenced)
                    VALUES ('memory', 'legacy row', '2025-01-01', '2025-01-01');",
                )
                .unwrap();
        }

        let store = MemoryStore::open(path.to_str().unwrap()).unwrap();
        let legacy = store.get(1).unwrap().unwrap();
        assert_eq!(legacy.content, "legacy row");
        let mut project_memory = sample();
        project_memory.target = Target::Project;
        project_memory.project = Some("ferritina".to_string());
        project_memory.content = "project target is accepted after migration".to_string();
        let id = store.insert(&project_memory).unwrap();
        let stored = store.get(id).unwrap().unwrap();
        assert_eq!(stored.target, Target::Project);
        assert_eq!(stored.project.as_deref(), Some("ferritina"));
        drop(store);
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
        }
    }
}
