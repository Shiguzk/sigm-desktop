//! Motor de ajuste (snap) para herramientas de medición, dibujo y captura.
//!
//! Combina geometrías locales (capas ANM cargadas, dibujos, mediciones y
//! coordenadas capturadas) con geometrías en línea de capas de contexto ANM
//! (cuadrícula, celdas, áreas excluibles, etc.) obtenidas mediante ArcGIS REST.

use std::collections::BTreeSet;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use eframe::egui;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sigm_core::geodesy::LatLng;
use sigm_sources::arcgis::{ArcgisClient, ArcgisLayerMeta, Envelope};
use walkers::{Projector, lon_lat};

use crate::features::LoadedFeature;
use crate::tools::{Kind, Tools};

pub const USER_DRAW_KEY: &str = "user:draw";
pub const USER_MEASURE_KEY: &str = "user:measure";
pub const USER_COORDS_KEY: &str = "user:coords";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum SnapMode {
    Vertex,
    Edge,
    #[default]
    Both,
}

impl SnapMode {
    pub fn label(self) -> &'static str {
        match self {
            SnapMode::Vertex => "Vértice",
            SnapMode::Edge => "Borde",
            SnapMode::Both => "Ambos",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SnapConfig {
    pub enabled: bool,
    pub mode: SnapMode,
    pub tolerance_px: f32,
    pub layers: BTreeSet<String>,
    /// Si es true, ajusta sobre todas las capas seleccionables sin filtrar.
    pub all_layers: bool,
}

impl Default for SnapConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            mode: SnapMode::Both,
            tolerance_px: 14.0,
            layers: BTreeSet::new(),
            all_layers: true,
        }
    }
}

impl SnapConfig {
    pub fn allows(&self, key: &str) -> bool {
        self.all_layers || self.layers.contains(key)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnapKind {
    Vertex,
    Edge,
    Point,
}

impl SnapKind {
    pub fn label(self) -> &'static str {
        match self {
            SnapKind::Vertex => "Vértice",
            SnapKind::Edge => "Borde",
            SnapKind::Point => "Punto",
        }
    }
}

#[derive(Debug, Clone)]
pub struct SnapHit {
    pub point: LatLng,
    pub screen: egui::Pos2,
    pub dist_px: f32,
    pub kind: SnapKind,
    pub layer_label: String,
}

#[derive(Debug, Clone)]
pub struct RemoteSnapGeom {
    pub key: String,
    pub label: String,
    pub polylines: Vec<Vec<[f64; 2]>>,
    pub points: Vec<[f64; 2]>,
}

struct RemoteJob {
    geoms: Vec<RemoteSnapGeom>,
}

pub struct RemoteSnapCache {
    pub geoms: Vec<RemoteSnapGeom>,
    pub loading: bool,
    rx: Option<Receiver<RemoteJob>>,
    last_key: Option<(i64, i64, i64, Vec<String>)>,
    last_fetch: Instant,
    data_dir: std::path::PathBuf,
}

impl RemoteSnapCache {
    pub fn new(data_dir: std::path::PathBuf) -> Self {
        Self {
            geoms: Vec::new(),
            loading: false,
            rx: None,
            last_key: None,
            last_fetch: Instant::now() - Duration::from_secs(60),
            data_dir,
        }
    }

