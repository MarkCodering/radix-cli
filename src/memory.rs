use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryEntry {
    pub id: String,
    pub kind: String,
    pub content: String,
    pub provenance: Option<String>,
    pub created_at: DateTime<Utc>,
}

pub trait MemoryStore: Send + Sync {
    fn add_memory(
        &self,
        kind: &str,
        content: &str,
        provenance: Option<&str>,
    ) -> Result<MemoryEntry>;
    fn list_memories(&self, limit: usize) -> Result<Vec<MemoryEntry>>;
    fn search_memories(&self, query: &str, limit: usize) -> Result<Vec<MemoryEntry>>;
    fn forget_memory(&self, id: &str) -> Result<bool>;
    fn add_workspace(&self, root: &Path) -> Result<()>;
    fn list_workspaces(&self) -> Result<Vec<PathBuf>>;
}

#[derive(Clone)]
pub struct SqliteMemoryStore {
    connection: Arc<Mutex<Connection>>,
}

impl SqliteMemoryStore {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("could not create {}", parent.display()))?;
        }
        let connection = Connection::open(path)
            .with_context(|| format!("could not open sqlite database {}", path.display()))?;
        let store = Self {
            connection: Arc::new(Mutex::new(connection)),
        };
        store.migrate()?;
        Ok(store)
    }

    fn migrate(&self) -> Result<()> {
        let connection = self.connection.lock().expect("sqlite mutex poisoned");
        connection.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS memory_entries (
                id TEXT PRIMARY KEY,
                kind TEXT NOT NULL,
                content TEXT NOT NULL,
                provenance TEXT,
                created_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS workspaces (
                root TEXT PRIMARY KEY,
                created_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS run_records (
                id TEXT PRIMARY KEY,
                goal TEXT NOT NULL,
                status TEXT NOT NULL,
                summary TEXT,
                created_at TEXT NOT NULL
            );
            "#,
        )?;
        Ok(())
    }

    pub fn record_run(
        &self,
        id: &str,
        goal: &str,
        status: &str,
        summary: Option<&str>,
    ) -> Result<()> {
        let now = Utc::now().to_rfc3339();
        let connection = self.connection.lock().expect("sqlite mutex poisoned");
        connection.execute(
            r#"
            INSERT INTO run_records (id, goal, status, summary, created_at)
            VALUES (?1, ?2, ?3, ?4, ?5)
            ON CONFLICT(id) DO UPDATE SET status = excluded.status, summary = excluded.summary
            "#,
            params![id, goal, status, summary, now],
        )?;
        Ok(())
    }
}

impl MemoryStore for SqliteMemoryStore {
    fn add_memory(
        &self,
        kind: &str,
        content: &str,
        provenance: Option<&str>,
    ) -> Result<MemoryEntry> {
        let entry = MemoryEntry {
            id: Uuid::new_v4().to_string(),
            kind: kind.to_string(),
            content: content.to_string(),
            provenance: provenance.map(ToOwned::to_owned),
            created_at: Utc::now(),
        };
        let connection = self.connection.lock().expect("sqlite mutex poisoned");
        connection.execute(
            "INSERT INTO memory_entries (id, kind, content, provenance, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                entry.id,
                entry.kind,
                entry.content,
                entry.provenance,
                entry.created_at.to_rfc3339()
            ],
        )?;
        Ok(entry)
    }

    fn list_memories(&self, limit: usize) -> Result<Vec<MemoryEntry>> {
        let connection = self.connection.lock().expect("sqlite mutex poisoned");
        let mut statement = connection.prepare(
            "SELECT id, kind, content, provenance, created_at FROM memory_entries ORDER BY created_at DESC LIMIT ?1",
        )?;
        let memories =
            rows_to_memories(statement.query_map(params![limit as i64], row_to_memory)?)?;
        Ok(memories)
    }

    fn search_memories(&self, query: &str, limit: usize) -> Result<Vec<MemoryEntry>> {
        let pattern = format!("%{}%", query);
        let connection = self.connection.lock().expect("sqlite mutex poisoned");
        let mut statement = connection.prepare(
            r#"
            SELECT id, kind, content, provenance, created_at
            FROM memory_entries
            WHERE content LIKE ?1 OR kind LIKE ?1
            ORDER BY created_at DESC
            LIMIT ?2
            "#,
        )?;
        let memories =
            rows_to_memories(statement.query_map(params![pattern, limit as i64], row_to_memory)?)?;
        Ok(memories)
    }

    fn forget_memory(&self, id: &str) -> Result<bool> {
        let connection = self.connection.lock().expect("sqlite mutex poisoned");
        let changed =
            connection.execute("DELETE FROM memory_entries WHERE id = ?1", params![id])?;
        Ok(changed > 0)
    }

    fn add_workspace(&self, root: &Path) -> Result<()> {
        let now = Utc::now().to_rfc3339();
        let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
        let connection = self.connection.lock().expect("sqlite mutex poisoned");
        connection.execute(
            "INSERT OR IGNORE INTO workspaces (root, created_at) VALUES (?1, ?2)",
            params![root.display().to_string(), now],
        )?;
        Ok(())
    }

    fn list_workspaces(&self) -> Result<Vec<PathBuf>> {
        let connection = self.connection.lock().expect("sqlite mutex poisoned");
        let mut statement = connection.prepare("SELECT root FROM workspaces ORDER BY root ASC")?;
        let roots = statement
            .query_map([], |row| Ok(PathBuf::from(row.get::<_, String>(0)?)))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(roots)
    }
}

fn row_to_memory(row: &rusqlite::Row<'_>) -> rusqlite::Result<MemoryEntry> {
    let created_at: String = row.get(4)?;
    Ok(MemoryEntry {
        id: row.get(0)?,
        kind: row.get(1)?,
        content: row.get(2)?,
        provenance: row.get(3)?,
        created_at: DateTime::parse_from_rfc3339(&created_at)
            .map(|dt| dt.with_timezone(&Utc))
            .unwrap_or_else(|_| Utc::now()),
    })
}

fn rows_to_memories<'stmt, F>(rows: rusqlite::MappedRows<'stmt, F>) -> Result<Vec<MemoryEntry>>
where
    F: FnMut(&rusqlite::Row<'_>) -> rusqlite::Result<MemoryEntry>,
{
    Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
}

#[derive(Debug, Clone)]
pub struct EventLog {
    events_dir: PathBuf,
}

impl EventLog {
    pub fn new(events_dir: PathBuf) -> Result<Self> {
        fs::create_dir_all(&events_dir)
            .with_context(|| format!("could not create {}", events_dir.display()))?;
        Ok(Self { events_dir })
    }

    pub fn append<T: Serialize>(&self, stream: &str, event_type: &str, payload: &T) -> Result<()> {
        let path = self.events_dir.join(format!("{stream}.jsonl"));
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .with_context(|| format!("could not open {}", path.display()))?;
        let event = json!({
            "id": Uuid::new_v4().to_string(),
            "type": event_type,
            "created_at": Utc::now(),
            "payload": payload,
        });
        writeln!(file, "{}", serde_json::to_string(&event)?)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_insert_search_and_forget_work() {
        let temp = tempfile::tempdir().unwrap();
        let store = SqliteMemoryStore::open(&temp.path().join("memory.sqlite")).unwrap();

        let entry = store
            .add_memory("preference", "Use local models first", Some("test"))
            .unwrap();

        assert_eq!(store.search_memories("local", 10).unwrap().len(), 1);
        assert!(store.forget_memory(&entry.id).unwrap());
        assert!(store.search_memories("local", 10).unwrap().is_empty());
    }
}
