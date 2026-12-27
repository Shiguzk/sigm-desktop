use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sigm_core::hash::{fnv1a64_hex, is_legacy_fnv1a64_hex, sha256_hex};
use sigm_core::time::{now_iso, parse_iso_utc_millis, unix_millis_to_iso_datetime};
use sigm_data::{Db, FeatureRecord, LayerAvailability, LayerSyncState};
use sigm_sources::anm::{
    ANM_LAYERS, AnmClient, AnmError, AnmLayerDef, AnmProgress, BASE_URL, DpaNames, GeoCollection,
    Phase, fields_for, geometry_bbox, layer_def,
};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LayerStatus {
    pub id: String,
    pub name: String,
    pub geometry: String,
    pub color: String,
    pub synced: bool,
    pub features: u64,
    pub bytes: u64,
    pub synced_at: Option<String>,
    pub last_success_at: Option<String>,
    pub last_attempt_at: Option<String>,
    pub last_error: Option<String>,
    pub source: String,
    pub availability: LayerAvailability,
    pub version_id: Option<String>,
    pub age_seconds: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryIssueKind {
    MissingFile,
    CorruptFile,
    HashMismatch,
    VersionMismatch,
}

impl RecoveryIssueKind {
    pub fn as_str(self) -> &'static str {
        match self {
            RecoveryIssueKind::MissingFile => "faltante",
            RecoveryIssueKind::CorruptFile => "corrupto",
            RecoveryIssueKind::HashMismatch => "hash",
            RecoveryIssueKind::VersionMismatch => "version",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayerRecoveryIssue {
    pub layer_id: String,
    pub kind: RecoveryIssueKind,
    pub detail: String,
    pub resync_marked: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RecoveryReport {
    pub staging_removed: usize,
    pub orphans_removed: usize,
    pub migrated_legacy: usize,
    pub issues: Vec<LayerRecoveryIssue>,
}

pub fn content_version(raw: &[u8]) -> String {
    sha256_hex(raw)
}

/// Comprueba si `raw` corresponde a `version_id`.
///
/// Acepta el SHA-256 actual (64 hex) y, por compatibilidad con archivos
/// versionados por 0.6.0, también el FNV-1a de 64 bits legado (16 hex).
fn version_matches(raw: &[u8], version_id: &str) -> bool {
    if content_version(raw) == version_id {
        return true;
    }
    is_legacy_fnv1a64_hex(version_id) && fnv1a64_hex(raw) == version_id
}

pub fn freshness_label(age_seconds: Option<u64>) -> String {
    match age_seconds {
        None => "sin fecha".to_string(),
        Some(seconds) if seconds < 60 => "hace menos de 1 min".to_string(),
        Some(seconds) if seconds < 3600 => {
            let minutes = seconds / 60;
            if minutes == 1 {
                "hace 1 min".to_string()
            } else {
                format!("hace {minutes} min")
            }
        }
        Some(seconds) if seconds < 86_400 => {
            let hours = seconds / 3600;
            if hours == 1 {
                "hace 1 h".to_string()
            } else {
                format!("hace {hours} h")
            }
        }
        Some(seconds) => {
            let days = seconds / 86_400;
            if days == 1 {
                "hace 1 día".to_string()
            } else {
                format!("hace {days} días")
            }
        }
    }
}

fn valid_file_name(file_name: &str) -> bool {
    !file_name.is_empty()
        && !file_name.contains('/')
        && !file_name.contains('\\')
        && !file_name.contains("..")
}

pub struct AnmStore {
    root: PathBuf,
    layers_dir: PathBuf,
    staging_dir: PathBuf,
}

impl AnmStore {
    pub fn new(data_dir: &Path) -> Self {
        let root = data_dir.join("data").join("anm");
        let layers_dir = root.join("layers");
        let staging_dir = root.join("staging");
        Self {
            root,
            layers_dir,
            staging_dir,
        }
    }

    pub fn ensure(&self) -> std::io::Result<()> {
        fs::create_dir_all(&self.layers_dir)?;
        fs::create_dir_all(&self.staging_dir)?;
        fs::create_dir_all(&self.root)
    }

    fn legacy_path(&self, layer_id: &str) -> PathBuf {
        self.root.join(format!("{layer_id}.geojson"))
    }

    fn status_path(&self) -> PathBuf {
        self.root.join("status.json")
    }

    pub fn prepare_file(
        &self,
        layer_id: &str,
        version_id: &str,
        raw: &[u8],
    ) -> std::io::Result<String> {
        self.ensure()?;
        let tmp = self
            .staging_dir
            .join(format!("{layer_id}.{version_id}.geojson.tmp"));
        let mut file = fs::File::create(&tmp)?;
        file.write_all(raw)?;
        file.sync_all()?;
        drop(file);
        let name = format!("{layer_id}.{version_id}.geojson");
        let dest = self.layers_dir.join(&name);
        if dest.exists() {
            let same = fs::read(&dest).is_ok_and(|existing| existing == raw);
            if same {
                let _ = fs::remove_file(&tmp);
                return Ok(name);
            }
            if let Err(error) = fs::remove_file(&dest) {
                let _ = fs::remove_file(&tmp);
                return Err(error);
            }
        }
        if let Err(error) = fs::rename(&tmp, &dest) {
            let _ = fs::remove_file(&tmp);
            return Err(error);
        }
        Ok(name)
    }

    pub fn remove_version_file(&self, file_name: &str) {
        if !valid_file_name(file_name) {
            return;
        }
        let _ = fs::remove_file(self.layers_dir.join(file_name));
    }

    pub fn load_geojson(&self, db: &Db, layer_id: &str) -> Option<GeoCollection> {
        match db.layer_sync(layer_id) {
            Ok(Some(state)) => {
                if state.availability != LayerAvailability::Available {
                    return None;
                }
                let file = state.data_file?;
                read_collection(&self.layers_dir.join(file))
            }
            Ok(None) => read_collection(&self.legacy_path(layer_id)),
            Err(_) => None,
        }
    }

    fn verify_layer_file(
        &self,
        state: &LayerSyncState,
    ) -> std::result::Result<(), (RecoveryIssueKind, String)> {
        let Some(data_file) = state.data_file.as_deref() else {
            if state.availability == LayerAvailability::Available || state.last_success_at.is_some()
            {
                return Err((
                    RecoveryIssueKind::VersionMismatch,
                    "estado sin archivo de datos asociado".to_string(),
                ));
            }
            return Ok(());
        };
        let Some(version_id) = state.version_id.as_deref() else {
            return Err((
                RecoveryIssueKind::VersionMismatch,
                format!("el archivo {data_file} no tiene version_id asociado"),
            ));
        };
        if !valid_file_name(data_file) {
            return Err((
                RecoveryIssueKind::VersionMismatch,
                format!("nombre de archivo inválido: {data_file}"),
            ));
        }
        let expected = format!("{}.{}.geojson", state.layer_id, version_id);
        if data_file != expected {
            return Err((
                RecoveryIssueKind::VersionMismatch,
                format!(
                    "el archivo {data_file} no corresponde a la versión {version_id} (se esperaba {expected})"
                ),
            ));
        }
        let path = self.layers_dir.join(data_file);
        let raw = match fs::read(&path) {
            Ok(raw) => raw,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Err((
                    RecoveryIssueKind::MissingFile,
                    format!("el archivo {data_file} no existe"),
                ));
            }
            Err(error) => {
                return Err((
                    RecoveryIssueKind::CorruptFile,
                    format!("no se pudo leer {data_file}: {error}"),
                ));
            }
        };
        let collection: GeoCollection = match serde_json::from_slice(&raw) {
            Ok(collection) => collection,
            Err(error) => {
                return Err((
                    RecoveryIssueKind::CorruptFile,
                    format!("{data_file} no contiene GeoJSON válido: {error}"),
                ));
            }
        };
        if let Err(error) = validate_collection(&collection) {
            return Err((
                RecoveryIssueKind::CorruptFile,
                format!("{data_file} contiene geometrías inválidas: {error}"),
            ));
        }
        if !version_matches(&raw, version_id) {
            let actual = content_version(&raw);
            return Err((
                RecoveryIssueKind::HashMismatch,
                format!("{data_file} tiene hash {actual}, se esperaba {version_id}"),
            ));
        }
        Ok(())
    }

    pub fn recover(&self, db: &Db) -> std::io::Result<RecoveryReport> {
        self.ensure()?;
        let mut report = RecoveryReport::default();

        if let Ok(entries) = fs::read_dir(&self.staging_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    continue;
                }
                match fs::remove_file(&path) {
                    Ok(()) => report.staging_removed += 1,
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                    Err(_) => {}
                }
            }
        }

        let states = db
            .all_layer_sync()
            .map_err(|error| std::io::Error::other(error.to_string()))?;
        for state in &states {
            match self.verify_layer_file(state) {
                Ok(()) => {
                    if db
                        .layer_resync_reason(&state.layer_id)
                        .map_err(|error| std::io::Error::other(error.to_string()))?
                        .is_some()
                    {
                        db.clear_layer_resync(&state.layer_id)
                            .map_err(|error| std::io::Error::other(error.to_string()))?;
                    }
                }
                Err((kind, detail)) => {
                    let reason = format!(
                        "Resincronización requerida por archivo {}: {detail}",
                        kind.as_str()
                    );
                    let resync_marked = db
                        .mark_layer_resync(&state.layer_id, &reason)
                        .map_err(|error| std::io::Error::other(error.to_string()))?;
                    report.issues.push(LayerRecoveryIssue {
                        layer_id: state.layer_id.clone(),
                        kind,
                        detail,
                        resync_marked,
                    });
                }
            }
        }

        let referenced: BTreeSet<String> = states
            .iter()
            .filter_map(|state| state.data_file.clone())
            .collect();
        if let Ok(entries) = fs::read_dir(&self.layers_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|ext| ext.to_str()) != Some("geojson") {
                    continue;
                }
                let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                    continue;
                };
                if referenced.contains(name) {
                    continue;
                }
                match fs::remove_file(&path) {
                    Ok(()) => report.orphans_removed += 1,
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                    Err(_) => {}
                }
            }
        }

        let status_path = self.status_path();
        let legacy_status: Option<Value> = fs::read_to_string(&status_path)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok());
        for def in &ANM_LAYERS {
            let existing = db
                .layer_sync(def.id)
                .map_err(|error| std::io::Error::other(error.to_string()))?;
            if existing.is_some() {
                continue;
            }
            let legacy_file = self.legacy_path(def.id);
            let size = fs::metadata(&legacy_file)
                .map(|meta| meta.len())
                .unwrap_or(0);
            if size <= 64 {
                continue;
            }
            let count = db
                .layer_count(def.id)
                .map_err(|error| std::io::Error::other(error.to_string()))?;
            if count == 0 {
                continue;
            }
            let raw = match fs::read(&legacy_file) {
                Ok(raw) => raw,
                Err(error) => {
                    report.issues.push(LayerRecoveryIssue {
                        layer_id: def.id.to_string(),
                        kind: RecoveryIssueKind::CorruptFile,
                        detail: format!(
                            "no se pudo leer el archivo legado {}: {error}",
                            legacy_file.display()
                        ),
                        resync_marked: false,
                    });
                    continue;
                }
            };
            let legacy_valid = serde_json::from_slice::<GeoCollection>(&raw)
                .ok()
                .is_some_and(|collection| validate_collection(&collection).is_ok());
            if !legacy_valid {
                report.issues.push(LayerRecoveryIssue {
                    layer_id: def.id.to_string(),
                    kind: RecoveryIssueKind::CorruptFile,
                    detail: format!(
                        "el archivo legado {} no contiene GeoJSON válido; no se migra",
                        legacy_file.display()
                    ),
                    resync_marked: false,
                });
                continue;
            }
            let version = content_version(&raw);
            let data_file = self.prepare_file(def.id, &version, &raw)?;
            let synced_at = legacy_status
                .as_ref()
                .and_then(|status| status.get("layers"))
                .and_then(|layers| layers.get(def.id))
                .and_then(|entry| entry.get("synced_at"))
                .and_then(Value::as_str)
                .map(str::to_string);
            let state = LayerSyncState {
                layer_id: def.id.to_string(),
                source: BASE_URL.to_string(),
                availability: LayerAvailability::Available,
                version_id: Some(version),
                data_file: Some(data_file),
                features: count,
                bytes: raw.len() as u64,
                last_attempt_at: synced_at.clone(),
                last_success_at: synced_at,
                last_error: None,
            };
            db.save_layer_sync(&state)
                .map_err(|error| std::io::Error::other(error.to_string()))?;
            let _ = fs::remove_file(&legacy_file);
            report.migrated_legacy += 1;
        }

        if status_path.exists() {
            let all_migrated = legacy_status
                .as_ref()
                .and_then(|status| status.get("layers"))
                .and_then(Value::as_object)
                .map(|layers| {
                    layers
                        .keys()
                        .all(|id| db.layer_sync(id).ok().flatten().is_some())
                })
                .unwrap_or(true);
            if report.migrated_legacy > 0 || all_migrated {
                let _ = fs::remove_file(&status_path);
            }
        }

        Ok(report)
    }

    pub fn statuses(&self, db: &Db) -> Vec<LayerStatus> {
        let states: BTreeMap<String, LayerSyncState> = db
            .all_layer_sync()
            .unwrap_or_default()
            .into_iter()
            .map(|state| (state.layer_id.clone(), state))
            .collect();
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|elapsed| elapsed.as_millis() as i64)
            .unwrap_or(0);
        ANM_LAYERS
            .iter()
            .map(|def| {
                let state = states.get(def.id);
                let availability = state
                    .map(|s| s.availability)
                    .unwrap_or(LayerAvailability::Never);
                let last_success_at = state.and_then(|s| s.last_success_at.clone());
                let age_seconds = last_success_at
                    .as_deref()
                    .and_then(parse_iso_utc_millis)
                    .map(|millis| ((now_ms - millis).max(0) / 1000) as u64);
                let source = state
                    .map(|s| s.source.clone())
                    .filter(|source| !source.is_empty())
                    .unwrap_or_else(|| BASE_URL.to_string());
                LayerStatus {
                    id: def.id.to_string(),
                    name: def.name.to_string(),
                    geometry: match def.geometry {
                        sigm_sources::anm::GeometryKind::Point => "point".into(),
                        sigm_sources::anm::GeometryKind::Polygon => "polygon".into(),
                    },
                    color: def.color.to_string(),
                    synced: availability == LayerAvailability::Available,
                    features: state.map(|s| s.features).unwrap_or(0),
                    bytes: state.map(|s| s.bytes).unwrap_or(0),
                    synced_at: last_success_at.clone(),
                    last_attempt_at: state.and_then(|s| s.last_attempt_at.clone()),
                    last_error: state.and_then(|s| s.last_error.clone()),
                    source,
                    availability,
                    version_id: state.and_then(|s| s.version_id.clone()),
                    age_seconds,
                    last_success_at,
                }
            })
            .collect()
    }
}

