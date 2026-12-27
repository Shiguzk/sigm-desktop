use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use sigm_core::time::now_iso;

pub const BASE_URL: &str = "https://annamineria.anm.gov.co/annageo/rest/services";

pub const WAYBACK_CONFIG_URL: &str =
    "https://s3-us-west-2.amazonaws.com/config.maptiles.arcgis.com/waybackconfig.json";

const CATALOG_TTL: Duration = Duration::from_secs(6 * 60 * 60);
const HTTP_TIMEOUT: Duration = Duration::from_secs(25);

#[derive(Debug, Clone, Copy)]
pub struct ArcgisService {
    pub id: &'static str,
    pub name: &'static str,
    pub url: &'static str,
    pub group: &'static str,
    pub order: u8,
}

pub const SIGM_SERVICES: [ArcgisService; 4] = [
    ArcgisService {
        id: "General_Base",
        name: "General_Base",
        url: "https://annamineria.anm.gov.co/annageo/rest/services/SIGM/General_Base/MapServer",
        group: "general",
        order: 2,
    },
    ArcgisService {
        id: "Exclusive_Restriction",
        name: "Áreas excluibles",
        url: "https://annamineria.anm.gov.co/annageo/rest/services/SIGM/Exclusive_Restriction/MapServer",
        group: "ambiental",
        order: 3,
    },
    ArcgisService {
        id: "Cuadricula",
        name: "Cuadrícula",
        url: "https://annamineria.anm.gov.co/annageo/rest/services/SIGM/Cuadricula/MapServer",
        group: "cuadricula",
        order: 4,
    },
    ArcgisService {
        id: "Celda",
        name: "Celda",
        url: "https://annamineria.anm.gov.co/annageo/rest/services/SIGM/Celda/MapServer",
        group: "cuadricula",
        order: 5,
    },
];

#[derive(Debug, Clone)]
struct ServiceDef {
    id: String,
    name: String,
    url: String,
    group: String,
    order: u8,
}

