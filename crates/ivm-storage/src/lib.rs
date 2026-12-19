//! SQLite storage and directory layout for iVM.
//!
//! Layout under the data root (default `%LOCALAPPDATA%\\iVM` on Windows):
//!
//! ```text
//! devices/{uuid}/config.json
//! devices/{uuid}/{data,snapshots,screenshots,recordings,logs}/
//! packages/ runtimes/ profiles/ cache/ logs/ settings.json ivm.db
//! ```

use std::fs;
use std::path::{Path, PathBuf};

use ivm_core::device::now_rfc3339;
use ivm_core::{
    Device, IvmError, IvmResult, InstalledApp, SnapshotRecord, HistoryEntry,
};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone)]
pub struct Migration {
    pub version: i64,
    pub description: &'static str,
    pub sql: &'static str,
}

/// Ordered schema migrations. Never edit a released migration; append a new one.
pub const MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        description: "initial schema",
        sql: r#"
CREATE TABLE IF NOT EXISTS devices (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    model_id TEXT NOT NULL,
    model_name TEXT NOT NULL,
    category TEXT NOT NULL,
    os_version_id TEXT NOT NULL,
    os_version TEXT NOT NULL,
    runtime TEXT NOT NULL,
    runtime_ref TEXT,
    state TEXT NOT NULL,
    config_json TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    last_started_at TEXT
);

CREATE TABLE IF NOT EXISTS installed_apps (
    device_id TEXT NOT NULL REFERENCES devices(id) ON DELETE CASCADE,
    bundle_id TEXT NOT NULL,
    name TEXT NOT NULL,
    version TEXT,
    build_number TEXT,
    target_platform TEXT,
    installed_at TEXT,
    source TEXT NOT NULL,
    PRIMARY KEY (device_id, bundle_id)
);