fn read_collection(path: &Path) -> Option<GeoCollection> {
    let raw = fs::read_to_string(path).ok()?;
    serde_json::from_str(&raw).ok()
}

#[derive(Debug, Clone)]
pub enum SyncEvent {
    Progress(AnmProgress),
    LayerDone {
        layer_id: String,
        features: u64,
        bytes: u64,
    },
    LayerFailed {
        layer_id: String,
        message: String,
        kept_previous: bool,
    },
    Finished {
        total_features: u64,
        took_ms: u64,
    },
}

pub trait LayerSource {
    fn fetch(
        &self,
        def: &AnmLayerDef,
        progress: &mut dyn FnMut(AnmProgress),
    ) -> Result<GeoCollection, AnmError>;
}

impl LayerSource for AnmClient {
    fn fetch(
        &self,
        def: &AnmLayerDef,
        progress: &mut dyn FnMut(AnmProgress),
    ) -> Result<GeoCollection, AnmError> {
        self.fetch_layer(def, progress)
    }
}

fn position_pair(value: &Value, index: usize) -> Result<(f64, f64), String> {
    let Some(pair) = value.as_array() else {
        return Err(format!("registro {index}: coordenada inválida"));
    };
    if pair.len() < 2 {
        return Err(format!("registro {index}: coordenada incompleta"));
    }
    let Some(x) = pair[0].as_f64().filter(|value| value.is_finite()) else {
        return Err(format!("registro {index}: longitud no finita"));
    };
    let Some(y) = pair[1].as_f64().filter(|value| value.is_finite()) else {
        return Err(format!("registro {index}: latitud no finita"));
    };
    if !(-180.0..=180.0).contains(&x) || !(-90.0..=90.0).contains(&y) {
        return Err(format!("registro {index}: coordenada fuera de rango"));
    }
    Ok((x, y))
}

fn validate_position(value: &Value, index: usize) -> Result<(), String> {
    position_pair(value, index).map(|_| ())
}

fn validate_positions(value: &Value, index: usize) -> Result<(), String> {
    let Some(items) = value.as_array() else {
        return Err(format!("registro {index}: lista de coordenadas inválida"));
    };
    for item in items {
        validate_position(item, index)?;
    }
    Ok(())
}

fn validate_lines(value: &Value, index: usize) -> Result<(), String> {
    let Some(lines) = value.as_array() else {
        return Err(format!("registro {index}: líneas de coordenadas inválidas"));
    };
    for line in lines {
        validate_positions(line, index)?;
    }
    Ok(())
}

fn normalized_key(value: f64) -> u64 {
    let value = if value == 0.0 { 0.0 } else { value };
    value.to_bits()
}

fn validate_ring(value: &Value, index: usize, ring_index: usize) -> Result<(), String> {
    let Some(items) = value.as_array() else {
        return Err(format!("registro {index}: anillo {ring_index} inválido"));
    };
    if items.len() < 4 {
        return Err(format!(
            "registro {index}: anillo {ring_index} requiere al menos 4 posiciones"
        ));
    }
    let mut coords = Vec::with_capacity(items.len());
    for item in items {
        coords.push(position_pair(item, index)?);
    }
    let Some((&first, rest)) = coords.split_first() else {
        return Err(format!(
            "registro {index}: anillo {ring_index} requiere al menos 4 posiciones"
        ));
    };
    let Some((&last, vertices)) = rest.split_last() else {
        return Err(format!("registro {index}: anillo {ring_index} incompleto"));
    };
    if first != last {
        return Err(format!("registro {index}: anillo {ring_index} sin cierre"));
    }
    let mut seen = BTreeSet::new();
    let mut repeated = false;
    seen.insert((normalized_key(first.0), normalized_key(first.1)));
    for &(x, y) in vertices {
        let key = (normalized_key(x), normalized_key(y));
        if !seen.insert(key) {
            repeated = true;
        }
    }
    if seen.len() < 3 {
        return Err(format!(
            "registro {index}: anillo {ring_index} requiere al menos 3 vértices distintos"
        ));
    }
    if repeated {
        return Err(format!(
            "registro {index}: anillo {ring_index} con posiciones repetidas"
        ));
    }
    Ok(())
}

fn validate_rings(value: &Value, index: usize) -> Result<(), String> {
    let Some(rings) = value.as_array() else {
        return Err(format!(
            "registro {index}: anillos de coordenadas inválidos"
        ));
    };
    if rings.is_empty() {
        return Err(format!("registro {index}: polígono sin anillos"));
    }
    for (ring_index, ring) in rings.iter().enumerate() {
        validate_ring(ring, index, ring_index)?;
    }
    Ok(())
}

fn validate_polygons(value: &Value, index: usize) -> Result<(), String> {
    let Some(polygons) = value.as_array() else {
        return Err(format!("registro {index}: polígonos inválidos"));
    };
    if polygons.is_empty() {
        return Err(format!("registro {index}: multipolígono sin polígonos"));
    }
    for polygon in polygons {
        validate_rings(polygon, index)?;
    }
    Ok(())
}

