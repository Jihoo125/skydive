pub mod credentials;

use crate::error::{AppError, AppResult};
use crate::models::{
    AppSettings, EndpointConfig, FileBackupRecord, MemoryItemRecord, TaskCheckpointRecord,
    TaskEventRecord, TaskSessionRecord, VaultEntryMetadata, WorkflowRecord,
};
use chrono::{DateTime, Utc};
use rusqlite::{params, Connection, OptionalExtension};
use std::path::Path;
use std::sync::{Arc, Mutex};

/// SQLite-backed local storage for endpoints (metadata only, never API keys),
/// application settings, task sessions, step events, and audit trail.
#[derive(Clone)]
pub struct Database {
    conn: Arc<Mutex<Connection>>,
}

impl Database {
    pub fn open(path: &Path) -> AppResult<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700));
            }
        }
        let conn = Connection::open(path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
        }
        let db = Self {
            conn: Arc::new(Mutex::new(conn)),
        };
        db.init_schema()?;
        Ok(db)
    }

    pub fn open_in_memory() -> AppResult<Self> {
        let conn = Connection::open_in_memory()?;
        let db = Self {
            conn: Arc::new(Mutex::new(conn)),
        };
        db.init_schema()?;
        Ok(db)
    }

    fn init_schema(&self) -> AppResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Storage("Database lock poisoned".into()))?;
        conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            PRAGMA foreign_keys = ON;

            CREATE TABLE IF NOT EXISTS endpoints (
                id TEXT PRIMARY KEY,
                display_name TEXT NOT NULL,
                is_default INTEGER NOT NULL DEFAULT 0,
                config_json TEXT NOT NULL,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS settings (
                key TEXT PRIMARY KEY,
                value_json TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS task_sessions (
                id TEXT PRIMARY KEY,
                instruction TEXT NOT NULL,
                endpoint_id TEXT,
                model_id TEXT,
                status TEXT NOT NULL,
                summary TEXT,
                step_count INTEGER NOT NULL DEFAULT 0,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS task_events (
                id TEXT PRIMARY KEY,
                session_id TEXT NOT NULL,
                kind TEXT NOT NULL,
                title TEXT NOT NULL,
                detail TEXT NOT NULL,
                risk_level TEXT,
                timestamp TEXT NOT NULL,
                FOREIGN KEY(session_id) REFERENCES task_sessions(id) ON DELETE CASCADE
            );

            CREATE INDEX IF NOT EXISTS idx_task_events_session ON task_events(session_id, timestamp);

            CREATE TABLE IF NOT EXISTS workflows (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                description TEXT NOT NULL,
                instruction TEXT NOT NULL,
                category TEXT NOT NULL,
                endpoint_id TEXT,
                pinned INTEGER NOT NULL DEFAULT 0,
                run_count INTEGER NOT NULL DEFAULT 0,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS vault_entries (
                id TEXT PRIMARY KEY,
                label TEXT NOT NULL,
                username TEXT,
                match_hints_json TEXT NOT NULL,
                notes TEXT NOT NULL,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS agent_memories (
                id TEXT PRIMARY KEY,
                category TEXT NOT NULL,
                content TEXT NOT NULL,
                enabled INTEGER NOT NULL DEFAULT 1,
                pinned INTEGER NOT NULL DEFAULT 0,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS file_backups (
                id TEXT PRIMARY KEY,
                session_id TEXT,
                operation TEXT NOT NULL,
                original_path TEXT NOT NULL,
                backup_path TEXT NOT NULL,
                byte_size INTEGER NOT NULL DEFAULT 0,
                restored INTEGER NOT NULL DEFAULT 0,
                created_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS task_checkpoints (
                id TEXT PRIMARY KEY,
                session_id TEXT NOT NULL,
                step_number INTEGER NOT NULL,
                active_window TEXT,
                reasoning_summary TEXT NOT NULL,
                actions_count INTEGER NOT NULL DEFAULT 0,
                total_tokens INTEGER NOT NULL DEFAULT 0,
                estimated_cost_usd REAL NOT NULL DEFAULT 0.0,
                created_at TEXT NOT NULL,
                FOREIGN KEY(session_id) REFERENCES task_sessions(id) ON DELETE CASCADE
            );

            CREATE INDEX IF NOT EXISTS idx_task_checkpoints_session ON task_checkpoints(session_id, step_number);
            ",
        )?;

        // Seed starter workflows once on first initialization if table is empty
        let wf_count: i64 = conn.query_row("SELECT COUNT(1) FROM workflows", [], |r| r.get(0))?;
        if wf_count == 0 {
            let now = Utc::now().to_rfc3339();
            let starters = [
                (
                    "wf-summarize",
                    "Summarize Active Window",
                    "Read and summarize key information visible in the active window without modifying anything.",
                    "Summarize the information displayed in the current active window.",
                    "Productivity",
                    1i64,
                ),
                (
                    "wf-browser-search",
                    "Web Search in Browser",
                    "Open the browser and look up tutorials or documentation.",
                    "Open Chrome and search for Python tutorials.",
                    "Browser",
                    1i64,
                ),
                (
                    "wf-dark-mode",
                    "Enable Dark Mode",
                    "Find the active app's settings menu and switch to dark mode.",
                    "Find the settings menu in the active application and enable dark mode.",
                    "System",
                    1i64,
                ),
                (
                    "wf-organize-files",
                    "Organize Folder by File Type",
                    "Sort visible files in File Explorer into folders grouped by file type.",
                    "Organize the files in the current File Explorer folder into subfolders by file type.",
                    "Files",
                    0i64,
                ),
                (
                    "wf-notepad-checklist",
                    "Draft Project Checklist",
                    "Open Notepad and write a structured daily checklist.",
                    "Open Notepad and draft a short project checklist.",
                    "Productivity",
                    1i64,
                ),
            ];
            for (id, name, desc, instr, cat, pinned) in starters {
                conn.execute(
                    "INSERT INTO workflows (id, name, description, instruction, category, endpoint_id, pinned, run_count, created_at, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, NULL, ?6, 0, ?7, ?7)",
                    params![id, name, desc, instr, cat, pinned, now],
                )?;
            }
        }
        Ok(())
    }

    // ---- Settings ----

    pub fn load_settings(&self) -> AppResult<AppSettings> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Storage("Database lock poisoned".into()))?;
        let raw: Option<String> = conn
            .query_row(
                "SELECT value_json FROM settings WHERE key = 'app_settings'",
                [],
                |row| row.get(0),
            )
            .optional()?;
        match raw {
            Some(json) => Ok(serde_json::from_str(&json)?),
            None => Ok(AppSettings::default()),
        }
    }

    pub fn save_settings(&self, settings: &AppSettings) -> AppResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Storage("Database lock poisoned".into()))?;
        let json = serde_json::to_string(settings)?;
        let now = Utc::now().to_rfc3339();
        conn.execute(
            "INSERT INTO settings (key, value_json, updated_at)
             VALUES ('app_settings', ?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json, updated_at = excluded.updated_at",
            params![json, now],
        )?;
        Ok(())
    }

    // ---- Endpoints ----

    pub fn list_endpoints(&self) -> AppResult<Vec<EndpointConfig>> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Storage("Database lock poisoned".into()))?;
        let mut stmt = conn.prepare(
            "SELECT config_json, is_default FROM endpoints ORDER BY is_default DESC, updated_at DESC",
        )?;
        let rows = stmt.query_map([], |row| {
            let json: String = row.get(0)?;
            let is_default: i64 = row.get(1)?;
            Ok((json, is_default != 0))
        })?;

        let mut list = Vec::new();
        for item in rows {
            let (json, is_default) = item?;
            let mut ep: EndpointConfig = serde_json::from_str(&json)?;
            ep.is_default = is_default;
            list.push(ep);
        }
        Ok(list)
    }

    pub fn get_endpoint(&self, id: &str) -> AppResult<Option<EndpointConfig>> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Storage("Database lock poisoned".into()))?;
        let row: Option<(String, i64)> = conn
            .query_row(
                "SELECT config_json, is_default FROM endpoints WHERE id = ?1",
                params![id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        match row {
            Some((json, is_default)) => {
                let mut ep: EndpointConfig = serde_json::from_str(&json)?;
                ep.is_default = is_default != 0;
                Ok(Some(ep))
            }
            None => Ok(None),
        }
    }

    pub fn upsert_endpoint(&self, endpoint: &EndpointConfig) -> AppResult<()> {
        let mut conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Storage("Database lock poisoned".into()))?;
        let tx = conn.transaction()?;

        if endpoint.is_default {
            tx.execute("UPDATE endpoints SET is_default = 0", [])?;
        }

        let mut sanitized = endpoint.clone();
        sanitized.has_api_key = false;
        let json = serde_json::to_string(&sanitized)?;
        tx.execute(
            "INSERT INTO endpoints (id, display_name, is_default, config_json, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(id) DO UPDATE SET
                display_name = excluded.display_name,
                is_default = excluded.is_default,
                config_json = excluded.config_json,
                updated_at = excluded.updated_at",
            params![
                sanitized.id,
                sanitized.display_name,
                if sanitized.is_default { 1 } else { 0 },
                json,
                sanitized.created_at.to_rfc3339(),
                sanitized.updated_at.to_rfc3339(),
            ],
        )?;

        tx.commit()?;
        Ok(())
    }

    pub fn set_default_endpoint(&self, id: &str) -> AppResult<()> {
        let mut conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Storage("Database lock poisoned".into()))?;
        let tx = conn.transaction()?;
        let exists: i64 = tx.query_row(
            "SELECT COUNT(1) FROM endpoints WHERE id = ?1",
            params![id],
            |r| r.get(0),
        )?;
        if exists == 0 {
            return Err(AppError::EndpointNotFound(id.to_string()));
        }
        tx.execute("UPDATE endpoints SET is_default = 0", [])?;
        tx.execute("UPDATE endpoints SET is_default = 1 WHERE id = ?1", params![id])?;
        tx.commit()?;
        Ok(())
    }

    pub fn delete_endpoint(&self, id: &str) -> AppResult<bool> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Storage("Database lock poisoned".into()))?;
        let affected = conn.execute("DELETE FROM endpoints WHERE id = ?1", params![id])?;
        Ok(affected > 0)
    }

    // ---- Sessions & Events ----

    pub fn upsert_session(&self, session: &TaskSessionRecord) -> AppResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Storage("Database lock poisoned".into()))?;
        conn.execute(
            "INSERT INTO task_sessions (id, instruction, endpoint_id, model_id, status, summary, step_count, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(id) DO UPDATE SET
                status = excluded.status,
                summary = excluded.summary,
                step_count = excluded.step_count,
                updated_at = excluded.updated_at",
            params![
                session.id,
                session.instruction,
                session.endpoint_id,
                session.model_id,
                session.status,
                session.summary,
                session.step_count,
                session.created_at.to_rfc3339(),
                session.updated_at.to_rfc3339(),
            ],
        )?;
        Ok(())
    }

    pub fn append_task_event(&self, event: &TaskEventRecord) -> AppResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Storage("Database lock poisoned".into()))?;
        conn.execute(
            "INSERT INTO task_events (id, session_id, kind, title, detail, risk_level, timestamp)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                event.id,
                event.session_id,
                event.kind,
                event.title,
                event.detail,
                event.risk_level,
                event.timestamp.to_rfc3339(),
            ],
        )?;
        Ok(())
    }

    pub fn list_sessions(&self, limit: usize) -> AppResult<Vec<TaskSessionRecord>> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Storage("Database lock poisoned".into()))?;
        let mut stmt = conn.prepare(
            "SELECT id, instruction, endpoint_id, model_id, status, summary, step_count, created_at, updated_at
             FROM task_sessions ORDER BY created_at DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit as i64], |row| {
            let created: String = row.get(7)?;
            let updated: String = row.get(8)?;
            Ok(TaskSessionRecord {
                id: row.get(0)?,
                instruction: row.get(1)?,
                endpoint_id: row.get(2)?,
                model_id: row.get(3)?,
                status: row.get(4)?,
                summary: row.get(5)?,
                step_count: row.get(6)?,
                created_at: DateTime::parse_from_rfc3339(&created)
                    .map(|d| d.with_timezone(&Utc))
                    .unwrap_or_else(|_| Utc::now()),
                updated_at: DateTime::parse_from_rfc3339(&updated)
                    .map(|d| d.with_timezone(&Utc))
                    .unwrap_or_else(|_| Utc::now()),
            })
        })?;

        let mut list = Vec::new();
        for r in rows {
            list.push(r?);
        }
        Ok(list)
    }

    pub fn list_session_events(&self, session_id: &str) -> AppResult<Vec<TaskEventRecord>> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Storage("Database lock poisoned".into()))?;
        let mut stmt = conn.prepare(
            "SELECT id, session_id, kind, title, detail, risk_level, timestamp
             FROM task_events WHERE session_id = ?1 ORDER BY timestamp ASC",
        )?;
        let rows = stmt.query_map(params![session_id], |row| {
            let ts: String = row.get(6)?;
            Ok(TaskEventRecord {
                id: row.get(0)?,
                session_id: row.get(1)?,
                kind: row.get(2)?,
                title: row.get(3)?,
                detail: row.get(4)?,
                risk_level: row.get(5)?,
                timestamp: DateTime::parse_from_rfc3339(&ts)
                    .map(|d| d.with_timezone(&Utc))
                    .unwrap_or_else(|_| Utc::now()),
            })
        })?;

        let mut list = Vec::new();
        for r in rows {
            list.push(r?);
        }
        Ok(list)
    }

    pub fn delete_session(&self, session_id: &str) -> AppResult<bool> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Storage("Database lock poisoned".into()))?;
        let affected = conn.execute("DELETE FROM task_sessions WHERE id = ?1", params![session_id])?;
        Ok(affected > 0)
    }

    /// Prunes oldest task sessions exceeding `max_sessions` (cascading to task_events).
    pub fn prune_sessions(&self, max_sessions: usize) -> AppResult<usize> {
        let keep = max_sessions.clamp(1, 5000) as i64;
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Storage("Database lock poisoned".into()))?;
        let deleted = conn.execute(
            "DELETE FROM task_sessions WHERE id NOT IN (
                SELECT id FROM task_sessions ORDER BY created_at DESC LIMIT ?1
            )",
            params![keep],
        )?;
        Ok(deleted)
    }

    pub fn clear_history(&self) -> AppResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Storage("Database lock poisoned".into()))?;
        conn.execute("DELETE FROM task_events", [])?;
        conn.execute("DELETE FROM task_sessions", [])?;
        Ok(())
    }

    // ---- Saved Workflows ----

    pub fn list_workflows(&self) -> AppResult<Vec<WorkflowRecord>> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Storage("Database lock poisoned".into()))?;
        let mut stmt = conn.prepare(
            "SELECT id, name, description, instruction, category, endpoint_id, pinned, run_count, created_at, updated_at
             FROM workflows ORDER BY pinned DESC, run_count DESC, updated_at DESC",
        )?;
        let rows = stmt.query_map([], |row| {
            let created: String = row.get(8)?;
            let updated: String = row.get(9)?;
            Ok(WorkflowRecord {
                id: row.get(0)?,
                name: row.get(1)?,
                description: row.get(2)?,
                instruction: row.get(3)?,
                category: row.get(4)?,
                endpoint_id: row.get(5)?,
                pinned: row.get::<_, i64>(6)? != 0,
                run_count: row.get(7)?,
                created_at: DateTime::parse_from_rfc3339(&created)
                    .map(|d| d.with_timezone(&Utc))
                    .unwrap_or_else(|_| Utc::now()),
                updated_at: DateTime::parse_from_rfc3339(&updated)
                    .map(|d| d.with_timezone(&Utc))
                    .unwrap_or_else(|_| Utc::now()),
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn upsert_workflow(&self, wf: &WorkflowRecord) -> AppResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Storage("Database lock poisoned".into()))?;
        conn.execute(
            "INSERT INTO workflows (id, name, description, instruction, category, endpoint_id, pinned, run_count, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                description = excluded.description,
                instruction = excluded.instruction,
                category = excluded.category,
                endpoint_id = excluded.endpoint_id,
                pinned = excluded.pinned,
                updated_at = excluded.updated_at",
            params![
                wf.id,
                wf.name,
                wf.description,
                wf.instruction,
                wf.category,
                wf.endpoint_id,
                if wf.pinned { 1 } else { 0 },
                wf.run_count,
                wf.created_at.to_rfc3339(),
                wf.updated_at.to_rfc3339(),
            ],
        )?;
        Ok(())
    }

    pub fn delete_workflow(&self, id: &str) -> AppResult<bool> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Storage("Database lock poisoned".into()))?;
        let n = conn.execute("DELETE FROM workflows WHERE id = ?1", params![id])?;
        Ok(n > 0)
    }

    pub fn increment_workflow_run(&self, id: &str) -> AppResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Storage("Database lock poisoned".into()))?;
        conn.execute(
            "UPDATE workflows SET run_count = run_count + 1, updated_at = ?2 WHERE id = ?1",
            params![id, Utc::now().to_rfc3339()],
        )?;
        Ok(())
    }

    // ---- Vault Entries Metadata (Secrets live ONLY in Windows Credential Manager) ----

    pub fn list_vault_entries(&self) -> AppResult<Vec<VaultEntryMetadata>> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Storage("Database lock poisoned".into()))?;
        let mut stmt = conn.prepare(
            "SELECT id, label, username, match_hints_json, notes, created_at, updated_at
             FROM vault_entries ORDER BY updated_at DESC",
        )?;
        let rows = stmt.query_map([], |row| {
            let hints_json: String = row.get(3)?;
            let created: String = row.get(5)?;
            let updated: String = row.get(6)?;
            Ok(VaultEntryMetadata {
                id: row.get(0)?,
                label: row.get(1)?,
                username: row.get(2)?,
                match_hints: serde_json::from_str(&hints_json).unwrap_or_default(),
                notes: row.get(4)?,
                has_secret: false,
                created_at: DateTime::parse_from_rfc3339(&created)
                    .map(|d| d.with_timezone(&Utc))
                    .unwrap_or_else(|_| Utc::now()),
                updated_at: DateTime::parse_from_rfc3339(&updated)
                    .map(|d| d.with_timezone(&Utc))
                    .unwrap_or_else(|_| Utc::now()),
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn get_vault_entry(&self, id: &str) -> AppResult<Option<VaultEntryMetadata>> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Storage("Database lock poisoned".into()))?;
        let row = conn
            .query_row(
                "SELECT id, label, username, match_hints_json, notes, created_at, updated_at
                 FROM vault_entries WHERE id = ?1",
                params![id],
                |row| {
                    let hints_json: String = row.get(3)?;
                    let created: String = row.get(5)?;
                    let updated: String = row.get(6)?;
                    Ok(VaultEntryMetadata {
                        id: row.get(0)?,
                        label: row.get(1)?,
                        username: row.get(2)?,
                        match_hints: serde_json::from_str(&hints_json).unwrap_or_default(),
                        notes: row.get(4)?,
                        has_secret: false,
                        created_at: DateTime::parse_from_rfc3339(&created)
                            .map(|d| d.with_timezone(&Utc))
                            .unwrap_or_else(|_| Utc::now()),
                        updated_at: DateTime::parse_from_rfc3339(&updated)
                            .map(|d| d.with_timezone(&Utc))
                            .unwrap_or_else(|_| Utc::now()),
                    })
                },
            )
            .optional()?;
        Ok(row)
    }

    pub fn upsert_vault_entry(&self, entry: &VaultEntryMetadata) -> AppResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Storage("Database lock poisoned".into()))?;
        let hints_json = serde_json::to_string(&entry.match_hints)?;
        conn.execute(
            "INSERT INTO vault_entries (id, label, username, match_hints_json, notes, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(id) DO UPDATE SET
                label = excluded.label,
                username = excluded.username,
                match_hints_json = excluded.match_hints_json,
                notes = excluded.notes,
                updated_at = excluded.updated_at",
            params![
                entry.id,
                entry.label,
                entry.username,
                hints_json,
                entry.notes,
                entry.created_at.to_rfc3339(),
                entry.updated_at.to_rfc3339(),
            ],
        )?;
        Ok(())
    }

    pub fn delete_vault_entry(&self, id: &str) -> AppResult<bool> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Storage("Database lock poisoned".into()))?;
        let n = conn.execute("DELETE FROM vault_entries WHERE id = ?1", params![id])?;
        Ok(n > 0)
    }

    // ---- Local Persistent Agent Memory ----

    pub fn list_memories(&self) -> AppResult<Vec<MemoryItemRecord>> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Storage("Database lock poisoned".into()))?;
        let mut stmt = conn.prepare(
            "SELECT id, category, content, enabled, pinned, created_at, updated_at
             FROM agent_memories ORDER BY pinned DESC, updated_at DESC",
        )?;
        let rows = stmt.query_map([], |row| {
            let created: String = row.get(5)?;
            let updated: String = row.get(6)?;
            Ok(MemoryItemRecord {
                id: row.get(0)?,
                category: row.get(1)?,
                content: row.get(2)?,
                enabled: row.get::<_, i64>(3)? != 0,
                pinned: row.get::<_, i64>(4)? != 0,
                created_at: DateTime::parse_from_rfc3339(&created)
                    .map(|d| d.with_timezone(&Utc))
                    .unwrap_or_else(|_| Utc::now()),
                updated_at: DateTime::parse_from_rfc3339(&updated)
                    .map(|d| d.with_timezone(&Utc))
                    .unwrap_or_else(|_| Utc::now()),
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn upsert_memory(&self, item: &MemoryItemRecord) -> AppResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Storage("Database lock poisoned".into()))?;
        conn.execute(
            "INSERT INTO agent_memories (id, category, content, enabled, pinned, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(id) DO UPDATE SET
                category = excluded.category,
                content = excluded.content,
                enabled = excluded.enabled,
                pinned = excluded.pinned,
                updated_at = excluded.updated_at",
            params![
                item.id,
                item.category,
                item.content,
                if item.enabled { 1 } else { 0 },
                if item.pinned { 1 } else { 0 },
                item.created_at.to_rfc3339(),
                item.updated_at.to_rfc3339(),
            ],
        )?;
        Ok(())
    }

    pub fn delete_memory(&self, id: &str) -> AppResult<bool> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Storage("Database lock poisoned".into()))?;
        let n = conn.execute("DELETE FROM agent_memories WHERE id = ?1", params![id])?;
        Ok(n > 0)
    }

    // ---- File Backup Snapshots (Rollback Journal) ----

    pub fn record_file_backup(&self, backup: &FileBackupRecord) -> AppResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Storage("Database lock poisoned".into()))?;
        conn.execute(
            "INSERT INTO file_backups (id, session_id, operation, original_path, backup_path, byte_size, restored, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                backup.id,
                backup.session_id,
                backup.operation,
                backup.original_path,
                backup.backup_path,
                backup.byte_size as i64,
                if backup.restored { 1 } else { 0 },
                backup.created_at.to_rfc3339(),
            ],
        )?;
        Ok(())
    }

    pub fn list_file_backups(&self, limit: usize) -> AppResult<Vec<FileBackupRecord>> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Storage("Database lock poisoned".into()))?;
        let mut stmt = conn.prepare(
            "SELECT id, session_id, operation, original_path, backup_path, byte_size, restored, created_at
             FROM file_backups ORDER BY created_at DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit.clamp(1, 500) as i64], |row| {
            let created: String = row.get(7)?;
            Ok(FileBackupRecord {
                id: row.get(0)?,
                session_id: row.get(1)?,
                operation: row.get(2)?,
                original_path: row.get(3)?,
                backup_path: row.get(4)?,
                byte_size: row.get::<_, i64>(5)?.max(0) as u64,
                restored: row.get::<_, i64>(6)? != 0,
                created_at: DateTime::parse_from_rfc3339(&created)
                    .map(|d| d.with_timezone(&Utc))
                    .unwrap_or_else(|_| Utc::now()),
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn get_file_backup(&self, id: &str) -> AppResult<Option<FileBackupRecord>> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Storage("Database lock poisoned".into()))?;
        let row = conn
            .query_row(
                "SELECT id, session_id, operation, original_path, backup_path, byte_size, restored, created_at
                 FROM file_backups WHERE id = ?1",
                params![id],
                |row| {
                    let created: String = row.get(7)?;
                    Ok(FileBackupRecord {
                        id: row.get(0)?,
                        session_id: row.get(1)?,
                        operation: row.get(2)?,
                        original_path: row.get(3)?,
                        backup_path: row.get(4)?,
                        byte_size: row.get::<_, i64>(5)?.max(0) as u64,
                        restored: row.get::<_, i64>(6)? != 0,
                        created_at: DateTime::parse_from_rfc3339(&created)
                            .map(|d| d.with_timezone(&Utc))
                            .unwrap_or_else(|_| Utc::now()),
                    })
                },
            )
            .optional()?;
        Ok(row)
    }

    pub fn mark_file_backup_restored(&self, id: &str) -> AppResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Storage("Database lock poisoned".into()))?;
        conn.execute(
            "UPDATE file_backups SET restored = 1 WHERE id = ?1",
            params![id],
        )?;
        Ok(())
    }

    pub fn delete_file_backup(&self, id: &str) -> AppResult<bool> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Storage("Database lock poisoned".into()))?;
        let n = conn.execute("DELETE FROM file_backups WHERE id = ?1", params![id])?;
        Ok(n > 0)
    }

    /// Removes the oldest file backup records beyond `keep` and returns the pruned records
    /// so callers can unlink the corresponding `.bak` snapshot files on disk.
    pub fn prune_file_backups(&self, keep: usize) -> AppResult<Vec<FileBackupRecord>> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Storage("Database lock poisoned".into()))?;
        let keep_clamped = keep.clamp(0, 5000) as i64;
        let mut stmt = conn.prepare(
            "SELECT id, session_id, operation, original_path, backup_path, byte_size, restored, created_at
             FROM file_backups
             WHERE id NOT IN (
                 SELECT id FROM file_backups ORDER BY created_at DESC LIMIT ?1
             )
             ORDER BY created_at ASC",
        )?;
        let rows = stmt.query_map(params![keep_clamped], |row| {
            let created: String = row.get(7)?;
            Ok(FileBackupRecord {
                id: row.get(0)?,
                session_id: row.get(1)?,
                operation: row.get(2)?,
                original_path: row.get(3)?,
                backup_path: row.get(4)?,
                byte_size: row.get::<_, i64>(5)?.max(0) as u64,
                restored: row.get::<_, i64>(6)? != 0,
                created_at: DateTime::parse_from_rfc3339(&created)
                    .map(|d| d.with_timezone(&Utc))
                    .unwrap_or_else(|_| Utc::now()),
            })
        })?;
        let mut pruned = Vec::new();
        for r in rows {
            pruned.push(r?);
        }
        drop(stmt);
        for rec in &pruned {
            conn.execute("DELETE FROM file_backups WHERE id = ?1", params![rec.id])?;
        }
        Ok(pruned)
    }

    /// Removes all file backup records from SQLite and returns them so callers can clean up disk snapshots.
    pub fn clear_file_backups(&self) -> AppResult<Vec<FileBackupRecord>> {
        self.prune_file_backups(0)
    }

    // ---- Structured Task Checkpoints ----

    pub fn append_task_checkpoint(&self, cp: &TaskCheckpointRecord) -> AppResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Storage("Database lock poisoned".into()))?;
        conn.execute(
            "INSERT INTO task_checkpoints (id, session_id, step_number, active_window, reasoning_summary, actions_count, total_tokens, estimated_cost_usd, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                cp.id,
                cp.session_id,
                cp.step_number,
                cp.active_window,
                cp.reasoning_summary,
                cp.actions_count,
                cp.total_tokens as i64,
                cp.estimated_cost_usd,
                cp.created_at.to_rfc3339(),
            ],
        )?;
        Ok(())
    }

    pub fn list_task_checkpoints(&self, session_id: &str) -> AppResult<Vec<TaskCheckpointRecord>> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Storage("Database lock poisoned".into()))?;
        let mut stmt = conn.prepare(
            "SELECT id, session_id, step_number, active_window, reasoning_summary, actions_count, total_tokens, estimated_cost_usd, created_at
             FROM task_checkpoints WHERE session_id = ?1 ORDER BY step_number ASC, created_at ASC",
        )?;
        let rows = stmt.query_map(params![session_id], |row| {
            let created: String = row.get(8)?;
            Ok(TaskCheckpointRecord {
                id: row.get(0)?,
                session_id: row.get(1)?,
                step_number: row.get(2)?,
                active_window: row.get(3)?,
                reasoning_summary: row.get(4)?,
                actions_count: row.get(5)?,
                total_tokens: row.get::<_, i64>(6)?.max(0) as u64,
                estimated_cost_usd: row.get(7)?,
                created_at: DateTime::parse_from_rfc3339(&created)
                    .map(|d| d.with_timezone(&Utc))
                    .unwrap_or_else(|_| Utc::now()),
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::ApiProtocol;

    #[test]
    fn settings_persistence_roundtrip() {
        let db = Database::open_in_memory().unwrap();
        let mut settings = AppSettings::default();
        settings.appearance.theme = "light".into();
        settings.capture.max_image_dimension = 1024;
        settings.execution.allow_app_launch = true;

        db.save_settings(&settings).unwrap();
        let loaded = db.load_settings().unwrap();
        assert_eq!(loaded, settings);
    }

    #[test]
    fn endpoint_default_switching_and_deletion() {
        let db = Database::open_in_memory().unwrap();
        let mut ep1 = EndpointConfig::default();
        ep1.id = "ep-1".into();
        ep1.display_name = "Local Ollama".into();
        ep1.base_url = "http://localhost:11434/v1".into();
        ep1.model_id = "qwen2.5vl".into();
        ep1.is_default = true;

        let mut ep2 = EndpointConfig::default();
        ep2.id = "ep-2".into();
        ep2.display_name = "Responses Endpoint".into();
        ep2.base_url = "https://api.example.com/v1".into();
        ep2.api_path = "/responses".into();
        ep2.protocol = ApiProtocol::Responses;
        ep2.model_id = "custom-vision".into();

        db.upsert_endpoint(&ep1).unwrap();
        db.upsert_endpoint(&ep2).unwrap();

        let list = db.list_endpoints().unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].id, "ep-1");
        assert!(list[0].is_default);

        db.set_default_endpoint("ep-2").unwrap();
        let list = db.list_endpoints().unwrap();
        assert_eq!(list[0].id, "ep-2");
        assert!(list[0].is_default);
        assert!(!list[1].is_default);

        assert!(db.delete_endpoint("ep-1").unwrap());
        assert_eq!(db.list_endpoints().unwrap().len(), 1);
    }

    #[test]
    fn session_and_events_roundtrip() {
        let db = Database::open_in_memory().unwrap();
        let now = Utc::now();
        let session = TaskSessionRecord {
            id: "sess-1".into(),
            instruction: "Open Notepad".into(),
            endpoint_id: Some("ep-1".into()),
            model_id: Some("test-model".into()),
            status: "completed".into(),
            summary: Some("Done".into()),
            step_count: 2,
            created_at: now,
            updated_at: now,
        };
        db.upsert_session(&session).unwrap();
        db.append_task_event(&TaskEventRecord {
            id: "ev-1".into(),
            session_id: "sess-1".into(),
            kind: "action".into(),
            title: "Click Start".into(),
            detail: "Clicked button".into(),
            risk_level: Some("low".into()),
            timestamp: now,
        })
        .unwrap();

        let sessions = db.list_sessions(10).unwrap();
        assert_eq!(sessions.len(), 1);
        let events = db.list_session_events("sess-1").unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].title, "Click Start");
    }

    #[test]
    fn prunes_oldest_sessions_beyond_retention_cap() {
        let db = Database::open_in_memory().unwrap();
        let base = Utc::now();
        for i in 0..5 {
            let ts = base + chrono::Duration::seconds(i * 10);
            let sid = format!("sess-{}", i);
            db.upsert_session(&TaskSessionRecord {
                id: sid.clone(),
                instruction: format!("Task {}", i),
                endpoint_id: None,
                model_id: None,
                status: "completed".into(),
                summary: None,
                step_count: 1,
                created_at: ts,
                updated_at: ts,
            })
            .unwrap();
            db.append_task_event(&TaskEventRecord {
                id: format!("ev-{}", i),
                session_id: sid,
                kind: "info".into(),
                title: "Step".into(),
                detail: "ok".into(),
                risk_level: None,
                timestamp: ts,
            })
            .unwrap();
        }

        let removed = db.prune_sessions(2).unwrap();
        assert_eq!(removed, 3);
        let remaining = db.list_sessions(10).unwrap();
        assert_eq!(remaining.len(), 2);
        assert_eq!(remaining[0].id, "sess-4");
        assert_eq!(remaining[1].id, "sess-3");
        // Cascaded event deletion verified
        assert!(db.list_session_events("sess-0").unwrap().is_empty());
        assert_eq!(db.list_session_events("sess-4").unwrap().len(), 1);
    }

    #[test]
    fn agent_memories_crud_and_pin_ordering() {
        let db = Database::open_in_memory().unwrap();
        let now = Utc::now();
        let m1 = MemoryItemRecord {
            id: "mem-1".into(),
            category: "Preferences".into(),
            content: "Prefer dark theme".into(),
            enabled: true,
            pinned: false,
            created_at: now,
            updated_at: now,
        };
        let m2 = MemoryItemRecord {
            id: "mem-2".into(),
            category: "Paths".into(),
            content: "Projects live in A:\\skydv".into(),
            enabled: true,
            pinned: true,
            created_at: now,
            updated_at: now,
        };
        db.upsert_memory(&m1).unwrap();
        db.upsert_memory(&m2).unwrap();

        let list = db.list_memories().unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].id, "mem-2", "Pinned memory must sort first");

        assert!(db.delete_memory("mem-1").unwrap());
        assert_eq!(db.list_memories().unwrap().len(), 1);
    }

    #[test]
    fn file_backups_and_task_checkpoints_roundtrip() {
        let db = Database::open_in_memory().unwrap();
        let now = Utc::now();
        let session = TaskSessionRecord {
            id: "sess-cp".into(),
            instruction: "Organize".into(),
            endpoint_id: None,
            model_id: Some("gpt-4o".into()),
            status: "completed".into(),
            summary: None,
            step_count: 1,
            created_at: now,
            updated_at: now,
        };
        db.upsert_session(&session).unwrap();

        let cp = TaskCheckpointRecord {
            id: "cp-1".into(),
            session_id: "sess-cp".into(),
            step_number: 1,
            active_window: Some("Explorer".into()),
            reasoning_summary: "Moved file safely".into(),
            actions_count: 1,
            total_tokens: 4500,
            estimated_cost_usd: 0.0125,
            created_at: now,
        };
        db.append_task_checkpoint(&cp).unwrap();
        let cps = db.list_task_checkpoints("sess-cp").unwrap();
        assert_eq!(cps.len(), 1);
        assert_eq!(cps[0].step_number, 1);
        assert!((cps[0].estimated_cost_usd - 0.0125).abs() < 1e-6);

        let b = FileBackupRecord {
            id: "bak-1".into(),
            session_id: Some("sess-cp".into()),
            operation: "archive_delete_file".into(),
            original_path: "A:\\work\\old.txt".into(),
            backup_path: "A:\\backups\\bak-1.bak".into(),
            byte_size: 128,
            restored: false,
            created_at: now,
        };
        db.record_file_backup(&b).unwrap();
        assert_eq!(db.list_file_backups(10).unwrap().len(), 1);
        db.mark_file_backup_restored("bak-1").unwrap();
        assert!(db.get_file_backup("bak-1").unwrap().unwrap().restored);
        assert!(db.delete_file_backup("bak-1").unwrap());
        assert!(db.list_file_backups(10).unwrap().is_empty());
    }

    #[test]
    fn prunes_and_clears_file_backups_retention() {
        let db = Database::open_in_memory().unwrap();
        let base = Utc::now();
        for i in 0..5 {
            db.record_file_backup(&FileBackupRecord {
                id: format!("bak-{}", i),
                session_id: None,
                operation: "write_text_file".into(),
                original_path: format!("A:\\work\\file-{}.txt", i),
                backup_path: format!("A:\\backups\\bak-{}.bak", i),
                byte_size: 64,
                restored: false,
                created_at: base + chrono::Duration::seconds(i * 10),
            })
            .unwrap();
        }
        let pruned = db.prune_file_backups(2).unwrap();
        assert_eq!(pruned.len(), 3);
        let remaining = db.list_file_backups(10).unwrap();
        assert_eq!(remaining.len(), 2);
        assert_eq!(remaining[0].id, "bak-4");
        assert_eq!(remaining[1].id, "bak-3");

        let cleared = db.clear_file_backups().unwrap();
        assert_eq!(cleared.len(), 2);
        assert!(db.list_file_backups(10).unwrap().is_empty());
    }
}