CREATE TABLE IF NOT EXISTS snapshots (
    id TEXT PRIMARY KEY,
    device_id TEXT NOT NULL REFERENCES devices(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    description TEXT NOT NULL,
    kind TEXT NOT NULL,
    path TEXT NOT NULL,
    size_bytes INTEGER NOT NULL,
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS history (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    device_id TEXT REFERENCES devices(id) ON DELETE SET NULL,
    action TEXT NOT NULL,
    detail TEXT NOT NULL,
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS connections (
    id TEXT PRIMARY KEY,
    kind TEXT NOT NULL,
    name TEXT NOT NULL,
    url TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS settings (
    key TEXT PRIMARY KEY,
    value_json TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_history_created ON history(created_at DESC);
CREATE INDEX IF NOT EXISTS idx_snapshots_device ON snapshots(device_id);
"#,
    },
    Migration {
        version: 2,
        description: "history lookup index by device",
        sql: r#"
CREATE INDEX IF NOT EXISTS idx_history_device ON history(device_id, id DESC);
"#,
    },
];

pub const SCHEMA_VERSION: i64 = 2;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredConnection {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub url: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone)]
pub struct Storage {
    root: PathBuf,
    db_path: PathBuf,
}

impl Storage {
    /// Opens (or creates) the data root and applies pending migrations.
    pub fn open(root: impl Into<PathBuf>) -> IvmResult<Self> {
        let root = root.into();
        for dir in [
            "",
            "devices",
            "packages",
            "runtimes",
            "profiles",
            "cache",
            "logs",
        ] {
            fs::create_dir_all(root.join(dir))?;
        }
        let storage = Self {
            db_path: root.join("ivm.db"),
            root,
        };
        storage.initialize_database()?;
        let settings_path = storage.root.join("settings.json");
        if !settings_path.exists() {
            let defaults = serde_json::to_string_pretty(&storage.all_settings()?)?;
            fs::write(settings_path, defaults)?;
        }
        Ok(storage)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn db_path(&self) -> &Path {
        &self.db_path
    }

    fn connect(&self) -> IvmResult<Connection> {
        let conn = Connection::open(&self.db_path)
            .map_err(|e| IvmError::Storage(format!("cannot open database: {e}")))?;
        conn.pragma_update(None, "foreign_keys", "ON")
            .map_err(|e| IvmError::Storage(e.to_string()))?;
        conn.busy_timeout(std::time::Duration::from_secs(5))
            .map_err(|e| IvmError::Storage(e.to_string()))?;
        Ok(conn)
    }

    fn initialize_database(&self) -> IvmResult<()> {
        let mut conn = self.connect()?;
        migrate(&mut conn).map_err(|e| IvmError::Storage(format!("migration failed: {e}")))?;
        Ok(())
    }

    // ----- directory layout -------------------------------------------------

    pub fn device_dir(&self, device_id: &str) -> PathBuf {
        self.root.join("devices").join(device_id)
    }

    pub fn device_data_dir(&self, device_id: &str) -> PathBuf {
        self.device_dir(device_id).join("data")
    }

    pub fn device_logs_dir(&self, device_id: &str) -> PathBuf {
        self.device_dir(device_id).join("logs")
    }

    pub fn device_screenshots_dir(&self, device_id: &str) -> PathBuf {
        self.device_dir(device_id).join("screenshots")
    }

    pub fn device_recordings_dir(&self, device_id: &str) -> PathBuf {
        self.device_dir(device_id).join("recordings")
    }

    pub fn device_snapshots_dir(&self, device_id: &str) -> PathBuf {
        self.device_dir(device_id).join("snapshots")
    }

    pub fn packages_dir(&self) -> PathBuf {
        self.root.join("packages")
    }

    /// Creates the isolated directory tree for one device.
    pub fn ensure_device_dirs(&self, device: &Device) -> IvmResult<()> {
        let base = self.device_dir(&device.id);
        for dir in [
            base.clone(),
            base.join("data"),
            base.join("snapshots"),
            base.join("screenshots"),
            base.join("recordings"),
            base.join("logs"),
        ] {
            fs::create_dir_all(dir)?;
        }
        let config_path = base.join("config.json");
        fs::write(&config_path, serde_json::to_string_pretty(device)?)?;
        Ok(())
    }

    pub fn remove_device_dir(&self, device_id: &str) -> IvmResult<()> {
        let dir = self.device_dir(device_id);
        if dir.exists() {
            fs::remove_dir_all(&dir)?;
        }
        Ok(())
    }

    // ----- devices ----------------------------------------------------------

    pub fn list_devices(&self) -> IvmResult<Vec<Device>> {
        let conn = self.connect()?;
        let mut stmt = conn
            .prepare("SELECT config_json FROM devices ORDER BY created_at ASC, id ASC")
            .map_err(storage_err)?;
        let rows = stmt
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(storage_err)?;
        let mut devices = Vec::new();
        for row in rows {
            let json = row.map_err(storage_err)?;
            devices.push(serde_json::from_str(&json)?);
        }
        Ok(devices)
    }

    pub fn get_device(&self, id: &str) -> IvmResult<Device> {
        let conn = self.connect()?;
        let json: Option<String> = conn
            .query_row(
                "SELECT config_json FROM devices WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )
            .optional()
            .map_err(storage_err)?;
        match json {
            Some(json) => Ok(serde_json::from_str(&json)?),
            None => Err(IvmError::NotFound(format!("device {id}"))),
        }
    }

    pub fn save_device(&self, device: &Device) -> IvmResult<()> {
        device.validate()?;
        let conn = self.connect()?;
        let json = serde_json::to_string(device)?;
        conn.execute(
            r#"
INSERT INTO devices (id, name, model_id, model_name, category, os_version_id, os_version,
                     runtime, runtime_ref, state, config_json, created_at, updated_at, last_started_at)
VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
ON CONFLICT(id) DO UPDATE SET
    name = excluded.name,
    model_id = excluded.model_id,
    model_name = excluded.model_name,
    category = excluded.category,
    os_version_id = excluded.os_version_id,
    os_version = excluded.os_version,
    runtime = excluded.runtime,
    runtime_ref = excluded.runtime_ref,
    state = excluded.state,
    config_json = excluded.config_json,
    updated_at = excluded.updated_at,
    last_started_at = excluded.last_started_at
"#,
            params![
                device.id,
                device.name,
                device.model_id,
                device.model_name,
                serde_json::to_string(&device.category)?,
                device.os_version_id,
                device.os_version,
                device.runtime.slug(),
                device.runtime_ref,
                serde_json::to_string(&device.state)?,
                json,
                device.created_at,
                device.updated_at,
                device.last_started_at,
            ],
        )
        .map_err(storage_err)?;
        Ok(())
    }

    /// Deletes only the database row. File deletion is a separate, explicit step.
    pub fn delete_device_row(&self, id: &str) -> IvmResult<bool> {
        let conn = self.connect()?;
        let count = conn
            .execute("DELETE FROM devices WHERE id = ?1", params![id])
            .map_err(storage_err)?;
        Ok(count > 0)
    }

    // ----- installed applications ------------------------------------------

    pub fn upsert_installed_app(&self, device_id: &str, app: &InstalledApp) -> IvmResult<()> {
        let conn = self.connect()?;
        conn.execute(
            r#"
INSERT INTO installed_apps (device_id, bundle_id, name, version, build_number, target_platform, installed_at, source)
VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
ON CONFLICT(device_id, bundle_id) DO UPDATE SET
    name = excluded.name,
    version = excluded.version,
    build_number = excluded.build_number,
    target_platform = excluded.target_platform,
    installed_at = excluded.installed_at,
    source = excluded.source
"#,
            params![
                device_id,
                app.bundle_id,
                app.name,
                app.version,
                app.build_number,
                app.target_platform,
                app.installed_at,
                app.source,
            ],
        )
        .map_err(storage_err)?;
        Ok(())
    }

    pub fn list_installed_apps(&self, device_id: &str) -> IvmResult<Vec<InstalledApp>> {
        let conn = self.connect()?;
        let mut stmt = conn
            .prepare(
                "SELECT bundle_id, name, version, build_number, target_platform, installed_at, source
                 FROM installed_apps WHERE device_id = ?1 ORDER BY name COLLATE NOCASE",
            )
            .map_err(storage_err)?;
        let rows = stmt
            .query_map(params![device_id], |row| {
                Ok(InstalledApp {
                    bundle_id: row.get(0)?,
                    name: row.get(1)?,
                    version: row.get(2)?,
                    build_number: row.get(3)?,
                    target_platform: row.get(4)?,
                    installed_at: row.get(5)?,
                    source: row.get(6)?,
                })
            })
            .map_err(storage_err)?;
        let mut apps = Vec::new();
        for row in rows {
            apps.push(row.map_err(storage_err)?);
        }
        Ok(apps)
    }

    pub fn remove_installed_app(&self, device_id: &str, bundle_id: &str) -> IvmResult<bool> {
        let conn = self.connect()?;
        let count = conn
            .execute(
                "DELETE FROM installed_apps WHERE device_id = ?1 AND bundle_id = ?2",
                params![device_id, bundle_id],
            )
            .map_err(storage_err)?;
        Ok(count > 0)
    }

    pub fn clear_installed_apps(&self, device_id: &str) -> IvmResult<()> {
        let conn = self.connect()?;
        conn.execute(
            "DELETE FROM installed_apps WHERE device_id = ?1",
            params![device_id],
        )
        .map_err(storage_err)?;
        Ok(())
    }

    // ----- snapshots --------------------------------------------------------

    pub fn save_snapshot(&self, snapshot: &SnapshotRecord) -> IvmResult<()> {
        let conn = self.connect()?;
        conn.execute(
            r#"
INSERT INTO snapshots (id, device_id, name, description, kind, path, size_bytes, created_at)
VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
"#,
            params![
                snapshot.id,
                snapshot.device_id,
                snapshot.name,
                snapshot.description,
                serde_json::to_string(&snapshot.kind)?,
                snapshot.path,
                snapshot.size_bytes as i64,
                snapshot.created_at,
            ],
        )
        .map_err(storage_err)?;
        Ok(())
    }

    pub fn list_snapshots(&self, device_id: Option<&str>) -> IvmResult<Vec<SnapshotRecord>> {
        let conn = self.connect()?;
        let mapper = |row: &rusqlite::Row<'_>| -> rusqlite::Result<(String, String, String, String, String, String, i64, String)> {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
                row.get(6)?,
                row.get(7)?,
            ))
        };
        let rows: Vec<_> = if let Some(device_id) = device_id {
            let mut stmt = conn
                .prepare(
                    "SELECT id, device_id, name, description, kind, path, size_bytes, created_at
                     FROM snapshots WHERE device_id = ?1 ORDER BY created_at DESC",
                )
                .map_err(storage_err)?;
            let mapped = stmt.query_map(params![device_id], mapper).map_err(storage_err)?;
            mapped.collect::<rusqlite::Result<Vec<_>>>().map_err(storage_err)?
        } else {
            let mut stmt = conn
                .prepare(
                    "SELECT id, device_id, name, description, kind, path, size_bytes, created_at
                     FROM snapshots ORDER BY created_at DESC",
                )
                .map_err(storage_err)?;
            let mapped = stmt.query_map([], mapper).map_err(storage_err)?;
            mapped.collect::<rusqlite::Result<Vec<_>>>().map_err(storage_err)?
        };
        let mut snapshots = Vec::new();
        for (id, device_id, name, description, kind, path, size_bytes, created_at) in rows {
            snapshots.push(SnapshotRecord {
                id,
                device_id,
                name,
                description,
                kind: serde_json::from_str(&kind)?,
                path,
                size_bytes: size_bytes.max(0) as u64,
                created_at,
            });
        }
        Ok(snapshots)
    }

    pub fn get_snapshot(&self, id: &str) -> IvmResult<SnapshotRecord> {
        Ok(self
            .list_snapshots(None)?
            .into_iter()
            .find(|s| s.id == id)
            .ok_or_else(|| IvmError::NotFound(format!("snapshot {id}")))?)
    }

    pub fn delete_snapshot_row(&self, id: &str) -> IvmResult<bool> {
        let conn = self.connect()?;
        let count = conn
            .execute("DELETE FROM snapshots WHERE id = ?1", params![id])
            .map_err(storage_err)?;
        Ok(count > 0)
    }

    // ----- history ----------------------------------------------------------

    pub fn add_history(
        &self,
        device_id: Option<&str>,
        action: &str,
        detail: &str,
    ) -> IvmResult<HistoryEntry> {
        let conn = self.connect()?;
        let created_at = now_rfc3339();
        conn.execute(
            "INSERT INTO history (device_id, action, detail, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![device_id, action, detail, created_at],
        )
        .map_err(storage_err)?;
        Ok(HistoryEntry {
            id: conn.last_insert_rowid(),
            device_id: device_id.map(str::to_owned),
            action: action.to_owned(),
            detail: detail.to_owned(),
            created_at,
        })
    }

    pub fn list_history(&self, limit: usize) -> IvmResult<Vec<HistoryEntry>> {
        let conn = self.connect()?;
        let mut stmt = conn
            .prepare(
                "SELECT id, device_id, action, detail, created_at FROM history ORDER BY id DESC LIMIT ?1",
            )
            .map_err(storage_err)?;
        let rows = stmt
            .query_map(params![limit as i64], |row| {
                Ok(HistoryEntry {
                    id: row.get(0)?,
                    device_id: row.get(1)?,
                    action: row.get(2)?,
                    detail: row.get(3)?,
                    created_at: row.get(4)?,
                })
            })
            .map_err(storage_err)?;
        let mut entries = Vec::new();
        for row in rows {
            entries.push(row.map_err(storage_err)?);
        }
        Ok(entries)
    }

    // ----- connections ------------------------------------------------------

    pub fn save_connection(&self, connection: &StoredConnection) -> IvmResult<()> {
        let conn = self.connect()?;
        conn.execute(
            r#"
INSERT INTO connections (id, kind, name, url, created_at, updated_at)
VALUES (?1, ?2, ?3, ?4, ?5, ?6)
ON CONFLICT(id) DO UPDATE SET
    kind = excluded.kind,
    name = excluded.name,
    url = excluded.url,
    updated_at = excluded.updated_at
"#,
            params![
                connection.id,
                connection.kind,
                connection.name,
                connection.url,
                connection.created_at,
                connection.updated_at,
            ],
        )
        .map_err(storage_err)?;
        Ok(())
    }

    pub fn get_connection(&self, id: &str) -> IvmResult<Option<StoredConnection>> {
        let conn = self.connect()?;
        conn.query_row(
            "SELECT id, kind, name, url, created_at, updated_at FROM connections WHERE id = ?1",
            params![id],
            |row| {
                Ok(StoredConnection {
                    id: row.get(0)?,
                    kind: row.get(1)?,
                    name: row.get(2)?,
                    url: row.get(3)?,
                    created_at: row.get(4)?,
                    updated_at: row.get(5)?,
                })
            },
        )
        .optional()
        .map_err(storage_err)
    }

    pub fn list_connections(&self) -> IvmResult<Vec<StoredConnection>> {
        let conn = self.connect()?;
        let mut stmt = conn
            .prepare("SELECT id, kind, name, url, created_at, updated_at FROM connections ORDER BY id")
            .map_err(storage_err)?;
        let rows = stmt
            .query_map([], |row| {
                Ok(StoredConnection {
                    id: row.get(0)?,
                    kind: row.get(1)?,
                    name: row.get(2)?,
                    url: row.get(3)?,
                    created_at: row.get(4)?,
                    updated_at: row.get(5)?,
                })
            })
            .map_err(storage_err)?;
        let mut connections = Vec::new();
        for row in rows {
            connections.push(row.map_err(storage_err)?);
        }
        Ok(connections)
    }

    pub fn delete_connection(&self, id: &str) -> IvmResult<()> {
        let conn = self.connect()?;
        conn.execute("DELETE FROM connections WHERE id = ?1", params![id])
            .map_err(storage_err)?;
        Ok(())
    }

    // ----- settings ---------------------------------------------------------

    pub fn get_setting(&self, key: &str) -> IvmResult<Option<Value>> {
        let conn = self.connect()?;
        let raw: Option<String> = conn
            .query_row(
                "SELECT value_json FROM settings WHERE key = ?1",
                params![key],
                |row| row.get(0),
            )
            .optional()
            .map_err(storage_err)?;
        match raw {
            Some(raw) => Ok(Some(serde_json::from_str(&raw)?)),
            None => Ok(None),
        }
    }

    pub fn set_setting(&self, key: &str, value: &Value) -> IvmResult<()> {
        let conn = self.connect()?;
        conn.execute(
            "INSERT INTO settings (key, value_json) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json",
            params![key, serde_json::to_string(value)?],
        )
        .map_err(storage_err)?;
        Ok(())
    }

    pub fn all_settings(&self) -> IvmResult<serde_json::Map<String, Value>> {
        let conn = self.connect()?;
        let mut stmt = conn
            .prepare("SELECT key, value_json FROM settings ORDER BY key")
            .map_err(storage_err)?;
        let rows = stmt
            .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))
            .map_err(storage_err)?;
        let mut map = serde_json::Map::new();
        for row in rows {
            let (key, raw) = row.map_err(storage_err)?;
            map.insert(key, serde_json::from_str(&raw)?);
        }
        Ok(map)
    }

    /// Writes the JSON mirror of all settings to `<root>/settings.json`.
    pub fn sync_settings_mirror(&self) -> IvmResult<()> {
        let all = self.all_settings()?;
        fs::write(
            self.root.join("settings.json"),
            serde_json::to_string_pretty(&Value::Object(all))?,
        )?;
        Ok(())
    }
}