pub fn service_group_label(group: &str) -> &str {
    match group {
        "tenencia" => "Títulos y Solicitudes",
        "general" => "General",
        "ambiental" => "Áreas excluibles",
        "cuadricula" => "Cuadrícula",
        other => other,
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ArcgisError {
    #[error("HTTP: {0}")]
    Http(String),
    #[error("JSON: {0}")]
    Json(String),
    #[error("IO: {0}")]
    Io(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ArcgisGeometry {
    Polygon,
    Line,
    Point,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArcgisField {
    pub name: String,
    pub alias: String,
    #[serde(rename = "type")]
    pub kind: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArcgisLayerMeta {
    pub service_id: String,
    pub service_name: String,
    pub service_url: String,
    pub layer_id: i64,
    pub name: String,
    pub group: String,
    pub group_label: String,
    pub geometry: ArcgisGeometry,
    pub min_scale: f64,
    pub max_scale: f64,
    pub visible: bool,
    pub color: Option<String>,
    pub fields: Vec<ArcgisField>,
    pub copyright: String,
    pub synced_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IdentifyHit {
    pub service_id: String,
    pub layer_id: i64,
    pub layer_name: String,
    pub attributes: Value,
}

#[derive(Debug, Clone)]
pub struct SnapGeometry {
    pub layer_id: i64,
    pub geometry: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WaybackRelease {
    pub release_num: u64,
    pub title: String,
    pub date: String,
    pub tile_url: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawLayer {
    id: i64,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    sub_layer_ids: Option<Vec<i64>>,
    #[serde(default)]
    default_visibility: Option<bool>,
    #[serde(default)]
    min_scale: Option<f64>,
    #[serde(default)]
    max_scale: Option<f64>,
    #[serde(default)]
    geometry_type: Option<String>,
    #[serde(default, rename = "type")]
    layer_type: Option<String>,
    #[serde(default)]
    fields: Vec<RawField>,
    #[serde(default)]
    drawing_info: Option<RawDrawingInfo>,
}

#[derive(Debug, Deserialize)]
struct RawField {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    alias: Option<String>,
    #[serde(default, rename = "type")]
    kind: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RawDrawingInfo {
    #[serde(default)]
    renderer: Option<RawRenderer>,
}

#[derive(Debug, Deserialize)]
struct RawRenderer {
    #[serde(default)]
    symbol: Option<RawSymbol>,
}

#[derive(Debug, Deserialize)]
struct RawSymbol {
    #[serde(default)]
    color: Option<Vec<Value>>,
    #[serde(default)]
    outline: Option<RawOutline>,
}

#[derive(Debug, Deserialize)]
struct RawOutline {
    #[serde(default)]
    color: Option<Vec<Value>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawService {
    #[serde(default)]
    copyright_text: Option<String>,
    #[serde(default)]
    layers: Option<Vec<RawLayer>>,
    #[serde(default)]
    error: Option<Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CatalogSource {
    Live,
    Cache,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CatalogState {
    /// Todos los servicios respondieron en la consulta en vivo.
    LiveComplete,
    /// Al menos un servicio falló; puede incluir respaldo de caché por servicio.
    LivePartial,
    /// Ningún servicio respondió y no hay caché utilizable.
    Failed,
    /// Ningún servicio respondió y la caché cubre todos los servicios.
    CacheComplete,
    /// Ningún servicio respondió y la caché solo cubre parte de los servicios.
    CachePartial,
}

impl CatalogState {
    pub fn is_cache(self) -> bool {
        matches!(self, Self::CacheComplete | Self::CachePartial)
    }

    pub fn is_partial(self) -> bool {
        matches!(self, Self::LivePartial | Self::CachePartial)
    }

    pub fn is_failed(self) -> bool {
        matches!(self, Self::Failed)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServiceOrigin {
    Live,
    Cache,
    Unavailable,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServiceCatalogStatus {
    pub service_id: String,
    pub origin: ServiceOrigin,
    /// Fecha real de los datos de este servicio: la consulta en vivo que los
    /// obtuvo o la entrada de caché que los conserva. Nunca se reescribe con la
    /// hora de una consulta parcial que no actualizó el servicio.
    pub updated_at: Option<String>,
    pub layer_count: usize,
}

#[derive(Debug, Clone)]
pub struct CatalogOutcome {
    pub layers: Vec<ArcgisLayerMeta>,
    pub source: CatalogSource,
    pub state: CatalogState,
    /// Fecha real del catálogo guardado que respalda estas capas. En
    /// `LiveComplete` es la hora de la consulta. En `LivePartial` es la hora
    /// de la consulta solo si no había caché previa; si existía, conserva la
    /// fecha del catálogo anterior porque la parcial no reemplaza esa caché. En
    /// `CacheComplete`/`CachePartial` coincide con la fecha del archivo o de la
    /// entrada en memoria, nunca con la hora de una consulta parcial.
    pub saved_at: Option<String>,
    pub failed_services: usize,
    pub cached_services: usize,
    pub complete: bool,
    /// Fecha de la última consulta en vivo completa (todos los servicios
    /// respondieron); las consultas parciales no la modifican.
    pub last_complete_at: Option<String>,
    pub services: Vec<ServiceCatalogStatus>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ServiceCacheEntry {
    saved_at: String,
    layers: Vec<ArcgisLayerMeta>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CatalogFile {
    saved_at: String,
    layers: Vec<ArcgisLayerMeta>,
    #[serde(default)]
    services: BTreeMap<String, ServiceCacheEntry>,
    #[serde(default)]
    last_complete_at: Option<String>,
}

impl CatalogFile {
    fn normalized(mut self) -> Self {
        if self.services.is_empty() && !self.layers.is_empty() {
            let mut grouped: BTreeMap<String, Vec<ArcgisLayerMeta>> = BTreeMap::new();
            for layer in &self.layers {
                grouped
                    .entry(layer.service_id.clone())
                    .or_default()
                    .push(layer.clone());
            }
            for (service_id, layers) in grouped {
                let saved_at = layers
                    .iter()
                    .map(|layer| layer.synced_at.as_str())
                    .filter(|value| !value.is_empty())
                    .max()
                    .map(str::to_string)
                    .unwrap_or_else(|| self.saved_at.clone());
                self.services
                    .insert(service_id, ServiceCacheEntry { saved_at, layers });
            }
        }
        for entry in self.services.values_mut() {
            let mut seen = BTreeSet::new();
            entry.layers.retain(|layer| seen.insert(layer.layer_id));
        }
        self
    }
}

pub struct ArcgisClient {
    http: reqwest::blocking::Client,
    cache_path: PathBuf,
    cache: Mutex<Option<(Instant, CatalogOutcome)>>,
    services: Vec<ServiceDef>,
}

impl ArcgisClient {
    pub fn new(data_dir: impl AsRef<Path>) -> Result<Self, ArcgisError> {
        Self::build(data_dir.as_ref(), None, HTTP_TIMEOUT)
    }

    pub fn with_config(
        data_dir: impl AsRef<Path>,
        base_url: Option<&str>,
        timeout: Duration,
    ) -> Result<Self, ArcgisError> {
        Self::build(data_dir.as_ref(), base_url, timeout)
    }

    pub fn with_base_url(data_dir: impl AsRef<Path>, base_url: &str) -> Result<Self, ArcgisError> {
        Self::with_config(data_dir, Some(base_url), HTTP_TIMEOUT)
    }

    fn build(
        data_dir: &Path,
        base_url: Option<&str>,
        timeout: Duration,
    ) -> Result<Self, ArcgisError> {
        let http = reqwest::blocking::Client::builder()
            .timeout(timeout)
            .user_agent("SIGM-Desktop/0.6")
            .build()
            .map_err(|error| ArcgisError::Http(error.to_string()))?;
        let services = SIGM_SERVICES
            .iter()
            .map(|service| {
                let url = match base_url {
                    Some(base) => service
                        .url
                        .strip_prefix(BASE_URL)
                        .map(|suffix| format!("{}{suffix}", base.trim_end_matches('/')))
                        .unwrap_or_else(|| service.url.to_string()),
                    None => service.url.to_string(),
                };
                ServiceDef {
                    id: service.id.to_string(),
                    name: service.name.to_string(),
                    url,
                    group: service.group.to_string(),
                    order: service.order,
                }
            })
            .collect();
        Ok(Self {
            http,
            cache_path: data_dir.join("arcgis-catalog.json"),
            cache: Mutex::new(None),
            services,
        })
    }

    pub fn fetch_catalog(&self, force: bool) -> Vec<ArcgisLayerMeta> {
        self.fetch_catalog_with_status(force).layers
    }

    pub fn fetch_catalog_with_status(&self, force: bool) -> CatalogOutcome {
        if !force
            && let Ok(guard) = self.cache.lock()
            && let Some((at, cached)) = guard.as_ref()
            && at.elapsed() < CATALOG_TTL
        {
            return memory_cache_outcome(cached);
        }

        let synced_at = now_iso();
        let outcomes: Vec<Result<Vec<ArcgisLayerMeta>, ArcgisError>> =
            std::thread::scope(|scope| {
                let handles: Vec<_> = self
                    .services
                    .iter()
                    .map(|service| scope.spawn(|| self.fetch_service(service, &synced_at)))
                    .collect();
                handles
                    .into_iter()
                    .map(|handle| {
                        handle
                            .join()
                            .unwrap_or_else(|_| Err(ArcgisError::Http("hilo abortado".into())))
                    })
                    .collect()
            });

        let existing_cache = self.read_cache();
        let mut services_cache = existing_cache
            .as_ref()
            .map(|file| file.services.clone())
            .unwrap_or_default();
        let mut last_complete_at = existing_cache
            .as_ref()
            .and_then(|file| file.last_complete_at.clone());

        let mut statuses = Vec::with_capacity(self.services.len());
        let mut live_ok = 0usize;
        let mut failed = 0usize;
        let mut cached_services = 0usize;

        for (service, outcome) in self.services.iter().zip(outcomes) {
            match outcome {
                Ok(layers) => {
                    live_ok += 1;
                    let layers = self.order_and_dedup_layers(layers);
                    let layer_count = layers.len();
                    services_cache.insert(
                        service.id.clone(),
                        ServiceCacheEntry {
                            saved_at: synced_at.clone(),
                            layers,
                        },
                    );
                    statuses.push(ServiceCatalogStatus {
                        service_id: service.id.clone(),
                        origin: ServiceOrigin::Live,
                        updated_at: Some(synced_at.clone()),
                        layer_count,
                    });
                }
                Err(_) => {
                    failed += 1;
                    if let Some(entry) = services_cache.get(&service.id) {
                        cached_services += 1;
                        statuses.push(ServiceCatalogStatus {
                            service_id: service.id.clone(),
                            origin: ServiceOrigin::Cache,
                            updated_at: Some(entry.saved_at.clone()),
                            layer_count: entry.layers.len(),
                        });
                    } else {
                        statuses.push(ServiceCatalogStatus {
                            service_id: service.id.clone(),
                            origin: ServiceOrigin::Unavailable,
                            updated_at: None,
                            layer_count: 0,
                        });
                    }
                }
            }
        }

        let total = self.services.len();
        if live_ok == total && failed == 0 {
            last_complete_at = Some(synced_at.clone());
            let layers = self.cached_layers(&services_cache);
            let _ = self.write_catalog(
                &services_cache,
                layers.clone(),
                &synced_at,
                last_complete_at.as_deref(),
            );
            let outcome = CatalogOutcome {
                layers,
                source: CatalogSource::Live,
                state: CatalogState::LiveComplete,
                saved_at: Some(synced_at.clone()),
                failed_services: 0,
                cached_services: 0,
                complete: true,
                last_complete_at,
                services: statuses,
            };
            if let Ok(mut guard) = self.cache.lock() {
                *guard = Some((Instant::now(), outcome.clone()));
            }
            return outcome;
        }

        if live_ok > 0 {
            let layers = self.cached_layers(&services_cache);
            let file_saved_at = existing_cache
                .as_ref()
                .map(|file| file.saved_at.clone())
                .unwrap_or_else(|| synced_at.clone());
            let _ = self.write_catalog(
                &services_cache,
                layers.clone(),
                &file_saved_at,
                last_complete_at.as_deref(),
            );
            let outcome = CatalogOutcome {
                layers,
                source: CatalogSource::Live,
                state: CatalogState::LivePartial,
                saved_at: Some(file_saved_at),
                failed_services: failed,
                cached_services,
                complete: false,
                last_complete_at,
                services: statuses,
            };
            if let Ok(mut guard) = self.cache.lock() {
                *guard = Some((Instant::now(), outcome.clone()));
            }
            return outcome;
        }

        if let Some(cache) = existing_cache {
            let layers = self.cached_layers(&cache.services);
            if !layers.is_empty() {
                let covered = self
                    .services
                    .iter()
                    .filter(|service| cache.services.contains_key(&service.id))
                    .count();
                let state = if covered == total {
                    CatalogState::CacheComplete
                } else {
                    CatalogState::CachePartial
                };
                let mut cache_statuses = Vec::with_capacity(total);
                let mut cached = 0usize;
                for service in &self.services {
                    if let Some(entry) = cache.services.get(&service.id) {
                        cached += 1;
                        cache_statuses.push(ServiceCatalogStatus {
                            service_id: service.id.clone(),
                            origin: ServiceOrigin::Cache,
                            updated_at: Some(entry.saved_at.clone()),
                            layer_count: entry.layers.len(),
                        });
                    } else {
                        cache_statuses.push(ServiceCatalogStatus {
                            service_id: service.id.clone(),
                            origin: ServiceOrigin::Unavailable,
                            updated_at: None,
                            layer_count: 0,
                        });
                    }
                }
                return CatalogOutcome {
                    layers,
                    source: CatalogSource::Cache,
                    state,
                    saved_at: Some(cache.saved_at),
                    failed_services: failed,
                    cached_services: cached,
                    complete: false,
                    last_complete_at: cache.last_complete_at,
                    services: cache_statuses,
                };
            }
        }

        let mut failed_statuses = Vec::with_capacity(total);
        for service in &self.services {
            failed_statuses.push(ServiceCatalogStatus {
                service_id: service.id.clone(),
                origin: ServiceOrigin::Unavailable,
                updated_at: None,
                layer_count: 0,
            });
        }
        CatalogOutcome {
            layers: Vec::new(),
            source: CatalogSource::Live,
            state: CatalogState::Failed,
            saved_at: None,
            failed_services: failed,
            cached_services: 0,
            complete: false,
            last_complete_at,
            services: failed_statuses,
        }
    }

    fn order_and_dedup_layers(&self, mut layers: Vec<ArcgisLayerMeta>) -> Vec<ArcgisLayerMeta> {
        layers.sort_by(|a, b| {
            let order_a = self.service_order(&a.service_id);
            let order_b = self.service_order(&b.service_id);
            order_a
                .cmp(&order_b)
                .then(a.layer_id.cmp(&b.layer_id))
                .then(a.name.cmp(&b.name))
        });
        let mut seen = BTreeSet::new();
        layers.retain(|layer| seen.insert((layer.service_id.clone(), layer.layer_id)));
        layers
    }

    fn cached_layers(
        &self,
        services: &BTreeMap<String, ServiceCacheEntry>,
    ) -> Vec<ArcgisLayerMeta> {
        let mut layers = Vec::new();
        for service in &self.services {
            if let Some(entry) = services.get(&service.id) {
                layers.extend(entry.layers.iter().cloned());
            }
        }
        self.order_and_dedup_layers(layers)
    }

    fn service_order(&self, id: &str) -> u8 {
        self.services
            .iter()
            .find(|service| service.id == id)
            .map(|service| service.order)
            .unwrap_or(99)
    }

    fn fetch_service(
        &self,
        service: &ServiceDef,
        synced_at: &str,
    ) -> Result<Vec<ArcgisLayerMeta>, ArcgisError> {
        let raw: RawService = self.get_json(&format!("{}?f=json", service.url))?;
        if let Some(error) = raw.error {
            return Err(ArcgisError::Json(format!("ArcGIS devolvió error: {error}")));
        }
        let layers = raw
            .layers
            .ok_or_else(|| ArcgisError::Json("respuesta ArcGIS sin campo layers".into()))?;
        let copyright = raw.copyright_text.unwrap_or_default();
        let mut out = Vec::new();

        for layer in layers {
            let is_group = layer
                .sub_layer_ids
                .as_ref()
                .is_some_and(|ids| !ids.is_empty());
            if is_group || layer.layer_type.as_deref() == Some("GroupLayer") {
                continue;
            }
            let Some(geometry) = geometry_from_raw(layer.geometry_type.as_deref()) else {
                continue;
            };
            out.push(ArcgisLayerMeta {
                service_id: service.id.to_string(),
                service_name: service.name.to_string(),
                service_url: service.url.to_string(),
                layer_id: layer.id,
                name: layer.name.unwrap_or_else(|| format!("Capa {}", layer.id)),
                group: service.group.clone(),
                group_label: service_group_label(&service.group).to_string(),
                geometry,
                min_scale: layer.min_scale.unwrap_or(0.0),
                max_scale: layer.max_scale.unwrap_or(0.0),
                visible: layer.default_visibility.unwrap_or(true),
                color: layer
                    .drawing_info
                    .as_ref()
                    .and_then(|info| info.renderer.as_ref())
                    .and_then(color_from_renderer),
                fields: layer
                    .fields
                    .into_iter()
                    .map(|field| {
                        let name = field.name.unwrap_or_default();
                        ArcgisField {
                            alias: field.alias.unwrap_or_else(|| name.clone()),
                            kind: field
                                .kind
                                .unwrap_or_else(|| "esriFieldTypeString".to_string()),
                            name,
                        }
                    })
                    .collect(),
                copyright: copyright.clone(),
                synced_at: synced_at.to_string(),
            });
        }

        Ok(out)
    }

    pub fn identify(&self, services: &[(&str, &str)], params: &IdentifyParams) -> Vec<IdentifyHit> {
        let mut hits = Vec::new();
        for (service_id, service_url) in services {
            let url = build_identify_url(service_url, params);
            let Ok(response) = self.get_json::<RawIdentifyResponse>(&url) else {
                continue;
            };
            for result in response.results.unwrap_or_default() {
                let Some(layer_id) = result.layer_id else {
                    continue;
                };
                hits.push(IdentifyHit {
                    service_id: service_id.to_string(),
                    layer_id,
                    layer_name: result
                        .layer_name
                        .unwrap_or_else(|| format!("Capa {layer_id}")),
                    attributes: result.attributes.unwrap_or(Value::Null),
                });
            }
        }
        hits
    }

    pub fn query_layer_geometry(
        &self,
        service_url: &str,
        layer_id: i64,
        envelope: &Envelope,
        limit: usize,
    ) -> Result<Vec<SnapGeometry>, ArcgisError> {
        let mut url = reqwest::Url::parse(&format!("{service_url}/{layer_id}/query"))
            .map_err(|error| ArcgisError::Http(error.to_string()))?;
        {
            let mut query = url.query_pairs_mut();
            query.append_pair("geometry", &envelope.to_json());
            query.append_pair("geometryType", "esriGeometryEnvelope");
            query.append_pair("inSR", "4326");
            query.append_pair("spatialRel", "esriSpatialRelIntersects");
            query.append_pair("outSR", "4326");
            query.append_pair("outFields", "OBJECTID");
            query.append_pair("returnGeometry", "true");
            query.append_pair("geometryPrecision", "6");
            query.append_pair("resultRecordCount", &limit.to_string());
            query.append_pair("f", "json");
        }

        let response: RawQueryResponse = self.get_json(url.as_str())?;
        let mut out = Vec::new();
        for feature in response.features.unwrap_or_default() {
            let Some(geometry) = feature.geometry else {
                continue;
            };
            if let Some(rings) = geometry.rings.filter(|rings| !rings.is_empty()) {
                out.push(SnapGeometry {
                    layer_id,
                    geometry: json!({"type": "Polygon", "coordinates": rings}),
                });
            } else if let Some(paths) = geometry.paths.filter(|paths| !paths.is_empty()) {
                let geometry = if paths.len() == 1 {
                    json!({"type": "LineString", "coordinates": paths[0]})
                } else {
                    json!({"type": "MultiLineString", "coordinates": paths})
                };
                out.push(SnapGeometry { layer_id, geometry });
            } else if let Some(points) = geometry.points.filter(|points| !points.is_empty()) {
                out.push(SnapGeometry {
                    layer_id,
                    geometry: json!({"type": "MultiPoint", "coordinates": points}),
                });
            } else if let (Some(x), Some(y)) = (geometry.x, geometry.y) {
                out.push(SnapGeometry {
                    layer_id,
                    geometry: json!({"type": "Point", "coordinates": [x, y]}),
                });
            }
        }
        Ok(out)
    }

    fn get_json<T: DeserializeOwned>(&self, url: &str) -> Result<T, ArcgisError> {
        let response = self
            .http
            .get(url)
            .send()
            .map_err(|error| ArcgisError::Http(format!("{error} en {url}")))?;
        if !response.status().is_success() {
            return Err(ArcgisError::Http(format!(
                "HTTP {} en {url}",
                response.status()
            )));
        }
        response
            .json::<T>()
            .map_err(|error| ArcgisError::Json(error.to_string()))
    }

    fn read_cache(&self) -> Option<CatalogFile> {
        let text = std::fs::read_to_string(&self.cache_path).ok()?;
        let file = serde_json::from_str::<CatalogFile>(&text).ok()?;
        Some(file.normalized())
    }

    fn write_catalog(
        &self,
        services: &BTreeMap<String, ServiceCacheEntry>,
        layers: Vec<ArcgisLayerMeta>,
        saved_at: &str,
        last_complete_at: Option<&str>,
    ) -> Option<String> {
        let parent = self.cache_path.parent()?;
        if std::fs::create_dir_all(parent).is_err() {
            return None;
        }
        let file_name = self.cache_path.file_name()?.to_os_string();
        let mut tmp_name = file_name;
        tmp_name.push(".tmp");
        let tmp_path = parent.join(tmp_name);
        let file = CatalogFile {
            saved_at: saved_at.to_string(),
            layers,
            services: services.clone(),
            last_complete_at: last_complete_at.map(str::to_string),
        };
        let Ok(text) = serde_json::to_string(&file) else {
            return None;
        };
        if std::fs::write(&tmp_path, text).is_err() {
            let _ = std::fs::remove_file(&tmp_path);
            return None;
        }
        if std::fs::rename(&tmp_path, &self.cache_path).is_err() {
            let _ = std::fs::remove_file(&tmp_path);
            return None;
        }
        Some(saved_at.to_string())
    }
}

/// Convierte un outcome guardado en memoria en uno servido como caché sin
/// alterar fechas: `saved_at`, `last_complete_at` y `services[].updated_at`
/// ya representan los datos reales guardados, no la hora de la consulta de
/// lectura.
fn memory_cache_outcome(cached: &CatalogOutcome) -> CatalogOutcome {
    let mut outcome = cached.clone();
    outcome.source = CatalogSource::Cache;
    outcome.state = match cached.state {
        CatalogState::LiveComplete | CatalogState::CacheComplete => CatalogState::CacheComplete,
        CatalogState::LivePartial | CatalogState::CachePartial => CatalogState::CachePartial,
        CatalogState::Failed => CatalogState::Failed,
    };
    outcome.complete = false;
    for status in &mut outcome.services {
        if status.origin == ServiceOrigin::Live {
            status.origin = ServiceOrigin::Cache;
        }
    }
    outcome
}

fn geometry_from_raw(raw: Option<&str>) -> Option<ArcgisGeometry> {
    let kind = raw.unwrap_or_default().to_lowercase();
    if kind.contains("polygon") {
        Some(ArcgisGeometry::Polygon)
    } else if kind.contains("line") {
        Some(ArcgisGeometry::Line)
    } else if kind.contains("point") {
        Some(ArcgisGeometry::Point)
    } else {
        None
    }
}

fn color_from_renderer(renderer: &RawRenderer) -> Option<String> {
    let symbol = renderer.symbol.as_ref()?;
    let color = symbol.color.as_ref().or_else(|| {
        symbol
            .outline
            .as_ref()
            .and_then(|outline| outline.color.as_ref())
    })?;
    if color.len() < 3 {
        return None;
    }
    let mut channels = [0u8; 3];
    for (index, value) in color.iter().take(3).enumerate() {
        channels[index] = value.as_f64()?.clamp(0.0, 255.0).round() as u8;
    }
    Some(format!(
        "#{:02x}{:02x}{:02x}",
        channels[0], channels[1], channels[2]
    ))
}

#[derive(Debug, Clone)]
pub struct Envelope {
    pub xmin: f64,
    pub ymin: f64,
    pub xmax: f64,
    pub ymax: f64,
}

impl Envelope {
    pub fn around(lng: f64, lat: f64, delta_deg: f64) -> Self {
        Self {
            xmin: lng - delta_deg,
            ymin: lat - delta_deg,
            xmax: lng + delta_deg,
            ymax: lat + delta_deg,
        }
    }

    pub fn to_json(&self) -> String {
        json!({
            "xmin": self.xmin,
            "ymin": self.ymin,
            "xmax": self.xmax,
            "ymax": self.ymax,
        })
        .to_string()
    }
}

#[derive(Debug, Clone)]
pub struct IdentifyParams {
    pub lng: f64,
    pub lat: f64,
    pub tolerance: f64,
    pub map_extent: [f64; 4],
    pub image_display: [f64; 3],
    pub layer_ids: Option<Vec<i64>>,
}

#[derive(Debug, Deserialize)]
struct RawIdentifyResponse {
    #[serde(default)]
    results: Option<Vec<RawIdentifyResult>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawIdentifyResult {
    #[serde(default)]
    layer_id: Option<i64>,
    #[serde(default)]
    layer_name: Option<String>,
    #[serde(default)]
    attributes: Option<Value>,
}

#[derive(Debug, Default, Deserialize)]
struct RawQueryResponse {
    #[serde(default)]
    features: Option<Vec<RawQueryFeature>>,
}

#[derive(Debug, Default, Deserialize)]
struct RawQueryFeature {
    #[serde(default)]
    geometry: Option<RawQueryGeometry>,
}

#[derive(Debug, Default, Deserialize)]
struct RawQueryGeometry {
    #[serde(default)]
    rings: Option<Vec<Vec<[f64; 2]>>>,
    #[serde(default)]
    paths: Option<Vec<Vec<[f64; 2]>>>,
    #[serde(default)]
    points: Option<Vec<[f64; 2]>>,
    #[serde(default)]
    x: Option<f64>,
    #[serde(default)]
    y: Option<f64>,
}

pub fn fetch_image(url: &str, timeout: Duration) -> Result<Vec<u8>, ArcgisError> {
    let client = reqwest::blocking::Client::builder()
        .timeout(timeout)
        .user_agent("SIGM-Desktop/0.6")
        .build()
        .map_err(|error| ArcgisError::Http(error.to_string()))?;
    let response = client
        .get(url)
        .send()
        .map_err(|error| ArcgisError::Http(error.to_string()))?;
    if !response.status().is_success() {
        return Err(ArcgisError::Http(format!("HTTP {}", response.status())));
    }
    response
        .bytes()
        .map(|bytes| bytes.to_vec())
        .map_err(|error| ArcgisError::Http(error.to_string()))
}

fn export_url(service_url: &str, params: &[(&str, String)]) -> String {
    let Ok(mut url) = reqwest::Url::parse(&format!("{service_url}/export")) else {
        return format!("{service_url}/export");
    };
    {
        let mut query = url.query_pairs_mut();
        for (key, value) in params {
            query.append_pair(key, value);
        }
    }
    url.to_string()
}

fn fill_symbol(fill: [u8; 4], outline: [u8; 4], width: f64, style: &str) -> Value {
    json!({
        "type": "simple",
        "symbol": {
            "type": "esriSFS",
            "style": style,
            "color": fill,
            "outline": {
                "type": "esriSLS",
                "style": "esriSLSSolid",
                "color": outline,
                "width": width,
            },
        },
    })
}

fn symbol_override(service_id: &str, layer_id: i64) -> Option<Value> {
    match (service_id, layer_id) {
        ("Celda", 0) => Some(fill_symbol(
            [255, 192, 203, 38],
            [232, 40, 195, 255],
            1.0,
            "esriSFSSolid",
        )),
        ("Cuadricula", 1) => Some(fill_symbol(
            [0, 0, 0, 0],
            [123, 45, 168, 255],
            1.6,
            "esriSFSNull",
        )),
        ("Cuadricula", 2) => Some(fill_symbol(
            [0, 0, 0, 0],
            [160, 80, 200, 255],
            1.2,
            "esriSFSNull",
        )),
        ("Cuadricula", 3) => Some(fill_symbol(
            [0, 0, 0, 0],
            [190, 120, 220, 255],
            1.0,
            "esriSFSNull",
        )),
        ("Cuadricula", 4) => Some(fill_symbol(
            [0, 0, 0, 0],
            [38, 115, 0, 255],
            1.2,
            "esriSFSNull",
        )),
        ("Cuadricula", 5) => Some(fill_symbol(
            [255, 255, 255, 18],
            [38, 140, 40, 255],
            1.0,
            "esriSFSNull",
        )),
        ("Cuadricula", 6) => Some(fill_symbol(
            [255, 255, 255, 10],
            [60, 160, 60, 255],
            0.8,
            "esriSFSNull",
        )),
        ("Exclusive_Restriction", 1) => Some(fill_symbol(
            [255, 211, 127, 235],
            [255, 190, 90, 255],
            0.8,
            "esriSFSForwardDiagonal",
        )),
        ("Exclusive_Restriction", 2) => Some(fill_symbol(
            [212, 59, 33, 235],
            [190, 40, 20, 255],
            0.8,
            "esriSFSBackwardDiagonal",
        )),
        _ => None,
    }
}

fn bbox_param(bbox: [f64; 4], round: bool) -> String {
    if round {
        bbox.iter()
            .map(|value| format!("{value:.2}"))
            .collect::<Vec<_>>()
            .join(",")
    } else {
        bbox.iter()
            .map(|value| value.to_string())
            .collect::<Vec<_>>()
            .join(",")
    }
}

pub fn build_dynamic_export_url(
    service_id: &str,
    service_url: &str,
    layer_ids: &[i64],
    bbox_3857: [f64; 4],
    width: f64,
    height: f64,
) -> String {
    let dynamic_layers: Vec<Value> = layer_ids
        .iter()
        .map(|&id| {
            let mut layer = json!({
                "id": id,
                "source": {"type": "mapLayer", "mapLayerId": id},
            });
            if let Some(renderer) = symbol_override(service_id, id) {
                layer["drawingInfo"] = json!({"renderer": renderer});
            }
            layer
        })
        .collect();

    let layers = layer_ids
        .iter()
        .map(|id| id.to_string())
        .collect::<Vec<_>>()
        .join(",");

    export_url(
        service_url,
        &[
            ("bbox", bbox_param(bbox_3857, true)),
            ("bboxSR", "3857".to_string()),
            ("imageSR", "3857".to_string()),
            (
                "size",
                format!(
                    "{},{}",
                    (width.round() as i64).clamp(64, 4096),
                    (height.round() as i64).clamp(64, 4096)
                ),
            ),
            ("dpi", "96".to_string()),
            ("format", "png32".to_string()),
            ("transparent", "true".to_string()),
            ("layers", format!("show:{layers}")),
            ("dynamicLayers", Value::Array(dynamic_layers).to_string()),
            ("f", "image".to_string()),
        ],
    )
}

pub fn build_export_url(
    service_url: &str,
    layer_ids: &[i64],
    bbox_3857: [f64; 4],
    width: f64,
    height: f64,
) -> String {
    let layers = layer_ids
        .iter()
        .map(|id| id.to_string())
        .collect::<Vec<_>>()
        .join(",");
    export_url(
        service_url,
        &[
            ("bbox", bbox_param(bbox_3857, false)),
            ("bboxSR", "3857".to_string()),
            ("imageSR", "3857".to_string()),
            (
                "size",
                format!("{},{}", width.round() as i64, height.round() as i64),
            ),
            ("dpi", "96".to_string()),
            ("format", "png32".to_string()),
            ("transparent", "true".to_string()),
            ("layers", format!("show:{layers}")),
            ("f", "image".to_string()),
        ],
    )
}

pub fn build_identify_url(service_url: &str, params: &IdentifyParams) -> String {
    let geometry = json!({
        "x": params.lng,
        "y": params.lat,
        "spatialReference": {"wkid": 4326},
    });
    let Ok(mut url) = reqwest::Url::parse(&format!("{service_url}/identify")) else {
        return format!("{service_url}/identify");
    };
    {
        let mut query = url.query_pairs_mut();
        query.append_pair("geometry", &geometry.to_string());
        query.append_pair("geometryType", "esriGeometryPoint");
        query.append_pair("sr", "4326");
        query.append_pair(
            "tolerance",
            &format!("{}", params.tolerance.max(1.0).round() as i64),
        );
        query.append_pair(
            "mapExtent",
            &params
                .map_extent
                .iter()
                .map(|value| value.to_string())
                .collect::<Vec<_>>()
                .join(","),
        );
        query.append_pair(
            "imageDisplay",
            &params
                .image_display
                .iter()
                .map(|value| value.to_string())
                .collect::<Vec<_>>()
                .join(","),
        );
        query.append_pair("returnGeometry", "false");
        query.append_pair("f", "json");
        if let Some(layer_ids) = &params.layer_ids
            && !layer_ids.is_empty()
        {
            let ids = layer_ids
                .iter()
                .map(|id| id.to_string())
                .collect::<Vec<_>>()
                .join(",");
            query.append_pair("layers", &format!("all:{ids}"));
        }
    }
    url.to_string()
}

pub struct WaybackClient {
    http: reqwest::blocking::Client,
    cache: Mutex<Option<(Instant, Vec<WaybackRelease>)>>,
}

impl WaybackClient {
    pub fn new() -> Result<Self, ArcgisError> {
        let http = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(15))
            .user_agent("SIGM-Desktop/0.6")
            .build()
            .map_err(|error| ArcgisError::Http(error.to_string()))?;
        Ok(Self {
            http,
            cache: Mutex::new(None),
        })
    }

    pub fn releases(&self, force: bool) -> Result<Vec<WaybackRelease>, ArcgisError> {
        if !force
            && let Ok(guard) = self.cache.lock()
            && let Some((at, data)) = guard.as_ref()
            && at.elapsed() < CATALOG_TTL
        {
            return Ok(data.clone());
        }

        let response = self
            .http
            .get(WAYBACK_CONFIG_URL)
            .send()
            .map_err(|error| ArcgisError::Http(error.to_string()))?;
        if !response.status().is_success() {
            return Err(ArcgisError::Http(format!("HTTP {}", response.status())));
        }
        let text = response
            .text()
            .map_err(|error| ArcgisError::Http(error.to_string()))?;
        let releases = parse_wayback_config(&text)?;

        if let Ok(mut guard) = self.cache.lock() {
            *guard = Some((Instant::now(), releases.clone()));
        }
        Ok(releases)
    }
}

fn parse_wayback_config(text: &str) -> Result<Vec<WaybackRelease>, ArcgisError> {
    let map: serde_json::Map<String, Value> =
        serde_json::from_str(text).map_err(|error| ArcgisError::Json(error.to_string()))?;
    let mut releases = Vec::new();

    for (key, item) in map {
        let title = item.get("itemTitle").and_then(Value::as_str).unwrap_or("");
        let Some(date) = parse_date(title) else {
            continue;
        };
        let tile_url = item.get("itemURL").and_then(Value::as_str).unwrap_or("");
        if !tile_url.contains("{level}") {
            continue;
        }
        releases.push(WaybackRelease {
            release_num: key.parse().unwrap_or(0),
            title: title.to_string(),
            date,
            tile_url: tile_url
                .replace("{level}", "{z}")
                .replace("{row}", "{y}")
                .replace("{col}", "{x}"),
        });
    }

    releases.sort_by(|a, b| b.date.cmp(&a.date).then(b.release_num.cmp(&a.release_num)));
    Ok(releases)
}

fn parse_date(title: &str) -> Option<String> {
    let chars: Vec<char> = title.chars().collect();
    if chars.len() < 10 {
        return None;
    }
    for window in chars.windows(10) {
        if window[4] != '-' || window[7] != '-' {
            continue;
        }
        let digits = window[0..4].iter().all(char::is_ascii_digit)
            && window[5..7].iter().all(char::is_ascii_digit)
            && window[8..10].iter().all(char::is_ascii_digit);
        if digits {
            return Some(window.iter().collect());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn with_config_rewrites_service_urls_to_local_base() {
        let dir = std::env::temp_dir().join(format!("sigm-arcgis-base-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let client = ArcgisClient::with_config(
            &dir,
            Some("http://127.0.0.1:9999"),
            Duration::from_millis(200),
        )
        .expect("client");
        assert_eq!(client.services.len(), SIGM_SERVICES.len());
        assert!(
            client
                .services
                .iter()
                .all(|s| s.url.starts_with("http://127.0.0.1:9999/SIGM/"))
        );
        assert_eq!(client.services[0].id, "General_Base");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn services_are_distinct_and_ordered() {
        let mut ids: Vec<_> = SIGM_SERVICES.iter().map(|service| service.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), SIGM_SERVICES.len());
        let mut orders: Vec<_> = SIGM_SERVICES.iter().map(|service| service.order).collect();
        orders.sort_unstable();
        orders.dedup();
        assert_eq!(orders.len(), SIGM_SERVICES.len());
    }

    #[test]
    fn export_urls_carry_layers_and_bbox() {
        let url = build_export_url(
            "https://example.com/MapServer",
            &[1, 2],
            [-74.2, 4.5, -74.0, 4.7],
            800.0,
            600.0,
        );
        assert!(url.contains("layers=show%3A1%2C2"), "{url}");
        assert!(url.contains("size=800%2C600"), "{url}");
        assert!(url.contains("f=image"), "{url}");
    }

    #[test]
    fn dynamic_export_includes_overrides() {
        let url = build_dynamic_export_url(
            "Cuadricula",
            "https://example.com/MapServer",
            &[1, 2],
            [-74.2, 4.5, -74.0, 4.7],
            400.0,
            300.0,
        );
        assert!(url.contains("dynamicLayers="), "{url}");
        assert!(url.contains("size=400%2C300"), "{url}");
        let decoded = reqwest::Url::parse(&url)
            .unwrap()
            .query_pairs()
            .find(|(key, _)| key == "dynamicLayers")
            .map(|(_, value)| value.into_owned())
            .expect("dynamicLayers");
        let layers: Value = serde_json::from_str(&decoded).unwrap();
        assert_eq!(layers.as_array().unwrap().len(), 2);
        assert_eq!(layers[0]["drawingInfo"]["renderer"]["type"], "simple");
    }

    #[test]
    fn identify_url_uses_wgs84_point() {
        let url = build_identify_url(
            "https://example.com/MapServer",
            &IdentifyParams {
                lng: -74.08,
                lat: 4.6,
                tolerance: 3.4,
                map_extent: [-75.0, 4.0, -73.0, 5.0],
                image_display: [1280.0, 800.0, 96.0],
                layer_ids: Some(vec![0, 3]),
            },
        );
        assert!(url.contains("geometryType=esriGeometryPoint"), "{url}");
        assert!(url.contains("tolerance=3"), "{url}");
        assert!(url.contains("layers=all%3A0%2C3"), "{url}");
    }

    #[test]
    fn wayback_config_sorts_and_rewrites_placeholders() {
        let text = r#"{
            "100": {"itemTitle": "World Imagery (Wayback 2014-02-20)", "itemURL": "https://a/{level}/{row}/{col}"},
            "200": {"itemTitle": "World Imagery (Wayback 2023-06-01)", "itemURL": "https://b/{level}/{row}/{col}"},
            "300": {"itemTitle": "Sin fecha", "itemURL": "https://c/{level}/{row}/{col}"}
        }"#;
        let releases = parse_wayback_config(text).expect("config");
        assert_eq!(releases.len(), 2);
        assert_eq!(releases[0].date, "2023-06-01");
        assert_eq!(releases[0].tile_url, "https://b/{z}/{y}/{x}");
        assert_eq!(releases[1].release_num, 100);
    }

    #[test]
    fn date_parser_finds_first_iso_date() {
        assert_eq!(
            parse_date("World Imagery (Wayback 2019-11-13)"),
            Some("2019-11-13".to_string())
        );
        assert_eq!(parse_date("sin fecha"), None);
    }

    #[test]
    fn catalog_cache_roundtrip_is_atomic_and_reports_saved_at() {
        let dir = std::env::temp_dir().join(format!("sigm-arcgis-cache-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let client = ArcgisClient::new(&dir).expect("client");
        let layers = vec![ArcgisLayerMeta {
            service_id: "General_Base".into(),
            service_name: "General_Base".into(),
            service_url: "http://127.0.0.1/MapServer".into(),
            layer_id: 1,
            name: "Capa prueba".into(),
            group: "general".into(),
            group_label: "General".into(),
            geometry: ArcgisGeometry::Polygon,
            min_scale: 0.0,
            max_scale: 0.0,
            visible: true,
            color: None,
            fields: vec![],
            copyright: String::new(),
            synced_at: "2026-12-26T10:00:00Z".into(),
        }];
        let mut services = BTreeMap::new();
        services.insert(
            "General_Base".to_string(),
            ServiceCacheEntry {
                saved_at: "2026-12-26T10:00:00Z".into(),
                layers: layers.clone(),
            },
        );
        let saved = client.write_catalog(
            &services,
            layers.clone(),
            "2026-12-26T10:00:00Z",
            Some("2026-12-26T10:00:00Z"),
        );
        assert_eq!(saved.as_deref(), Some("2026-12-26T10:00:00Z"));
        assert!(dir.join("arcgis-catalog.json").exists());
        assert!(!dir.join("arcgis-catalog.json.tmp").exists());
        let cached = client.read_cache().expect("cache");
        assert_eq!(cached.layers.len(), 1);
        assert_eq!(cached.saved_at, "2026-12-26T10:00:00Z");
        assert!(!cached.saved_at.is_empty());
        assert_eq!(
            cached.services["General_Base"].saved_at,
            "2026-12-26T10:00:00Z"
        );
        let raw_json: Value = serde_json::from_str(
            &std::fs::read_to_string(dir.join("arcgis-catalog.json")).expect("leer catalogo"),
        )
        .expect("json catalogo");
        assert_eq!(raw_json["saved_at"], "2026-12-26T10:00:00Z");
        assert_eq!(raw_json["last_complete_at"], "2026-12-26T10:00:00Z");
        std::fs::write(dir.join("arcgis-catalog.json"), "roto").expect("corrupt");
        assert!(client.read_cache().is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn color_from_esri_renderer() {
        let renderer: RawRenderer = serde_json::from_value(json!({
            "symbol": {"color": [232.0, 40.0, 195.0, 255]}
        }))
        .unwrap();
        assert_eq!(color_from_renderer(&renderer).as_deref(), Some("#e828c3"));
    }

    #[test]
    #[ignore = "live ArcGIS"]
    fn live_catalog_and_export() {
        let dir = std::env::temp_dir().join(format!("sigm-arcgis-{}", std::process::id()));
        let client = ArcgisClient::new(&dir).expect("cliente");
        let catalog = client.fetch_catalog(true);
        println!("capas de contexto={}", catalog.len());
        assert!(!catalog.is_empty(), "catálogo vacío");

        let Some(meta) = catalog
            .iter()
            .find(|meta| meta.geometry == ArcgisGeometry::Polygon)
        else {
            println!("sin capas de polígonos; nada que exportar");
            let _ = std::fs::remove_dir_all(&dir);
            return;
        };

        let (cx, cy) = sigm_core::geodesy::to_mercator(4.6, -74.08);
        let half = 5_000.0;
        let url = build_dynamic_export_url(
            &meta.service_id,
            &meta.service_url,
            &[meta.layer_id],
            [cx - half, cy - half, cx + half, cy + half],
            512.0,
            512.0,
        );
        let bytes = fetch_image(&url, Duration::from_secs(30)).expect("export");
        println!(
            "export capa {} ({}) → {} bytes",
            meta.layer_id,
            meta.service_id,
            bytes.len()
        );
        assert!(bytes.starts_with(&[0x89, b'P', b'N', b'G']), "no es PNG");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