pub fn validate_collection(collection: &GeoCollection) -> Result<(), String> {
    if collection.kind != "FeatureCollection" {
        return Err(format!("esquema inesperado: type={:?}", collection.kind));
    }
    if collection.features.is_empty() {
        return Err("la ANM no devolvió registros".into());
    }
    for (index, feature) in collection.features.iter().enumerate() {
        let Some(geometry) = feature.geometry.as_ref().and_then(Value::as_object) else {
            return Err(format!("registro {index}: geometría ausente o inválida"));
        };
        let Some(kind) = geometry.get("type").and_then(Value::as_str) else {
            return Err(format!("registro {index}: tipo de geometría ausente"));
        };
        let Some(coordinates) = geometry.get("coordinates") else {
            return Err(format!("registro {index}: coordenadas ausentes"));
        };
        match kind {
            "Point" => validate_position(coordinates, index)?,
            "MultiPoint" | "LineString" => validate_positions(coordinates, index)?,
            "MultiLineString" => validate_lines(coordinates, index)?,
            "Polygon" => validate_rings(coordinates, index)?,
            "MultiPolygon" => validate_polygons(coordinates, index)?,
            other => {
                return Err(format!(
                    "registro {index}: geometría no soportada type={other:?}"
                ));
            }
        }
        if feature.properties.is_none() {
            return Err(format!("registro {index}: propiedades ausentes"));
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SyncSummary {
    pub updated: usize,
    pub failed: usize,
    pub total_features: u64,
}

fn emit(tx: Option<&Sender<SyncEvent>>, event: SyncEvent) {
    if let Some(tx) = tx {
        let _ = tx.send(event);
    }
}

fn fail_layer(db: &Db, def: &AnmLayerDef, message: &str) -> bool {
    let mut attempted_at = now_iso();
    if let Ok(Some(previous)) = db.layer_sync(def.id)
        && previous.last_attempt_at.as_deref() == Some(attempted_at.as_str())
        && let Some(millis) = parse_iso_utc_millis(&attempted_at)
    {
        attempted_at = unix_millis_to_iso_datetime(millis + 1000);
    }
    let _ = db.record_layer_failure(def.id, BASE_URL, &attempted_at, message);
    db.layer_sync(def.id).ok().flatten().is_some_and(|state| {
        state.last_success_at.is_some() && state.availability == LayerAvailability::Available
    })
}

pub fn run_sync(
    db: &mut Db,
    store: &AnmStore,
    source: &dyn LayerSource,
    layer_ids: &[String],
    tx: Option<&Sender<SyncEvent>>,
) -> SyncSummary {
    let started = Instant::now();
    let mut summary = SyncSummary::default();

    if let Err(error) = store.recover(db) {
        emit(
            tx,
            SyncEvent::LayerFailed {
                layer_id: String::new(),
                message: format!("Recuperando archivos locales: {error}"),
                kept_previous: false,
            },
        );
    }

    let mut dpa = DpaNames::default();
    for id in ["departamento", "municipio"] {
        if let Some(collection) = store.load_geojson(db, id) {
            dpa.remember(id, &collection);
        }
    }

    for layer_id in layer_ids {
        let Some(def) = layer_def(layer_id) else {
            emit(
                tx,
                SyncEvent::LayerFailed {
                    layer_id: layer_id.clone(),
                    message: "Capa desconocida".into(),
                    kept_previous: false,
                },
            );
            summary.failed += 1;
            continue;
        };

        emit(
            tx,
            SyncEvent::Progress(AnmProgress {
                layer_id: def.id.to_string(),
                phase: Phase::Start,
                fetched: 0,
                total: 0,
                message: None,
            }),
        );

        let mut last_emit = Instant::now() - std::time::Duration::from_secs(1);
        let fetched = source.fetch(def, &mut |progress| {
            if last_emit.elapsed().as_millis() >= 250 || progress.fetched == progress.total {
                last_emit = Instant::now();
                emit(tx, SyncEvent::Progress(progress));
            }
        });

        let collection = match fetched {
            Ok(collection) => collection,
            Err(error) => {
                let message = error.to_string();
                let kept_previous = fail_layer(db, def, &message);
                emit(
                    tx,
                    SyncEvent::LayerFailed {
                        layer_id: def.id.to_string(),
                        message,
                        kept_previous,
                    },
                );
                summary.failed += 1;
                continue;
            }
        };

        if let Err(message) = validate_collection(&collection) {
            let kept_previous = fail_layer(db, def, &message);
            emit(
                tx,
                SyncEvent::LayerFailed {
                    layer_id: def.id.to_string(),
                    message,
                    kept_previous,
                },
            );
            summary.failed += 1;
            continue;
        }

        dpa.remember(def.id, &collection);
        let records = records_for(def, &collection, &dpa);
        if records.len() != collection.features.len() {
            let message = format!(
                "solo se pudieron convertir {} de {} registros",
                records.len(),
                collection.features.len()
            );
            let kept_previous = fail_layer(db, def, &message);
            emit(
                tx,
                SyncEvent::LayerFailed {
                    layer_id: def.id.to_string(),
                    message,
                    kept_previous,
                },
            );
            summary.failed += 1;
            continue;
        }

        let raw = match serde_json::to_vec(&collection) {
            Ok(raw) => raw,
            Err(error) => {
                let message = format!("serializando GeoJSON: {error}");
                let kept_previous = fail_layer(db, def, &message);
                emit(
                    tx,
                    SyncEvent::LayerFailed {
                        layer_id: def.id.to_string(),
                        message,
                        kept_previous,
                    },
                );
                summary.failed += 1;
                continue;
            }
        };
        let version_id = content_version(&raw);
        let data_file = match store.prepare_file(def.id, &version_id, &raw) {
            Ok(file) => file,
            Err(error) => {
                let message = format!("preparando archivo: {error}");
                let kept_previous = fail_layer(db, def, &message);
                emit(
                    tx,
                    SyncEvent::LayerFailed {
                        layer_id: def.id.to_string(),
                        message,
                        kept_previous,
                    },
                );
                summary.failed += 1;
                continue;
            }
        };

        let previous = db.layer_sync(def.id).ok().flatten();

        emit(
            tx,
            SyncEvent::Progress(AnmProgress {
                layer_id: def.id.to_string(),
                phase: Phase::Saving,
                fetched: records.len(),
                total: records.len(),
                message: None,
            }),
        );

        let now = now_iso();
        let state = LayerSyncState {
            layer_id: def.id.to_string(),
            source: BASE_URL.to_string(),
            availability: LayerAvailability::Available,
            version_id: Some(version_id),
            data_file: Some(data_file.clone()),
            features: records.len() as u64,
            bytes: raw.len() as u64,
            last_attempt_at: Some(now.clone()),
            last_success_at: Some(now),
            last_error: None,
        };
        match db.publish_layer(def.id, &records, &state) {
            Ok(count) => {
                if let Some(old) = previous
                    .as_ref()
                    .and_then(|state| state.data_file.as_deref())
                    && old != data_file
                {
                    store.remove_version_file(old);
                }
                summary.updated += 1;
                summary.total_features += count as u64;
                emit(
                    tx,
                    SyncEvent::LayerDone {
                        layer_id: def.id.to_string(),
                        features: count as u64,
                        bytes: raw.len() as u64,
                    },
                );
            }
            Err(error) => {
                if previous
                    .as_ref()
                    .and_then(|state| state.data_file.as_deref())
                    != Some(data_file.as_str())
                {
                    store.remove_version_file(&data_file);
                }
                let message = format!("guardando en SQLite: {error}");
                let kept_previous = fail_layer(db, def, &message);
                emit(
                    tx,
                    SyncEvent::LayerFailed {
                        layer_id: def.id.to_string(),
                        message,
                        kept_previous,
                    },
                );
                summary.failed += 1;
            }
        }
    }

    emit(
        tx,
        SyncEvent::Finished {
            total_features: summary.total_features,
            took_ms: started.elapsed().as_millis() as u64,
        },
    );
    summary
}

pub fn spawn_sync(
    db_path: PathBuf,
    store: AnmStore,
    layer_ids: Vec<String>,
    tx: Sender<SyncEvent>,
) {
    std::thread::spawn(move || {
        let mut db = match Db::open(&db_path) {
            Ok(db) => db,
            Err(error) => {
                let _ = tx.send(SyncEvent::LayerFailed {
                    layer_id: String::new(),
                    message: format!("No se pudo abrir la base de datos: {error}"),
                    kept_previous: false,
                });
                let _ = tx.send(SyncEvent::Finished {
                    total_features: 0,
                    took_ms: 0,
                });
                return;
            }
        };
        let client = match AnmClient::new() {
            Ok(client) => client,
            Err(error) => {
                let _ = tx.send(SyncEvent::LayerFailed {
                    layer_id: String::new(),
                    message: format!("No se pudo crear el cliente ANM: {error}"),
                    kept_previous: false,
                });
                let _ = tx.send(SyncEvent::Finished {
                    total_features: 0,
                    took_ms: 0,
                });
                return;
            }
        };
        run_sync(&mut db, &store, &client, &layer_ids, Some(&tx));
    });
}

pub fn records_for(
    def: &AnmLayerDef,
    collection: &GeoCollection,
    dpa: &DpaNames,
) -> Vec<FeatureRecord> {
    collection
        .features
        .iter()
        .filter_map(|feature| {
            let bbox = geometry_bbox(feature.geometry.as_ref())?;
            let mut props: Map<String, Value> = feature.props().clone();
            let fields = fields_for(def, &props, dpa);
            props.insert(
                "_sigm".to_string(),
                serde_json::to_value(&fields).unwrap_or(Value::Null),
            );
            Some(FeatureRecord::new(
                def.id,
                Value::Object(props),
                feature.geometry.clone().unwrap_or(Value::Null),
                bbox,
            ))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;
    use std::time::Duration;

    use sigm_core::geodesy::Bbox;
    use sigm_core::time::now_iso;
    use sigm_sources::anm::GeoFeature;

    fn temp_dir(tag: &str) -> PathBuf {
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("sigm-sync-test-{}-{n}-{tag}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    fn sample_collection(name: &str) -> GeoCollection {
        GeoCollection {
            kind: "FeatureCollection".into(),
            features: vec![GeoFeature {
                id: Some(Value::from(1)),
                geometry: Some(serde_json::json!({
                    "type": "Polygon",
                    "coordinates": [[[-74.05, 4.55], [-73.95, 4.55], [-73.95, 4.65], [-74.05, 4.65], [-74.05, 4.55]]]
                })),
                properties: Some(
                    serde_json::json!({ "NOMBRE": name, "COD_DPTO": "11", "COD_MPIO": "11001" })
                        .as_object()
                        .expect("objeto")
                        .clone(),
                ),
            }],
        }
    }

    fn raw_collection(name: &str) -> Vec<u8> {
        serde_json::to_vec(&sample_collection(name)).expect("json")
    }

    fn collection_from_geometries(geometries: Vec<Value>) -> GeoCollection {
        GeoCollection {
            kind: "FeatureCollection".into(),
            features: geometries
                .into_iter()
                .enumerate()
                .map(|(i, geometry)| GeoFeature {
                    id: Some(Value::from(i + 1)),
                    geometry: Some(geometry),
                    properties: Some(
                        serde_json::json!({ "NOMBRE": format!("F{i}"), "COD_DPTO": "11", "COD_MPIO": "11001" })
                            .as_object()
                            .expect("objeto")
                            .clone(),
                    ),
                })
                .collect(),
        }
    }

    fn collection_from_geometry(geometry: Value) -> GeoCollection {
        collection_from_geometries(vec![geometry])
    }

    fn valid_outer_ring() -> Value {
        serde_json::json!([
            [-74.05, 4.55],
            [-73.95, 4.55],
            [-73.95, 4.65],
            [-74.05, 4.65],
            [-74.05, 4.55]
        ])
    }

    fn valid_hole_ring() -> Value {
        serde_json::json!([
            [-74.02, 4.58],
            [-73.98, 4.58],
            [-73.98, 4.62],
            [-74.02, 4.62],
            [-74.02, 4.58]
        ])
    }

    #[test]
    fn validate_collection_accepts_valid_closed_ring_with_hole() {
        let collection = collection_from_geometry(serde_json::json!({
            "type": "Polygon",
            "coordinates": [valid_outer_ring(), valid_hole_ring()]
        }));
        assert!(validate_collection(&collection).is_ok());
    }

    #[test]
    fn validate_collection_rejects_ring_without_closure() {
        let collection = collection_from_geometry(serde_json::json!({
            "type": "Polygon",
            "coordinates": [[
                [-74.05, 4.55],
                [-73.95, 4.55],
                [-73.95, 4.65],
                [-74.05, 4.65]
            ]]
        }));
        let error = validate_collection(&collection).expect_err("anillo sin cierre");
        assert!(error.contains("sin cierre"), "error={error}");
    }

    #[test]
    fn validate_collection_rejects_ring_with_fewer_than_four_positions() {
        let collection = collection_from_geometry(serde_json::json!({
            "type": "Polygon",
            "coordinates": [[
                [-74.05, 4.55],
                [-73.95, 4.55],
                [-74.05, 4.55]
            ]]
        }));
        let error = validate_collection(&collection).expect_err("anillo corto");
        assert!(error.contains("al menos 4 posiciones"), "error={error}");
    }

    #[test]
    fn validate_collection_rejects_ring_with_repeated_positions() {
        let collection = collection_from_geometry(serde_json::json!({
            "type": "Polygon",
            "coordinates": [[
                [-74.05, 4.55],
                [-73.95, 4.55],
                [-73.95, 4.55],
                [-73.95, 4.65],
                [-74.05, 4.55]
            ]]
        }));
        let error = validate_collection(&collection).expect_err("posiciones repetidas");
        assert!(error.contains("repetidas"), "error={error}");
    }

    #[test]
    fn validate_collection_rejects_ring_with_fewer_than_three_distinct_vertices() {
        let collection = collection_from_geometry(serde_json::json!({
            "type": "Polygon",
            "coordinates": [[
                [-74.05, 4.55],
                [-73.95, 4.55],
                [-74.05, 4.55],
                [-73.95, 4.55],
                [-74.05, 4.55]
            ]]
        }));
        let error = validate_collection(&collection).expect_err("dos vértices distintos");
        assert!(
            error.contains("al menos 3 vértices distintos"),
            "error={error}"
        );
    }

    #[test]
    fn validate_collection_rejects_invalid_hole() {
        let collection = collection_from_geometry(serde_json::json!({
            "type": "Polygon",
            "coordinates": [
                valid_outer_ring(),
                [[-74.02, 4.58], [-73.98, 4.58], [-73.98, 4.62]]
            ]
        }));
        let error = validate_collection(&collection).expect_err("agujero inválido");
        assert!(error.contains("anillo 1"), "error={error}");
        assert!(error.contains("al menos 4 posiciones"), "error={error}");
    }

    #[test]
    fn validate_collection_rejects_invalid_polygon_structure() {
        let empty = collection_from_geometry(serde_json::json!({
            "type": "Polygon",
            "coordinates": []
        }));
        assert!(validate_collection(&empty).is_err());
        let non_ring = collection_from_geometry(serde_json::json!({
            "type": "Polygon",
            "coordinates": [[-74.05, 4.55], [-73.95, 4.55], [-73.95, 4.65]]
        }));
        assert!(validate_collection(&non_ring).is_err());
        let not_array = collection_from_geometry(serde_json::json!({
            "type": "Polygon",
            "coordinates": "invalido"
        }));
        assert!(validate_collection(&not_array).is_err());
    }

    #[test]
    fn validate_collection_rejects_invalid_multipolygon() {
        let invalid_second = collection_from_geometry(serde_json::json!({
            "type": "MultiPolygon",
            "coordinates": [
                [valid_outer_ring()],
                [[
                    [-74.05, 4.55],
                    [-73.95, 4.55],
                    [-73.95, 4.65],
                    [-74.05, 4.65]
                ]]
            ]
        }));
        let error = validate_collection(&invalid_second).expect_err("multipolígono inválido");
        assert!(error.contains("sin cierre"), "error={error}");
        let empty = collection_from_geometry(serde_json::json!({
            "type": "MultiPolygon",
            "coordinates": []
        }));
        assert!(validate_collection(&empty).is_err());
        let missing_ring = collection_from_geometry(serde_json::json!({
            "type": "MultiPolygon",
            "coordinates": [[]]
        }));
        assert!(validate_collection(&missing_ring).is_err());
    }

    #[test]
    fn validate_collection_rejects_collection_with_valid_and_invalid_geometries() {
        let valid = serde_json::json!({
            "type": "Polygon",
            "coordinates": [valid_outer_ring()]
        });
        let invalid = serde_json::json!({
            "type": "Polygon",
            "coordinates": [[
                [-74.05, 4.55],
                [-73.95, 4.55],
                [-73.95, 4.65],
                [-74.05, 4.65]
            ]]
        });
        assert!(validate_collection(&collection_from_geometry(valid.clone())).is_ok());
        assert!(validate_collection(&collection_from_geometry(invalid.clone())).is_err());
        let mixed = collection_from_geometries(vec![valid, invalid]);
        let error = validate_collection(&mixed).expect_err("colección mixta inválida");
        assert!(error.contains("registro 1"), "error={error}");
    }

    #[test]
    fn validate_collection_accepts_valid_anm_data() {
        let collection = collection_from_geometries(vec![
            serde_json::json!({
                "type": "Polygon",
                "coordinates": [valid_outer_ring(), valid_hole_ring()]
            }),
            serde_json::json!({
                "type": "MultiPolygon",
                "coordinates": [
                    [valid_outer_ring()],
                    [
                        [[-73.5, 4.0], [-73.4, 4.0], [-73.4, 4.1], [-73.5, 4.1], [-73.5, 4.0]],
                        [[-73.47, 4.03], [-73.43, 4.03], [-73.43, 4.07], [-73.47, 4.07], [-73.47, 4.03]]
                    ]
                ]
            }),
            serde_json::json!({ "type": "Point", "coordinates": [-74.1, 4.6] }),
            serde_json::json!({ "type": "MultiPoint", "coordinates": [[-74.1, 4.6], [-74.2, 4.7]] }),
            serde_json::json!({ "type": "LineString", "coordinates": [[-74.1, 4.6], [-74.2, 4.7]] }),
            serde_json::json!({
                "type": "MultiLineString",
                "coordinates": [[[-74.1, 4.6], [-74.2, 4.7]], [[-73.9, 4.5], [-73.8, 4.6]]]
            }),
            serde_json::json!({
                "type": "Polygon",
                "coordinates": [[
                    [-74.05, 4.55, 100.0],
                    [-73.95, 4.55, 100.0],
                    [-73.95, 4.65, 100.0],
                    [-74.05, 4.65, 100.0],
                    [-74.05, 4.55, 100.0]
                ]]
            }),
        ]);
        assert!(validate_collection(&collection).is_ok());
    }

    #[test]
    fn prepare_file_publishes_immutable_version_and_recover_cleans_partials() {
        let dir = temp_dir("store");
        let db = Db::open_in_memory().expect("db");
        let store = AnmStore::new(&dir);
        store.ensure().expect("ensure");
        let raw = raw_collection("Antioquia");
        let version = content_version(&raw);
        assert_eq!(
            content_version(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(version, sigm_core::hash::sha256_hex(&raw));
        assert_eq!(version.len(), 64);
        assert!(version.bytes().all(|byte| byte.is_ascii_hexdigit()));
        assert_ne!(version, content_version(b"otra cosa"));
        let file = store
            .prepare_file("departamento", &version, &raw)
            .expect("prepare");
        assert_eq!(file, format!("departamento.{version}.geojson"));
        let state = LayerSyncState {
            layer_id: "departamento".into(),
            source: "fuente".into(),
            availability: LayerAvailability::Available,
            version_id: Some(version.clone()),
            data_file: Some(file.clone()),
            features: 1,
            bytes: raw.len() as u64,
            last_attempt_at: Some(now_iso()),
            last_success_at: Some(now_iso()),
            last_error: None,
        };
        db.save_layer_sync(&state).expect("state");
        fs::write(dir.join("data/anm/staging/huerfano.tmp"), b"parcial").expect("tmp");
        fs::write(dir.join("data/anm/layers/huerfano.geojson"), b"{}").expect("huerfano");
        let report = store.recover(&db).expect("recover");
        assert_eq!(report.staging_removed, 1);
        assert_eq!(report.orphans_removed, 1);
        assert!(dir.join("data/anm/layers").join(&file).exists());
        assert!(!dir.join("data/anm/staging/huerfano.tmp").exists());
        assert_eq!(
            store
                .load_geojson(&db, "departamento")
                .expect("load")
                .features
                .len(),
            1
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn prepare_file_rejects_same_size_existing_file_with_different_content() {
        let dir = temp_dir("prepare-same-size");
        let store = AnmStore::new(&dir);
        store.ensure().expect("ensure");
        let raw = raw_collection("Antioquia");
        let version = content_version(&raw);
        let name = format!("departamento.{version}.geojson");
        let dest = dir.join("data/anm/layers").join(&name);
        let mut tampered = raw.clone();
        let middle = tampered.len() / 2;
        tampered[middle] ^= 0xff;
        assert_eq!(tampered.len(), raw.len());
        assert_ne!(tampered, raw);
        fs::write(&dest, &tampered).expect("archivo existente distinto");
        let file = store
            .prepare_file("departamento", &version, &raw)
            .expect("prepare");
        assert_eq!(file, name);
        assert_eq!(fs::read(&dest).expect("leer destino"), raw);
        assert!(
            !dir.join("data/anm/staging")
                .join(format!("{name}.tmp"))
                .exists()
        );
        assert_eq!(
            fs::read_dir(dir.join("data/anm/staging"))
                .expect("staging")
                .count(),
            0
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn migrates_legacy_status_and_geojson_once() {
        let dir = temp_dir("legacy");
        let mut db = Db::open_in_memory().expect("db");
        let store = AnmStore::new(&dir);
        store.ensure().expect("ensure");
        let raw = raw_collection("Antioquia");
        fs::write(dir.join("data/anm/departamento.geojson"), &raw).expect("legacy geojson");
        fs::write(
            dir.join("data/anm/status.json"),
            r#"{"layers":{"departamento":{"features":1,"bytes":300,"synced_at":"2026-12-01T00:00:00Z"}}}"#,
        )
        .expect("legacy status");
        let record = FeatureRecord::new(
            "departamento",
            serde_json::json!({"nombre":"Antioquia"}),
            serde_json::json!({"type":"Point","coordinates":[-75.5,6.2]}),
            Bbox::new(-75.6, 6.1, -75.4, 6.3),
        );
        db.replace_layer("departamento", &[record])
            .expect("features");
        let report = store.recover(&db).expect("recover");
        assert_eq!(report.migrated_legacy, 1);
        let state = db
            .layer_sync("departamento")
            .expect("state")
            .expect("existe");
        assert_eq!(state.availability, LayerAvailability::Available);
        assert_eq!(
            state.last_success_at.as_deref(),
            Some("2026-12-01T00:00:00Z")
        );
        assert_eq!(state.features, 1);
        let file = state.data_file.expect("file");
        assert!(dir.join("data/anm/layers").join(&file).exists());
        let report = store.recover(&db).expect("recover idempotente");
        assert_eq!(report.migrated_legacy, 0);
        let _ = fs::remove_dir_all(&dir);
    }

    fn publish_test_layer(store: &AnmStore, db: &Db, layer_id: &str, raw: &[u8]) -> String {
        let version = content_version(raw);
        let file = store
            .prepare_file(layer_id, &version, raw)
            .expect("prepare archivo");
        let state = LayerSyncState {
            layer_id: layer_id.into(),
            source: "fuente".into(),
            availability: LayerAvailability::Available,
            version_id: Some(version),
            data_file: Some(file.clone()),
            features: 1,
            bytes: raw.len() as u64,
            last_attempt_at: Some(now_iso()),
            last_success_at: Some(now_iso()),
            last_error: None,
        };
        db.save_layer_sync(&state).expect("guardar estado");
        file
    }

    fn assert_layer_marked_for_resync(
        store: &AnmStore,
        db: &Db,
        layer_id: &str,
        expected_kind: RecoveryIssueKind,
    ) {
        let report = store.recover(db).expect("recover");
        let issue = report
            .issues
            .iter()
            .find(|issue| issue.layer_id == layer_id)
            .unwrap_or_else(|| panic!("sin issue para {layer_id}: {:?}", report.issues));
        assert_eq!(issue.kind, expected_kind, "issue={issue:?}");
        assert!(issue.resync_marked, "issue={issue:?}");
        let state = db
            .layer_sync(layer_id)
            .expect("estado")
            .expect("fila layer_sync");
        assert_eq!(state.availability, LayerAvailability::Unavailable);
        assert!(state.version_id.is_some());
        assert!(state.data_file.is_some());
        assert!(state.last_success_at.is_some());
        assert!(state.last_error.is_some());
        assert!(db.layer_resync_reason(layer_id).expect("motivo").is_some());
        assert!(store.load_geojson(db, layer_id).is_none());
    }

    #[test]
    fn recover_accepts_valid_referenced_file() {
        let dir = temp_dir("recover-valid");
        let db = Db::open_in_memory().expect("db");
        let store = AnmStore::new(&dir);
        store.ensure().expect("ensure");
        let raw = raw_collection("Antioquia");
        let expected_version = content_version(&raw);
        assert_eq!(expected_version.len(), 64);
        let file = publish_test_layer(&store, &db, "departamento", &raw);
        assert_eq!(file, format!("departamento.{expected_version}.geojson"));
        let report = store.recover(&db).expect("recover");
        assert!(report.issues.is_empty(), "issues={:?}", report.issues);
        assert_eq!(report.orphans_removed, 0);
        assert_eq!(report.staging_removed, 0);
        assert!(dir.join("data/anm/layers").join(&file).exists());
        let state = db
            .layer_sync("departamento")
            .expect("estado")
            .expect("fila");
        assert_eq!(state.availability, LayerAvailability::Available);
        assert_eq!(
            db.layer_resync_reason("departamento").expect("motivo"),
            None
        );
        assert_eq!(
            store
                .load_geojson(&db, "departamento")
                .expect("cargar")
                .features
                .len(),
            1
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn recover_accepts_legacy_fnv1a64_version_and_rejects_tampering() {
        let dir = temp_dir("recover-legacy-fnv");
        let db = Db::open_in_memory().expect("db");
        let store = AnmStore::new(&dir);
        store.ensure().expect("ensure");
        let raw = raw_collection("Antioquia");
        let legacy_version = fnv1a64_hex(&raw);
        assert_eq!(legacy_version.len(), 16);
        let file = store
            .prepare_file("departamento", &legacy_version, &raw)
            .expect("prepare legacy");
        assert_eq!(file, format!("departamento.{legacy_version}.geojson"));
        let state = LayerSyncState {
            layer_id: "departamento".into(),
            source: "fuente".into(),
            availability: LayerAvailability::Available,
            version_id: Some(legacy_version.clone()),
            data_file: Some(file.clone()),
            features: 1,
            bytes: raw.len() as u64,
            last_attempt_at: Some(now_iso()),
            last_success_at: Some(now_iso()),
            last_error: None,
        };
        db.save_layer_sync(&state).expect("estado");
        let report = store.recover(&db).expect("recover");
        assert!(report.issues.is_empty(), "issues={:?}", report.issues);
        let after = db
            .layer_sync("departamento")
            .expect("estado")
            .expect("fila");
        assert_eq!(after.availability, LayerAvailability::Available);
        assert_eq!(after.version_id.as_deref(), Some(legacy_version.as_str()));
        assert_eq!(after.data_file.as_deref(), Some(file.as_str()));
        assert_eq!(
            store
                .load_geojson(&db, "departamento")
                .expect("cargar")
                .features
                .len(),
            1
        );
        fs::write(
            dir.join("data/anm/layers").join(&file),
            raw_collection("Otro"),
        )
        .expect("alterar archivo legado");
        assert_layer_marked_for_resync(
            &store,
            &db,
            "departamento",
            RecoveryIssueKind::HashMismatch,
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn recover_detects_missing_file_and_preserves_rows() {
        let dir = temp_dir("recover-missing");
        let mut db = Db::open_in_memory().expect("db");
        let store = AnmStore::new(&dir);
        store.ensure().expect("ensure");
        let record = FeatureRecord::new(
            "departamento",
            serde_json::json!({"nombre": "Antioquia"}),
            serde_json::json!({"type": "Point", "coordinates": [-75.5, 6.2]}),
            Bbox::new(-75.6, 6.1, -75.4, 6.3),
        );
        db.replace_layer("departamento", &[record])
            .expect("features");
        let raw = raw_collection("Antioquia");
        let file = publish_test_layer(&store, &db, "departamento", &raw);
        fs::remove_file(dir.join("data/anm/layers").join(&file)).expect("eliminar archivo");
        assert_layer_marked_for_resync(&store, &db, "departamento", RecoveryIssueKind::MissingFile);
        assert_eq!(db.layer_count("departamento").expect("conteo"), 1);
        let state = db
            .layer_sync("departamento")
            .expect("estado")
            .expect("fila");
        assert_eq!(state.features, 1);
        assert_eq!(state.bytes, raw.len() as u64);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn recover_detects_corrupt_file_without_deleting_rows() {
        let dir = temp_dir("recover-corrupt");
        let mut db = Db::open_in_memory().expect("db");
        let store = AnmStore::new(&dir);
        store.ensure().expect("ensure");
        let record = FeatureRecord::new(
            "departamento",
            serde_json::json!({"nombre": "Antioquia"}),
            serde_json::json!({"type": "Point", "coordinates": [-75.5, 6.2]}),
            Bbox::new(-75.6, 6.1, -75.4, 6.3),
        );
        db.replace_layer("departamento", &[record])
            .expect("features");
        let raw = raw_collection("Antioquia");
        let file = publish_test_layer(&store, &db, "departamento", &raw);
        let path = dir.join("data/anm/layers").join(&file);
        fs::write(&path, b"{ esto no es geojson").expect("corromper");
        assert_layer_marked_for_resync(&store, &db, "departamento", RecoveryIssueKind::CorruptFile);
        assert_eq!(db.layer_count("departamento").expect("conteo"), 1);
        assert!(path.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn recover_detects_hash_mismatch_and_does_not_load_wrong_content() {
        let dir = temp_dir("recover-hash");
        let db = Db::open_in_memory().expect("db");
        let store = AnmStore::new(&dir);
        store.ensure().expect("ensure");
        let raw = raw_collection("Antioquia");
        let file = publish_test_layer(&store, &db, "departamento", &raw);
        let path = dir.join("data/anm/layers").join(&file);
        fs::write(&path, raw_collection("Otro")).expect("contenido distinto");
        assert_layer_marked_for_resync(
            &store,
            &db,
            "departamento",
            RecoveryIssueKind::HashMismatch,
        );
        assert!(store.load_geojson(&db, "departamento").is_none());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn recover_detects_inconsistent_version_and_missing_version() {
        let dir = temp_dir("recover-version");
        let db = Db::open_in_memory().expect("db");
        let store = AnmStore::new(&dir);
        store.ensure().expect("ensure");
        let raw = raw_collection("Antioquia");
        let version = content_version(&raw);
        let mismatched_file = format!("departamento.{version}.geojson");
        fs::write(dir.join("data/anm/layers").join(&mismatched_file), &raw).expect("archivo");
        let state = LayerSyncState {
            layer_id: "departamento".into(),
            source: "fuente".into(),
            availability: LayerAvailability::Available,
            version_id: Some("version-incorrecta".into()),
            data_file: Some(mismatched_file.clone()),
            features: 1,
            bytes: raw.len() as u64,
            last_attempt_at: Some(now_iso()),
            last_success_at: Some(now_iso()),
            last_error: None,
        };
        db.save_layer_sync(&state).expect("estado");
        let report = store.recover(&db).expect("recover");
        let issue = report
            .issues
            .iter()
            .find(|issue| issue.layer_id == "departamento")
            .expect("issue departamento");
        assert_eq!(issue.kind, RecoveryIssueKind::VersionMismatch);
        assert!(issue.resync_marked);
        assert!(
            dir.join("data/anm/layers").join(&mismatched_file).exists(),
            "el archivo referenciado no debe borrarse como huérfano"
        );

        let missing_version = LayerSyncState {
            layer_id: "municipio".into(),
            source: "fuente".into(),
            availability: LayerAvailability::Available,
            version_id: None,
            data_file: None,
            features: 0,
            bytes: 0,
            last_attempt_at: Some(now_iso()),
            last_success_at: Some(now_iso()),
            last_error: None,
        };
        db.save_layer_sync(&missing_version)
            .expect("estado municipio");
        let report = store.recover(&db).expect("recover municipio");
        let issue = report
            .issues
            .iter()
            .find(|issue| issue.layer_id == "municipio")
            .expect("issue municipio");
        assert_eq!(issue.kind, RecoveryIssueKind::VersionMismatch);
        assert!(issue.resync_marked);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn recover_removes_staging_partial_and_orphans_keeps_valid() {
        let dir = temp_dir("recover-staging");
        let db = Db::open_in_memory().expect("db");
        let store = AnmStore::new(&dir);
        store.ensure().expect("ensure");
        let raw = raw_collection("Antioquia");
        let valid_file = publish_test_layer(&store, &db, "departamento", &raw);
        fs::write(
            dir.join("data/anm/staging/departamento.parcial.geojson.tmp"),
            b"parcial",
        )
        .expect("staging");
        fs::write(
            dir.join("data/anm/layers/huerfano.otra.geojson"),
            raw_collection("Huerfano"),
        )
        .expect("huerfano");
        let report = store.recover(&db).expect("recover");
        assert!(report.issues.is_empty(), "issues={:?}", report.issues);
        assert_eq!(report.staging_removed, 1);
        assert_eq!(report.orphans_removed, 1);
        assert!(dir.join("data/anm/layers").join(&valid_file).exists());
        assert!(!dir.join("data/anm/layers/huerfano.otra.geojson").exists());
        assert!(
            !dir.join("data/anm/staging/departamento.parcial.geojson.tmp")
                .exists()
        );
        assert!(store.load_geojson(&db, "departamento").is_some());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn recover_cleans_interrupted_publication_and_keeps_previous_version() {
        let dir = temp_dir("recover-interrupted");
        let path = dir.join("sigm.sqlite");
        let db = Db::open(&path).expect("db");
        let store = AnmStore::new(&dir);
        store.ensure().expect("ensure");
        let old_raw = raw_collection("Antioquia");
        let old_file = publish_test_layer(&store, &db, "departamento", &old_raw);
        let old_version = db
            .layer_sync("departamento")
            .expect("estado")
            .expect("fila")
            .version_id
            .expect("version");

        let new_raw = raw_collection("Nueva version");
        let new_version = content_version(&new_raw);
        let new_file = store
            .prepare_file("departamento", &new_version, &new_raw)
            .expect("nuevo archivo");
        assert!(dir.join("data/anm/layers").join(&new_file).exists());
        fs::write(
            dir.join("data/anm/staging/departamento.interrumpido.tmp"),
            b"parcial",
        )
        .expect("staging parcial");

        let report = store.recover(&db).expect("recover");
        assert!(report.issues.is_empty(), "issues={:?}", report.issues);
        assert_eq!(report.orphans_removed, 1);
        assert_eq!(report.staging_removed, 1);
        assert!(!dir.join("data/anm/layers").join(&new_file).exists());
        assert!(dir.join("data/anm/layers").join(&old_file).exists());
        let state = db
            .layer_sync("departamento")
            .expect("estado")
            .expect("fila");
        assert_eq!(state.availability, LayerAvailability::Available);
        assert_eq!(state.version_id.as_deref(), Some(old_version.as_str()));
        assert_eq!(state.data_file.as_deref(), Some(old_file.as_str()));
        assert!(store.load_geojson(&db, "departamento").is_some());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn recover_after_unexpected_close_keeps_valid_data() {
        let dir = temp_dir("recover-crash");
        let path = dir.join("sigm.sqlite");
        let raw = raw_collection("Antioquia");
        let file;
        {
            let db = Db::open(&path).expect("db");
            let store = AnmStore::new(&dir);
            store.ensure().expect("ensure");
            file = publish_test_layer(&store, &db, "departamento", &raw);
            fs::write(
                dir.join("data/anm/staging/huella.tmp"),
                b"escritura interrumpida",
            )
            .expect("staging");
            fs::write(dir.join("data/anm/layers/sin_referencia.geojson"), b"{}").expect("huerfano");
        }
        let db = Db::open(&path).expect("reabrir db");
        let store = AnmStore::new(&dir);
        let report = store.recover(&db).expect("recover tras cierre");
        assert!(report.issues.is_empty(), "issues={:?}", report.issues);
        assert_eq!(report.staging_removed, 1);
        assert_eq!(report.orphans_removed, 1);
        assert!(dir.join("data/anm/layers").join(&file).exists());
        assert!(db.integrity_check().is_ok());
        let state = db
            .layer_sync("departamento")
            .expect("estado")
            .expect("fila");
        assert_eq!(state.availability, LayerAvailability::Available);
        assert!(store.load_geojson(&db, "departamento").is_some());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn recover_marks_only_affected_layers_and_resync_repairs_them() {
        let dir = temp_dir("recover-resync");
        let mut db = Db::open_in_memory().expect("db");
        let store = AnmStore::new(&dir);
        store.ensure().expect("ensure");

        let good_raw = raw_collection("Antioquia");
        let good_file = publish_test_layer(&store, &db, "departamento", &good_raw);

        let corrupt_raw = raw_collection("Bogota");
        let corrupt_file = publish_test_layer(&store, &db, "municipio", &corrupt_raw);
        fs::write(
            dir.join("data/anm/layers").join(&corrupt_file),
            b"contenido corrupto",
        )
        .expect("corromper municipio");

        let missing_raw = raw_collection("Titulo");
        let missing_file = publish_test_layer(&store, &db, "titulo-vigente", &missing_raw);
        fs::remove_file(dir.join("data/anm/layers").join(&missing_file)).expect("eliminar archivo");

        let report = store.recover(&db).expect("recover");
        assert_eq!(report.issues.len(), 2, "issues={:?}", report.issues);
        assert!(report.issues.iter().all(|issue| issue.resync_marked));
        assert!(report.issues.iter().any(|issue| {
            issue.layer_id == "municipio" && issue.kind == RecoveryIssueKind::CorruptFile
        }));
        assert!(report.issues.iter().any(|issue| {
            issue.layer_id == "titulo-vigente" && issue.kind == RecoveryIssueKind::MissingFile
        }));

        let dep = db
            .layer_sync("departamento")
            .expect("estado")
            .expect("fila");
        assert_eq!(dep.availability, LayerAvailability::Available);
        assert_eq!(
            db.layer_resync_reason("departamento").expect("motivo"),
            None
        );
        assert!(dir.join("data/anm/layers").join(&good_file).exists());

        let mut responses = BTreeMap::new();
        responses.insert("municipio".to_string(), Ok(sample_collection("Bogota")));
        responses.insert(
            "titulo-vigente".to_string(),
            Ok(sample_collection("Titulo")),
        );
        let source = FakeSource { responses };
        let summary = run_sync(
            &mut db,
            &store,
            &source,
            &["municipio".to_string(), "titulo-vigente".to_string()],
            None,
        );
        assert_eq!(summary.updated, 2, "summary={summary:?}");
        assert_eq!(summary.failed, 0);
        for layer_id in ["municipio", "titulo-vigente"] {
            let state = db.layer_sync(layer_id).expect("estado").expect("fila");
            assert_eq!(state.availability, LayerAvailability::Available);
            assert_eq!(state.last_error, None);
            assert_eq!(db.layer_resync_reason(layer_id).expect("motivo"), None);
            assert!(store.load_geojson(&db, layer_id).is_some());
        }
        let report = store.recover(&db).expect("recover final");
        assert!(report.issues.is_empty(), "issues={:?}", report.issues);
        let dep_file = db
            .layer_sync("departamento")
            .expect("estado")
            .expect("fila")
            .data_file
            .expect("archivo");
        assert_eq!(dep_file, good_file);
        assert!(dir.join("data/anm/layers").join(&good_file).exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn statuses_expose_availability_age_and_last_error() {
        let dir = temp_dir("status");
        let db = Db::open_in_memory().expect("db");
        let store = AnmStore::new(&dir);
        store.ensure().expect("ensure");
        let initial = store.statuses(&db);
        assert_eq!(initial.len(), ANM_LAYERS.len());
        assert!(
            initial
                .iter()
                .all(|s| !s.synced && s.availability == LayerAvailability::Never)
        );
        let state = LayerSyncState {
            layer_id: "departamento".into(),
            source: "fuente".into(),
            availability: LayerAvailability::Available,
            version_id: Some("v1".into()),
            data_file: Some("departamento.v1.geojson".into()),
            features: 1,
            bytes: 100,
            last_attempt_at: Some("2026-12-26T10:00:00Z".into()),
            last_success_at: Some("2026-12-26T10:00:00Z".into()),
            last_error: None,
        };
        db.save_layer_sync(&state).expect("state");
        db.record_layer_failure("departamento", "fuente", "2026-12-26T11:00:00Z", "HTTP 500")
            .expect("fail");
        let statuses = store.statuses(&db);
        let dep = statuses
            .iter()
            .find(|s| s.id == "departamento")
            .expect("departamento");
        assert!(dep.synced);
        assert_eq!(dep.availability, LayerAvailability::Available);
        assert_eq!(dep.version_id.as_deref(), Some("v1"));
        assert_eq!(dep.last_error.as_deref(), Some("HTTP 500"));
        assert!(dep.age_seconds.is_some());
        assert_eq!(freshness_label(Some(0)), "hace menos de 1 min");
        assert_eq!(freshness_label(Some(120)), "hace 2 min");
        assert_eq!(freshness_label(Some(7200)), "hace 2 h");
        assert_eq!(freshness_label(Some(172_800)), "hace 2 días");
        assert_eq!(freshness_label(None), "sin fecha");
        let _ = fs::remove_dir_all(&dir);
    }

    struct FakeSource {
        responses: BTreeMap<String, Result<GeoCollection, String>>,
    }

    impl LayerSource for FakeSource {
        fn fetch(
            &self,
            def: &AnmLayerDef,
            _progress: &mut dyn FnMut(AnmProgress),
        ) -> Result<GeoCollection, AnmError> {
            match self.responses.get(def.id) {
                Some(Ok(collection)) => Ok(collection.clone()),
                Some(Err(message)) => Err(AnmError::Http(message.clone())),
                None => Err(AnmError::Http("sin respuesta simulada".into())),
            }
        }
    }

    fn valid_polygon(name: &str, offset: f64) -> Value {
        let _ = name;
        serde_json::json!({
            "type": "Polygon",
            "coordinates": [[
                [-74.05 + offset, 4.55], [-73.95 + offset, 4.55],
                [-73.95 + offset, 4.65], [-74.05 + offset, 4.65],
                [-74.05 + offset, 4.55]
            ]]
        })
    }

    fn named_collection(name: &str, offset: f64) -> GeoCollection {
        GeoCollection {
            kind: "FeatureCollection".into(),
            features: vec![GeoFeature {
                id: Some(Value::from(1)),
                geometry: Some(valid_polygon(name, offset)),
                properties: Some(
                    serde_json::json!({ "NOMBRE": name })
                        .as_object()
                        .expect("obj")
                        .clone(),
                ),
            }],
        }
    }

    #[test]
    fn sync_success_publishes_versioned_file_and_state() {
        let dir = temp_dir("sync-ok");
        let mut db = Db::open(dir.join("sigm.sqlite")).expect("db");
        let store = AnmStore::new(&dir);
        let source = FakeSource {
            responses: BTreeMap::from([(
                "departamento".to_string(),
                Ok(named_collection("Antioquia", 0.0)),
            )]),
        };
        let (tx, rx) = channel();
        let summary = run_sync(
            &mut db,
            &store,
            &source,
            &["departamento".into()],
            Some(&tx),
        );
        assert_eq!(
            summary,
            SyncSummary {
                updated: 1,
                failed: 0,
                total_features: 1
            }
        );
        let state = db
            .layer_sync("departamento")
            .expect("state")
            .expect("existe");
        assert_eq!(state.availability, LayerAvailability::Available);
        assert_eq!(state.features, 1);
        let version = state.version_id.as_deref().expect("version");
        assert_eq!(version.len(), 64);
        assert!(version.bytes().all(|byte| byte.is_ascii_hexdigit()));
        let file = state.data_file.clone().expect("file");
        assert_eq!(file, format!("departamento.{version}.geojson"));
        let stored =
            fs::read(dir.join("data/anm/layers").join(&file)).expect("leer archivo publicado");
        assert_eq!(content_version(&stored), version);
        assert!(dir.join("data/anm/layers").join(file).exists());
        assert_eq!(db.layer_count("departamento").expect("count"), 1);
        let events: Vec<SyncEvent> = rx.try_iter().collect();
        assert!(
            events
                .iter()
                .any(|e| matches!(e, SyncEvent::LayerDone { .. }))
        );
        assert!(events.iter().any(|e| matches!(
            e,
            SyncEvent::Finished {
                total_features: 1,
                ..
            }
        )));
        let status = store
            .statuses(&db)
            .into_iter()
            .find(|s| s.id == "departamento")
            .expect("status");
        assert!(status.synced);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn sync_failure_keeps_last_valid_version() {
        let dir = temp_dir("sync-fail");
        let mut db = Db::open(dir.join("sigm.sqlite")).expect("db");
        let store = AnmStore::new(&dir);
        let ok_source = FakeSource {
            responses: BTreeMap::from([(
                "departamento".to_string(),
                Ok(named_collection("Antioquia", 0.0)),
            )]),
        };
        run_sync(&mut db, &store, &ok_source, &["departamento".into()], None);
        let before = db
            .layer_sync("departamento")
            .expect("state")
            .expect("existe");
        let fail_source = FakeSource {
            responses: BTreeMap::from([("departamento".to_string(), Err("HTTP 500".into()))]),
        };
        let (tx, rx) = channel();
        let summary = run_sync(
            &mut db,
            &store,
            &fail_source,
            &["departamento".into()],
            Some(&tx),
        );
        assert_eq!(
            summary,
            SyncSummary {
                updated: 0,
                failed: 1,
                total_features: 0
            }
        );
        let after = db
            .layer_sync("departamento")
            .expect("state")
            .expect("existe");
        assert_eq!(after.availability, LayerAvailability::Available);
        assert_eq!(after.version_id, before.version_id);
        assert_eq!(after.last_success_at, before.last_success_at);
        assert_eq!(after.data_file, before.data_file);
        assert!(
            after
                .last_error
                .as_deref()
                .unwrap_or_default()
                .contains("HTTP 500")
        );
        assert_ne!(after.last_attempt_at, before.last_attempt_at);
        assert_eq!(db.layer_count("departamento").expect("count"), 1);
        assert!(
            dir.join("data/anm/layers")
                .join(before.data_file.as_ref().expect("file"))
                .exists()
        );
        let events: Vec<SyncEvent> = rx.try_iter().collect();
        assert!(events.iter().any(|e| matches!(
            e,
            SyncEvent::LayerFailed {
                kept_previous: true,
                ..
            }
        )));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn sync_persistence_failure_rolls_back_and_keeps_previous() {
        let dir = temp_dir("sync-persist");
        let mut db = Db::open(dir.join("sigm.sqlite")).expect("db");
        let store = AnmStore::new(&dir);
        let first = FakeSource {
            responses: BTreeMap::from([(
                "departamento".to_string(),
                Ok(named_collection("Antioquia", 0.0)),
            )]),
        };
        run_sync(&mut db, &store, &first, &["departamento".into()], None);
        let before = db
            .layer_sync("departamento")
            .expect("state")
            .expect("existe");
        db.execute_batch(
            "CREATE TRIGGER bloquea_departamento BEFORE INSERT ON features \
             WHEN NEW.layer_id = 'departamento' BEGIN SELECT RAISE(ABORT, 'disco lleno'); END;",
        )
        .expect("trigger");
        let second = FakeSource {
            responses: BTreeMap::from([(
                "departamento".to_string(),
                Ok(named_collection("Nuevo", 0.2)),
            )]),
        };
        let summary = run_sync(&mut db, &store, &second, &["departamento".into()], None);
        assert_eq!(summary.failed, 1);
        assert_eq!(db.layer_count("departamento").expect("count"), 1);
        let hits = db.search("Antioquia", 10).expect("search");
        assert_eq!(hits.len(), 1);
        assert!(db.search("Nuevo", 10).expect("search").is_empty());
        let after = db
            .layer_sync("departamento")
            .expect("state")
            .expect("existe");
        assert_eq!(after.version_id, before.version_id);
        assert_eq!(after.last_success_at, before.last_success_at);
        assert!(
            after
                .last_error
                .as_deref()
                .unwrap_or_default()
                .contains("disco lleno")
        );
        assert_eq!(after.availability, LayerAvailability::Available);
        assert!(
            dir.join("data/anm/layers")
                .join(before.data_file.as_ref().expect("file"))
                .exists()
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn sync_partial_layers_and_invalid_schema() {
        let dir = temp_dir("sync-partial");
        let mut db = Db::open(dir.join("sigm.sqlite")).expect("db");
        let store = AnmStore::new(&dir);
        let mut bad_schema = named_collection("Rara", 0.0);
        bad_schema.kind = "Feature".into();
        let source = FakeSource {
            responses: BTreeMap::from([
                (
                    "departamento".to_string(),
                    Ok(named_collection("Antioquia", 0.0)),
                ),
                ("municipio".to_string(), Err("HTTP 500".into())),
                ("vereda".to_string(), Ok(bad_schema)),
            ]),
        };
        let summary = run_sync(
            &mut db,
            &store,
            &source,
            &["departamento".into(), "municipio".into(), "vereda".into()],
            None,
        );
        assert_eq!(summary.updated, 1);
        assert_eq!(summary.failed, 2);
        assert_eq!(db.layer_count("departamento").expect("count"), 1);
        assert_eq!(
            db.layer_sync("municipio")
                .expect("state")
                .expect("row")
                .availability,
            LayerAvailability::Unavailable
        );
        assert_eq!(
            db.layer_sync("vereda")
                .expect("state")
                .expect("row")
                .availability,
            LayerAvailability::Unavailable
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn sync_rejects_invalid_geometry_before_publish() {
        let dir = temp_dir("sync-invalid-ring");
        let mut db = Db::open(dir.join("sigm.sqlite")).expect("db");
        let store = AnmStore::new(&dir);
        let invalid = collection_from_geometry(serde_json::json!({
            "type": "Polygon",
            "coordinates": [[
                [-74.05, 4.55],
                [-73.95, 4.55],
                [-73.95, 4.65],
                [-74.05, 4.65]
            ]]
        }));
        let invalid_source = FakeSource {
            responses: BTreeMap::from([("departamento".to_string(), Ok(invalid.clone()))]),
        };
        let summary = run_sync(
            &mut db,
            &store,
            &invalid_source,
            &["departamento".into()],
            None,
        );
        assert_eq!(summary.updated, 0);
        assert_eq!(summary.failed, 1);
        assert_eq!(db.layer_count("departamento").expect("count"), 0);
        let state = db.layer_sync("departamento").expect("state").expect("row");
        assert_eq!(state.availability, LayerAvailability::Unavailable);
        assert!(
            state
                .last_error
                .as_deref()
                .unwrap_or_default()
                .contains("sin cierre")
        );
        assert!(state.data_file.is_none());
        let files: Vec<_> = fs::read_dir(dir.join("data/anm/layers"))
            .expect("layers")
            .flatten()
            .collect();
        assert!(files.is_empty());

        let valid_source = FakeSource {
            responses: BTreeMap::from([(
                "departamento".to_string(),
                Ok(named_collection("Antioquia", 0.0)),
            )]),
        };
        let summary = run_sync(
            &mut db,
            &store,
            &valid_source,
            &["departamento".into()],
            None,
        );
        assert_eq!(summary.updated, 1);
        assert_eq!(summary.failed, 0);
        let before = db.layer_sync("departamento").expect("state").expect("row");

        let summary = run_sync(
            &mut db,
            &store,
            &invalid_source,
            &["departamento".into()],
            None,
        );
        assert_eq!(summary.updated, 0);
        assert_eq!(summary.failed, 1);
        assert_eq!(db.layer_count("departamento").expect("count"), 1);
        assert_eq!(db.search("Antioquia", 10).expect("search").len(), 1);
        let after = db.layer_sync("departamento").expect("state").expect("row");
        assert_eq!(after.availability, LayerAvailability::Available);
        assert_eq!(after.version_id, before.version_id);
        assert_eq!(after.last_success_at, before.last_success_at);
        assert_eq!(after.data_file, before.data_file);
        assert!(
            after
                .last_error
                .as_deref()
                .unwrap_or_default()
                .contains("sin cierre")
        );
        assert!(
            dir.join("data/anm/layers")
                .join(before.data_file.as_ref().expect("file"))
                .exists()
        );
        let _ = fs::remove_dir_all(&dir);
    }

    use crate::test_http::{MockServer, Reply};

    fn anm_json(name: &str, offset: f64) -> String {
        serde_json::json!({
            "type": "FeatureCollection",
            "features": [{
                "id": 1,
                "geometry": {
                    "type": "Polygon",
                    "coordinates": [[
                        [-74.05 + offset, 4.55], [-73.95 + offset, 4.55],
                        [-73.95 + offset, 4.65], [-74.05 + offset, 4.65],
                        [-74.05 + offset, 4.55]
                    ]]
                },
                "properties": { "NOMBRE": name, "COD_DPTO": "11", "COD_MPIO": "11001" }
            }]
        })
        .to_string()
    }

    fn anm_handler(
        name: &'static str,
        offset: f64,
    ) -> impl Fn(&str) -> Reply + Send + Sync + 'static {
        move |line: &str| {
            if line.contains("returnCountOnly=true") {
                Reply::ok(r#"{"count":1}"#)
            } else {
                Reply::ok(anm_json(name, offset))
            }
        }
    }

    fn live_client(server: &MockServer, timeout_ms: u64) -> AnmClient {
        AnmClient::with_options(
            server.url(),
            Duration::from_millis(timeout_ms),
            1,
            Duration::ZERO,
        )
        .expect("cliente")
    }

    #[test]
    fn http_sync_correct_response_publishes() {
        let dir = temp_dir("http-sync-ok");
        let mut db = Db::open(dir.join("sigm.sqlite")).expect("db");
        let store = AnmStore::new(&dir);
        let server = MockServer::start(anm_handler("Antioquia", 0.0));
        let summary = run_sync(
            &mut db,
            &store,
            &live_client(&server, 1000),
            &["departamento".into()],
            None,
        );
        assert_eq!(summary.updated, 1);
        assert_eq!(summary.failed, 0);
        assert_eq!(db.layer_count("departamento").expect("count"), 1);
        let state = db.layer_sync("departamento").expect("state").expect("row");
        assert_eq!(state.availability, LayerAvailability::Available);
        assert!(state.version_id.is_some());
        let file = state.data_file.clone().expect("file");
        assert!(dir.join("data/anm/layers").join(&file).exists());
        let status = store
            .statuses(&db)
            .into_iter()
            .find(|s| s.id == "departamento")
            .expect("status");
        assert!(status.synced);
        assert!(status.age_seconds.is_some());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn http_sync_http_500_preserves_previous_version() {
        let dir = temp_dir("http-sync-500");
        let mut db = Db::open(dir.join("sigm.sqlite")).expect("db");
        let store = AnmStore::new(&dir);
        let ok_server = MockServer::start(anm_handler("Antioquia", 0.0));
        let summary = run_sync(
            &mut db,
            &store,
            &live_client(&ok_server, 1000),
            &["departamento".into()],
            None,
        );
        assert_eq!(summary.updated, 1);
        let before = db.layer_sync("departamento").expect("state").expect("row");
        let server500 = MockServer::start(|_line: &str| Reply::status(500, "caido"));
        let summary = run_sync(
            &mut db,
            &store,
            &live_client(&server500, 1000),
            &["departamento".into()],
            None,
        );
        assert_eq!(summary.failed, 1);
        assert_eq!(db.search("Antioquia", 10).expect("search").len(), 1);
        let after = db.layer_sync("departamento").expect("state").expect("row");
        assert_eq!(after.version_id, before.version_id);
        assert_eq!(after.last_success_at, before.last_success_at);
        assert!(
            after
                .last_error
                .as_deref()
                .unwrap_or_default()
                .contains("HTTP 500")
        );
        assert_eq!(after.availability, LayerAvailability::Available);
        let file = before.data_file.clone().expect("file");
        assert!(dir.join("data/anm/layers").join(&file).exists());
        let status = store
            .statuses(&db)
            .into_iter()
            .find(|s| s.id == "departamento")
            .expect("status");
        assert!(status.synced);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn http_sync_timeout_preserves_previous_version() {
        let dir = temp_dir("http-sync-timeout");
        let mut db = Db::open(dir.join("sigm.sqlite")).expect("db");
        let store = AnmStore::new(&dir);
        let ok_server = MockServer::start(anm_handler("Antioquia", 0.0));
        run_sync(
            &mut db,
            &store,
            &live_client(&ok_server, 1000),
            &["departamento".into()],
            None,
        );
        let before = db.layer_sync("departamento").expect("state").expect("row");
        let slow = MockServer::start(|_line: &str| Reply::Delay(Duration::from_millis(400)));
        let summary = run_sync(
            &mut db,
            &store,
            &live_client(&slow, 80),
            &["departamento".into()],
            None,
        );
        assert_eq!(summary.failed, 1);
        let after = db.layer_sync("departamento").expect("state").expect("row");
        assert_eq!(after.version_id, before.version_id);
        assert_eq!(after.last_success_at, before.last_success_at);
        assert_eq!(after.availability, LayerAvailability::Available);
        assert!(
            after
                .last_error
                .as_deref()
                .is_some_and(|error| !error.is_empty())
        );
        assert_eq!(db.search("Antioquia", 10).expect("search").len(), 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn http_sync_malformed_json_preserves_previous_version() {
        let dir = temp_dir("http-sync-malformed");
        let mut db = Db::open(dir.join("sigm.sqlite")).expect("db");
        let store = AnmStore::new(&dir);
        let ok_server = MockServer::start(anm_handler("Antioquia", 0.0));
        run_sync(
            &mut db,
            &store,
            &live_client(&ok_server, 1000),
            &["departamento".into()],
            None,
        );
        let before = db.layer_sync("departamento").expect("state").expect("row");
        let broken = MockServer::start(|_line: &str| Reply::ok("<html>no json</html>"));
        let summary = run_sync(
            &mut db,
            &store,
            &live_client(&broken, 1000),
            &["departamento".into()],
            None,
        );
        assert_eq!(summary.failed, 1);
        let after = db.layer_sync("departamento").expect("state").expect("row");
        assert_eq!(after.version_id, before.version_id);
        assert_eq!(after.last_success_at, before.last_success_at);
        assert_eq!(after.availability, LayerAvailability::Available);
        assert!(
            after
                .last_error
                .as_deref()
                .is_some_and(|error| error.to_lowercase().contains("json"))
        );
        assert_eq!(db.search("Antioquia", 10).expect("search").len(), 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn http_sync_partial_layers_one_ok_one_down() {
        let dir = temp_dir("http-sync-partial-http");
        let mut db = Db::open(dir.join("sigm.sqlite")).expect("db");
        let store = AnmStore::new(&dir);
        let old_server = MockServer::start(|line: &str| {
            if line.contains("returnCountOnly=true") {
                Reply::ok(r#"{"count":1}"#)
            } else if line.contains("/121/") {
                Reply::ok(anm_json("ViejoDep", 0.0))
            } else if line.contains("/122/") {
                Reply::ok(anm_json("ViejoMun", 0.0))
            } else {
                Reply::status(404, "desconocido")
            }
        });
        let ids = vec!["departamento".to_string(), "municipio".to_string()];
        let first = run_sync(&mut db, &store, &live_client(&old_server, 1000), &ids, None);
        assert_eq!(first.updated, 2);
        let before_mun = db.layer_sync("municipio").expect("state").expect("row");
        let new_server = MockServer::start(|line: &str| {
            if line.contains("returnCountOnly=true") {
                Reply::ok(r#"{"count":1}"#)
            } else if line.contains("/121/") {
                Reply::ok(anm_json("NuevoDep", 0.0))
            } else if line.contains("/122/") {
                Reply::status(500, "caido")
            } else {
                Reply::status(404, "desconocido")
            }
        });
        let second = run_sync(&mut db, &store, &live_client(&new_server, 1000), &ids, None);
        assert_eq!(second.updated, 1);
        assert_eq!(second.failed, 1);
        assert_eq!(db.search("NuevoDep", 10).expect("search").len(), 1);
        assert_eq!(db.search("ViejoMun", 10).expect("search").len(), 1);
        let after_mun = db.layer_sync("municipio").expect("state").expect("row");
        assert_eq!(after_mun.version_id, before_mun.version_id);
        assert_eq!(after_mun.last_success_at, before_mun.last_success_at);
        assert_eq!(after_mun.availability, LayerAvailability::Available);
        assert!(
            after_mun
                .last_error
                .as_deref()
                .unwrap_or_default()
                .contains("HTTP 500")
        );
        let file = before_mun.data_file.clone().expect("file");
        assert!(dir.join("data/anm/layers").join(&file).exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn http_sync_incomplete_data_does_not_publish() {
        let dir = temp_dir("http-sync-incomplete");
        let mut db = Db::open(dir.join("sigm.sqlite")).expect("db");
        let store = AnmStore::new(&dir);
        let ok_server = MockServer::start(anm_handler("Antioquia", 0.0));
        run_sync(
            &mut db,
            &store,
            &live_client(&ok_server, 1000),
            &["departamento".into()],
            None,
        );
        let before = db.layer_sync("departamento").expect("state").expect("row");
        let incomplete = MockServer::start(|line: &str| {
            if line.contains("returnCountOnly=true") {
                Reply::ok(r#"{"count":5}"#)
            } else {
                Reply::ok(serde_json::json!({
                    "type": "FeatureCollection",
                    "features": [
                        {
                            "id": 1,
                            "geometry": {"type": "Polygon", "coordinates": [[[-74.05, 4.55], [-73.95, 4.55], [-73.95, 4.65], [-74.05, 4.65], [-74.05, 4.55]]]},
                            "properties": {"NOMBRE": "A", "COD_DPTO": "11", "COD_MPIO": "11001"}
                        },
                        {
                            "id": 2,
                            "geometry": {"type": "Polygon", "coordinates": [[[-74.05, 4.55], [-73.95, 4.55], [-73.95, 4.65], [-74.05, 4.65], [-74.05, 4.55]]]},
                            "properties": {"NOMBRE": "B", "COD_DPTO": "11", "COD_MPIO": "11001"}
                        }
                    ]
                }).to_string())
            }
        });
        let summary = run_sync(
            &mut db,
            &store,
            &live_client(&incomplete, 1000),
            &["departamento".into()],
            None,
        );
        assert_eq!(summary.failed, 1);
        assert_eq!(summary.updated, 0);
        let after = db.layer_sync("departamento").expect("state").expect("row");
        assert_eq!(after.version_id, before.version_id);
        assert_eq!(after.last_success_at, before.last_success_at);
        assert!(
            after
                .last_error
                .as_deref()
                .unwrap_or_default()
                .contains("incompleta")
        );
        assert_eq!(db.search("Antioquia", 10).expect("search").len(), 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn http_sync_cache_recovery_after_failure() {
        let dir = temp_dir("http-sync-cache");
        let mut db = Db::open(dir.join("sigm.sqlite")).expect("db");
        let store = AnmStore::new(&dir);
        let ok_server = MockServer::start(anm_handler("Antioquia", 0.0));
        run_sync(
            &mut db,
            &store,
            &live_client(&ok_server, 1000),
            &["departamento".into()],
            None,
        );
        let before = db.layer_sync("departamento").expect("state").expect("row");
        let server500 = MockServer::start(|_line: &str| Reply::status(500, "caido"));
        let summary = run_sync(
            &mut db,
            &store,
            &live_client(&server500, 1000),
            &["departamento".into()],
            None,
        );
        assert_eq!(summary.failed, 1);
        let cached = store
            .load_geojson(&db, "departamento")
            .expect("geojson previo");
        assert_eq!(cached.features.len(), 1);
        assert_eq!(db.search("Antioquia", 10).expect("search").len(), 1);
        let status = store
            .statuses(&db)
            .into_iter()
            .find(|s| s.id == "departamento")
            .expect("status");
        assert_eq!(status.availability, LayerAvailability::Available);
        assert!(status.synced);
        assert_eq!(status.version_id, before.version_id);
        assert!(status.last_error.is_some());
        assert!(status.age_seconds.is_some());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn http_sync_persistence_failure_preserves_previous() {
        let dir = temp_dir("http-sync-persist-http");
        let mut db = Db::open(dir.join("sigm.sqlite")).expect("db");
        let store = AnmStore::new(&dir);
        let ok_server = MockServer::start(anm_handler("Antioquia", 0.0));
        run_sync(
            &mut db,
            &store,
            &live_client(&ok_server, 1000),
            &["departamento".into()],
            None,
        );
        let before = db.layer_sync("departamento").expect("state").expect("row");
        db.execute_batch(
            "CREATE TRIGGER bloquea_departamento BEFORE INSERT ON features \
             WHEN NEW.layer_id = 'departamento' BEGIN SELECT RAISE(ABORT, 'disco lleno'); END;",
        )
        .expect("trigger");
        let new_server = MockServer::start(anm_handler("Nuevo", 0.0));
        let summary = run_sync(
            &mut db,
            &store,
            &live_client(&new_server, 1000),
            &["departamento".into()],
            None,
        );
        assert_eq!(summary.failed, 1);
        assert_eq!(db.search("Antioquia", 10).expect("search").len(), 1);
        assert!(db.search("Nuevo", 10).expect("search").is_empty());
        let after = db.layer_sync("departamento").expect("state").expect("row");
        assert_eq!(after.version_id, before.version_id);
        assert_eq!(after.last_success_at, before.last_success_at);
        assert_eq!(after.availability, LayerAvailability::Available);
        assert!(
            after
                .last_error
                .as_deref()
                .unwrap_or_default()
                .contains("disco lleno")
        );
        let previous_file = before.data_file.clone().expect("file");
        assert!(dir.join("data/anm/layers").join(&previous_file).exists());
        let referenced: BTreeSet<String> = db
            .all_layer_sync()
            .expect("states")
            .into_iter()
            .filter_map(|state| state.data_file)
            .collect();
        if let Ok(entries) = fs::read_dir(dir.join("data/anm/layers")) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                if name.ends_with(".geojson") {
                    assert!(
                        referenced.contains(&name),
                        "archivo sin referenciar: {name}"
                    );
                }
            }
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn http_recovery_cleans_interrupted_publication() {
        let dir = temp_dir("http-recovery");
        let mut db = Db::open(dir.join("sigm.sqlite")).expect("db");
        let store = AnmStore::new(&dir);
        let ok_server = MockServer::start(anm_handler("Antioquia", 0.0));
        run_sync(
            &mut db,
            &store,
            &live_client(&ok_server, 1000),
            &["departamento".into()],
            None,
        );
        let state = db.layer_sync("departamento").expect("state").expect("row");
        let referenced_file = state.data_file.clone().expect("file");
        let orphan = store
            .prepare_file("departamento", "interrumpida", b"{}")
            .expect("prepare");
        let orphan_path = dir.join("data/anm/layers").join(&orphan);
        assert!(orphan_path.exists());
        let report = store.recover(&db).expect("recover");
        assert_eq!(report.orphans_removed, 1);
        assert!(!orphan_path.exists());
        assert!(dir.join("data/anm/layers").join(&referenced_file).exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    #[ignore = "live ANM API"]
    fn sync_departments_into_temp_db() {
        let override_dir = std::env::var_os("SIGM_DATA_DIR").map(PathBuf::from);
        let ephemeral = override_dir.is_none();
        let dir = override_dir.unwrap_or_else(|| {
            std::env::temp_dir().join(format!("sigm-anm-sync-{}", std::process::id()))
        });
        if ephemeral {
            let _ = fs::remove_dir_all(&dir);
        }
        fs::create_dir_all(&dir).expect("temp dir");
        let db_path = dir.join("sigm.sqlite");
        let store = AnmStore::new(&dir);
        store.ensure().expect("anm dir");

        let (tx, rx) = channel();
        spawn_sync(db_path.clone(), store, vec!["departamento".to_string()], tx);

        let mut finished = None;
        while let Ok(event) = rx.recv_timeout(Duration::from_secs(180)) {
            if let SyncEvent::Finished {
                total_features,
                took_ms,
            } = event
            {
                finished = Some((total_features, took_ms));
                break;
            }
        }
        let (total, took_ms) = finished.expect("sync finished");
        assert_eq!(total, 33);
        println!("departamentos sincronizados: {total} en {took_ms} ms");

        let db = Db::open(&db_path).expect("db");
        assert_eq!(db.layer_count("departamento").unwrap(), 33);
        let hits = db.search("Antioquia", 10).expect("search");
        assert!(
            hits.iter()
                .any(|hit| hit.props["_sigm"]["nombre"] == "Antioquia"),
            "se esperaba Antioquia en los resultados"
        );

        if ephemeral {
            let _ = fs::remove_dir_all(&dir);
        }
    }

    #[test]
    #[ignore = "requiere SIGM_DATA_DIR sembrado"]
    fn loads_seeded_departments() {
        use sigm_core::geodesy::Bbox;
        let dir = PathBuf::from(std::env::var_os("SIGM_DATA_DIR").expect("define SIGM_DATA_DIR"));
        let db = Db::open(dir.join("sigm.sqlite")).expect("db");
        let bbox = Bbox::new(-79.0, -4.0, 67.0, 13.0);
        let records = db.features_in_bbox(bbox, 1000).expect("query");
        assert!(records.len() >= 30, "records={}", records.len());
        let parsed = records
            .iter()
            .filter(|record| crate::features::parse(record, eframe::egui::Color32::RED).is_some())
            .count();
        assert_eq!(parsed, records.len(), "todos los registros deben parsear");
        println!(
            "departamentos cargados={} parseados={parsed}",
            records.len()
        );
    }

    #[test]
    #[ignore = "genera datos sinteticos de ejemplo para capturas"]
    fn seed_demo_fixture() {
        use std::collections::BTreeMap;
        let dir = PathBuf::from(std::env::var_os("SIGM_DATA_DIR").expect("define SIGM_DATA_DIR"));
        fs::create_dir_all(&dir).expect("dir");
        let raw = include_str!("../../../examples/demo/demo_data.json");
        let parsed: BTreeMap<String, Vec<Value>> = serde_json::from_str(raw).expect("demo json");
        let mut db = Db::open(dir.join("sigm.sqlite")).expect("db");
        let store = AnmStore::new(&dir);
        store.ensure().expect("store");
        for (layer_id, features) in parsed {
            let def = layer_def(&layer_id).expect("capa demo conocida");
            let collection: GeoCollection = serde_json::from_value(serde_json::json!({
                "type": "FeatureCollection",
                "features": features
            }))
            .expect("coleccion demo");
            validate_collection(&collection).expect("demo valida");
            let records = records_for(def, &collection, &DpaNames::default());
            let raw_bytes = serde_json::to_vec(&collection).expect("filas");
            let version = content_version(&raw_bytes);
            let file = store
                .prepare_file(def.id, &version, &raw_bytes)
                .expect("archivo demo");
            let now = now_iso();
            let state = LayerSyncState {
                layer_id: def.id.to_string(),
                source: sigm_sources::anm::BASE_URL.to_string(),
                availability: LayerAvailability::Available,
                version_id: Some(version),
                data_file: Some(file),
                features: records.len() as u64,
                bytes: raw_bytes.len() as u64,
                last_attempt_at: Some(now.clone()),
                last_success_at: Some(now),
                last_error: None,
            };
            db.publish_layer(def.id, &records, &state)
                .expect("publicar demo");
        }
        // DPA sintética para nombres de departamento/municipio
        let mut dpa = DpaNames::default();
        for id in ["departamento", "municipio"] {
            if let Some(collection) = store.load_geojson(&db, id) {
                dpa.remember(id, &collection);
            }
        }
        let statuses = store.statuses(&db);
        let synced = statuses.iter().filter(|s| s.synced).count();
        println!("demo lista en {} con {synced} capas", dir.display());
        assert!(synced >= 3, "capas demo={synced}");
    }
}
