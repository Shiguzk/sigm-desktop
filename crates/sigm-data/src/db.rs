use std::path::{Path, PathBuf};

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use sigm_core::geodesy::Bbox;

pub const SCHEMA_VERSION: u32 = 2;
pub const APP_DIR_NAME: &str = "co.sigm.desktop";

struct Migration {
    version: u32,
    sql: &'static str,
}

const MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        sql: SCHEMA_SQL,
    },
    Migration {
        version: 2,
        sql: "ALTER TABLE layer_sync ADD COLUMN resync_reason TEXT;",
    },
];

#[derive(Debug, thiserror::Error)]
pub enum DbError {
    #[error("sqlite: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("esquema incompatible: versión {found}, máxima soportada {supported}")]
    IncompatibleSchema { found: i64, supported: u32 },
    #[error("migración {version} falló: {source}")]
    Migration {
        version: u32,
        #[source]
        source: rusqlite::Error,
    },
    #[error("integridad de base de datos: {0}")]
    Integrity(String),
}

pub type Result<T> = std::result::Result<T, DbError>;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FeatureRecord {
    pub id: i64,
    pub layer_id: String,
    pub props: serde_json::Value,
    pub geom: serde_json::Value,
    pub bbox: Bbox,
}

impl FeatureRecord {
    pub fn new(
        layer_id: impl Into<String>,
        props: serde_json::Value,
        geom: serde_json::Value,
        bbox: Bbox,
    ) -> Self {
        Self {
            id: 0,
            layer_id: layer_id.into(),
            props,
            geom,
            bbox,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DbInfo {
    pub path: String,
    pub size_bytes: u64,
    pub schema_version: u32,
    pub feature_count: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectRow {
    pub id: String,
    pub name: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum LayerAvailability {
    #[default]
    Never,
    Available,
    Unavailable,
}

impl LayerAvailability {
    pub fn as_str(self) -> &'static str {
        match self {
            LayerAvailability::Never => "never",
            LayerAvailability::Available => "available",
            LayerAvailability::Unavailable => "unavailable",
        }
    }

    fn from_db(raw: &str) -> Self {
        match raw {
            "available" => LayerAvailability::Available,
            "unavailable" => LayerAvailability::Unavailable,
            _ => LayerAvailability::Never,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LayerSyncState {
    pub layer_id: String,
    pub source: String,
    pub availability: LayerAvailability,
    pub version_id: Option<String>,
    pub data_file: Option<String>,
    pub features: u64,
    pub bytes: u64,
    pub last_attempt_at: Option<String>,
    pub last_success_at: Option<String>,
    pub last_error: Option<String>,
}

pub fn data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("SIGM_DATA_DIR") {
        return PathBuf::from(dir);
    }
    directories::BaseDirs::new()
        .map(|b| b.data_dir().join(APP_DIR_NAME).join("v0.5"))
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn default_db_path() -> PathBuf {
    data_dir().join("sigm.sqlite")
}

pub struct Db {
    conn: Connection,
    path: PathBuf,
}

impl Db {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let mut conn = Connection::open(&path)?;
        configure_connection(&conn)?;
        apply_migrations(&mut conn, MIGRATIONS, SCHEMA_VERSION)?;
        Ok(Self { conn, path })
    }

    pub fn open_in_memory() -> Result<Self> {
        let mut conn = Connection::open_in_memory()?;
        configure_connection(&conn)?;
        apply_migrations(&mut conn, MIGRATIONS, SCHEMA_VERSION)?;
        Ok(Self {
            conn,
            path: PathBuf::from(":memory:"),
        })
    }

    pub fn schema_version(&self) -> Result<u32> {
        let raw = read_user_version(&self.conn)?;
        if raw < 0 || raw > i64::from(SCHEMA_VERSION) {
            return Err(DbError::IncompatibleSchema {
                found: raw,
                supported: SCHEMA_VERSION,
            });
        }
        Ok(raw as u32)
    }

    pub fn integrity_check(&self) -> Result<()> {
        let mut stmt = self.conn.prepare("PRAGMA integrity_check")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        let mut results = Vec::new();
        for row in rows {
            results.push(row?);
        }
        if results.len() == 1 && results[0].eq_ignore_ascii_case("ok") {
            Ok(())
        } else if results.is_empty() {
            Err(DbError::Integrity("sin resultado".into()))
        } else {
            Err(DbError::Integrity(results.join("; ")))
        }
    }

    pub fn info(&self) -> Result<DbInfo> {
        let feature_count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM features", [], |r| r.get(0))?;
        let size_bytes = std::fs::metadata(&self.path).map(|m| m.len()).unwrap_or(0);
        let schema_version = self.schema_version()?;
        Ok(DbInfo {
            path: self.path.display().to_string(),
            size_bytes,
            schema_version,
            feature_count: feature_count.max(0) as u64,
        })
    }

    pub fn feature_count(&self) -> Result<u64> {
        let count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM features", [], |r| r.get(0))?;
        Ok(count.max(0) as u64)
    }

    pub fn layer_count(&self, layer_id: &str) -> Result<u64> {
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM features WHERE layer_id = ?1",
            [layer_id],
            |r| r.get(0),
        )?;
        Ok(count.max(0) as u64)
    }

    pub fn replace_layer(&mut self, layer_id: &str, features: &[FeatureRecord]) -> Result<usize> {
        let tx = self.conn.transaction()?;
        let count = write_features(&tx, layer_id, features)?;
        tx.commit()?;
        Ok(count)
    }

    pub fn execute_batch(&self, sql: &str) -> Result<()> {
        self.conn.execute_batch(sql)?;
        Ok(())
    }

    pub fn save_layer_sync(&self, state: &LayerSyncState) -> Result<()> {
        upsert_layer_sync(
            &self.conn,
            &state.layer_id,
            &state.source,
            state.availability,
            state.version_id.as_deref(),
            state.data_file.as_deref(),
            state.features,
            state.bytes,
            state.last_attempt_at.as_deref(),
            state.last_success_at.as_deref(),
            state.last_error.as_deref(),
        )
    }

    pub fn publish_layer(
        &mut self,
        layer_id: &str,
        features: &[FeatureRecord],
        state: &LayerSyncState,
    ) -> Result<usize> {
        let tx = self.conn.transaction()?;
        let count = write_features(&tx, layer_id, features)?;
        upsert_layer_sync(
            &tx,
            layer_id,
            &state.source,
            state.availability,
            state.version_id.as_deref(),
            state.data_file.as_deref(),
            count as u64,
            state.bytes,
            state.last_attempt_at.as_deref(),
            state.last_success_at.as_deref(),
            state.last_error.as_deref(),
        )?;
        tx.commit()?;
        Ok(count)
    }

    pub fn layer_sync(&self, layer_id: &str) -> Result<Option<LayerSyncState>> {
        let mut stmt = self.conn.prepare(
            "SELECT layer_id, source, availability, version_id, data_file, features, bytes, \
             last_attempt_at, last_success_at, last_error \
             FROM layer_sync WHERE layer_id = ?1",
        )?;
        let mut rows = stmt.query([layer_id])?;
        match rows.next()? {
            Some(row) => Ok(Some(map_state(row)?)),
            None => Ok(None),
        }
    }

    pub fn all_layer_sync(&self) -> Result<Vec<LayerSyncState>> {
        let mut stmt = self.conn.prepare(
            "SELECT layer_id, source, availability, version_id, data_file, features, bytes, \
             last_attempt_at, last_success_at, last_error \
             FROM layer_sync ORDER BY layer_id",
        )?;
        let rows = stmt.query_map([], map_state)?;
        rows.collect::<std::result::Result<Vec<_>, _>>()
            .map_err(DbError::from)
    }

    pub fn record_layer_failure(
        &self,
        layer_id: &str,
        source: &str,
        attempted_at: &str,
        error: &str,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT INTO layer_sync (layer_id, source, availability, features, bytes, last_attempt_at, last_error) \
             VALUES (?1, ?2, 'unavailable', 0, 0, ?3, ?4) \
             ON CONFLICT(layer_id) DO UPDATE SET \
                 source = excluded.source, \
                 last_attempt_at = excluded.last_attempt_at, \
                 last_error = excluded.last_error, \
                 availability = CASE WHEN layer_sync.resync_reason IS NULL AND layer_sync.last_success_at IS NOT NULL THEN 'available' ELSE 'unavailable' END",
            params![layer_id, source, attempted_at, error],
        )?;
        Ok(())
    }

    pub fn mark_layer_resync(&self, layer_id: &str, reason: &str) -> Result<bool> {
        let changed = self.conn.execute(
            "UPDATE layer_sync SET availability = 'unavailable', last_error = ?2, resync_reason = ?2 \
             WHERE layer_id = ?1",
            params![layer_id, reason],
        )?;
        Ok(changed > 0)
    }

    pub fn clear_layer_resync(&self, layer_id: &str) -> Result<bool> {
        let changed = self.conn.execute(
            "UPDATE layer_sync SET \
                 last_error = CASE WHEN last_error = resync_reason THEN NULL ELSE last_error END, \
                 availability = CASE WHEN last_success_at IS NOT NULL THEN 'available' ELSE availability END, \
                 resync_reason = NULL \
             WHERE layer_id = ?1 AND resync_reason IS NOT NULL",
            [layer_id],
        )?;
        Ok(changed > 0)
    }

    pub fn layer_resync_reason(&self, layer_id: &str) -> Result<Option<String>> {
        let mut stmt = self
            .conn
            .prepare("SELECT resync_reason FROM layer_sync WHERE layer_id = ?1")?;
        let mut rows = stmt.query([layer_id])?;
        match rows.next()? {
            Some(row) => Ok(row.get::<_, Option<String>>(0)?),
            None => Ok(None),
        }
    }

    pub fn search(&self, query: &str, limit: usize) -> Result<Vec<FeatureRecord>> {
        self.search_filtered(query, None, limit)
    }

    pub fn search_filtered(
        &self,
        query: &str,
        layer_id: Option<&str>,
        limit: usize,
    ) -> Result<Vec<FeatureRecord>> {
        let Some(match_query) = fts_query(query) else {
            return Ok(Vec::new());
        };
        if let Some(layer) = layer_id.filter(|l| !l.is_empty()) {
            let mut stmt = self.conn.prepare(
                "SELECT f.id, f.layer_id, f.props, f.geom, f.min_lng, f.min_lat, f.max_lng, f.max_lat \
                 FROM features_fts JOIN features f ON f.id = features_fts.id \
                 WHERE features_fts MATCH ?1 AND f.layer_id = ?2 ORDER BY rank LIMIT ?3",
            )?;
            let rows = stmt.query_map(params![match_query, layer, limit as i64], row_to_feature)?;
            rows.collect::<std::result::Result<Vec<_>, _>>()
                .map_err(DbError::from)
        } else {
            let mut stmt = self.conn.prepare(
                "SELECT f.id, f.layer_id, f.props, f.geom, f.min_lng, f.min_lat, f.max_lng, f.max_lat \
                 FROM features_fts JOIN features f ON f.id = features_fts.id \
                 WHERE features_fts MATCH ?1 ORDER BY rank LIMIT ?2",
            )?;
            let rows = stmt.query_map(params![match_query, limit as i64], row_to_feature)?;
            rows.collect::<std::result::Result<Vec<_>, _>>()
                .map_err(DbError::from)
        }
    }

    pub fn get_feature(&self, id: i64) -> Result<Option<FeatureRecord>> {
        let mut stmt = self.conn.prepare(
            "SELECT f.id, f.layer_id, f.props, f.geom, f.min_lng, f.min_lat, f.max_lng, f.max_lat \
             FROM features f WHERE f.id = ?1",
        )?;
        let mut rows = stmt.query([id])?;
        if let Some(row) = rows.next()? {
            Ok(Some(row_to_feature(row)?))
        } else {
            Ok(None)
        }
    }

    pub fn features_in_bbox(&self, bbox: Bbox, limit: usize) -> Result<Vec<FeatureRecord>> {
        let mut stmt = self.conn.prepare(
            "SELECT f.id, f.layer_id, f.props, f.geom, f.min_lng, f.min_lat, f.max_lng, f.max_lat \
             FROM features_rtree r JOIN features f ON f.id = r.id \
             WHERE r.max_lng >= ?1 AND r.min_lng <= ?3 AND r.max_lat >= ?2 AND r.min_lat <= ?4 \
             LIMIT ?5",
        )?;
        let rows = stmt.query_map(
            params![
                bbox.min_lng,
                bbox.min_lat,
                bbox.max_lng,
                bbox.max_lat,
                limit as i64
            ],
            row_to_feature,
        )?;
        rows.collect::<std::result::Result<Vec<_>, _>>()
            .map_err(DbError::from)
    }

    pub fn features_in_bbox_layers(
        &self,
        bbox: Bbox,
        layer_ids: &[String],
        limit: usize,
    ) -> Result<Vec<FeatureRecord>> {
        if layer_ids.is_empty() || limit == 0 {
            return Ok(Vec::new());
        }
        let placeholders = std::iter::repeat_n("?", layer_ids.len())
            .collect::<Vec<_>>()
            .join(",");
        let sql = format!(
            "SELECT f.id, f.layer_id, f.props, f.geom, f.min_lng, f.min_lat, f.max_lng, f.max_lat \
             FROM features_rtree r JOIN features f ON f.id = r.id \
             WHERE r.max_lng >= ?1 AND r.min_lng <= ?3 AND r.max_lat >= ?2 AND r.min_lat <= ?4 \
             AND f.layer_id IN ({placeholders}) \
             LIMIT ?{}",
            5 + layer_ids.len()
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let mut param_values: Vec<rusqlite::types::Value> = Vec::with_capacity(5 + layer_ids.len());
        param_values.push(bbox.min_lng.into());
        param_values.push(bbox.min_lat.into());
        param_values.push(bbox.max_lng.into());
        param_values.push(bbox.max_lat.into());
        for id in layer_ids {
            param_values.push(id.clone().into());
        }
        param_values.push((limit as i64).into());
        let rows = stmt.query_map(rusqlite::params_from_iter(param_values), row_to_feature)?;
        rows.collect::<std::result::Result<Vec<_>, _>>()
            .map_err(DbError::from)
    }

    pub fn get_pref(&self, key: &str) -> Result<Option<String>> {
        let mut stmt = self
            .conn
            .prepare("SELECT value FROM prefs WHERE key = ?1")?;
        let mut rows = stmt.query([key])?;
        match rows.next()? {
            Some(row) => Ok(Some(row.get(0)?)),
            None => Ok(None),
        }
    }

    pub fn set_pref(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO prefs (key, value) VALUES (?1, ?2) \
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn save_project(&self, id: &str, name: &str, scene: &str, updated_at: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO projects (id, name, scene, updated_at) VALUES (?1, ?2, ?3, ?4) \
             ON CONFLICT(id) DO UPDATE SET name = excluded.name, scene = excluded.scene, \
             updated_at = excluded.updated_at",
            params![id, name, scene, updated_at],
        )?;
        Ok(())
    }

    pub fn list_projects(&self) -> Result<Vec<ProjectRow>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, name, updated_at FROM projects ORDER BY updated_at DESC")?;
        let rows = stmt.query_map([], |row| {
            Ok(ProjectRow {
                id: row.get(0)?,
                name: row.get(1)?,
                updated_at: row.get(2)?,
            })
        })?;
        rows.collect::<std::result::Result<Vec<_>, _>>()
            .map_err(DbError::from)
    }

    pub fn load_project(&self, id: &str) -> Result<Option<String>> {
        let mut stmt = self
            .conn
            .prepare("SELECT scene FROM projects WHERE id = ?1")?;
        let mut rows = stmt.query([id])?;
        match rows.next()? {
            Some(row) => Ok(Some(row.get(0)?)),
            None => Ok(None),
        }
    }

    pub fn delete_project(&self, id: &str) -> Result<bool> {
        Ok(self
            .conn
            .execute("DELETE FROM projects WHERE id = ?1", [id])?
            > 0)
    }
}

fn configure_connection(conn: &Connection) -> Result<()> {
    conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON;")?;
    Ok(())
}

fn read_user_version(conn: &Connection) -> Result<i64> {
    let version: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    Ok(version)
}

fn apply_migrations(conn: &mut Connection, migrations: &[Migration], target: u32) -> Result<()> {
    let raw_current = read_user_version(conn)?;
    if raw_current < 0 || raw_current > i64::from(target) {
        return Err(DbError::IncompatibleSchema {
            found: raw_current,
            supported: target,
        });
    }
    let mut applied = raw_current as u32;
    for migration in migrations {
        if migration.version <= applied {
            continue;
        }
        if migration.version != applied + 1 {
            return Err(DbError::IncompatibleSchema {
                found: i64::from(applied),
                supported: target,
            });
        }
        let tx = conn.transaction()?;
        tx.execute_batch(migration.sql)
            .map_err(|source| DbError::Migration {
                version: migration.version,
                source,
            })?;
        tx.pragma_update(None, "user_version", i64::from(migration.version))
            .map_err(|source| DbError::Migration {
                version: migration.version,
                source,
            })?;
        tx.commit()?;
        applied = migration.version;
    }
    if applied != target {
        return Err(DbError::IncompatibleSchema {
            found: i64::from(applied),
            supported: target,
        });
    }
    Ok(())
}

fn write_features(
    tx: &rusqlite::Transaction<'_>,
    layer_id: &str,
    features: &[FeatureRecord],
) -> Result<usize> {
    tx.execute(
        "DELETE FROM features_fts WHERE id IN (SELECT id FROM features WHERE layer_id = ?1)",
        [layer_id],
    )?;
    tx.execute(
        "DELETE FROM features_rtree WHERE id IN (SELECT id FROM features WHERE layer_id = ?1)",
        [layer_id],
    )?;
    tx.execute("DELETE FROM features WHERE layer_id = ?1", [layer_id])?;
    {
        let mut insert = tx.prepare(
            "INSERT INTO features (layer_id, props, geom, min_lng, min_lat, max_lng, max_lat) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        )?;
        let mut insert_rtree = tx.prepare(
            "INSERT INTO features_rtree (id, min_lng, max_lng, min_lat, max_lat) \
                        VALUES (?1, ?2, ?3, ?4, ?5)",
        )?;
        let mut insert_fts =
            tx.prepare("INSERT INTO features_fts (id, layer_id, text) VALUES (?1, ?2, ?3)")?;
        for feature in features {
            let props = serde_json::to_string(&feature.props)?;
            let geom = serde_json::to_string(&feature.geom)?;
            insert.execute(params![
                layer_id,
                props,
                geom,
                feature.bbox.min_lng,
                feature.bbox.min_lat,
                feature.bbox.max_lng,
                feature.bbox.max_lat
            ])?;
            let id = tx.last_insert_rowid();
            insert_rtree.execute(params![
                id,
                feature.bbox.min_lng,
                feature.bbox.max_lng,
                feature.bbox.min_lat,
                feature.bbox.max_lat
            ])?;
            insert_fts.execute(params![id, layer_id, props_text(&feature.props)])?;
        }
    }
    Ok(features.len())
}

#[expect(clippy::too_many_arguments, reason = "columnas de la fila layer_sync")]
fn upsert_layer_sync(
    conn: &rusqlite::Connection,
    layer_id: &str,
    source: &str,
    availability: LayerAvailability,
    version_id: Option<&str>,
    data_file: Option<&str>,
    features: u64,
    bytes: u64,
    last_attempt_at: Option<&str>,
    last_success_at: Option<&str>,
    last_error: Option<&str>,
) -> Result<()> {
    conn.execute(
        "INSERT INTO layer_sync (layer_id, source, availability, version_id, data_file, features, bytes, \
         last_attempt_at, last_success_at, last_error) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10) \
         ON CONFLICT(layer_id) DO UPDATE SET \
             source = excluded.source, \
             availability = excluded.availability, \
             version_id = excluded.version_id, \
             data_file = excluded.data_file, \
             features = excluded.features, \
             bytes = excluded.bytes, \
             last_attempt_at = excluded.last_attempt_at, \
             last_success_at = excluded.last_success_at, \
             last_error = excluded.last_error, \
             resync_reason = NULL",
        params![
            layer_id,
            source,
            availability.as_str(),
            version_id,
            data_file,
            features as i64,
            bytes as i64,
            last_attempt_at,
            last_success_at,
            last_error
        ],
    )?;
    Ok(())
}

fn map_state(row: &rusqlite::Row<'_>) -> rusqlite::Result<LayerSyncState> {
    let availability: String = row.get(2)?;
    let features: i64 = row.get(5)?;
    let bytes: i64 = row.get(6)?;
    Ok(LayerSyncState {
        layer_id: row.get(0)?,
        source: row.get(1)?,
        availability: LayerAvailability::from_db(&availability),
        version_id: row.get(3)?,
        data_file: row.get(4)?,
        features: features.max(0) as u64,
        bytes: bytes.max(0) as u64,
        last_attempt_at: row.get(7)?,
        last_success_at: row.get(8)?,
        last_error: row.get(9)?,
    })
}

fn row_to_feature(row: &rusqlite::Row<'_>) -> rusqlite::Result<FeatureRecord> {
    let props: String = row.get(2)?;
    let geom: String = row.get(3)?;
    Ok(FeatureRecord {
        id: row.get(0)?,
        layer_id: row.get(1)?,
        props: serde_json::from_str(&props).unwrap_or(serde_json::Value::Null),
        geom: serde_json::from_str(&geom).unwrap_or(serde_json::Value::Null),
        bbox: Bbox::new(row.get(4)?, row.get(5)?, row.get(6)?, row.get(7)?),
    })
}

fn props_text(props: &serde_json::Value) -> String {
    let mut out = String::new();
    collect_text(props, &mut out);
    out
}

fn collect_text(value: &serde_json::Value, out: &mut String) {
    match value {
        serde_json::Value::String(s) => {
            out.push_str(s);
            out.push(' ');
        }
        serde_json::Value::Number(n) => {
            out.push_str(&n.to_string());
            out.push(' ');
        }
        serde_json::Value::Bool(b) => {
            out.push_str(if *b { "true" } else { "false" });
            out.push(' ');
        }
        serde_json::Value::Array(items) => {
            for item in items {
                collect_text(item, out);
            }
        }
        serde_json::Value::Object(map) => {
            for item in map.values() {
                collect_text(item, out);
            }
        }
        serde_json::Value::Null => {}
    }
}

fn fts_query(query: &str) -> Option<String> {
    let terms: Vec<String> = query
        .split_whitespace()
        .map(|t| t.replace('"', ""))
        .filter(|t| !t.is_empty())
        .map(|t| format!("\"{t}\"*"))
        .collect();
    if terms.is_empty() {
        None
    } else {
        Some(terms.join(" "))
    }
}

pub const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS meta (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS features (
    id       INTEGER PRIMARY KEY,
    layer_id TEXT NOT NULL,
    props    TEXT NOT NULL,
    geom     TEXT NOT NULL,
    min_lng  REAL NOT NULL,
    min_lat  REAL NOT NULL,
    max_lng  REAL NOT NULL,
    max_lat  REAL NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_features_layer ON features(layer_id);

CREATE VIRTUAL TABLE IF NOT EXISTS features_rtree USING rtree(
    id, min_lng, max_lng, min_lat, max_lat
);

CREATE VIRTUAL TABLE IF NOT EXISTS features_fts USING fts5(
    id UNINDEXED,
    layer_id UNINDEXED,
    text,
    tokenize = 'unicode61 remove_diacritics 2'
);

CREATE TABLE IF NOT EXISTS prefs (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS projects (
    id         TEXT PRIMARY KEY,
    name       TEXT NOT NULL,
    scene      TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS layer_sync (
    layer_id        TEXT PRIMARY KEY,
    source          TEXT NOT NULL,
    availability    TEXT NOT NULL DEFAULT 'never',
    version_id      TEXT,
    data_file       TEXT,
    features        INTEGER NOT NULL DEFAULT 0,
    bytes           INTEGER NOT NULL DEFAULT 0,
    last_attempt_at TEXT,
    last_success_at TEXT,
    last_error      TEXT
);
"#;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn feature(layer: &str, name: &str, lng: f64, lat: f64) -> FeatureRecord {
        FeatureRecord::new(
            layer,
            json!({ "nombre": name, "estado": "VIGENTE" }),
            json!({ "type": "Point", "coordinates": [lng, lat] }),
            Bbox::new(lng - 0.01, lat - 0.01, lng + 0.01, lat + 0.01),
        )
    }

    fn state(layer: &str, version: &str, features: u64) -> LayerSyncState {
        LayerSyncState {
            layer_id: layer.to_string(),
            source: "https://annamineria.anm.gov.co/annageo/rest/services".to_string(),
            availability: LayerAvailability::Available,
            version_id: Some(version.to_string()),
            data_file: Some(format!("{layer}.{version}.geojson")),
            features,
            bytes: 128,
            last_attempt_at: Some("2026-12-26T10:00:00Z".to_string()),
            last_success_at: Some("2026-12-26T10:00:00Z".to_string()),
            last_error: None,
        }
    }

    #[test]
    fn publish_layer_updates_features_and_state_atomically() -> Result<()> {
        let mut db = Db::open_in_memory()?;
        let features = [
            feature("titulos", "A", -74.1, 4.6),
            feature("titulos", "B", -74.2, 4.7),
        ];
        let count = db.publish_layer("titulos", &features, &state("titulos", "v1", 2))?;
        assert_eq!(count, 2);
        assert_eq!(db.layer_count("titulos")?, 2);
        let saved = db.layer_sync("titulos")?.expect("estado");
        assert_eq!(saved.availability, LayerAvailability::Available);
        assert_eq!(saved.version_id.as_deref(), Some("v1"));
        assert_eq!(db.all_layer_sync()?.len(), 1);
        db.publish_layer("titulos", &features[..1], &state("titulos", "v2", 1))?;
        assert_eq!(db.layer_count("titulos")?, 1);
        assert_eq!(
            db.layer_sync("titulos")?.unwrap().version_id.as_deref(),
            Some("v2")
        );
        Ok(())
    }

    #[test]
    fn record_layer_failure_preserves_last_valid_version() -> Result<()> {
        let mut db = Db::open_in_memory()?;
        let features = [feature("titulos", "A", -74.1, 4.6)];
        db.publish_layer("titulos", &features, &state("titulos", "v1", 1))?;
        db.record_layer_failure(
            "titulos",
            "https://annamineria.anm.gov.co/annageo/rest/services",
            "2026-12-26T11:00:00Z",
            "HTTP 500",
        )?;
        assert_eq!(db.layer_count("titulos")?, 1);
        let saved = db.layer_sync("titulos")?.expect("estado");
        assert_eq!(saved.availability, LayerAvailability::Available);
        assert_eq!(saved.version_id.as_deref(), Some("v1"));
        assert_eq!(
            saved.last_success_at.as_deref(),
            Some("2026-12-26T10:00:00Z")
        );
        assert_eq!(
            saved.last_attempt_at.as_deref(),
            Some("2026-12-26T11:00:00Z")
        );
        assert_eq!(saved.last_error.as_deref(), Some("HTTP 500"));
        assert!(saved.last_success_at.is_some());

        db.record_layer_failure("nunca", "fuente", "2026-12-26T11:00:00Z", "timeout")?;
        let never = db.layer_sync("nunca")?.expect("estado fallo");
        assert_eq!(never.availability, LayerAvailability::Unavailable);
        assert!(never.last_success_at.is_none());
        assert_eq!(never.last_error.as_deref(), Some("timeout"));
        Ok(())
    }

    #[test]
    fn publish_layer_rolls_back_state_on_sqlite_failure() -> Result<()> {
        let mut db = Db::open_in_memory()?;
        let old = [feature("titulos", "A", -74.1, 4.6)];
        db.publish_layer("titulos", &old, &state("titulos", "v1", 1))?;
        db.execute_batch(
            "CREATE TRIGGER fail_titulos BEFORE INSERT ON features \
             WHEN NEW.layer_id = 'titulos' BEGIN SELECT RAISE(ABORT, 'fallo simulado'); END;",
        )?;
        let new = [
            feature("titulos", "B", -74.2, 4.7),
            feature("titulos", "C", -74.3, 4.8),
        ];
        assert!(
            db.publish_layer("titulos", &new, &state("titulos", "v2", 2))
                .is_err()
        );
        assert_eq!(db.layer_count("titulos")?, 1);
        let hits = db.search("A", 10)?;
        assert_eq!(hits.len(), 1);
        let saved = db.layer_sync("titulos")?.expect("estado");
        assert_eq!(saved.version_id.as_deref(), Some("v1"));
        assert_eq!(saved.features, 1);
        Ok(())
    }

    #[test]
    fn replace_layer_is_idempotent() -> Result<()> {
        let mut db = Db::open_in_memory()?;
        db.replace_layer(
            "titulos",
            &[
                feature("titulos", "A", -74.1, 4.6),
                feature("titulos", "B", -74.2, 4.7),
            ],
        )?;
        assert_eq!(db.layer_count("titulos")?, 2);
        db.replace_layer("titulos", &[feature("titulos", "C", -74.3, 4.8)])?;
        assert_eq!(db.layer_count("titulos")?, 1);
        assert_eq!(db.feature_count()?, 1);
        Ok(())
    }

    #[test]
    fn search_matches_property_text() -> Result<()> {
        let mut db = Db::open_in_memory()?;
        db.replace_layer(
            "titulos",
            &[
                feature("titulos", "Mina El Roble", -74.1, 4.6),
                feature("titulos", "Contrato Norte", -74.2, 4.7),
            ],
        )?;
        let hits = db.search("roble", 10)?;
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].props["nombre"], "Mina El Roble");
        assert!(db.search("   ", 10)?.is_empty());
        Ok(())
    }

    #[test]
    fn bbox_query_filters_by_location() -> Result<()> {
        let mut db = Db::open_in_memory()?;
        db.replace_layer(
            "titulos",
            &[
                feature("titulos", "Centro", -74.1, 4.6),
                feature("titulos", "Lejos", -70.0, 10.0),
            ],
        )?;
        let hits = db.features_in_bbox(Bbox::new(-74.5, 4.0, -73.5, 5.0), 10)?;
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].props["nombre"], "Centro");
        Ok(())
    }

    #[test]
    fn prefs_roundtrip() -> Result<()> {
        let db = Db::open_in_memory()?;
        assert_eq!(db.get_pref("basemap")?, None);
        db.set_pref("basemap", "osm")?;
        db.set_pref("basemap", "satellite")?;
        assert_eq!(db.get_pref("basemap")?, Some("satellite".to_string()));
        Ok(())
    }

    #[test]
    fn projects_crud() -> Result<()> {
        let db = Db::open_in_memory()?;
        db.save_project("p1", "Proyecto", "{\"zoom\":6}", "2026-11-10T00:00:00Z")?;
        db.save_project("p2", "Otro", "{}", "2026-11-11T00:00:00Z")?;
        let list = db.list_projects()?;
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].id, "p2");
        assert_eq!(db.load_project("p1")?, Some("{\"zoom\":6}".to_string()));
        assert!(db.delete_project("p1")?);
        assert!(!db.delete_project("p1")?);
        Ok(())
    }

    fn temp_dir(tag: &str) -> PathBuf {
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("sigm-data-test-{}-{n}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("directorio temporal");
        dir
    }

    fn create_legacy_db(path: &Path, user_version: i64) -> Result<()> {
        let conn = Connection::open(path)?;
        configure_connection(&conn)?;
        conn.execute_batch(SCHEMA_SQL)?;
        conn.pragma_update(None, "user_version", user_version)?;
        conn.execute(
            "INSERT INTO prefs (key, value) VALUES ('basemap', 'osm')",
            [],
        )?;
        conn.execute(
            "INSERT INTO layer_sync (layer_id, source, availability, version_id, data_file, features, bytes, \
             last_attempt_at, last_success_at, last_error) \
             VALUES ('titulos', 'fuente', 'available', 'v1', 'titulos.v1.geojson', 1, 128, \
             '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z', NULL)",
            [],
        )?;
        Ok(())
    }

    #[test]
    fn new_database_reports_real_current_schema_version() -> Result<()> {
        let dir = temp_dir("new");
        let path = dir.join("sigm.sqlite");
        {
            let db = Db::open(&path)?;
            assert_eq!(db.schema_version()?, SCHEMA_VERSION);
            let info = db.info()?;
            assert_eq!(info.schema_version, SCHEMA_VERSION);
            assert_eq!(info.feature_count, 0);
            assert!(db.integrity_check().is_ok());
        }
        let conn = Connection::open(&path)?;
        let raw: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        assert_eq!(raw, i64::from(SCHEMA_VERSION));

        let in_memory = Db::open_in_memory()?;
        assert_eq!(in_memory.info()?.schema_version, SCHEMA_VERSION);
        assert!(in_memory.integrity_check().is_ok());
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn reopening_current_database_preserves_data() -> Result<()> {
        let dir = temp_dir("current");
        let path = dir.join("sigm.sqlite");
        {
            let mut db = Db::open(&path)?;
            db.replace_layer(
                "titulos",
                &[feature("titulos", "Mina El Roble", -74.1, 4.6)],
            )?;
            db.set_pref("basemap", "satellite")?;
            assert_eq!(db.info()?.schema_version, SCHEMA_VERSION);
        }
        let db = Db::open(&path)?;
        assert_eq!(db.info()?.schema_version, SCHEMA_VERSION);
        assert_eq!(db.feature_count()?, 1);
        assert_eq!(db.search("roble", 10)?.len(), 1);
        assert_eq!(db.get_pref("basemap")?, Some("satellite".to_string()));
        assert!(db.integrity_check().is_ok());
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn migrates_legacy_unversioned_database_preserving_data() -> Result<()> {
        let dir = temp_dir("legacy-zero");
        let path = dir.join("sigm.sqlite");
        create_legacy_db(&path, 0)?;
        let db = Db::open(&path)?;
        assert_eq!(db.schema_version()?, SCHEMA_VERSION);
        assert_eq!(db.info()?.schema_version, SCHEMA_VERSION);
        assert_eq!(db.get_pref("basemap")?, Some("osm".to_string()));
        let state = db.layer_sync("titulos")?.expect("estado legado");
        assert_eq!(state.version_id.as_deref(), Some("v1"));
        assert_eq!(state.data_file.as_deref(), Some("titulos.v1.geojson"));
        assert_eq!(state.features, 1);
        assert_eq!(state.availability, LayerAvailability::Available);
        assert_eq!(db.layer_resync_reason("titulos")?, None);
        assert!(db.mark_layer_resync("titulos", "archivo faltante")?);
        let marked = db.layer_sync("titulos")?.expect("estado marcado");
        assert_eq!(marked.availability, LayerAvailability::Unavailable);
        assert_eq!(marked.last_error.as_deref(), Some("archivo faltante"));
        assert_eq!(marked.version_id.as_deref(), Some("v1"));
        assert_eq!(marked.data_file.as_deref(), Some("titulos.v1.geojson"));
        assert_eq!(
            db.layer_resync_reason("titulos")?.as_deref(),
            Some("archivo faltante")
        );
        db.record_layer_failure("titulos", "fuente", "2026-01-02T00:00:00Z", "HTTP 500")?;
        assert_eq!(
            db.layer_sync("titulos")?.expect("tras fallo").availability,
            LayerAvailability::Unavailable
        );
        assert!(db.clear_layer_resync("titulos")?);
        let restored = db.layer_sync("titulos")?.expect("restaurado");
        assert_eq!(restored.availability, LayerAvailability::Available);
        assert_eq!(restored.last_error.as_deref(), Some("HTTP 500"));
        assert_eq!(db.layer_resync_reason("titulos")?, None);
        assert!(db.mark_layer_resync("titulos", "otra vez")?);
        assert!(db.clear_layer_resync("titulos")?);
        let clean = db.layer_sync("titulos")?.expect("limpio");
        assert_eq!(clean.availability, LayerAvailability::Available);
        assert_eq!(clean.last_error, None);
        assert!(db.integrity_check().is_ok());
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn migrates_simulated_previous_version_preserving_data() -> Result<()> {
        let dir = temp_dir("previous");
        let path = dir.join("sigm.sqlite");
        create_legacy_db(&path, 1)?;
        {
            let conn = Connection::open(&path)?;
            let has_column: i64 = conn.query_row(
                "SELECT COUNT(*) FROM pragma_table_info('layer_sync') WHERE name = 'resync_reason'",
                [],
                |row| row.get(0),
            )?;
            assert_eq!(has_column, 0);
        }
        let db = Db::open(&path)?;
        assert_eq!(db.info()?.schema_version, SCHEMA_VERSION);
        assert_eq!(db.get_pref("basemap")?, Some("osm".to_string()));
        let state = db.layer_sync("titulos")?.expect("estado preservado");
        assert_eq!(state.version_id.as_deref(), Some("v1"));
        assert_eq!(db.layer_resync_reason("titulos")?, None);
        assert!(db.mark_layer_resync("titulos", "hash incorrecto")?);
        assert!(db.integrity_check().is_ok());
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn rejects_unknown_and_future_schema_versions_without_touching_data() -> Result<()> {
        let dir = temp_dir("future");
        let path = dir.join("sigm.sqlite");
        let future = i64::from(SCHEMA_VERSION) + 7;
        create_legacy_db(&path, future)?;
        let error = Db::open(&path).err().expect("versión futura rechazada");
        assert!(matches!(
            error,
            DbError::IncompatibleSchema { found, supported }
                if found == future && supported == SCHEMA_VERSION
        ));
        {
            let conn = Connection::open(&path)?;
            assert_eq!(read_user_version(&conn)?, future);
            let pref: String =
                conn.query_row("SELECT value FROM prefs WHERE key = 'basemap'", [], |row| {
                    row.get(0)
                })?;
            assert_eq!(pref, "osm");
        }

        let negative_path = dir.join("negative.sqlite");
        create_legacy_db(&negative_path, -1)?;
        let error = Db::open(&negative_path)
            .err()
            .expect("versión negativa rechazada");
        assert!(matches!(
            error,
            DbError::IncompatibleSchema { found: -1, supported } if supported == SCHEMA_VERSION
        ));
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn failed_migration_rolls_back_schema_version_and_data() -> Result<()> {
        let mut conn = Connection::open_in_memory()?;
        configure_connection(&conn)?;
        conn.execute_batch(SCHEMA_SQL)?;
        conn.execute(
            "INSERT INTO prefs (key, value) VALUES ('clave', 'valor')",
            [],
        )?;
        conn.pragma_update(None, "user_version", 1i64)?;
        let migrations = [
            Migration {
                version: 1,
                sql: SCHEMA_SQL,
            },
            Migration {
                version: 2,
                sql: "ALTER TABLE layer_sync ADD COLUMN resync_reason TEXT; \
                      CREATE TABLE extra (id INTEGER); \
                      INSERT INTO tabla_inexistente (id) VALUES (1);",
            },
        ];
        let error = apply_migrations(&mut conn, &migrations, 2).expect_err("migración fallida");
        assert!(matches!(error, DbError::Migration { version: 2, .. }));
        assert_eq!(read_user_version(&conn)?, 1);
        let value: String =
            conn.query_row("SELECT value FROM prefs WHERE key = 'clave'", [], |row| {
                row.get(0)
            })?;
        assert_eq!(value, "valor");
        let has_column: i64 = conn.query_row(
            "SELECT COUNT(*) FROM pragma_table_info('layer_sync') WHERE name = 'resync_reason'",
            [],
            |row| row.get(0),
        )?;
        assert_eq!(has_column, 0);
        let has_extra: i64 = conn.query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'extra'",
            [],
            |row| row.get(0),
        )?;
        assert_eq!(has_extra, 0);
        Ok(())
    }

    #[test]
    fn failed_real_migration_keeps_previous_version_and_rows() -> Result<()> {
        let dir = temp_dir("migration-fail");
        let path = dir.join("sigm.sqlite");
        create_legacy_db(&path, 1)?;
        {
            let conn = Connection::open(&path)?;
            conn.execute_batch("ALTER TABLE layer_sync ADD COLUMN resync_reason TEXT;")?;
        }
        let error = Db::open(&path).err().expect("columna duplicada");
        assert!(matches!(error, DbError::Migration { version: 2, .. }));
        let conn = Connection::open(&path)?;
        assert_eq!(read_user_version(&conn)?, 1);
        let pref: String =
            conn.query_row("SELECT value FROM prefs WHERE key = 'basemap'", [], |row| {
                row.get(0)
            })?;
        assert_eq!(pref, "osm");
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn integrity_check_detects_damaged_database() -> Result<()> {
        use std::io::{Seek, SeekFrom, Write};

        let dir = temp_dir("damaged");
        let path = dir.join("sigm.sqlite");
        {
            let mut db = Db::open(&path)?;
            let features: Vec<FeatureRecord> = (0..200)
                .map(|i| {
                    FeatureRecord::new(
                        "titulos",
                        json!({ "nombre": format!("Registro {i}"), "detalle": "x".repeat(400) }),
                        json!({ "type": "Point", "coordinates": [-74.0, 4.0] }),
                        Bbox::new(-74.1, 3.9, -73.9, 4.1),
                    )
                })
                .collect();
            db.replace_layer("titulos", &features)?;
            assert!(db.integrity_check().is_ok());
        }
        let len = std::fs::metadata(&path)?.len();
        assert!(len > 8192, "tamaño inesperado: {len}");
        let mut file = std::fs::OpenOptions::new().write(true).open(&path)?;
        file.seek(SeekFrom::Start(len - 2048))?;
        file.write_all(&[0xFF; 2048])?;
        file.sync_all()?;
        drop(file);

        let conn = Connection::open(&path)?;
        let damaged = Db {
            conn,
            path: path.clone(),
        };
        assert!(damaged.integrity_check().is_err());
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }
}
