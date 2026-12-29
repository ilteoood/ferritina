use chrono::Utc;
use rand::Rng;
use rusqlite::{Connection, params};
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::store::Target;

#[derive(Debug, Clone)]
pub struct Principal {
    pub name: String,
    pub read_access: bool,
    pub write_access: bool,
    pub targets: Vec<Target>,
}

impl Principal {
    pub fn allows_read(&self, target: Target) -> bool {
        self.read_access && (self.targets.is_empty() || self.targets.contains(&target))
    }

    pub fn allows_write(&self, target: Target) -> bool {
        self.write_access && (self.targets.is_empty() || self.targets.contains(&target))
    }
}

pub fn generate_token() -> String {
    let mut bytes = [0u8; 32];
    rand::thread_rng().fill(&mut bytes);
    hex::encode(bytes)
}

pub fn hash_token(token: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(token.as_bytes());
    hex::encode(hasher.finalize())
}

#[derive(Debug, Serialize)]
pub struct TokenRecord {
    pub id: i64,
    pub name: String,
    pub read_access: bool,
    pub write_access: bool,
    pub targets: String,
    pub created: String,
}

fn parse_targets(raw: &str) -> Vec<Target> {
    raw.split(',')
        .filter(|entry| !entry.is_empty())
        .filter_map(|entry| Target::parse(entry.trim()))
        .collect()
}

pub fn issue_token(
    connection: &Connection,
    name: &str,
    read_access: bool,
    write_access: bool,
    targets: &[Target],
) -> anyhow::Result<String> {
    let token = generate_token();
    let targets_csv = targets
        .iter()
        .map(|target| target.as_str().to_string())
        .collect::<Vec<_>>()
        .join(",");
    connection.execute(
        "INSERT INTO tokens (name, token_hash, read_access, write_access, targets, created)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            name,
            hash_token(&token),
            read_access as i64,
            write_access as i64,
            targets_csv,
            Utc::now().to_rfc3339(),
        ],
    )?;
    Ok(token)
}

pub fn list_tokens(connection: &Connection) -> anyhow::Result<Vec<TokenRecord>> {
    let mut statement = connection.prepare(
        "SELECT id, name, read_access, write_access, targets, created FROM tokens ORDER BY id",
    )?;
    let tokens = statement
        .query_map([], |row| {
            Ok(TokenRecord {
                id: row.get("id")?,
                name: row.get("name")?,
                read_access: row.get::<_, i64>("read_access")? != 0,
                write_access: row.get::<_, i64>("write_access")? != 0,
                targets: row.get("targets")?,
                created: row.get("created")?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(tokens)
}

pub fn revoke_token(connection: &Connection, name: &str) -> anyhow::Result<bool> {
    let changed = connection.execute("DELETE FROM tokens WHERE name = ?1", params![name])?;
    Ok(changed > 0)
}

pub fn lookup_principal(connection: &Connection, token: &str) -> Option<Principal> {
    let hash = hash_token(token);
    connection
        .query_row(
            "SELECT name, read_access, write_access, targets FROM tokens WHERE token_hash = ?1",
            params![hash],
            |row| {
                Ok(Principal {
                    name: row.get("name")?,
                    read_access: row.get::<_, i64>("read_access")? != 0,
                    write_access: row.get::<_, i64>("write_access")? != 0,
                    targets: parse_targets(&row.get::<_, String>("targets")?),
                })
            },
        )
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Category;

    #[test]
    fn issue_and_lookup_round_trip() {
        let connection = Connection::open_in_memory().unwrap();
        connection
            .execute_batch(crate::store::SCHEMA)
            .unwrap();
        let token = issue_token(
            &connection,
            "pi",
            true,
            true,
            &[Target::Memory, Target::User],
        )
        .unwrap();
        let principal = lookup_principal(&connection, &token).unwrap();
        assert_eq!(principal.name, "pi");
        assert!(principal.allows_read(Target::Memory));
        assert!(principal.allows_write(Target::User));
        assert!(!principal.allows_write(Target::Failure));
    }

    #[test]
    fn empty_allowlist_means_all_targets() {
        let connection = Connection::open_in_memory().unwrap();
        connection
            .execute_batch(crate::store::SCHEMA)
            .unwrap();
        let token = issue_token(&connection, "full", true, true, &[]).unwrap();
        let principal = lookup_principal(&connection, &token).unwrap();
        assert!(principal.allows_read(Target::Failure));
        assert!(principal.allows_write(Target::Memory));
    }

    #[test]
    fn revoke_removes_token() {
        let connection = Connection::open_in_memory().unwrap();
        connection
            .execute_batch(crate::store::SCHEMA)
            .unwrap();
        let token = issue_token(&connection, "temp", true, false, &[]).unwrap();
        assert!(lookup_principal(&connection, &token).is_some());
        assert!(revoke_token(&connection, "temp").unwrap());
        assert!(lookup_principal(&connection, &token).is_none());
        assert!(!revoke_token(&connection, "temp").unwrap());
    }

    #[test]
    fn token_is_256_bits_of_hex() {
        let token = generate_token();
        assert_eq!(token.len(), 64);
        assert!(token.chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn category_parse_covers_all_variants() {
        for raw in [
            "failure",
            "correction",
            "insight",
            "preference",
            "convention",
            "tool-quirk",
        ] {
            assert!(Category::parse(raw).is_some(), "{raw}");
        }
        assert!(Category::parse("nonsense").is_none());
    }
}