    pub fn poll(&mut self) {
        let Some(rx) = &self.rx else {
            return;
        };
        match rx.try_recv() {
            Ok(job) => {
                self.geoms = job.geoms;
                self.loading = false;
                self.rx = None;
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => {
                self.loading = false;
                self.rx = None;
            }
        }
    }

    pub fn maybe_fetch(
        &mut self,
        enabled: bool,
        config: &SnapConfig,
        center: LatLng,
        zoom: f64,
        catalog: &[ArcgisLayerMeta],
        visible: &BTreeSet<(String, i64)>,
    ) {
        if !enabled || !config.enabled || zoom < 10.0 {
            if self.geoms.is_empty() {
                return;
            }
            if !enabled || !config.enabled {
                self.geoms.clear();
                self.last_key = None;
            }
            return;
        }
        if self.loading || self.last_fetch.elapsed() < Duration::from_millis(900) {
            return;
        }

        let targets: Vec<(String, String, i64, String)> = catalog
            .iter()
            .filter(|meta| {
                let svc_key = (meta.service_id.clone(), meta.layer_id);
                if !visible.contains(&svc_key) {
                    return false;
                }
                let snap_key = service_snap_key(&meta.service_id, meta.layer_id);
                config.allows(&snap_key)
            })
            .take(8)
            .map(|meta| {
                (
                    service_snap_key(&meta.service_id, meta.layer_id),
                    meta.service_url.clone(),
                    meta.layer_id,
                    meta.name.clone(),
                )
            })
            .collect();

        if targets.is_empty() {
            self.geoms.clear();
            self.last_key = None;
            return;
        }

        let key_ids: Vec<String> = targets.iter().map(|t| t.0.clone()).collect();
        let req_key = (
            (center.lat * 200.0).round() as i64,
            (center.lng * 200.0).round() as i64,
            zoom.round() as i64,
            key_ids,
        );
        if self.last_key.as_ref() == Some(&req_key) {
            return;
        }
        self.last_key = Some(req_key);
        self.last_fetch = Instant::now();
        self.loading = true;

        let delta = (0.04 / 2f64.powf((zoom - 12.0).max(-2.0))).clamp(0.002, 0.08);
        let env = Envelope::around(center.lng, center.lat, delta);
        let data_dir = self.data_dir.clone();
        let (tx, rx) = channel();
        self.rx = Some(rx);

        std::thread::spawn(move || {
            let mut geoms = Vec::new();
            if let Ok(client) = ArcgisClient::new(&data_dir) {
                for (snap_key, url, layer_id, label) in targets {
                    if let Ok(list) = client.query_layer_geometry(&url, layer_id, &env, 120) {
                        for item in list {
                            if let Some(parsed) =
                                parse_geojson_geom(&item.geometry, &snap_key, &label)
                            {
                                geoms.push(parsed);
                            }
                        }
                    }
                }
            }
            let _ = tx.send(RemoteJob { geoms });
        });
    }
}

pub fn service_snap_key(service_id: &str, layer_id: i64) -> String {
    format!("svc:{service_id}:{layer_id}")
}

fn parse_geojson_geom(geom: &Value, key: &str, label: &str) -> Option<RemoteSnapGeom> {
    let kind = geom.get("type")?.as_str()?;
    let coords = geom.get("coordinates")?;
    let mut polylines = Vec::new();
    let mut points = Vec::new();

    match kind {
        "Point" => {
            if let Some(p) = to_pt(coords) {
                points.push(p);
            }
        }
        "MultiPoint" => {
            if let Some(arr) = coords.as_array() {
                for item in arr {
                    if let Some(p) = to_pt(item) {
                        points.push(p);
                    }
                }
            }
        }
        "LineString" => {
            let line = to_line(coords);
            if line.len() >= 2 {
                polylines.push(line);
            }
        }
        "MultiLineString" => {
            if let Some(arr) = coords.as_array() {
                for item in arr {
                    let line = to_line(item);
                    if line.len() >= 2 {
                        polylines.push(line);
                    }
                }
            }
        }
        "Polygon" => {
            if let Some(rings) = coords.as_array() {
                for ring in rings {
                    let line = to_line(ring);
                    if line.len() >= 2 {
                        polylines.push(line);
                    }
                }
            }
        }
        _ => return None,
    }

    if polylines.is_empty() && points.is_empty() {
        return None;
    }

    Some(RemoteSnapGeom {
        key: key.to_string(),
        label: label.to_string(),
        polylines,
        points,
    })
}

fn to_pt(value: &Value) -> Option<[f64; 2]> {
    let arr = value.as_array()?;
    Some([arr.first()?.as_f64()?, arr.get(1)?.as_f64()?])
}

fn to_line(value: &Value) -> Vec<[f64; 2]> {
    value
        .as_array()
        .map(|arr| arr.iter().filter_map(to_pt).collect())
        .unwrap_or_default()
}

pub fn find_snap(
    config: &SnapConfig,
    cursor_px: egui::Pos2,
    projector: &Projector,
    loaded: &[LoadedFeature],
    tools: &Tools,
    remote: &[RemoteSnapGeom],
    layer_name: impl Fn(&str) -> &'static str,
) -> Option<SnapHit> {
    if !config.enabled {
        return None;
    }
    let tol = config.tolerance_px.clamp(4.0, 48.0);
    let mut best: Option<SnapHit> = None;

    let try_point = |best: &mut Option<SnapHit>, pt: LatLng, kind: SnapKind, label: &str| {
        let proj = projector.project(lon_lat(pt.lng, pt.lat));
        if !(proj.x.is_finite() && proj.y.is_finite()) {
            return;
        }
        let sp = egui::pos2(proj.x, proj.y);
        let dist = cursor_px.distance(sp);
        if dist <= tol && best.as_ref().is_none_or(|b| dist < b.dist_px) {
            *best = Some(SnapHit {
                point: pt,
                screen: sp,
                dist_px: dist,
                kind,
                layer_label: label.to_string(),
            });
        }
    };

    let try_polyline =
        |best: &mut Option<SnapHit>, pts: &[LatLng], closed: bool, label: &str| {
            if config.mode != SnapMode::Edge {
                for &pt in pts {
                    try_point(best, pt, SnapKind::Vertex, label);
                }
            }
            if config.mode != SnapMode::Vertex && pts.len() >= 2 {
                let count = if closed { pts.len() } else { pts.len() - 1 };
                for i in 0..count {
                    let a = pts[i];
                    let b = pts[(i + 1) % pts.len()];
                    let pa = projector.project(lon_lat(a.lng, a.lat));
                    let pb = projector.project(lon_lat(b.lng, b.lat));
                    if !(pa.x.is_finite() && pa.y.is_finite() && pb.x.is_finite() && pb.y.is_finite())
                    {
                        continue;
                    }
                    let (t, sp) = project_cursor_to_segment(
                        cursor_px,
                        egui::pos2(pa.x, pa.y),
                        egui::pos2(pb.x, pb.y),
                    );
                    let dist = cursor_px.distance(sp);
                    if dist <= tol && best.as_ref().is_none_or(|b| dist < b.dist_px) {
                        let lat = a.lat + (b.lat - a.lat) * t as f64;
                        let lng = a.lng + (b.lng - a.lng) * t as f64;
                        *best = Some(SnapHit {
                            point: LatLng::new(lat, lng),
                            screen: sp,
                            dist_px: dist,
                            kind: SnapKind::Edge,
                            layer_label: label.to_string(),
                        });
                    }
                }
            }
        };

    // 1. Capas ANM locales cargadas
    for feature in loaded {
        if !config.allows(&feature.layer_id) {
            continue;
        }
        let label = layer_name(&feature.layer_id);
        for ring in &feature.rings {
            let pts: Vec<LatLng> = ring
                .points
                .iter()
                .map(|[lng, lat]| LatLng::new(*lat, *lng))
                .collect();
            try_polyline(&mut best, &pts, true, label);
        }
        for [lng, lat] in &feature.points {
            try_point(&mut best, LatLng::new(*lat, *lng), SnapKind::Point, label);
        }
    }

    // 2. Elementos del usuario (dibujos, mediciones, coordenadas)
    for shape in tools.shapes() {
        if !shape.visible {
            continue;
        }
        let is_measure = matches!(shape.kind, Kind::Distance | Kind::Area);
        let key = if is_measure {
            USER_MEASURE_KEY
        } else {
            USER_DRAW_KEY
        };
        if !config.allows(key) {
            continue;
        }
        if shape.points.len() == 1 {
            try_point(&mut best, shape.points[0], SnapKind::Point, &shape.name);
        } else {
            let closed = matches!(shape.kind, Kind::Area | Kind::Polygon);
            try_polyline(&mut best, &shape.points, closed, &shape.name);
        }
    }
    if config.allows(USER_COORDS_KEY) {
        for (idx, cap) in tools.captures().iter().enumerate() {
            if !cap.visible {
                continue;
            }
            let label = format!("Coord {}", idx + 1);
            try_point(&mut best, cap.point, SnapKind::Point, &label);
        }
    }

    // 3. Geometrías remotas de capas de contexto ANM (cuadrícula, celda, etc.)
    for geom in remote {
        if !config.allows(&geom.key) {
            continue;
        }
        for line in &geom.polylines {
            let pts: Vec<LatLng> = line
                .iter()
                .map(|[lng, lat]| LatLng::new(*lat, *lng))
                .collect();
            try_polyline(&mut best, &pts, false, &geom.label);
        }
        for [lng, lat] in &geom.points {
            try_point(
                &mut best,
                LatLng::new(*lat, *lng),
                SnapKind::Point,
                &geom.label,
            );
        }
    }

    best
}

pub fn project_cursor_to_segment(
    p: egui::Pos2,
    a: egui::Pos2,
    b: egui::Pos2,
) -> (f32, egui::Pos2) {
    let ab = b - a;
    let len_sq = ab.length_sq();
    if len_sq < 1e-6 {
        return (0.0, a);
    }
    let t = ((p - a).dot(ab) / len_sq).clamp(0.0, 1.0);
    (t, a + ab * t)
}

pub fn draw_indicator(painter: &egui::Painter, hit: &SnapHit) {
    let p = hit.screen;
    let color = match hit.kind {
        SnapKind::Vertex => egui::Color32::from_rgb(245, 158, 11), // ámbar
        SnapKind::Edge => egui::Color32::from_rgb(56, 189, 248),    // cian
        SnapKind::Point => egui::Color32::from_rgb(74, 222, 128),   // verde
    };
    let bg = egui::Color32::from_rgba_unmultiplied(13, 17, 23, 210);
    match hit.kind {
        SnapKind::Vertex => {
            let rect = egui::Rect::from_center_size(p, egui::vec2(12.0, 12.0));
            painter.rect_filled(rect, 1.5, bg);
            painter.rect_stroke(
                rect,
                1.5,
                egui::Stroke::new(2.0, color),
                egui::StrokeKind::Middle,
            );
        }
        SnapKind::Edge => {
            let r = 7.5;
            let diamond = vec![
                egui::pos2(p.x, p.y - r),
                egui::pos2(p.x + r, p.y),
                egui::pos2(p.x, p.y + r),
                egui::pos2(p.x - r, p.y),
            ];
            painter.add(egui::Shape::convex_polygon(
                diamond,
                bg,
                egui::Stroke::new(2.0, color),
            ));
        }
        SnapKind::Point => {
            painter.circle_filled(p, 7.0, bg);
            painter.circle_stroke(p, 7.0, egui::Stroke::new(2.0, color));
            painter.circle_filled(p, 2.5, color);
        }
    }

    let text = format!("{} · {}", hit.kind.label(), hit.layer_label);
    let galley = painter.layout_no_wrap(text, egui::FontId::proportional(11.0), color);
    let pad = egui::vec2(6.0, 3.0);
    let rect = egui::Rect::from_min_size(
        egui::pos2(p.x + 11.0, p.y - galley.size().y - pad.y * 2.0 - 6.0),
        galley.size() + pad * 2.0,
    );
    painter.rect_filled(
        rect,
        4.0,
        egui::Color32::from_rgba_unmultiplied(15, 20, 28, 232),
    );
    painter.rect_stroke(
        rect,
        4.0,
        egui::Stroke::new(1.0, color.gamma_multiply(0.75)),
        egui::StrokeKind::Inside,
    );
    painter.galley(rect.min + pad, galley, color);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_to_segment_clamps_endpoints() {
        let a = egui::pos2(0.0, 0.0);
        let b = egui::pos2(10.0, 0.0);
        let (t_mid, p_mid) = project_cursor_to_segment(egui::pos2(5.0, 3.0), a, b);
        assert!((t_mid - 0.5).abs() < 1e-6);
        assert_eq!(p_mid, egui::pos2(5.0, 0.0));

        let (t_before, _) = project_cursor_to_segment(egui::pos2(-4.0, 2.0), a, b);
        assert_eq!(t_before, 0.0);

        let (t_after, _) = project_cursor_to_segment(egui::pos2(20.0, 2.0), a, b);
        assert_eq!(t_after, 1.0);
    }

    #[test]
    fn snap_config_respects_layer_filter() {
        let mut cfg = SnapConfig::default();
        assert!(cfg.allows("titulo-vigente"));
        cfg.all_layers = false;
        assert!(!cfg.allows("titulo-vigente"));
        cfg.layers.insert("titulo-vigente".to_string());
        assert!(cfg.allows("titulo-vigente"));
        assert!(!cfg.allows("municipio"));
    }

    #[test]
    fn parses_remote_polygon_geometry() {
        let json = serde_json::json!({
            "type": "Polygon",
            "coordinates": [[[-74.0, 4.0], [-73.9, 4.0], [-73.9, 4.1], [-74.0, 4.0]]]
        });
        let parsed = parse_geojson_geom(&json, "svc:Celda:0", "Celda").expect("geom");
        assert_eq!(parsed.polylines.len(), 1);
        assert_eq!(parsed.polylines[0].len(), 4);
    }
}
