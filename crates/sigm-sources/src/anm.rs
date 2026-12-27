use std::collections::HashMap;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sigm_core::geodesy::Bbox;

pub const BASE_URL: &str = "https://annamineria.anm.gov.co/annageo/rest/services";
pub const PAGE_SIZE: usize = 2000;
pub const SIMPLIFY: &str = "0.0004";
const RETRIES: usize = 4;
const TIMEOUT_SECS: u64 = 120;
const RETRY_BACKOFF_MS: u64 = 1500;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GeometryKind {
    Point,
    Polygon,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnmLayerDef {
    pub id: &'static str,
    pub source_id: u8,
    pub name: &'static str,
    pub service: &'static str,
    pub layer_id: u32,
    pub geometry: GeometryKind,
    pub color: &'static str,
    pub description: &'static str,
    pub simplify: Option<&'static str>,
    pub z_index: i32,
    pub min_zoom: u8,
}

pub const ANM_LAYERS: [AnmLayerDef; 10] = [
    AnmLayerDef {
        id: "titulo-vigente",
        source_id: 1,
        name: "Título vigente",
        service: "SIGM/TenureLayers",
        layer_id: 4,
        geometry: GeometryKind::Polygon,
        color: "#e8a33d",
        description: "Títulos mineros vigentes con expediente, modalidad, minerales y titulares.",
        simplify: Some("0.0004"),
        z_index: 50,
        min_zoom: 0,
    },
    AnmLayerDef {
        id: "solicitud-vigente",
        source_id: 2,
        name: "Solicitud vigente",
        service: "SIGM/TenureLayers",
        layer_id: 3,
        geometry: GeometryKind::Polygon,
        color: "#38bdf8",
        description: "Solicitudes de título vigentes radicadas ante la ANM.",
        simplify: Some("0.0004"),
        z_index: 51,
        min_zoom: 0,
    },
    AnmLayerDef {
        id: "subcontrato",
        source_id: 3,
        name: "Subcontrato",
        service: "SIGM/TenureLayers",
        layer_id: 2,
        geometry: GeometryKind::Polygon,
        color: "#c084fc",
        description: "Subcontratos mineros registrados.",
        simplify: Some("0.0004"),
        z_index: 52,
        min_zoom: 0,
    },
    AnmLayerDef {
        id: "frentes-are",
        source_id: 4,
        name: "Frentes ARE",
        service: "SIGM/TenureLayers",
        layer_id: 1,
        geometry: GeometryKind::Point,
        color: "#5fd39a",
        description: "Frentes de explotación en Áreas de Reserva Especial.",
        simplify: None,
        z_index: 60,
        min_zoom: 0,
    },
    AnmLayerDef {
        id: "solicitud-original",
        source_id: 5,
        name: "Solicitud original",
        service: "SIGM/TenureLayers",
        layer_id: 5,
        geometry: GeometryKind::Polygon,
        color: "#60a5fa",
        description: "Solicitudes originales radicadas ante la ANM (10.175 registros).",
        simplify: Some("0.0004"),
        z_index: 53,
        min_zoom: 0,
    },
    AnmLayerDef {
        id: "mapa-tierras",
        source_id: 6,
        name: "Mapa de Tierras",
        service: "SIGM/General_Base",
        layer_id: 24,
        geometry: GeometryKind::Polygon,
        color: "#f59e0b",
        description: "Áreas de contratos de tierras (ANH) con operador, estado y área.",
        simplify: Some("0.0004"),
        z_index: 30,
        min_zoom: 0,
    },
    AnmLayerDef {
        id: "aem",
        source_id: 7,
        name: "AEM",
        service: "SIGM/General_Base",
        layer_id: 33,
        geometry: GeometryKind::Polygon,
        color: "#eab308",
        description: "Áreas Estratégicas Mineras delimitadas por la ANM.",
        simplify: Some("0.0002"),
        z_index: 40,
        min_zoom: 0,
    },
    AnmLayerDef {
        id: "departamento",
        source_id: 8,
        name: "Departamento",
        service: "SIGM/General_Base",
        layer_id: 121,
        geometry: GeometryKind::Polygon,
        color: "#94a3b8",
        description: "Límites departamentales (IGAC, 33 registros).",
        simplify: Some("0.0001"),
        z_index: 10,
        min_zoom: 0,
    },
    AnmLayerDef {
        id: "municipio",
        source_id: 9,
        name: "Municipio",
        service: "SIGM/General_Base",
        layer_id: 122,
        geometry: GeometryKind::Polygon,
        color: "#cbd5e1",
        description: "Límites municipales (IGAC, 1.121 registros).",
        simplify: Some("0.0002"),
        z_index: 11,
        min_zoom: 5,
    },
    AnmLayerDef {
        id: "vereda",
        source_id: 10,
        name: "Vereda",
        service: "SIGM/General_Base",
        layer_id: 123,
        geometry: GeometryKind::Polygon,
        color: "#e2e8f0",
        description: "Límites veredales (IGAC/PBOT, 32.130 registros).",
        simplify: Some("0.0005"),
        z_index: 12,
        min_zoom: 9,
    },
];

pub fn layer_def(id: &str) -> Option<&'static AnmLayerDef> {
    ANM_LAYERS.iter().find(|layer| layer.id == id)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnmProgress {
    pub layer_id: String,
    pub phase: Phase,
    pub fetched: usize,
    pub total: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    Start,
    Fetching,
    Saving,
    Done,
    Error,
}

#[derive(Debug, thiserror::Error)]
pub enum AnmError {
    #[error("ANM: {0}")]
    Http(String),
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
    #[error("respuesta incompleta: se esperaban {expected} registros y llegaron {received}")]
    Incomplete { expected: usize, received: usize },
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GeoCollection {
    #[serde(rename = "type", default)]
    pub kind: String,
    #[serde(default)]
    pub features: Vec<GeoFeature>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GeoFeature {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub geometry: Option<Value>,
    #[serde(default)]
    pub properties: Option<Map<String, Value>>,
}

impl GeoFeature {
    pub fn props(&self) -> &Map<String, Value> {
        static EMPTY: std::sync::OnceLock<Map<String, Value>> = std::sync::OnceLock::new();
        self.properties
            .as_ref()
            .unwrap_or_else(|| EMPTY.get_or_init(Map::new))
    }
}

#[derive(Debug, Clone, Default)]
pub struct DpaNames {
    departments: HashMap<String, String>,
    municipalities: HashMap<String, String>,
}

impl DpaNames {
    pub fn remember(&mut self, layer_id: &str, collection: &GeoCollection) {
        let (target, key) = match layer_id {
            "departamento" => (&mut self.departments, "COD_DPTO"),
            "municipio" => (&mut self.municipalities, "COD_MPIO"),
            _ => return,
        };
        for feature in &collection.features {
            let props = feature.props();
            let code = text(props.get(key));
            let name = text(props.get("NOMBRE"));
            if !code.is_empty() && !name.is_empty() {
                target.insert(code, name);
            }
        }
    }

    pub fn department(&self, code: &str) -> Option<&str> {
        self.departments.get(code).map(String::as_str)
    }

    pub fn municipality(&self, code: &str) -> Option<&str> {
        self.municipalities.get(code).map(String::as_str)
    }
}

pub struct AnmClient {
    client: reqwest::blocking::Client,
    base_url: String,
    retries: usize,
    retry_backoff: Duration,
}

impl AnmClient {
    pub fn new() -> Result<Self, AnmError> {
        Self::with_options(
            BASE_URL,
            Duration::from_secs(TIMEOUT_SECS),
            RETRIES,
            Duration::from_millis(RETRY_BACKOFF_MS),
        )
    }

    pub fn with_options(
        base_url: impl Into<String>,
        timeout: Duration,
        retries: usize,
        retry_backoff: Duration,
    ) -> Result<Self, AnmError> {
        let client = reqwest::blocking::Client::builder()
            .timeout(timeout)
            .user_agent("SIGM-Desktop/0.6")
            .build()
            .map_err(|e| AnmError::Http(e.to_string()))?;
        Ok(Self {
            client,
            base_url: base_url.into(),
            retries: retries.max(1),
            retry_backoff,
        })
    }

    pub fn with_base_url(base_url: impl Into<String>) -> Result<Self, AnmError> {
        Self::with_options(
            base_url,
            Duration::from_secs(TIMEOUT_SECS),
            RETRIES,
            Duration::from_millis(RETRY_BACKOFF_MS),
        )
    }

    fn query_url(
        &self,
        def: &AnmLayerDef,
        offset: usize,
        count: usize,
        with_geometry: bool,
    ) -> Result<reqwest::Url, AnmError> {
        let raw = format!(
            "{}/{}/MapServer/{}/query",
            self.base_url, def.service, def.layer_id
        );
        let mut url = reqwest::Url::parse(&raw).map_err(|e| AnmError::Http(e.to_string()))?;
        {
            let mut query = url.query_pairs_mut();
            query.append_pair("where", "1=1");
            query.append_pair("outFields", "*");
            query.append_pair("outSR", "4326");
            query.append_pair("f", "geojson");
            if with_geometry {
                query.append_pair("resultOffset", &offset.to_string());
                query.append_pair("resultRecordCount", &count.to_string());
                query.append_pair("orderByFields", "OBJECTID ASC");
                if def.geometry != GeometryKind::Point {
                    query.append_pair("maxAllowableOffset", def.simplify.unwrap_or(SIMPLIFY));
                    query.append_pair("geometryPrecision", "6");
                }
            } else {
                query.append_pair("returnGeometry", "false");
                query.append_pair("returnCountOnly", "true");
            }
        }
        Ok(url)
    }

    fn get_json<T: serde::de::DeserializeOwned>(&self, url: reqwest::Url) -> Result<T, AnmError> {
        let mut last = String::from("sin intentos");
        for attempt in 1..=self.retries {
            match self.client.get(url.clone()).send() {
                Ok(response) if !response.status().is_success() => {
                    last = format!("HTTP {}", response.status());
                }
                Ok(response) => match response.json::<T>() {
                    Ok(value) => return Ok(value),
                    Err(error) => last = format!("json: {error}"),
                },
                Err(error) => last = error.to_string(),
            }
            if attempt < self.retries && !self.retry_backoff.is_zero() {
                std::thread::sleep(self.retry_backoff * attempt as u32);
            }
        }
        Err(AnmError::Http(last))
    }

    pub fn count_layer(&self, def: &AnmLayerDef) -> Result<usize, AnmError> {
        #[derive(Deserialize)]
        struct CountOnly {
            #[serde(default)]
            count: Option<u64>,
        }
        let json: CountOnly = self.get_json(self.query_url(def, 0, 0, false)?)?;
        Ok(json.count.unwrap_or(0) as usize)
    }

    pub fn fetch_layer(
        &self,
        def: &AnmLayerDef,
        mut on_progress: impl FnMut(AnmProgress),
    ) -> Result<GeoCollection, AnmError> {
        let total = self.count_layer(def)?;
        let mut features = Vec::with_capacity(total.min(200_000));
        let mut offset = 0usize;

        on_progress(AnmProgress {
            layer_id: def.id.to_string(),
            phase: Phase::Fetching,
            fetched: 0,
            total,
            message: None,
        });

        while offset < total {
            let page: GeoCollection =
                self.get_json(self.query_url(def, offset, PAGE_SIZE, true)?)?;
            let batch = page.features;
            if batch.is_empty() {
                break;
            }
            let received = batch.len();
            features.extend(batch);
            offset += received;
            on_progress(AnmProgress {
                layer_id: def.id.to_string(),
                phase: Phase::Fetching,
                fetched: features.len(),
                total,
                message: None,
            });
            if received < PAGE_SIZE {
                break;
            }
        }

        if offset < total {
            return Err(AnmError::Incomplete {
                expected: total,
                received: features.len(),
            });
        }

        Ok(GeoCollection {
            kind: "FeatureCollection".into(),
            features,
        })
    }
}

pub fn geometry_bbox(geometry: Option<&Value>) -> Option<Bbox> {
    let coords = geometry?.get("coordinates")?;
    let mut bbox: Option<Bbox> = None;
    walk_coords(coords, &mut bbox);
    bbox
}

fn walk_coords(value: &Value, bbox: &mut Option<Bbox>) {
    let Some(items) = value.as_array() else {
        return;
    };
    if items.len() >= 2 {
        if let (Some(lng), Some(lat)) = (items[0].as_f64(), items[1].as_f64()) {
            *bbox = Some(match *bbox {
                None => Bbox::new(lng, lat, lng, lat),
                Some(current) => Bbox::new(
                    current.min_lng.min(lng),
                    current.min_lat.min(lat),
                    current.max_lng.max(lng),
                    current.max_lat.max(lat),
                ),
            });
            return;
        }
    }
    for item in items {
        walk_coords(item, bbox);
    }
}

pub fn geometry_centroid(geometry: Option<&Value>) -> Option<(f64, f64)> {
    let bbox = geometry_bbox(geometry)?;
    let center = bbox.center();
    Some((center.lng, center.lat))
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AnmFields {
    pub nombre: String,
    pub expediente: String,
    pub modalidad: String,
    pub estado: String,
    pub clasificacion: String,
    pub etapa: String,
    pub minerales: String,
    pub titulares: String,
    pub municipios: String,
    pub departamentos: String,
    pub area_ha: Option<f64>,
    pub fecha: Option<String>,
}

impl AnmFields {
    pub fn search_text(&self) -> String {
        let mut parts: Vec<&str> = Vec::with_capacity(11);
        for value in [
            &self.nombre,
            &self.expediente,
            &self.modalidad,
            &self.estado,
            &self.clasificacion,
            &self.etapa,
            &self.minerales,
            &self.titulares,
            &self.municipios,
            &self.departamentos,
        ] {
            if !value.is_empty() {
                parts.push(value);
            }
        }
        if let Some(fecha) = &self.fecha {
            parts.push(fecha);
        }
        parts.join(" ")
    }

    pub fn to_value(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

pub fn fields_for(def: &AnmLayerDef, props: &Map<String, Value>, dpa: &DpaNames) -> AnmFields {
    match def.id {
        "solicitud-original" => {
            let expediente = text(first(props, &["COD_EXPEDIENTE", "CODIGO_OBJETO"]));
            AnmFields {
                nombre: expediente.clone(),
                expediente,
                modalidad: "Solicitud original".into(),
                estado: "Solicitud original".into(),
                area_ha: number(props.get("AREA_HA")),
                fecha: epoch_to_iso(props.get("FECHAACTUALIZACION")),
                ..AnmFields::default()
            }
        }
        "mapa-tierras" => AnmFields {
            nombre: non_empty(text(props.get("AREA_NOMBR")))
                .or_else(|| non_empty(text(first(props, &["NUM_CONTRATO", "ID_CONTRATO"]))))
                .unwrap_or_else(|| text(props.get("ID"))),
            expediente: text(first(props, &["NUM_CONTRATO", "ID_CONTRATO", "ID"])),
            modalidad: "Mapa de Tierras".into(),
            estado: text(first(props, &["LEYENDA_WM", "ESTADO_AREA"])),
            clasificacion: text(first(props, &["CLASIF_AREA", "TIPO_CONTRATO"])),
            titulares: text(props.get("OPERADOR")),
            area_ha: number(props.get("AREA_HA")),
            fecha: epoch_to_iso(first(props, &["FECHAACTUALIZA", "FECHAACTUALIZACION"])),
            ..AnmFields::default()
        },
        "aem" => AnmFields {
            nombre: non_empty(text(props.get("NOMBRE")))
                .unwrap_or_else(|| format!("AEM {}", text(props.get("ID")))),
            expediente: text(first(props, &["ID", "CODIGO_OBJETO"])),
            modalidad: "Área Estratégica Minera".into(),
            estado: "AEM".into(),
            titulares: "Agencia Nacional de Minería".into(),
            area_ha: number(props.get("AREA_HA")),
            fecha: epoch_to_iso(props.get("FECHAPRESENTACION")),
            ..AnmFields::default()
        },
        "departamento" | "municipio" | "vereda" => {
            let is_municipio = def.id == "municipio";
            let is_vereda = def.id == "vereda";
            let dept_code = text(props.get("COD_DPTO"));
            let muni_code = text(props.get("COD_MPIO"));
            AnmFields {
                nombre: text(props.get("NOMBRE")),
                expediente: if is_vereda {
                    text(first(props, &["ID", "CODIGO_OBJETO"]))
                } else {
                    text(first(props, &["COD_MPIO", "COD_DPTO", "ID"]))
                },
                modalidad: "DPA".into(),
                estado: "DPA".into(),
                clasificacion: text(props.get("CATEGORIA")),
                municipios: if is_municipio {
                    text(props.get("NOMBRE"))
                } else if is_vereda {
                    dpa.municipality(&muni_code)
                        .map(str::to_string)
                        .unwrap_or(muni_code.clone())
                } else {
                    String::new()
                },
                departamentos: dpa
                    .department(&dept_code)
                    .map(str::to_string)
                    .unwrap_or(dept_code),
                fecha: epoch_to_iso(props.get("FECHAACTUALIZACION")),
                ..AnmFields::default()
            }
        }
        _ => tenure_fields(props),
    }
}

fn tenure_fields(props: &Map<String, Value>) -> AnmFields {
    let expediente = {
        let direct = text(first(props, &["CODIGO_EXPEDIENTE", "EXPEDIENTE"]));
        if !direct.is_empty() {
            direct
        } else {
            let are = text(props.get("SPECIAL_RESERVE_AREA_ID"));
            if are.is_empty() {
                String::new()
            } else {
                format!("ARE-{are}")
            }
        }
    };
    let titular = text(first(props, &["SOLICITANTES_O_TITULARES", "TITULARES"]));
    let estado = {
        let direct = text(first(props, &["TITULO_ESTADO", "ESTADO"]));
        if !direct.is_empty() {
            direct
        } else if !text(props.get("SPECIAL_RESERVE_AREA_ID")).is_empty() {
            "Frente ARE".into()
        } else {
            String::new()
        }
    };
    let titulares = if !titular.is_empty() {
        titular.clone()
    } else {
        let client = text(props.get("CLIENT_ID"));
        if client.is_empty() {
            String::new()
        } else {
            format!("Cliente {client}")
        }
    };
    AnmFields {
        nombre: non_empty(titular).unwrap_or_else(|| expediente.clone()),
        expediente,
        modalidad: text(props.get("MODALIDAD")),
        estado,
        clasificacion: text(props.get("CLASIFICACION_MINERIA")),
        etapa: text(props.get("ETAPA")),
        minerales: text(props.get("MINERALES")),
        titulares,
        municipios: text(props.get("MUNICIPIOS")),
        departamentos: text(props.get("DEPARTAMENTOS")),
        area_ha: number(props.get("AREA_HA")),
        fecha: epoch_to_iso(first(props, &["FECHA_DE_EXPEDICION", "FECHA_DE_SOLICITUD"])),
    }
}

fn first<'a>(props: &'a Map<String, Value>, keys: &[&str]) -> Option<&'a Value> {
    keys.iter()
        .filter_map(|key| props.get(*key))
        .find(|value| !value.is_null())
}

fn text(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(raw)) => raw.clone(),
        Some(Value::Number(number)) => number.to_string(),
        Some(Value::Bool(flag)) => flag.to_string(),
        Some(other) => other.to_string(),
    }
}

fn non_empty(value: String) -> Option<String> {
    if value.is_empty() { None } else { Some(value) }
}

fn number(value: Option<&Value>) -> Option<f64> {
    let raw = value?;
    if raw.is_null() {
        return None;
    }
    if let Some(number) = raw.as_f64() {
        return Some(number);
    }
    let parsed: f64 = raw.as_str()?.trim().parse().ok()?;
    parsed.is_finite().then_some(parsed)
}

fn epoch_to_iso(value: Option<&Value>) -> Option<String> {
    let millis = number(value)? as i64;
    Some(sigm_core::time::unix_millis_to_iso(millis))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_with_options_applies_overrides() {
        let client = AnmClient::with_options(
            "http://127.0.0.1:1",
            Duration::from_millis(150),
            2,
            Duration::ZERO,
        )
        .expect("cliente");
        assert_eq!(client.base_url, "http://127.0.0.1:1");
        assert_eq!(client.retries, 2);
        assert!(client.retry_backoff.is_zero());
    }

    #[test]
    fn incomplete_error_message_is_clear() {
        let error = AnmError::Incomplete {
            expected: 5,
            received: 2,
        };
        assert!(error.to_string().contains("5"));
        assert!(error.to_string().contains("2"));
    }

    #[test]
    fn layer_defs_are_unique() {
        let mut ids: Vec<&str> = ANM_LAYERS.iter().map(|l| l.id).collect();
        ids.sort_unstable();
        let count = ids.len();
        ids.dedup();
        assert_eq!(ids.len(), count);
        assert_eq!(layer_def("titulo-vigente").map(|l| l.layer_id), Some(4));
        assert!(layer_def("nope").is_none());
    }

    #[test]
    fn polygon_bbox_and_centroid() {
        let geom = serde_json::json!({
            "type": "Polygon",
            "coordinates": [[[-74.2, 4.5], [-74.0, 4.5], [-74.0, 4.7], [-74.2, 4.7], [-74.2, 4.5]]]
        });
        let bbox = geometry_bbox(Some(&geom)).unwrap();
        assert_eq!(bbox, Bbox::new(-74.2, 4.5, -74.0, 4.7));
        let (lng, lat) = geometry_centroid(Some(&geom)).unwrap();
        assert!((lng + 74.1).abs() < 1e-9);
        assert!((lat - 4.6).abs() < 1e-9);
        assert!(geometry_bbox(None).is_none());
    }

    #[test]
    fn point_bbox() {
        let geom = serde_json::json!({"type": "Point", "coordinates": [-73.1, 3.9]});
        let bbox = geometry_bbox(Some(&geom)).unwrap();
        assert_eq!(bbox, Bbox::new(-73.1, 3.9, -73.1, 3.9));
    }

    #[test]
    fn tenure_fields_fallbacks() {
        let def = layer_def("titulo-vigente").unwrap();
        let props = serde_json::json!({
            "CODIGO_EXPEDIENTE": "ABC-123",
            "SOLICITANTES_O_TITULARES": "Minera Sur",
            "MODALIDAD": "Contrato de concesión",
            "AREA_HA": "1500.5",
            "FECHA_DE_EXPEDICION": 1_700_000_000_000_i64
        });
        let fields = fields_for(def, props.as_object().unwrap(), &DpaNames::default());
        assert_eq!(fields.nombre, "Minera Sur");
        assert_eq!(fields.expediente, "ABC-123");
        assert_eq!(fields.area_ha, Some(1500.5));
        assert_eq!(fields.fecha.as_deref(), Some("2023-11-14"));
        assert!(fields.search_text().contains("Minera Sur"));
    }

    #[test]
    fn dpa_names_resolve_municipality() {
        let def = layer_def("vereda").unwrap();
        let mut dpa = DpaNames::default();
        let collection = GeoCollection {
            kind: "FeatureCollection".into(),
            features: vec![GeoFeature {
                id: None,
                geometry: None,
                properties: Some(
                    serde_json::json!({"COD_MPIO": "05001", "NOMBRE": "Medellín"})
                        .as_object()
                        .unwrap()
                        .clone(),
                ),
            }],
        };
        dpa.remember("municipio", &collection);
        let props =
            serde_json::json!({"NOMBRE": "Vereda Alta", "COD_MPIO": "05001", "COD_DPTO": "05"});
        let fields = fields_for(def, props.as_object().unwrap(), &dpa);
        assert_eq!(fields.municipios, "Medellín");
        assert_eq!(fields.departamentos, "05");
    }

    #[test]
    fn epoch_to_iso_handles_invalid() {
        assert_eq!(epoch_to_iso(None), None);
        assert_eq!(epoch_to_iso(Some(&Value::String("nope".into()))), None);
        assert_eq!(
            epoch_to_iso(Some(&Value::from(0))).as_deref(),
            Some("1970-01-01")
        );
    }

    #[test]
    #[ignore = "live ANM API"]
    fn live_count_departments() {
        let client = AnmClient::new().expect("client");
        let def = layer_def("departamento").expect("def");
        let count = client.count_layer(def).expect("count");
        assert_eq!(count, 33);
    }
}