fn storage_err(error: rusqlite::Error) -> IvmError {
    IvmError::Storage(error.to_string())
}

/// Applies pending migrations inside a transaction.
///
/// Returns the number of migrations applied.
pub fn migrate(conn: &mut Connection) -> Result<usize, rusqlite::Error> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_migrations (
            version INTEGER PRIMARY KEY,
            description TEXT NOT NULL,
            applied_at TEXT NOT NULL
        );",
    )?;
    let current: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    let mut applied = 0usize;
    for migration in MIGRATIONS {
        if migration.version <= current {
            continue;
        }
        let tx = conn.transaction()?;
        tx.execute_batch(migration.sql)?;
        tx.execute(
            "INSERT OR REPLACE INTO schema_migrations (version, description, applied_at)
             VALUES (?1, ?2, ?3)",
            params![migration.version, migration.description, now_rfc3339()],
        )?;
        tx.pragma_update(None, "user_version", migration.version)?;
        tx.commit()?;
        applied += 1;
    }
    Ok(applied)
}

pub fn schema_version(conn: &Connection) -> Result<i64, rusqlite::Error> {
    conn.query_row("PRAGMA user_version", [], |row| row.get(0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ivm_core::{DeviceCategory, DeviceState, HardwareConfig, RuntimeKind};
    use tempfile::tempdir;

    fn sample_device(root: &Path, name: &str) -> Device {
        let now = now_rfc3339();
        Device {
            id: uuid::Uuid::new_v4().to_string(),
            name: name.into(),
            model_id: "iphone-16-pro".into(),
            model_name: "iPhone 16 Pro".into(),
            category: DeviceCategory::IPhone,
            os_version_id: "ios-27".into(),
            os_version: "27.3".into(),
            runtime: RuntimeKind::RemoteXcode,
            runtime_ref: None,
            state: DeviceState::Created,
            hardware: HardwareConfig::default(),
            created_at: now.clone(),
            updated_at: now,
            last_started_at: None,
            last_error: None,
        }
    }

    #[test]
    fn migrations_apply_once_and_survive_reopen() {
        let dir = tempdir().unwrap();
        let root = dir.path().join("data");
        let applied = {
            let conn = Connection::open(root.join("ivm.db"))
                .unwrap_or_else(|_| Connection::open_in_memory().unwrap());
            let _ = conn;
            0
        };
        let _ = applied;
        let storage = Storage::open(&root).unwrap();
        let conn = storage.connect().unwrap();
        assert_eq!(schema_version(&conn).unwrap(), SCHEMA_VERSION);
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM schema_migrations", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, MIGRATIONS.len() as i64);
        drop(conn);
        drop(storage);

        // Re-open: no duplicate migration rows and no errors.
        let reopened = Storage::open(&root).unwrap();
        let conn = reopened.connect().unwrap();
        assert_eq!(schema_version(&conn).unwrap(), SCHEMA_VERSION);
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM schema_migrations", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, MIGRATIONS.len() as i64);
    }

    #[test]
    fn migration_versions_are_strictly_increasing() {
        let mut last = 0;
        for migration in MIGRATIONS {
            assert!(migration.version > last);
            last = migration.version;
        }
        assert_eq!(last, SCHEMA_VERSION);
    }

    #[test]
    fn device_crud_is_isolated() {
        let dir = tempdir().unwrap();
        let storage = Storage::open(dir.path().join("data")).unwrap();
        let a = sample_device(storage.root(), "Device A");
        let b = sample_device(storage.root(), "Device B");
        storage.save_device(&a).unwrap();
        storage.save_device(&b).unwrap();
        storage.ensure_device_dirs(&a).unwrap();
        storage.ensure_device_dirs(&b).unwrap();
        assert!(storage.device_dir(&a.id).join("config.json").exists());
        assert_ne!(storage.device_data_dir(&a.id), storage.device_data_dir(&b.id));

        assert_eq!(storage.list_devices().unwrap().len(), 2);
        assert!(storage.delete_device_row(&a.id).unwrap());
        let remaining = storage.list_devices().unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].id, b.id);
        assert!(storage.get_device(&a.id).is_err());
        // Deleting the row must not delete files on disk implicitly.
        assert!(storage.device_dir(&a.id).exists());
    }

    #[test]
    fn apps_snapshots_history_and_settings_round_trip() {
        let dir = tempdir().unwrap();
        let storage = Storage::open(dir.path().join("data")).unwrap();
        let device = sample_device(storage.root(), "Device A");
        storage.save_device(&device).unwrap();

        let app = InstalledApp {
            bundle_id: "com.example.demo".into(),
            name: "Demo".into(),
            version: Some("1.0".into()),
            build_number: Some("1".into()),
            target_platform: Some("iphonesimulator".into()),
            installed_at: Some(now_rfc3339()),
            source: "runtime".into(),
        };
        storage.upsert_installed_app(&device.id, &app).unwrap();
        assert_eq!(storage.list_installed_apps(&device.id).unwrap(), vec![app]);

        let snapshot = SnapshotRecord {
            id: uuid::Uuid::new_v4().to_string(),
            device_id: device.id.clone(),
            name: "copy".into(),
            description: "data copy".into(),
            kind: ivm_core::SnapshotKind::DataCopy,
            path: format!("devices/{}/snapshots/x", device.id),
            size_bytes: 42,
            created_at: now_rfc3339(),
        };
        storage.save_snapshot(&snapshot).unwrap();
        assert_eq!(storage.list_snapshots(Some(&device.id)).unwrap(), vec![snapshot.clone()]);
        assert!(storage.delete_snapshot_row(&snapshot.id).unwrap());

        storage.add_history(Some(&device.id), "test", "detail").unwrap();
        assert_eq!(storage.list_history(10).unwrap().len(), 1);

        storage
            .set_setting("ui", &serde_json::json!({"theme": "dark"}))
            .unwrap();
        assert_eq!(
            storage.get_setting("ui").unwrap(),
            Some(serde_json::json!({"theme": "dark"}))
        );
        storage.sync_settings_mirror().unwrap();
        assert!(storage.root().join("settings.json").exists());
    }
}
