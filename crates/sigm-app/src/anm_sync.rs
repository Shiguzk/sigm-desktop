use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::time::Instant;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sigm_data::{Db, FeatureRecord};
use sigm_sources::anm::{
    ANM_LAYERS, AnmClient, AnmLayerDef, AnmProgress, DpaNames, GeoCollection, Phase, fields_for,
    geometry_bbox, layer_def,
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
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct StatusFile {
    #[serde(default)]
    layers: BTreeMap<String, StatusEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StatusEntry {
    features: u64,
    bytes: u64,
    synced_at: String,
}

pub struct AnmStore {
    root: PathBuf,
}

impl AnmStore {
    pub fn new(data_dir: &Path) -> Self {
        Self { root: data_dir.join("data").join("anm") }
    }

    pub fn ensure(&self) -> std::io::Result<()> {
        fs::create_dir_all(&self.root)
    }

    fn layer_path(&self, layer_id: &str) -> PathBuf {
        self.root.join(format!("{layer_id}.geojson"))
    }

    fn status_path(&self) -> PathBuf {
        self.root.join("status.json")
    }

    fn read_status(&self) -> StatusFile {
        fs::read_to_string(self.status_path())
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default()
    }

    fn write_status(&self, status: &StatusFile) -> std::io::Result<()> {
        let raw = serde_json::to_vec_pretty(status)
            .map_err(|error| std::io::Error::other(error.to_string()))?;
        fs::write(self.status_path(), raw)
    }

    fn write_geojson(&self, layer_id: &str, raw: &[u8]) -> std::io::Result<()> {
        fs::write(self.layer_path(layer_id), raw)
    }

    pub fn load_geojson(&self, layer_id: &str) -> Option<GeoCollection> {
        let raw = fs::read_to_string(self.layer_path(layer_id)).ok()?;
        serde_json::from_str(&raw).ok()
    }

    pub fn statuses(&self, db: &Db) -> Vec<LayerStatus> {
        let status = self.read_status();
        ANM_LAYERS
            .iter()
            .map(|def| {
                let bytes = fs::metadata(self.layer_path(def.id))
                    .map(|meta| meta.len())
                    .unwrap_or(0);
                let entry = status.layers.get(def.id);
                LayerStatus {
                    id: def.id.to_string(),
                    name: def.name.to_string(),
                    geometry: match def.geometry {
                        sigm_sources::anm::GeometryKind::Point => "point".into(),
                        sigm_sources::anm::GeometryKind::Polygon => "polygon".into(),
                    },
                    color: def.color.to_string(),
                    synced: bytes > 64,
                    features: db.layer_count(def.id).unwrap_or(0),
                    bytes,
                    synced_at: entry.map(|e| e.synced_at.clone()),
                }
            })
            .collect()
    }
}

#[derive(Debug, Clone)]
pub enum SyncEvent {
    Progress(AnmProgress),
    LayerDone { layer_id: String, features: u64, bytes: u64 },
    LayerFailed { layer_id: String, message: String },
    Finished { total_features: u64, took_ms: u64 },
}

pub fn spawn_sync(
    db_path: PathBuf,
    store: AnmStore,
    layer_ids: Vec<String>,
    tx: Sender<SyncEvent>,
) {
    std::thread::spawn(move || {
        let started = Instant::now();
        let mut total_features = 0u64;

        let mut db = match Db::open(&db_path) {
            Ok(db) => db,
            Err(error) => {
                let _ = tx.send(SyncEvent::LayerFailed {
                    layer_id: String::new(),
                    message: format!("No se pudo abrir la base de datos: {error}"),
                });
                let _ = tx.send(SyncEvent::Finished { total_features: 0, took_ms: 0 });
                return;
            }
        };
        let client = match AnmClient::new() {
            Ok(client) => client,
            Err(error) => {
                let _ = tx.send(SyncEvent::LayerFailed {
                    layer_id: String::new(),
                    message: format!("No se pudo crear el cliente ANM: {error}"),
                });
                let _ = tx.send(SyncEvent::Finished { total_features: 0, took_ms: 0 });
                return;
            }
        };

        let mut dpa = DpaNames::default();
        for id in ["departamento", "municipio"] {
            if let Some(collection) = store.load_geojson(id) {
                dpa.remember(id, &collection);
            }
        }

        let mut status = store.read_status();

        for layer_id in layer_ids {
            let Some(def) = layer_def(&layer_id) else {
                let _ = tx.send(SyncEvent::LayerFailed {
                    layer_id,
                    message: "Capa desconocida".into(),
                });
                continue;
            };

            let _ = tx.send(SyncEvent::Progress(AnmProgress {
                layer_id: def.id.to_string(),
                phase: Phase::Start,
                fetched: 0,
                total: 0,
                message: None,
            }));

            let mut last_emit = Instant::now() - std::time::Duration::from_secs(1);
            let fetched = client.fetch_layer(def, |progress| {
                if last_emit.elapsed().as_millis() >= 250 || progress.fetched == progress.total {
                    last_emit = Instant::now();
                    let _ = tx.send(SyncEvent::Progress(progress));
                }
            });

            let collection = match fetched {
                Ok(collection) => collection,
                Err(error) => {
                    let _ = tx.send(SyncEvent::LayerFailed {
                        layer_id: def.id.to_string(),
                        message: error.to_string(),
                    });
                    continue;
                }
            };

            if collection.features.is_empty() {
                let _ = tx.send(SyncEvent::LayerFailed {
                    layer_id: def.id.to_string(),
                    message: "La ANM no devolvió registros".into(),
                });
                continue;
            }

            let count = collection.features.len();
            let _ = tx.send(SyncEvent::Progress(AnmProgress {
                layer_id: def.id.to_string(),
                phase: Phase::Saving,
                fetched: count,
                total: count,
                message: None,
            }));

            let raw = match serde_json::to_vec(&collection) {
                Ok(raw) => raw,
                Err(error) => {
                    let _ = tx.send(SyncEvent::LayerFailed {
                        layer_id: def.id.to_string(),
                        message: format!("serializando GeoJSON: {error}"),
                    });
                    continue;
                }
            };
            if let Err(error) = store.write_geojson(def.id, &raw) {
                let _ = tx.send(SyncEvent::LayerFailed {
                    layer_id: def.id.to_string(),
                    message: format!("guardando GeoJSON: {error}"),
                });
                continue;
            }

            dpa.remember(def.id, &collection);
            let records = records_for(def, &collection, &dpa);
            if let Err(error) = db.replace_layer(def.id, &records) {
                let _ = tx.send(SyncEvent::LayerFailed {
                    layer_id: def.id.to_string(),
                    message: format!("guardando en SQLite: {error}"),
                });
                continue;
            }

            status.layers.insert(
                def.id.to_string(),
                StatusEntry {
                    features: records.len() as u64,
                    bytes: raw.len() as u64,
                    synced_at: sigm_core::time::now_iso(),
                },
            );
            let _ = store.write_status(&status);
            total_features += records.len() as u64;

            let _ = tx.send(SyncEvent::LayerDone {
                layer_id: def.id.to_string(),
                features: records.len() as u64,
                bytes: raw.len() as u64,
            });
        }

        let _ = tx.send(SyncEvent::Finished {
            total_features,
            took_ms: started.elapsed().as_millis() as u64,
        });
    });
}

pub fn records_for(
    def: &AnmLayerDef,
    collection: &GeoCollection,
    dpa: &DpaNames,
) -> Vec<FeatureRecord> {    collection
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
            if let SyncEvent::Finished { total_features, took_ms } = event {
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
        let dir = PathBuf::from(
            std::env::var_os("SIGM_DATA_DIR").expect("define SIGM_DATA_DIR"),
        );
        let db = Db::open(dir.join("sigm.sqlite")).expect("db");
        let bbox = Bbox::new(-79.0, -4.0, -67.0, 13.0);
        let records = db.features_in_bbox(bbox, 1000).expect("query");
        assert!(records.len() >= 30, "records={}", records.len());
        let parsed = records
            .iter()
            .filter(|record| crate::features::parse(record, eframe::egui::Color32::RED).is_some())
            .count();
        assert_eq!(parsed, records.len(), "todos los registros deben parsear");
        println!("departamentos cargados={} parseados={parsed}", records.len());
    }
}
