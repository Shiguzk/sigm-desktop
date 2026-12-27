#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod anm_sync;
mod arcgis_layers;
mod area_check;
mod basemaps;
mod bitmap_font;
mod export_footer;
mod features;
mod pdf;
mod print;
mod project_file;
mod snap;
#[cfg(test)]
#[expect(dead_code, reason = "soporte de pruebas HTTP")]
mod test_http;
mod theme;
mod tools;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use eframe::egui;
use sigm_core::{
    APP_NAME,
    geodesy::{
        Bbox, GeodesyError, format_ctm12, format_dms, parse_coord_input, resolution_at_zoom,
    },
    legal::LEGAL_NOTICE,
    types::{ActiveTool, CoordsFormat, LayerStyle, ToastMessage, ToastTone},
};
use sigm_data::{Db, DbInfo, FeatureRecord, LayerAvailability};
use sigm_map::Viewport;
use sigm_sources::anm::{ANM_LAYERS, AnmClient, AnmProgress, Phase, layer_def};
use sigm_sources::arcgis::{ArcgisClient, CatalogState, WaybackClient, WaybackRelease};
use walkers::{HttpTiles, Map, MapMemory, PmTiles, Position, Tiles, lon_lat};

use anm_sync::{AnmStore, LayerStatus, SyncEvent, freshness_label, spawn_sync};
use arcgis_layers::ArcgisState;
use basemaps::BasemapId;
use features::{LoadedFeature, hex_color};
use print::{
    LegendOptions, Orientation, PRINT_SCALES, PrintLayout, format_scale, scale_for_zoom,
    zoom_for_scale,
};

const SPIKE_COUNT: usize = 20_000;
const BOGOTA: (f64, f64) = (-74.0817, 4.6097);
const COLOMBIA_CENTER: (f64, f64) = (-73.2, 4.5);
const COLOMBIA_ZOOM: f64 = 5.6;
const SEARCH_LIMIT: usize = 100;
const MAX_FEATURES: usize = 10_000;
const RELOAD_DEBOUNCE_MS: u64 = 160;

type LayerGroupRows = BTreeMap<String, Vec<(String, i64, String, Option<String>)>>;

fn max_features_for_zoom(zoom: f64) -> usize {
    if zoom < 7.0 {
        1_200
    } else if zoom < 9.0 {
        3_000
    } else if zoom < 11.0 {
        6_000
    } else {
        MAX_FEATURES
    }
}

fn main() -> eframe::Result {
    if std::env::args().any(|arg| arg == "--self-check") {
        std::process::exit(run_self_check());
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1360.0, 840.0])
            .with_min_inner_size([960.0, 620.0])
            .with_title(APP_NAME),
        ..Default::default()
    };
    eframe::run_native(
        APP_NAME,
        options,
        Box::new(|cc| Ok(Box::new(SigmApp::new(cc)))),
    )
}

fn run_self_check() -> i32 {
    run_self_check_in(&sigm_data::data_dir())
}

fn run_self_check_in(data_dir: &Path) -> i32 {
    let db_path = data_dir.join("sigm.sqlite");
    let mut lines = vec![
        format!("version={}", env!("CARGO_PKG_VERSION")),
        format!("data_dir={}", data_dir.display()),
        format!("db={}", db_path.display()),
    ];
    let mut ok = true;
    let legal_ok = LEGAL_NOTICE.starts_with("SIGM Desktop presenta")
        && LEGAL_NOTICE.ends_with("autoridades competentes.");
    lines.push(format!(
        "legal_notice={}",
        if legal_ok { "ok" } else { "error" }
    ));
    ok &= legal_ok;
    match Db::open(&db_path) {
        Ok(db) => {
            match db.info() {
                Ok(info) => {
                    lines.push(format!("schema={}", info.schema_version));
                    ok &= info.schema_version == sigm_data::SCHEMA_VERSION;
                }
                Err(error) => {
                    ok = false;
                    lines.push(format!("schema=error {error}"));
                }
            }
            match db.integrity_check() {
                Ok(()) => lines.push("integrity=ok".into()),
                Err(error) => {
                    ok = false;
                    lines.push(format!("integrity=error {error}"));
                }
            }
            let store = AnmStore::new(data_dir);
            match store.ensure().and_then(|_| store.recover(&db)) {
                Ok(report) => {
                    lines.push(format!(
                        "recovery=ok staging={} orphans={} migrated={} affected={}",
                        report.staging_removed,
                        report.orphans_removed,
                        report.migrated_legacy,
                        report.issues.len()
                    ));
                    for issue in &report.issues {
                        lines.push(format!(
                            "layer_recovery={} kind={} resync={} detail={}",
                            issue.layer_id,
                            issue.kind.as_str(),
                            issue.resync_marked,
                            issue.detail
                        ));
                    }
                }
                Err(error) => {
                    ok = false;
                    lines.push(format!("recovery=error {error}"));
                }
            }
        }
        Err(error) => {
            ok = false;
            lines.push(format!("db=error {error}"));
        }
    }
    match AnmClient::new() {
        Ok(_) => lines.push("anm_client=ok".into()),
        Err(error) => {
            ok = false;
            lines.push(format!("anm_client=error {error}"));
        }
    }
    match ArcgisClient::new(data_dir) {
        Ok(_) => lines.push("arcgis_client=ok".into()),
        Err(error) => {
            ok = false;
            lines.push(format!("arcgis_client=error {error}"));
        }
    }
    lines.insert(0, format!("status={}", if ok { "ok" } else { "error" }));
    let report_path = data_dir.join("self-check.txt");
    let written = std::fs::create_dir_all(data_dir).is_ok()
        && std::fs::write(&report_path, lines.join("\n") + "\n").is_ok();
    if !written {
        eprintln!(
            "self-check: no se pudo escribir el informe {}",
            report_path.display()
        );
        return 1;
    }
    if ok { 0 } else { 1 }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SidebarTab {
    Layers,
    Search,
    MyData,
}

struct SigmApp {
    tiles: Box<dyn Tiles>,
    overlay: Option<HttpTiles>,
    pmtiles_path: Option<PathBuf>,
    basemap: BasemapId,
    map_memory: MapMemory,
    my_position: Position,
    viewport: Viewport,
    coords_format: CoordsFormat,
    status: String,
    cursor: Option<Position>,
    frame_ms: f32,
    draw_ms: f32,

    sidebar_open: bool,
    sidebar_tab: SidebarTab,
    sigm_filter: String,
    search_layer_filter: String,

    data_dir: PathBuf,
    db_path: PathBuf,
    db: Db,
    db_info: Option<DbInfo>,
    store: AnmStore,
    layers: Vec<LayerStatus>,
    visible_layers: BTreeSet<String>,
    layer_order: Vec<String>,
    sync_rx: Option<Receiver<SyncEvent>>,
    progress: Option<AnmProgress>,

    loaded: Vec<LoadedFeature>,
    loaded_drawn: usize,
    load_ms: f32,
    arcgis: ArcgisState,
    last_view: (f64, f64, f64, f32, f32),
    last_motion: Instant,
    observed_view: (f64, f64, f64),
    reload_requested: bool,

    search_query: String,
    hits: Vec<FeatureRecord>,
    selected_feature: Option<FeatureRecord>,
    selected_geom: Option<LoadedFeature>,
    jump: Option<(f64, f64, f64)>,
    goto_input: String,

    spike: Vec<[Position; 4]>,
    show_spike: bool,
    spike_drawn: usize,
    wayback: Option<Vec<WaybackRelease>>,
    wayback_index: usize,
    wayback_active: bool,
    wayback_pending: bool,
    wayback_rx: Option<Receiver<Result<Vec<WaybackRelease>, String>>>,
    bench: Option<Bench>,

    tools: tools::Tools,
    snap_config: snap::SnapConfig,
    snap_open: bool,
    snap_cache: snap::RemoteSnapCache,
    current_snap: Option<snap::SnapHit>,
    manual_coord_input: String,
    styles: HashMap<String, LayerStyle>,
    styles_dirty: bool,
    toasts: Vec<(ToastMessage, Instant)>,

    settings_open: bool,
    projects_open: bool,
    palette_open: bool,
    palette_query: String,
    project_name: String,
    projects: Vec<sigm_data::ProjectRow>,
    project_seq: u64,

    map_rect: egui::Rect,
    map_ppp: f32,
    pending_shot: Option<PendingShot>,
    shot_rx: Option<Receiver<Arc<egui::ColorImage>>>,

    export_open: bool,
    export_format: ExportFormat,
    export_scale: u32,
    export_title: String,
    export_footer: bool,

    print_open: bool,
    print_layout: PrintLayout,
    print_orientation: Orientation,
    print_scale: Option<u64>,
    print_legend: LegendOptions,
}

struct PendingShot {
    kind: ShotKind,
    started: Instant,
    sent: bool,
    restore_zoom: Option<f64>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ShotKind {
    Export,
    Print,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ExportFormat {
    Png,
    Jpeg,
}

struct Bench {
    frames: u32,
    warmup: u32,
    draw_ms: Vec<f32>,
    frame_ms: Vec<f32>,
}

impl SigmApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::apply(&cc.egui_ctx);

        let mut map_memory = MapMemory::default();
        let _ = map_memory.set_zoom(COLOMBIA_ZOOM);
        map_memory.center_at(lon_lat(COLOMBIA_CENTER.0, COLOMBIA_CENTER.1));

        let data_dir = sigm_data::data_dir();
        let db_path = sigm_data::default_db_path();
        let db = Db::open(&db_path)
            .or_else(|_| Db::open_in_memory())
            .expect("base de datos");
        let store = AnmStore::new(&data_dir);
        let _ = store.ensure();
        let _ = store.recover(&db);
        let layers = store.statuses(&db);
        let db_info = db.info().ok();

        let saved_basemap = db
            .get_pref("basemap")
            .ok()
            .flatten()
            .and_then(|slug| BasemapId::from_slug(&slug))
            .unwrap_or(BasemapId::GoogleHybrid);
        let coords_format = db
            .get_pref("coordsFormat")
            .ok()
            .flatten()
            .map(|raw| match raw.as_str() {
                "latlng-dms" => CoordsFormat::LatLngDms,
                "ctm12" => CoordsFormat::Ctm12,
                _ => CoordsFormat::LatLngDec,
            })
            .unwrap_or(CoordsFormat::LatLngDec);

        let visible_layers: BTreeSet<String> = db
            .get_pref("visibleLayers")
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str::<Vec<String>>(&raw).ok())
            .map(|list| list.into_iter().collect())
            .unwrap_or_else(|| {
                layers
                    .iter()
                    .filter(|layer| layer.synced)
                    .map(|layer| layer.id.clone())
                    .collect()
            });
        let layer_order: Vec<String> = db
            .get_pref("layerOrder")
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_else(|| layers.iter().map(|layer| layer.id.clone()).collect());
        let bench = std::env::var_os("SIGM_SPIKE_BENCH").map(|_| Bench {
            frames: 0,
            warmup: 0,
            draw_ms: Vec::with_capacity(240),
            frame_ms: Vec::with_capacity(240),
        });

        let snap_config: snap::SnapConfig = db
            .get_pref("snapConfig")
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        let snap_cache = snap::RemoteSnapCache::new(data_dir.clone());

        let mut arcgis = ArcgisState::new(data_dir.clone());
        arcgis.request_catalog();

        let mut styles: HashMap<String, LayerStyle> = db
            .get_pref("layerStyles")
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        for id in ["departamento", "municipio", "vereda"] {
            styles.entry(id.to_string()).or_insert(LayerStyle {
                color: layer_def(id)
                    .map(|def| def.color.to_string())
                    .unwrap_or_else(|| "#94a3b8".to_string()),
                opacity: 0.0,
                width: 1.2,
            });
        }

        let overlay = if saved_basemap == BasemapId::EsriHybrid {
            Some(HttpTiles::new(
                basemaps::esri_reference_source(),
                cc.egui_ctx.clone(),
            ))
        } else {
            None
        };

        let mut app = Self {
            tiles: Box::new(HttpTiles::new(
                basemaps::source(saved_basemap),
                cc.egui_ctx.clone(),
            )),
            overlay,
            pmtiles_path: None,
            basemap: saved_basemap,
            map_memory,
            my_position: lon_lat(COLOMBIA_CENTER.0, COLOMBIA_CENTER.1),
            viewport: Viewport::default(),
            coords_format,
            status: "Listo".to_string(),
            cursor: None,
            frame_ms: 0.0,
            draw_ms: 0.0,

            sidebar_open: true,
            sidebar_tab: SidebarTab::Layers,
            sigm_filter: String::new(),
            search_layer_filter: String::new(),

            data_dir,
            db_path,
            db,
            db_info,
            store,
            layers,
            visible_layers,
            layer_order,
            sync_rx: None,
            progress: None,

            loaded: Vec::new(),
            loaded_drawn: 0,
            load_ms: 0.0,
            arcgis,
            last_view: (0.0, 0.0, 0.0, 0.0, 0.0),
            last_motion: Instant::now() - Duration::from_secs(10),
            observed_view: (0.0, 0.0, 0.0),
            reload_requested: true,

            search_query: String::new(),
            hits: Vec::new(),
            selected_feature: None,
            selected_geom: None,
            jump: None,
            goto_input: String::new(),

            spike: generate_spike(SPIKE_COUNT),
            show_spike: bench.is_some(),
            spike_drawn: 0,
            wayback: None,
            wayback_index: 0,
            wayback_active: false,
            wayback_pending: false,
            wayback_rx: None,
            bench,

            tools: tools::Tools::default(),
            snap_config,
            snap_open: false,
            snap_cache,
            current_snap: None,
            manual_coord_input: String::new(),
            styles,
            styles_dirty: false,
            toasts: Vec::new(),

            settings_open: false,
            projects_open: false,
            palette_open: false,
            palette_query: String::new(),
            project_name: String::new(),
            projects: Vec::new(),
            project_seq: 1,

            map_rect: egui::Rect::NOTHING,
            map_ppp: 1.0,
            pending_shot: None,
            shot_rx: None,

            export_open: false,
            export_format: ExportFormat::Png,
            export_scale: 2,
            export_title: "Mapa minero".to_string(),
            export_footer: true,

            print_open: false,
            print_layout: PrintLayout::Tabloid,
            print_orientation: Orientation::Landscape,
            print_scale: None,
            print_legend: LegendOptions::default(),
        };
        if let Some(path) = std::env::var_os("SIGM_OPEN_PROJECT") {
            match std::fs::read_to_string(&path)
                .map_err(|error| format!("No se pudo leer el proyecto: {error}"))
                .and_then(|raw| project_file::parse_project_file(&raw))
            {
                Ok(project) => {
                    app.apply_scene(&project.scene, &cc.egui_ctx);
                    app.project_name = project.name;
                    app.status = format!("Proyecto abierto: {}", app.project_name);
                }
                Err(error) => app.toast(error, ToastTone::Error),
            }
        }
        app
    }

    fn coords_format_slug(format: CoordsFormat) -> &'static str {
        match format {
            CoordsFormat::LatLngDec => "latlng-dec",
            CoordsFormat::LatLngDms => "latlng-dms",
            CoordsFormat::Ctm12 => "ctm12",
        }
    }

    fn set_coords_format(&mut self, format: CoordsFormat) {
        if self.coords_format == format {
            return;
        }
        self.coords_format = format;
        let _ = self
            .db
            .set_pref("coordsFormat", Self::coords_format_slug(format));
    }

    fn persist_snap(&self) {
        if let Ok(raw) = serde_json::to_string(&self.snap_config) {
            let _ = self.db.set_pref("snapConfig", &raw);
        }
    }

    fn persist_visible_layers(&self) {
        let list: Vec<String> = self.visible_layers.iter().cloned().collect();
        if let Ok(raw) = serde_json::to_string(&list) {
            let _ = self.db.set_pref("visibleLayers", &raw);
        }
    }

    fn select_feature(&mut self, feature: Option<FeatureRecord>) {
        self.selected_geom = feature
            .as_ref()
            .and_then(|record| features::parse(record, theme::INFO));
        self.selected_feature = feature;
    }

    fn coords_label(&self) -> String {
        let Some(p) = self.cursor else {
            return "—".to_string();
        };
        let (lng, lat) = (p.x(), p.y());
        match self.coords_format {
            CoordsFormat::LatLngDec => format!("{lat:.6}, {lng:.6}"),
            CoordsFormat::LatLngDms => {
                format!(
                    "{} {}",
                    format_dms(lat, "N", "S"),
                    format_dms(lng, "E", "W")
                )
            }
            CoordsFormat::Ctm12 => format_ctm12(lat, lng),
        }
    }

    fn set_basemap(&mut self, id: BasemapId, ctx: &egui::Context) {
        if self.basemap == id && !self.wayback_active && self.pmtiles_path.is_none() {
            return;
        }
        self.basemap = id;
        self.tiles = Box::new(HttpTiles::new(basemaps::source(id), ctx.clone()));
        self.pmtiles_path = None;
        self.wayback_active = false;
        self.overlay = if id == BasemapId::EsriHybrid {
            Some(HttpTiles::new(
                basemaps::esri_reference_source(),
                ctx.clone(),
            ))
        } else {
            None
        };
        let _ = self.db.set_pref("basemap", id.slug());
        self.status = format!("Mapa base: {}", id.label());
    }

    fn open_pmtiles(&mut self, path: PathBuf, ctx: &egui::Context) {
        self.tiles = Box::new(PmTiles::new(&path, ctx.clone()));
        self.pmtiles_path = Some(path);
        self.wayback_active = false;
        self.overlay = None;
        self.status = "PMTiles cargado".to_string();
    }

    fn request_wayback(&mut self) {
        if self.wayback_rx.is_some() {
            return;
        }
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let result = WaybackClient::new()
                .and_then(|client| client.releases(false))
                .map_err(|error| error.to_string());
            let _ = tx.send(result);
        });
        self.wayback_rx = Some(rx);
        self.wayback_pending = true;
        self.status = "Consultando lanzamientos Wayback…".to_string();
    }

    fn poll_wayback(&mut self, ctx: &egui::Context) {
        let done = self.wayback_rx.as_ref().and_then(|rx| rx.try_recv().ok());
        let Some(result) = done else {
            return;
        };
        self.wayback_rx = None;
        match result {
            Ok(releases) if !releases.is_empty() => {
                self.wayback = Some(releases);
                self.wayback_index = 0;
                if self.wayback_pending {
                    self.wayback_pending = false;
                    let release = self.wayback.as_ref().expect("releases")[0].clone();
                    self.set_wayback(&release, ctx);
                }
            }
            Ok(_) => {
                self.wayback_pending = false;
                self.status = "Wayback sin lanzamientos disponibles".to_string();
            }
            Err(error) => {
                self.wayback_pending = false;
                self.status = format!("Wayback: {error}");
                self.toast(format!("Wayback no disponible: {error}"), ToastTone::Error);
            }
        }
    }

    fn set_wayback(&mut self, release: &WaybackRelease, ctx: &egui::Context) {
        self.tiles = Box::new(HttpTiles::new(
            basemaps::TemplateSource::single(release.tile_url.clone()),
            ctx.clone(),
        ));
        self.wayback_active = true;
        self.pmtiles_path = None;
        self.overlay = None;
        self.status = format!("Wayback {} · {}", release.date, release.title);
    }

    fn attribution_text(&self) -> String {
        if self.wayback_active {
            return "Esri, Maxar · Wayback".to_string();
        }
        match &self.pmtiles_path {
            Some(path) => format!(
                "PMTiles · {}",
                path.file_name()
                    .map(|name| name.to_string_lossy().to_string())
                    .unwrap_or_default()
            ),
            None => self.basemap.def().attribution.to_string(),
        }
    }

    fn maybe_reload(&mut self, ctx: &egui::Context) {
        let center = self.viewport.center;
        let zoom = self.viewport.zoom;
        let obs = (
            (center.lat * 10_000.0).round() / 10_000.0,
            (center.lng * 10_000.0).round() / 10_000.0,
            (zoom * 100.0).round() / 100.0,
        );
        if obs != self.observed_view {
            self.observed_view = obs;
            self.last_motion = Instant::now();
        }

        let (last_lat, last_lng, last_zoom, last_w, last_h) = self.last_view;
        let pad = self.viewport.bounds_pad_deg().max(1e-6);
        let moved = (center.lat - last_lat).abs() > pad * 0.35
            || (center.lng - last_lng).abs() > pad * 0.35;
        let zoomed = (zoom - last_zoom).abs() > 0.45;
        let resized = (self.viewport.width_px - last_w).abs() > last_w * 0.2
            || (self.viewport.height_px - last_h).abs() > last_h * 0.2;

        if !(self.reload_requested || moved || zoomed || resized) {
            return;
        }
        // Esperar a que termine la ráfaga de rueda/paneo antes de consultar SQLite
        // para mantener el zoom fluido.
        if !self.reload_requested
            && self.last_motion.elapsed() < Duration::from_millis(RELOAD_DEBOUNCE_MS)
        {
            ctx.request_repaint_after(Duration::from_millis(RELOAD_DEBOUNCE_MS));
            return;
        }

        self.reload_requested = false;
        self.last_view = (
            center.lat,
            center.lng,
            zoom,
            self.viewport.width_px,
            self.viewport.height_px,
        );

        let started = Instant::now();
        let active_layers: Vec<String> = self
            .visible_layers
            .iter()
            .filter(|id| layer_def(id).is_some_and(|def| zoom >= def.min_zoom as f64))
            .cloned()
            .collect();
        if active_layers.is_empty() {
            self.loaded.clear();
            self.load_ms = 0.0;
            return;
        }

        let lat_pad = pad * 1.3;
        let lng_pad = lat_pad / center.lat.to_radians().cos().max(1e-3);
        let bbox = Bbox::new(
            center.lng - lng_pad,
            center.lat - lat_pad,
            center.lng + lng_pad,
            center.lat + lat_pad,
        );
        let records = self
            .db
            .features_in_bbox_layers(bbox, &active_layers, max_features_for_zoom(zoom))
            .unwrap_or_default();

        self.loaded = records
            .iter()
            .filter_map(|record| {
                let def = layer_def(&record.layer_id)?;
                features::parse(record, hex_color(def.color))
            })
            .collect();
        let order = &self.layer_order;
        self.loaded.sort_by_key(|feature| {
            order
                .iter()
                .position(|id| id == &feature.layer_id)
                .unwrap_or(usize::MAX)
        });
        self.load_ms = started.elapsed().as_secs_f32() * 1000.0;
    }

    fn parse_goto(&self) -> Result<(f64, f64, f64), GeodesyError> {
        let point = parse_coord_input(&self.goto_input)?;
        Ok((point.lng, point.lat, 14.0))
    }

    fn syncing(&self) -> bool {
        self.sync_rx.is_some()
    }

    fn toast(&mut self, text: impl Into<String>, tone: ToastTone) {
        self.toasts.push((
            ToastMessage {
                text: text.into(),
                tone,
            },
            Instant::now(),
        ));
        if self.toasts.len() > 4 {
            self.toasts.remove(0);
        }
    }

    fn start_shot(&mut self, kind: ShotKind, ctx: &egui::Context) {
        let restore_zoom = if kind == ShotKind::Print {
            if let Some(scale) = self.print_scale {
                let prev = self.map_memory.zoom();
                let lat = self.viewport.center.lat;
                let zoom = zoom_for_scale(scale as f64, lat);
                let _ = self.map_memory.set_zoom(zoom);
                Some(prev)
            } else {
                None
            }
        } else {
            None
        };
        self.pending_shot = Some(PendingShot {
            kind,
            started: Instant::now(),
            sent: false,
            restore_zoom,
        });
        self.status = "Preparando captura…".to_string();
        ctx.request_repaint_after(Duration::from_millis(60));
    }

    fn poll_shot(&mut self, ctx: &egui::Context) {
        if let Some(job) = &mut self.pending_shot
            && !job.sent
        {
            if job.started.elapsed() >= Duration::from_millis(750) {
                let (tx, rx) = channel();
                self.shot_rx = Some(rx);
                ctx.request_screenshot(move |shot| {
                    let _ = tx.send(shot);
                });
                job.sent = true;
            }
            ctx.request_repaint_after(Duration::from_millis(50));
        }
        let received = self.shot_rx.as_ref().and_then(|rx| rx.try_recv().ok());
        if let Some(shot) = received {
            self.shot_rx = None;
            let Some(job) = self.pending_shot.take() else {
                return;
            };
            if let Some(prev_zoom) = job.restore_zoom {
                let _ = self.map_memory.set_zoom(prev_zoom);
            }
            match job.kind {
                ShotKind::Export => self.save_export(crop_shot(&shot, self.map_rect, self.map_ppp)),
                ShotKind::Print => self.save_print(crop_shot(&shot, self.map_rect, self.map_ppp)),
            }
        } else if self.pending_shot.is_some() {
            ctx.request_repaint_after(Duration::from_millis(50));
        }
    }

    fn save_export(&mut self, mut img: image::RgbaImage) {
        let scale = self.export_scale.max(1);
        if scale > 1 {
            let (w, h) = (img.width() * scale, img.height() * scale);
            img = image::imageops::resize(&img, w, h, image::imageops::FilterType::CatmullRom);
        }
        let title = if self.export_title.trim().is_empty() {
            "Mapa minero"
        } else {
            self.export_title.trim()
        };
        let attribution = self.attribution_text();
        let generated_at = sigm_core::time::now_iso();
        export_footer::draw_footer(
            &mut img,
            title,
            &attribution,
            &generated_at,
            self.export_footer,
        );
        let (name, filter, ext) = match self.export_format {
            ExportFormat::Png => ("sigm-mapa.png", "PNG", "png"),
            ExportFormat::Jpeg => ("sigm-mapa.jpg", "JPEG", "jpg"),
        };
        let Some(path) = rfd::FileDialog::new()
            .add_filter(filter, &[ext])
            .set_file_name(name)
            .save_file()
        else {
            self.status = "Exportación cancelada".to_string();
            return;
        };
        let result = match self.export_format {
            ExportFormat::Png => img.save(&path),
            ExportFormat::Jpeg => image::DynamicImage::ImageRgba8(img).to_rgb8().save(&path),
        };
        match result {
            Ok(()) => {
                self.toast(
                    format!("Imagen exportada: {}", path.display()),
                    ToastTone::Success,
                );
                self.status = "Imagen exportada".to_string();
            }
            Err(error) => self.toast(format!("No se pudo exportar: {error}"), ToastTone::Error),
        }
    }

    fn save_print(&mut self, img: image::RgbaImage) {
        let (px_w, px_h) = (img.width(), img.height());
        let rgb = image::DynamicImage::ImageRgba8(img).to_rgb8();
        let mut jpeg = std::io::Cursor::new(Vec::with_capacity((px_w * px_h) as usize / 4));
        if let Err(error) =
            image::DynamicImage::ImageRgb8(rgb).write_to(&mut jpeg, image::ImageFormat::Jpeg)
        {
            self.toast(
                format!("No se pudo codificar el mapa: {error}"),
                ToastTone::Error,
            );
            return;
        }

        let lat = self.viewport.center.lat;
        let scale_label = self
            .print_scale
            .map(|scale| format_scale(scale as f64))
            .unwrap_or_else(|| format_scale(scale_for_zoom(self.viewport.zoom, lat)));
        let layers: Vec<(String, String)> = self
            .layers
            .iter()
            .filter(|status| status.synced && self.visible_layers.contains(&status.id))
            .map(|status| (status.name.clone(), status.color.clone()))
            .collect();
        let layer_refs: Vec<(&str, &str)> = layers
            .iter()
            .map(|(name, color)| (name.as_str(), color.as_str()))
            .collect();
        let (measurements, drawings, captures) = self.tools.counts();
        let coords = self.coords_label();
        let attribution = self.attribution_text();
        let generated_at = sigm_core::time::now_iso();

        let data = print::SheetData {
            title: if self.export_title.trim().is_empty() {
                "Mapa minero"
            } else {
                self.export_title.trim()
            },
            map_jpeg: jpeg.into_inner(),
            map_px: (px_w, px_h),
            center: (lat, self.viewport.center.lng),
            zoom: self.viewport.zoom,
            layers: layer_refs,
            measurements,
            drawings,
            captures,
            coords_label: &coords,
            attribution: &attribution,
            legend: self.print_legend,
            scale_label,
            generated_at: &generated_at,
        };
        let pdf = print::build_sheet(self.print_layout, self.print_orientation, &data);

        let Some(path) = rfd::FileDialog::new()
            .add_filter("PDF", &["pdf"])
            .set_file_name("sigm-hoja.pdf")
            .save_file()
        else {
            self.status = "Impresión cancelada".to_string();
            return;
        };
        match std::fs::write(&path, &pdf) {
            Ok(()) => {
                self.toast(
                    format!("Hoja PDF generada: {}", path.display()),
                    ToastTone::Success,
                );
                self.status = "Hoja de impresión generada".to_string();
                let _ = std::process::Command::new("explorer.exe")
                    .arg(&path)
                    .spawn();
            }
            Err(error) => self.toast(format!("No se pudo guardar: {error}"), ToastTone::Error),
        }
    }

    fn save_styles(&mut self) {
        if !self.styles_dirty {
            return;
        }
        if let Ok(raw) = serde_json::to_string(&self.styles)
            && self.db.set_pref("layerStyles", &raw).is_ok()
        {
            self.styles_dirty = false;
        }
    }

    fn scene(&self) -> serde_json::Value {
        serde_json::json!({
            "basemap": self.basemap.slug(),
            "visible": self.visible_layers.iter().cloned().collect::<Vec<_>>(),
            "styles": self.styles,
            "center": [self.viewport.center.lat, self.viewport.center.lng],
            "zoom": self.viewport.zoom,
            "coordsFormat": Self::coords_format_slug(self.coords_format),
        })
    }

    fn apply_scene(&mut self, scene: &serde_json::Value, ctx: &egui::Context) {
        if let Some(slug) = scene.get("basemap").and_then(|value| value.as_str())
            && let Some(id) = BasemapId::from_slug(slug)
        {
            self.set_basemap(id, ctx);
        }
        if let Some(visible) = scene.get("visible").and_then(|value| value.as_array()) {
            self.visible_layers = visible
                .iter()
                .filter_map(|value| value.as_str().map(str::to_string))
                .collect();
            self.persist_visible_layers();
            self.reload_requested = true;
        }
        if let Some(styles) = scene.get("styles")
            && let Ok(parsed) =
                serde_json::from_value::<HashMap<String, LayerStyle>>(styles.clone())
        {
            self.styles = parsed;
            self.styles_dirty = true;
        }
        if let Some(center) = scene.get("center").and_then(|value| value.as_array()) {
            let lat = center.first().and_then(|value| value.as_f64());
            let lng = center.get(1).and_then(|value| value.as_f64());
            if let (Some(lat), Some(lng)) = (lat, lng) {
                self.map_memory.center_at(lon_lat(lng, lat));
            }
        }
        if let Some(zoom) = scene.get("zoom").and_then(|value| value.as_f64()) {
            let _ = self.map_memory.set_zoom(zoom);
        }
        if let Some(format) = scene.get("coordsFormat").and_then(|value| value.as_str()) {
            let fmt = match format {
                "latlng-dms" => CoordsFormat::LatLngDms,
                "ctm12" => CoordsFormat::Ctm12,
                _ => CoordsFormat::LatLngDec,
            };
            self.set_coords_format(fmt);
        }
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        let typing = ctx.egui_wants_keyboard_input();
        let (palette, escape, export, undo, toggle_snap) = ctx.input(|input| {
            (
                input.modifiers.command && input.key_pressed(egui::Key::K),
                input.key_pressed(egui::Key::Escape),
                input.modifiers.command && input.key_pressed(egui::Key::E),
                input.modifiers.command && input.key_pressed(egui::Key::Z),
                !typing && input.key_pressed(egui::Key::S),
            )
        });
        if toggle_snap {
            self.snap_config.enabled = !self.snap_config.enabled;
            self.persist_snap();
            let msg = if self.snap_config.enabled {
                "Ajuste (Snap) activado"
            } else {
                "Ajuste (Snap) desactivado"
            };
            self.status = msg.to_string();
            self.toast(msg, ToastTone::Info);
        }
        if palette {
            self.palette_open = !self.palette_open;
            self.palette_query.clear();
        }
        if undo && self.tools.has_draft() {
            self.tools.undo_draft_point();
        }
        if escape {
            if self.palette_open {
                self.palette_open = false;
            } else if self.snap_open {
                self.snap_open = false;
            } else if self.export_open {
                self.export_open = false;
            } else if self.print_open {
                self.print_open = false;
            } else if self.settings_open {
                self.settings_open = false;
            } else if self.projects_open {
                self.projects_open = false;
            } else if !self.tools.is_idle() {
                if self.tools.has_draft() {
                    self.tools.finish();
                } else {
                    self.tools.set_active(ActiveTool::Pan);
                    self.status = "Herramienta: Mover".to_string();
                }
            } else if self.selected_feature.is_some() {
                self.select_feature(None);
            }
        }
        if export {
            self.export_open = true;
        }
    }

    fn draw_snap_window(&mut self, ctx: &egui::Context) {
        if !self.snap_open {
            return;
        }
        let mut open = true;
        let mut changed = false;
        egui::Window::new("Ajuste (Snap)")
            .open(&mut open)
            .resizable(true)
            .default_width(340.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if ui
                        .checkbox(&mut self.snap_config.enabled, "Activar ajuste")
                        .changed()
                    {
                        changed = true;
                    }
                    with_layout_right(ui, |ui| {
                        ui.weak("Atajo: S");
                    });
                });
                ui.weak("Alinea puntos, coordenadas, mediciones y dibujos con vértices y bordes.");
                ui.add_space(4.0);
                ui.separator();

                ui.label(egui::RichText::new("Modo de ajuste").strong());
                ui.horizontal(|ui| {
                    for mode in [
                        snap::SnapMode::Vertex,
                        snap::SnapMode::Edge,
                        snap::SnapMode::Both,
                    ] {
                        if ui
                            .selectable_value(&mut self.snap_config.mode, mode, mode.label())
                            .changed()
                        {
                            changed = true;
                        }
                    }
                });

                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label("Tolerancia");
                    if ui
                        .add(
                            egui::Slider::new(&mut self.snap_config.tolerance_px, 6.0..=30.0)
                                .suffix(" px"),
                        )
                        .changed()
                    {
                        changed = true;
                    }
                });

                ui.add_space(4.0);
                ui.separator();

                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Capas de ajuste").strong());
                    with_layout_right(ui, |ui| {
                        if ui.small_button("Ninguna").clicked() {
                            self.snap_config.all_layers = false;
                            self.snap_config.layers.clear();
                            changed = true;
                        }
                        if ui.small_button("Todas").clicked() {
                            self.snap_config.all_layers = true;
                            changed = true;
                        }
                    });
                });
                if ui
                    .checkbox(
                        &mut self.snap_config.all_layers,
                        "Ajustar sobre todas las capas visibles",
                    )
                    .changed()
                {
                    if !self.snap_config.all_layers && self.snap_config.layers.is_empty() {
                        for id in &self.visible_layers {
                            self.snap_config.layers.insert(id.clone());
                        }
                        self.snap_config
                            .layers
                            .insert(snap::USER_DRAW_KEY.to_string());
                        self.snap_config
                            .layers
                            .insert(snap::USER_MEASURE_KEY.to_string());
                        self.snap_config
                            .layers
                            .insert(snap::USER_COORDS_KEY.to_string());
                    }
                    changed = true;
                }

                if !self.snap_config.all_layers {
                    egui::ScrollArea::vertical()
                        .id_salt("snap_layers_scroll")
                        .max_height(260.0)
                        .show(ui, |ui| {
                            ui.weak("Mis datos");
                            for (key, label) in [
                                (snap::USER_DRAW_KEY, "Dibujos y notas"),
                                (snap::USER_MEASURE_KEY, "Mediciones"),
                                (snap::USER_COORDS_KEY, "Coordenadas capturadas"),
                            ] {
                                let mut on = self.snap_config.layers.contains(key);
                                if ui.checkbox(&mut on, label).changed() {
                                    if on {
                                        self.snap_config.layers.insert(key.to_string());
                                    } else {
                                        self.snap_config.layers.remove(key);
                                    }
                                    changed = true;
                                }
                            }

                            ui.add_space(4.0);
                            ui.weak("Capas ANM locales");
                            for status in &self.layers {
                                if !status.synced {
                                    continue;
                                }
                                let mut on = self.snap_config.layers.contains(&status.id);
                                if ui.checkbox(&mut on, status.name.as_str()).changed() {
                                    if on {
                                        self.snap_config.layers.insert(status.id.clone());
                                    } else {
                                        self.snap_config.layers.remove(&status.id);
                                    }
                                    changed = true;
                                }
                            }

                            let remote_active: Vec<_> = self
                                .arcgis
                                .catalog
                                .iter()
                                .filter(|m| {
                                    self.arcgis
                                        .visible
                                        .contains(&(m.service_id.clone(), m.layer_id))
                                })
                                .collect();
                            if !remote_active.is_empty() {
                                ui.add_space(4.0);
                                ui.horizontal(|ui| {
                                    ui.weak("Capas SIGM en línea (zoom ≥ 10)");
                                    if self.snap_cache.loading {
                                        ui.spinner();
                                    }
                                });
                                for meta in remote_active {
                                    let key =
                                        snap::service_snap_key(&meta.service_id, meta.layer_id);
                                    let mut on = self.snap_config.layers.contains(&key);
                                    let label = format!("{} ({})", meta.name, meta.group_label);
                                    if ui.checkbox(&mut on, label).changed() {
                                        if on {
                                            self.snap_config.layers.insert(key);
                                        } else {
                                            self.snap_config.layers.remove(&key);
                                        }
                                        changed = true;
                                    }
                                }
                            }
                        });
                } else if self.snap_cache.loading {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.weak("Cargando geometrías de contexto para ajuste…");
                    });
                } else if self.viewport.zoom < 10.0 && !self.arcgis.visible.is_empty() {
                    ui.weak(
                        "Acerca a zoom ≥ 10 para ajustar sobre Cuadrícula, Celda y capas en línea.",
                    );
                }
            });
        self.snap_open = open;
        if changed {
            self.persist_snap();
        }
    }

    fn draw_settings(&mut self, ctx: &egui::Context) {
        if !self.settings_open {
            return;
        }
        let mut open = true;
        let mut coords = self.coords_format;
        egui::Window::new("Ajustes")
            .open(&mut open)
            .resizable(false)
            .collapsible(false)
            .default_width(380.0)
            .show(ctx, |ui| {
                ui.label(egui::RichText::new("Formato de coordenadas").strong());
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut coords, CoordsFormat::LatLngDec, "Decimal");
                    ui.selectable_value(&mut coords, CoordsFormat::LatLngDms, "DMS");
                    ui.selectable_value(&mut coords, CoordsFormat::Ctm12, "CTM12");
                });
                ui.add_space(6.0);
                ui.separator();
                ui.label(egui::RichText::new("Unidades de medición").strong());
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.tools.unit, tools::Unit::Auto, "Auto (m/km)");
                    ui.selectable_value(
                        &mut self.tools.unit,
                        tools::Unit::Kilometers,
                        "Siempre km",
                    );
                });
                ui.add_space(6.0);
                ui.separator();
                ui.label(egui::RichText::new("Datos locales").strong());
                ui.weak(format!("Carpeta: {}", self.data_dir.display()));
                ui.weak(format!("SQLite: {}", self.db_path.display()));
                if let Some(info) = &self.db_info {
                    ui.weak(format!(
                        "{} registros · {:.1} MB · esquema v{}",
                        info.feature_count,
                        info.size_bytes as f64 / 1_000_000.0,
                        info.schema_version
                    ));
                }
                ui.add_space(6.0);
                ui.collapsing("Diagnóstico avanzado", |ui| {
                    ui.checkbox(
                        &mut self.show_spike,
                        "Prueba de carga (Spike 20k polígonos)",
                    );
                    ui.weak(format!(
                        "Frame: {:.1} ms · FPS: {:.0} · Spike visibles: {}",
                        self.frame_ms,
                        1000.0 / self.frame_ms.max(0.001),
                        self.spike_drawn
                    ));
                    ui.weak(format!(
                        "ANM visibles: {} · consulta: {:.1} ms",
                        self.loaded_drawn, self.load_ms
                    ));
                });
            });
        self.set_coords_format(coords);
        self.settings_open = open;
    }

    fn draw_projects(&mut self, ctx: &egui::Context) {
        if !self.projects_open {
            return;
        }
        let mut open = true;
        let mut load_id = None;
        let mut delete_id = None;
        let mut save = false;
        let mut import_path: Option<PathBuf> = None;
        egui::Window::new("Proyectos y escenas")
            .open(&mut open)
            .resizable(true)
            .default_width(400.0)
            .show(ctx, |ui| {
                ui.weak("Guarda la vista actual, mapa base, capas visibles y estilos.");
                ui.add_space(4.0);
                if ui.button("Importar proyecto (.json)").clicked() {
                    import_path = rfd::FileDialog::new()
                        .add_filter("Proyecto JSON", &["json"])
                        .pick_file();
                }
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let w = (ui.available_width() - 80.0).max(160.0);
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut self.project_name)
                            .hint_text("Nombre del proyecto")
                            .desired_width(w),
                    );
                    let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    let clicked = ui
                        .add_enabled(
                            !self.project_name.trim().is_empty(),
                            egui::Button::new("Guardar"),
                        )
                        .clicked();
                    save = (enter && !self.project_name.trim().is_empty()) || clicked;
                });
                ui.separator();
                if self.projects.is_empty() {
                    ui.weak("No hay proyectos guardados aún.");
                }
                for project in &self.projects {
                    theme::card_frame().show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.label(egui::RichText::new(&project.name).strong());
                                ui.weak(&project.updated_at);
                            });
                            with_layout_right(ui, |ui| {
                                if ui.button("Eliminar").clicked() {
                                    delete_id = Some(project.id.clone());
                                }
                                if ui.button("Abrir").clicked() {
                                    load_id = Some(project.id.clone());
                                }
                            });
                        });
                    });
                    ui.add_space(2.0);
                }
            });
        self.projects_open = open;

        if let Some(path) = import_path {
            match std::fs::read_to_string(&path)
                .map_err(|error| format!("No se pudo leer el archivo: {error}"))
                .and_then(|raw| project_file::parse_project_file(&raw))
            {
                Ok(project) => {
                    self.apply_scene(&project.scene, ctx);
                    let millis = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .map(|d| d.as_millis())
                        .unwrap_or(0);
                    let id = format!("proj-{millis}-{}", self.project_seq);
                    self.project_seq += 1;
                    let scene = self.scene().to_string();
                    match self.db.save_project(
                        &id,
                        &project.name,
                        &scene,
                        &sigm_core::time::now_iso(),
                    ) {
                        Ok(()) => {
                            self.projects = self.db.list_projects().unwrap_or_default();
                            self.project_name.clear();
                            self.toast("Proyecto importado", ToastTone::Success);
                        }
                        Err(error) => {
                            self.toast(format!("No se pudo guardar: {error}"), ToastTone::Error)
                        }
                    }
                }
                Err(error) => self.toast(error, ToastTone::Error),
            }
        }
        if save {
            let millis = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0);
            let id = format!("proj-{millis}-{}", self.project_seq);
            self.project_seq += 1;
            let scene = self.scene().to_string();
            match self.db.save_project(
                &id,
                self.project_name.trim(),
                &scene,
                &sigm_core::time::now_iso(),
            ) {
                Ok(()) => {
                    self.toast("Proyecto guardado", ToastTone::Success);
                    self.projects = self.db.list_projects().unwrap_or_default();
                    self.project_name.clear();
                }
                Err(error) => self.toast(format!("No se pudo guardar: {error}"), ToastTone::Error),
            }
        }
        if let Some(id) = load_id {
            match self.db.load_project(&id) {
                Ok(Some(raw)) => match serde_json::from_str::<serde_json::Value>(&raw) {
                    Ok(scene) => {
                        self.apply_scene(&scene, ctx);
                        self.toast("Proyecto abierto", ToastTone::Success);
                    }
                    Err(error) => self.toast(format!("Escena inválida: {error}"), ToastTone::Error),
                },
                Ok(None) => self.toast("Proyecto no encontrado", ToastTone::Error),
                Err(error) => self.toast(format!("Error: {error}"), ToastTone::Error),
            }
        }
        if let Some(id) = delete_id
            && self.db.delete_project(&id).unwrap_or(false)
        {
            self.toast("Proyecto eliminado", ToastTone::Info);
            self.projects = self.db.list_projects().unwrap_or_default();
        }
    }

    fn draw_export(&mut self, ctx: &egui::Context) {
        if !self.export_open {
            return;
        }
        let mut open = true;
        let mut cancel = false;
        let mut do_export = false;
        egui::Window::new("Exportar imagen")
            .open(&mut open)
            .resizable(false)
            .collapsible(false)
            .default_width(360.0)
            .show(ctx, |ui| {
                ui.label(egui::RichText::new("Formato").strong());
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.export_format, ExportFormat::Png, "PNG (sin pérdida)");
                    ui.selectable_value(&mut self.export_format, ExportFormat::Jpeg, "JPEG (liviano)");
                });
                ui.add_space(4.0);
                ui.label(egui::RichText::new("Resolución").strong());
                egui::ComboBox::from_id_salt("export_scale")
                    .selected_text(format!("{}×", self.export_scale))
                    .show_ui(ui, |ui| {
                        for scale in [1u32, 2, 3] {
                            let label = match scale {
                                1 => "1× · pantalla",
                                2 => "2× · alta resolución",
                                _ => "3× · impresión",
                            };
                            ui.selectable_value(&mut self.export_scale, scale, label);
                        }
                    });
                ui.add_space(4.0);
                ui.label(egui::RichText::new("Título").strong());
                let width = ui.available_width();
                ui.add(
                    egui::TextEdit::singleline(&mut self.export_title)
                        .hint_text("Mapa minero")
                        .desired_width(width),
                );
                ui.checkbox(
                    &mut self.export_footer,
                    "Añadir título, fuente y fecha en la banda de pie (el aviso legal siempre se incluye)",
                );
                let out_w = self.map_rect.width() * self.map_ppp * self.export_scale as f32;
                let out_h = self.map_rect.height() * self.map_ppp * self.export_scale as f32;
                ui.weak(format!("Salida estimada: {out_w:.0} × {out_h:.0} px"));
                ui.separator();
                ui.horizontal(|ui| {
                    if ui
                        .add(egui::Button::new("Exportar imagen").fill(theme::ACCENT_SOFT))
                        .clicked()
                    {
                        do_export = true;
                    }
                    with_layout_right(ui, |ui| {
                        if ui.button("Cancelar").clicked() {
                            cancel = true;
                        }
                    });
                });
            });
        if cancel {
            open = false;
        }
        self.export_open = open;
        clamp_title(&mut self.export_title);
        if do_export {
            self.export_open = false;
            self.start_shot(ShotKind::Export, ctx);
        }
    }

    fn draw_print(&mut self, ctx: &egui::Context) {
        if !self.print_open {
            return;
        }
        let current_scale = scale_for_zoom(self.viewport.zoom, self.viewport.center.lat);
        let mut open = true;
        let mut cancel = false;
        let mut do_print = false;
        egui::Window::new("Imprimir hoja PDF")
            .open(&mut open)
            .resizable(false)
            .collapsible(false)
            .default_width(400.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Tamaño");
                    egui::ComboBox::from_id_salt("print_layout")
                        .selected_text(self.print_layout.name())
                        .show_ui(ui, |ui| {
                            for layout in PrintLayout::all() {
                                if ui
                                    .selectable_value(&mut self.print_layout, layout, layout.name())
                                    .clicked()
                                {
                                    self.print_orientation = if layout == PrintLayout::Tabloid {
                                        Orientation::Landscape
                                    } else {
                                        Orientation::Portrait
                                    };
                                }
                            }
                        });
                });
                ui.horizontal(|ui| {
                    ui.label("Orientación");
                    ui.selectable_value(
                        &mut self.print_orientation,
                        Orientation::Portrait,
                        "Vertical",
                    );
                    ui.selectable_value(
                        &mut self.print_orientation,
                        Orientation::Landscape,
                        "Horizontal",
                    );
                });
                ui.horizontal(|ui| {
                    ui.label("Escala");
                    egui::ComboBox::from_id_salt("print_scale")
                        .selected_text(match self.print_scale {
                            None => format!("Actual ({})", format_scale(current_scale)),
                            Some(scale) => format_scale(scale as f64),
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.print_scale, None, "Actual");
                            for scale in PRINT_SCALES {
                                ui.selectable_value(
                                    &mut self.print_scale,
                                    Some(scale),
                                    format_scale(scale as f64),
                                );
                            }
                        });
                });
                ui.separator();
                ui.label(egui::RichText::new("Título del mapa").strong());
                let width = ui.available_width();
                ui.add(
                    egui::TextEdit::singleline(&mut self.export_title)
                        .hint_text("Mapa minero")
                        .desired_width(width),
                );
                ui.separator();
                ui.label(egui::RichText::new("Incluir en la leyenda").strong());
                ui.checkbox(&mut self.print_legend.anm_layers, "Capas ANM visibles");
                ui.checkbox(&mut self.print_legend.measurements, "Mediciones");
                ui.checkbox(&mut self.print_legend.drawings, "Dibujos");
                ui.checkbox(&mut self.print_legend.coords, "Coordenadas capturadas");
                ui.separator();
                ui.horizontal(|ui| {
                    if ui
                        .add(egui::Button::new("Generar PDF").fill(theme::ACCENT_SOFT))
                        .clicked()
                    {
                        do_print = true;
                    }
                    with_layout_right(ui, |ui| {
                        if ui.button("Cancelar").clicked() {
                            cancel = true;
                        }
                    });
                });
            });
        if cancel {
            open = false;
        }
        self.print_open = open;
        clamp_title(&mut self.export_title);
        if do_print {
            self.print_open = false;
            self.start_shot(ShotKind::Print, ctx);
        }
    }

    fn draw_palette(&mut self, ctx: &egui::Context) {
        if !self.palette_open {
            return;
        }
        let actions: [(&str, PaletteAction); 15] = [
            ("Centrar en Colombia", PaletteAction::CenterColombia),
            ("Centrar en Bogotá", PaletteAction::CenterBogota),
            ("Acercar mapa", PaletteAction::ZoomIn),
            ("Alejar mapa", PaletteAction::ZoomOut),
            ("Herramienta: Mover", PaletteAction::Tool(ActiveTool::Pan)),
            (
                "Medir distancia",
                PaletteAction::Tool(ActiveTool::MeasureDistance),
            ),
            ("Medir área", PaletteAction::Tool(ActiveTool::MeasureArea)),
            ("Dibujar punto", PaletteAction::Tool(ActiveTool::DrawPoint)),
            ("Dibujar línea", PaletteAction::Tool(ActiveTool::DrawLine)),
            (
                "Dibujar polígono",
                PaletteAction::Tool(ActiveTool::DrawPolygon),
            ),
            (
                "Añadir nota de texto",
                PaletteAction::Tool(ActiveTool::DrawText),
            ),
            (
                "Capturar coordenadas",
                PaletteAction::Tool(ActiveTool::CaptureCoords),
            ),
            ("Sincronizar todas las capas ANM", PaletteAction::SyncAll),
            ("Exportar imagen…", PaletteAction::Export),
            ("Imprimir hoja PDF…", PaletteAction::Print),
        ];
        let query = self.palette_query.to_lowercase();
        let mut chosen = None;
        let mut open = true;
        let enter_pressed = ctx.input(|i| i.key_pressed(egui::Key::Enter));
        egui::Window::new("Paleta de comandos")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 90.0))
            .default_width(420.0)
            .show(ctx, |ui| {
                let width = ui.available_width();
                let response = ui.add(
                    egui::TextEdit::singleline(&mut self.palette_query)
                        .hint_text("Escribe una acción y pulsa Enter…")
                        .desired_width(width),
                );
                response.request_focus();
                ui.separator();
                let mut first_match = None;
                for (label, action) in actions.iter() {
                    if !query.is_empty() && !label.to_lowercase().contains(&query) {
                        continue;
                    }
                    if first_match.is_none() {
                        first_match = Some(*action);
                    }
                    if ui.selectable_label(false, *label).clicked() {
                        chosen = Some(*action);
                    }
                }
                if chosen.is_none() && enter_pressed {
                    chosen = first_match;
                }
            });
        self.palette_open = open;
        if let Some(action) = chosen {
            self.palette_open = false;
            self.run_palette_action(action);
        }
    }

    fn run_palette_action(&mut self, action: PaletteAction) {
        match action {
            PaletteAction::CenterColombia => {
                self.map_memory
                    .center_at(lon_lat(COLOMBIA_CENTER.0, COLOMBIA_CENTER.1));
                let _ = self.map_memory.set_zoom(COLOMBIA_ZOOM);
            }
            PaletteAction::CenterBogota => {
                self.map_memory.center_at(lon_lat(BOGOTA.0, BOGOTA.1));
                let _ = self.map_memory.set_zoom(11.0);
            }
            PaletteAction::ZoomIn => {
                let _ = self.map_memory.zoom_in();
            }
            PaletteAction::ZoomOut => {
                let _ = self.map_memory.zoom_out();
            }
            PaletteAction::Tool(tool) => {
                self.tools.set_active(tool);
                self.status = format!("Herramienta: {}", tool_label(tool));
            }
            PaletteAction::SyncAll => {
                self.start_sync(ANM_LAYERS.iter().map(|def| def.id.to_string()).collect());
            }
            PaletteAction::Export => self.export_open = true,
            PaletteAction::Print => self.print_open = true,
        }
    }

    fn draw_toasts(&mut self, ctx: &egui::Context) {
        if self.pending_shot.is_some() {
            return;
        }
        let now = Instant::now();
        self.toasts
            .retain(|(_, created)| now.duration_since(*created) < Duration::from_secs(4));
        if self.toasts.is_empty() {
            return;
        }
        egui::Area::new(egui::Id::unique("toasts"))
            .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-16.0, -44.0))
            .show(ctx, |ui| {
                for (toast, _) in &self.toasts {
                    let color = match toast.tone {
                        ToastTone::Info => theme::INFO,
                        ToastTone::Success => theme::SUCCESS,
                        ToastTone::Error => theme::DANGER,
                    };
                    egui::Frame::new()
                        .fill(theme::BG_SURFACE)
                        .stroke(egui::Stroke::new(1.0, color.gamma_multiply(0.6)))
                        .corner_radius(egui::CornerRadius::same(8))
                        .inner_margin(egui::Margin::symmetric(12, 8))
                        .show(ui, |ui| {
                            ui.colored_label(color, &toast.text);
                        });
                    ui.add_space(4.0);
                }
            });
        ctx.request_repaint_after(Duration::from_millis(250));
    }

    fn start_sync(&mut self, layer_ids: Vec<String>) {
        if self.syncing() || layer_ids.is_empty() {
            return;
        }
        let (tx, rx) = channel();
        spawn_sync(
            self.db_path.clone(),
            AnmStore::new(&self.data_dir),
            layer_ids,
            tx,
        );
        self.sync_rx = Some(rx);
        self.progress = None;
        self.status = "Sincronizando ANM…".to_string();
    }

    fn poll_sync(&mut self) {
        let Some(rx) = self.sync_rx.take() else {
            return;
        };
        let mut finished = false;
        let mut disconnected = false;
        loop {
            match rx.try_recv() {
                Ok(SyncEvent::Progress(progress)) => {
                    if progress.phase != Phase::Done {
                        self.progress = Some(progress);
                    }
                }
                Ok(SyncEvent::LayerDone {
                    layer_id,
                    features,
                    bytes,
                }) => {
                    self.status = format!(
                        "{}: {} registros ({:.1} MB)",
                        layer_name(&layer_id),
                        features,
                        bytes as f64 / 1_000_000.0
                    );
                }
                Ok(SyncEvent::LayerFailed {
                    layer_id,
                    message,
                    kept_previous,
                }) => {
                    let text = if layer_id.is_empty() {
                        message
                    } else if kept_previous {
                        format!(
                            "{}: {message}. Se conserva la última versión válida.",
                            layer_name(&layer_id)
                        )
                    } else {
                        format!("{}: {message}", layer_name(&layer_id))
                    };
                    self.status = text.clone();
                    self.toast(text, ToastTone::Error);
                }
                Ok(SyncEvent::Finished {
                    total_features,
                    took_ms,
                }) => {
                    let text = format!(
                        "Sincronización completa: {total_features} registros en {:.1} s",
                        took_ms as f64 / 1000.0
                    );
                    self.status = text.clone();
                    self.toast(text, ToastTone::Success);
                    finished = true;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    disconnected = true;
                    break;
                }
            }
        }
        if finished || disconnected {
            self.progress = None;
            self.layers = self.store.statuses(&self.db);
            self.db_info = self.db.info().ok();
            for layer in &self.layers {
                if layer.synced {
                    self.visible_layers.insert(layer.id.clone());
                }
            }
            self.persist_visible_layers();
            self.reload_requested = true;
            self.refresh_search();
            if disconnected && !finished {
                self.status = "Sincronización interrumpida".to_string();
                self.toast(
                    "El hilo de sincronización finalizó inesperadamente",
                    ToastTone::Error,
                );
            }
        } else {
            self.sync_rx = Some(rx);
        }
    }

    fn refresh_search(&mut self) {
        let query = self.search_query.trim().to_string();
        if query.is_empty() {
            self.hits.clear();
            return;
        }
        let filter =
            (!self.search_layer_filter.is_empty()).then_some(self.search_layer_filter.as_str());
        match self.db.search_filtered(&query, filter, SEARCH_LIMIT) {
            Ok(hits) => self.hits = hits,
            Err(error) => self.status = format!("Búsqueda: {error}"),
        }
    }

    fn jump_to(&mut self, bbox: Bbox) {
        let center = bbox.center();
        self.jump = Some((center.lng, center.lat, zoom_for_bbox(bbox)));
    }

    fn draw_top_bar(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        egui::Panel::top("top_bar")
            .frame(
                egui::Frame::new()
                    .fill(theme::BG_PANEL)
                    .stroke(egui::Stroke::new(1.0, theme::BORDER))
                    .inner_margin(egui::Margin::symmetric(12, 8)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    // Brand + sidebar toggle
                    let toggle_label = if self.sidebar_open { "◧" } else { "☰" };
                    if ui
                        .button(toggle_label)
                        .on_hover_text("Mostrar / ocultar panel lateral")
                        .clicked()
                    {
                        self.sidebar_open = !self.sidebar_open;
                    }
                    ui.label(
                        egui::RichText::new("SIGM")
                            .strong()
                            .size(16.0)
                            .color(theme::ACCENT),
                    );
                    ui.label(egui::RichText::new("Desktop").strong().size(15.0));
                    theme::badge(ui, &format!("v{}", sigm_core::version()), theme::TEXT_MUTED);

                    ui.separator();

                    // Tools strip
                    let current = self.tools.active;
                    for (tool, label, tip) in [
                        (ActiveTool::Pan, "Mover", "Desplazar mapa y consultar"),
                        (
                            ActiveTool::MeasureDistance,
                            "Distancia",
                            "Medir distancia geodésica",
                        ),
                        (ActiveTool::MeasureArea, "Área", "Medir área y perímetro"),
                        (ActiveTool::DrawPoint, "Punto", "Marcar punto"),
                        (ActiveTool::DrawLine, "Línea", "Dibujar polilínea"),
                        (ActiveTool::DrawPolygon, "Polígono", "Dibujar polígono"),
                        (ActiveTool::DrawText, "Nota", "Añadir etiqueta de texto"),
                        (ActiveTool::CaptureCoords, "Coords", "Capturar coordenadas"),
                    ] {
                        let active = current == tool;
                        let resp = ui.selectable_label(active, label).on_hover_text(tip);
                        if resp.clicked() {
                            self.tools.set_active(tool);
                            self.status = format!("Herramienta: {}", tool_label(tool));
                            if tool == ActiveTool::DrawText {
                                self.sidebar_open = true;
                                self.sidebar_tab = SidebarTab::MyData;
                            }
                        }
                    }

                    ui.separator();
                    let snap_label = if self.snap_config.enabled {
                        "Ajuste: ON"
                    } else {
                        "Ajuste"
                    };
                    if ui
                        .selectable_label(self.snap_config.enabled || self.snap_open, snap_label)
                        .on_hover_text("Configurar capas de ajuste / snap (atajo S)")
                        .clicked()
                    {
                        self.snap_open = !self.snap_open;
                    }

                    // Right-aligned actions & basemap
                    with_layout_right(ui, |ui| {
                        if ui
                            .button("⌘K")
                            .on_hover_text("Paleta de comandos (Ctrl+K)")
                            .clicked()
                        {
                            self.palette_open = true;
                            self.palette_query.clear();
                        }
                        if ui
                            .button("Ajustes")
                            .on_hover_text("Coordenadas, unidades y diagnóstico")
                            .clicked()
                        {
                            self.settings_open = true;
                        }
                        if ui.button("Proyectos").clicked() {
                            self.projects = self.db.list_projects().unwrap_or_default();
                            self.projects_open = true;
                        }
                        if ui
                            .button("Imprimir")
                            .on_hover_text("Generar hoja PDF")
                            .clicked()
                        {
                            self.print_open = true;
                        }
                        if ui
                            .button("Exportar")
                            .on_hover_text("Guardar imagen PNG/JPEG (Ctrl+E)")
                            .clicked()
                        {
                            self.export_open = true;
                        }

                        ui.separator();

                        if self.wayback_active {
                            let releases = self.wayback.clone().unwrap_or_default();
                            let current_date = releases
                                .get(self.wayback_index)
                                .map(|r| r.date.clone())
                                .unwrap_or_default();
                            let mut selected = self.wayback_index;
                            egui::ComboBox::from_id_salt("wayback_release")
                                .width(105.0)
                                .selected_text(current_date)
                                .show_ui(ui, |ui| {
                                    for (index, release) in releases.iter().enumerate() {
                                        if ui
                                            .selectable_label(selected == index, &release.date)
                                            .on_hover_text(&release.title)
                                            .clicked()
                                        {
                                            selected = index;
                                        }
                                    }
                                });
                            if selected != self.wayback_index {
                                self.wayback_index = selected;
                                if let Some(release) = releases.get(selected) {
                                    self.set_wayback(release, &ctx);
                                }
                            }
                        }

                        let mut new_basemap = None;
                        let mut want_wayback = false;
                        egui::ComboBox::from_id_salt("basemap")
                            .width(140.0)
                            .selected_text(if self.wayback_active {
                                "Wayback"
                            } else {
                                self.basemap.label()
                            })
                            .show_ui(ui, |ui| {
                                for def in basemaps::BASEMAPS.iter() {
                                    if ui
                                        .selectable_label(
                                            !self.wayback_active && self.basemap == def.id,
                                            def.name,
                                        )
                                        .on_hover_text(def.hint)
                                        .clicked()
                                    {
                                        new_basemap = Some(def.id);
                                    }
                                }
                                ui.separator();
                                if ui
                                    .selectable_label(self.wayback_active, "Wayback (histórico)")
                                    .on_hover_text("Imágenes satelitales de archivo de Esri")
                                    .clicked()
                                {
                                    want_wayback = true;
                                }
                            });
                        if let Some(id) = new_basemap {
                            self.set_basemap(id, &ctx);
                        }
                        if want_wayback {
                            if let Some(releases) = self.wayback.clone() {
                                if let Some(release) = releases.get(self.wayback_index) {
                                    self.set_wayback(release, &ctx);
                                }
                            } else {
                                self.request_wayback();
                            }
                        }
                    });
                });
            });
    }

    fn draw_sidebar(&mut self, ui: &mut egui::Ui) {
        if !self.sidebar_open {
            return;
        }
        let ctx = ui.ctx().clone();
        egui::Panel::left("layer_panel")
            .resizable(true)
            .default_size(320.0)
            .size_range(270.0..=480.0)
            .frame(
                egui::Frame::new()
                    .fill(theme::BG_PANEL)
                    .stroke(egui::Stroke::new(1.0, theme::BORDER))
                    .inner_margin(egui::Margin::same(10)),
            )
            .show(ui, |ui| {
                // Segmented tab bar
                let (m, d, c) = self.tools.counts();
                let my_count = m + d + c;
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.sidebar_tab, SidebarTab::Layers, "Capas");
                    let search_label = if self.hits.is_empty() {
                        "Buscar".to_string()
                    } else {
                        format!("Buscar ({})", self.hits.len())
                    };
                    ui.selectable_value(&mut self.sidebar_tab, SidebarTab::Search, search_label);
                    let my_label = if my_count == 0 {
                        "Mis datos".to_string()
                    } else {
                        format!("Mis datos ({my_count})")
                    };
                    ui.selectable_value(&mut self.sidebar_tab, SidebarTab::MyData, my_label);
                });
                ui.add_space(6.0);
                ui.separator();
                ui.add_space(4.0);

                egui::ScrollArea::vertical()
                    .id_salt("sidebar_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| match self.sidebar_tab {
                        SidebarTab::Layers => self.draw_tab_layers(ui),
                        SidebarTab::Search => self.draw_tab_search(ui, &ctx),
                        SidebarTab::MyData => self.draw_tab_my_data(ui),
                    });
            });
    }

    fn draw_tab_layers(&mut self, ui: &mut egui::Ui) {
        let total_records = self.db_info.as_ref().map(|i| i.feature_count).unwrap_or(0);
        let syncing = self.syncing();

        // Friendly onboarding card if no ANM data downloaded yet
        if total_records == 0 && !syncing {
            theme::card_frame().show(ui, |ui| {
                ui.label(egui::RichText::new("Sin datos locales ANM").strong().color(theme::ACCENT));
                ui.weak("Descarga las capas de la Agencia Nacional de Minería para consultar y buscar sin conexión.");
                ui.add_space(4.0);
                if ui
                    .add(egui::Button::new("Descargar Título vigente").fill(theme::ACCENT_SOFT))
                    .clicked()
                {
                    self.start_sync(vec!["titulo-vigente".to_string()]);
                }
            });
            ui.add_space(8.0);
        }

        // ANM layers card
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Capas ANM (Local)").strong());
            with_layout_right(ui, |ui| {
                if ui
                    .add_enabled(!syncing, egui::Button::new("Todo").small())
                    .on_hover_text("Descargar todas las capas ANM")
                    .clicked()
                {
                    self.start_sync(ANM_LAYERS.iter().map(|def| def.id.to_string()).collect());
                }
                if ui
                    .add_enabled(!syncing, egui::Button::new("Sincronizar").small())
                    .on_hover_text("Sincronizar capas marcadas o Título vigente")
                    .clicked()
                {
                    let ids: Vec<String> = if self.visible_layers.is_empty() {
                        vec!["titulo-vigente".to_string()]
                    } else {
                        self.visible_layers.iter().cloned().collect()
                    };
                    self.start_sync(ids);
                }
            });
        });
        if let Some(progress) = &self.progress {
            let fraction = if progress.total > 0 {
                progress.fetched as f32 / progress.total as f32
            } else {
                0.0
            };
            ui.add(egui::ProgressBar::new(fraction).text(format!(
                "{} · {}/{}",
                layer_name(&progress.layer_id),
                progress.fetched,
                progress.total
            )));
        }
        ui.add_space(2.0);
        let mut toggles: Vec<(String, bool)> = Vec::new();
        for status in &self.layers {
            let row = ui.horizontal(|ui| {
                let mut checked = self.visible_layers.contains(&status.id);
                if ui.checkbox(&mut checked, "").changed() {
                    toggles.push((status.id.clone(), checked));
                }
                let color = self
                    .styles
                    .get(&status.id)
                    .map(|s| hex_color(&s.color))
                    .unwrap_or_else(|| hex_color(&status.color));
                let (rect, _) =
                    ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
                ui.painter().rect_filled(rect, 2.5, color);
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        ui.label(status.name.as_str());
                        with_layout_right(ui, |ui| {
                            if status.synced {
                                ui.weak(format!("{}", status.features));
                            } else {
                                ui.weak("—");
                            }
                        });
                    });
                    let freshness = freshness_label(status.age_seconds);
                    match status.availability {
                        LayerAvailability::Available => {
                            if status.last_error.is_some() {
                                ui.label(
                                    egui::RichText::new(format!(
                                        "Mostrando última versión válida (caché local, {freshness}); el último intento falló"
                                    ))
                                    .color(theme::ACCENT)
                                    .small(),
                                );
                            } else {
                                ui.weak(
                                    egui::RichText::new(format!(
                                        "Copia local · actualizada {freshness}"
                                    ))
                                    .small(),
                                );
                            }
                        }
                        LayerAvailability::Unavailable => {
                            ui.label(
                                egui::RichText::new("No disponible · el último intento falló")
                                    .color(theme::ACCENT)
                                    .small(),
                            );
                        }
                        LayerAvailability::Never => {
                            ui.weak(egui::RichText::new("Sin datos locales").small());
                        }
                    }
                });
            });
            let tooltip = format!(
                "Fuente: {}\nÚltimo intento: {}\nÚltima sincronización exitosa: {}\nVersión de datos: {}\nEstado: {}\nÚltimo error: {}",
                status.source,
                status.last_attempt_at.as_deref().unwrap_or("—"),
                status.last_success_at.as_deref().unwrap_or("—"),
                status.version_id.as_deref().unwrap_or("—"),
                status.availability.as_str(),
                status.last_error.as_deref().unwrap_or("—"),
            );
            row.response.on_hover_text(tooltip);
        }
        let mut changed_vis = false;
        for (id, checked) in toggles {
            if checked {
                self.visible_layers.insert(id);
            } else {
                self.visible_layers.remove(&id);
            }
            changed_vis = true;
        }
        if changed_vis {
            self.persist_visible_layers();
            self.reload_requested = true;
        }

        if !self.visible_layers.is_empty() {
            ui.add_space(4.0);
            ui.collapsing("Estilos y opacidad", |ui| {
                let ids: Vec<String> = self.visible_layers.iter().cloned().collect();
                for id in ids {
                    let name = layer_name(&id).to_string();
                    let mut style = self.styles.get(&id).cloned().unwrap_or_else(|| LayerStyle {
                        color: layer_def(&id)
                            .map(|def| def.color.to_string())
                            .unwrap_or_else(|| "#f59e0b".to_string()),
                        opacity: 0.45,
                        width: 1.5,
                    });
                    let mut color = hex_color(&style.color);
                    let mut changed = false;
                    ui.horizontal(|ui| {
                        if ui.color_edit_button_srgba(&mut color).changed() {
                            style.color =
                                format!("#{:02x}{:02x}{:02x}", color.r(), color.g(), color.b());
                            changed = true;
                        }
                        ui.label(name);
                    });
                    ui.horizontal(|ui| {
                        ui.weak("Relleno");
                        if ui
                            .add(egui::Slider::new(&mut style.opacity, 0.0..=1.0).show_value(false))
                            .changed()
                        {
                            changed = true;
                        }
                        ui.weak("Grosor");
                        if ui
                            .add(egui::Slider::new(&mut style.width, 0.5..=6.0).show_value(false))
                            .changed()
                        {
                            changed = true;
                        }
                    });
                    if changed {
                        self.styles.insert(id.clone(), style);
                        self.styles_dirty = true;
                    }
                }
                if ui.small_button("Restablecer estilos").clicked() {
                    self.styles.clear();
                    self.styles_dirty = true;
                }
            });

            ui.collapsing("Orden de dibujo", |ui| {
                let mut changed = false;
                let mut move_up = None;
                let mut move_down = None;
                let visible: Vec<String> = self
                    .layer_order
                    .iter()
                    .filter(|id| self.visible_layers.contains(*id))
                    .cloned()
                    .collect();
                for (index, id) in visible.iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.label(layer_name(id));
                        with_layout_right(ui, |ui| {
                            if ui
                                .add_enabled(
                                    index + 1 < visible.len(),
                                    egui::Button::new("↓").small(),
                                )
                                .clicked()
                            {
                                move_down = Some(index);
                            }
                            if ui
                                .add_enabled(index > 0, egui::Button::new("↑").small())
                                .clicked()
                            {
                                move_up = Some(index);
                            }
                        });
                    });
                }
                if let Some(index) = move_up.or(move_down) {
                    let target = if move_up.is_some() {
                        index - 1
                    } else {
                        index + 1
                    };
                    if let (Some(source_id), Some(target_id)) =
                        (visible.get(index), visible.get(target))
                        && let (Some(sp), Some(tp)) = (
                            self.layer_order.iter().position(|id| id == source_id),
                            self.layer_order.iter().position(|id| id == target_id),
                        )
                    {
                        self.layer_order.swap(sp, tp);
                        changed = true;
                    }
                }
                if changed {
                    if let Ok(raw) = serde_json::to_string(&self.layer_order) {
                        let _ = self.db.set_pref("layerOrder", &raw);
                    }
                    self.reload_requested = true;
                }
            });
        }

        ui.add_space(10.0);
        ui.separator();
        ui.add_space(6.0);

        // ArcGIS context layers (grouped, searchable, collapsible)
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Capas SIGM (Contexto)").strong());
            with_layout_right(ui, |ui| {
                if self.arcgis.loading_catalog {
                    ui.spinner();
                } else if ui.small_button("Recargar").clicked() {
                    self.arcgis.request_catalog();
                }
            });
        });
        if let Some(warning) = self.arcgis.catalog_warning() {
            ui.label(egui::RichText::new(warning).color(theme::ACCENT).small());
        } else if self.arcgis.catalog_state == CatalogState::LiveComplete
            && !self.arcgis.catalog.is_empty()
        {
            let saved_at = self.arcgis.catalog_saved_at.as_deref().unwrap_or("—");
            ui.weak(
                egui::RichText::new(format!("Catálogo en vivo · última consulta {saved_at}"))
                    .small(),
            );
        }
        if let Some(error) = &self.arcgis.error {
            ui.colored_label(theme::DANGER, error);
        }
        if !self.arcgis.catalog.is_empty() {
            let filter_w = ui.available_width();
            ui.add(
                egui::TextEdit::singleline(&mut self.sigm_filter)
                    .hint_text("Filtrar capas de contexto…")
                    .desired_width(filter_w),
            );
            let q = self.sigm_filter.trim().to_lowercase();

            // Group layers preserving order
            let mut groups: LayerGroupRows = BTreeMap::new();
            for meta in &self.arcgis.catalog {
                if !q.is_empty() && !meta.name.to_lowercase().contains(&q) {
                    continue;
                }
                groups.entry(meta.group_label.clone()).or_default().push((
                    meta.service_id.clone(),
                    meta.layer_id,
                    meta.name.clone(),
                    meta.color.clone(),
                ));
            }

            let mut toggles: Vec<((String, i64), bool)> = Vec::new();
            for (group_label, items) in &groups {
                let active_count = items
                    .iter()
                    .filter(|(s, id, _, _)| self.arcgis.visible.contains(&(s.clone(), *id)))
                    .count();
                let header = if active_count > 0 {
                    format!("{group_label} ({active_count}/{})", items.len())
                } else {
                    format!("{group_label} ({})", items.len())
                };
                egui::CollapsingHeader::new(header)
                    .default_open(!q.is_empty())
                    .show(ui, |ui| {
                        for (service_id, layer_id, name, color_opt) in items {
                            let key = (service_id.clone(), *layer_id);
                            let mut checked = self.arcgis.visible.contains(&key);
                            ui.horizontal(|ui| {
                                if ui.checkbox(&mut checked, "").changed() {
                                    toggles.push((key.clone(), checked));
                                }
                                let color = color_opt
                                    .as_deref()
                                    .map(hex_color)
                                    .unwrap_or(theme::TEXT_MUTED);
                                let (rect, _) = ui.allocate_exact_size(
                                    egui::vec2(8.0, 8.0),
                                    egui::Sense::hover(),
                                );
                                ui.painter().rect_filled(rect, 2.0, color);
                                ui.label(name.as_str());
                            });
                        }
                    });
            }
            for (key, checked) in toggles {
                if checked {
                    self.arcgis.visible.insert(key);
                } else {
                    self.arcgis.visible.remove(&key);
                }
            }

            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.weak("Opacidad");
                ui.add(egui::Slider::new(&mut self.arcgis.opacity, 0.1..=1.0));
            });
            if !self.arcgis.visible.is_empty() {
                let mut services: Vec<String> = self
                    .arcgis
                    .visible
                    .iter()
                    .map(|(service, _)| service.clone())
                    .collect();
                services.sort();
                services.dedup();
                ui.collapsing("Opacidad por servicio", |ui| {
                    for service in services {
                        let mut value = self
                            .arcgis
                            .service_opacity
                            .get(&service)
                            .copied()
                            .unwrap_or(self.arcgis.opacity);
                        if ui
                            .add(egui::Slider::new(&mut value, 0.1..=1.0).text(&service))
                            .changed()
                        {
                            self.arcgis.service_opacity.insert(service, value);
                        }
                    }
                });
            }
        }
    }

    fn draw_tab_search(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.label(egui::RichText::new("Búsqueda de registros").strong());
        let search_w = ui.available_width();
        let response = ui.add(
            egui::TextEdit::singleline(&mut self.search_query)
                .hint_text("Expediente, titular, municipio, mineral…")
                .desired_width(search_w),
        );
        let enter = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let mut filter_changed = false;
        ui.horizontal(|ui| {
            ui.weak("Capa");
            let selected_label = if self.search_layer_filter.is_empty() {
                "Todas las capas"
            } else {
                layer_name(&self.search_layer_filter)
            };
            egui::ComboBox::from_id_salt("search_layer_filter")
                .width((ui.available_width() - 4.0).max(120.0))
                .selected_text(selected_label)
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_value(
                            &mut self.search_layer_filter,
                            String::new(),
                            "Todas las capas",
                        )
                        .clicked()
                    {
                        filter_changed = true;
                    }
                    for def in ANM_LAYERS {
                        if ui
                            .selectable_value(
                                &mut self.search_layer_filter,
                                def.id.to_string(),
                                def.name,
                            )
                            .clicked()
                        {
                            filter_changed = true;
                        }
                    }
                });
        });
        if enter || filter_changed || (response.changed() && self.search_query.trim().len() >= 2) {
            self.refresh_search();
        }

        ui.add_space(4.0);
        if self.search_query.trim().is_empty() {
            ui.weak("Escribe al menos 2 caracteres para buscar en SQLite (FTS5).");
        } else if self.hits.is_empty() {
            ui.weak("Sin coincidencias para esta búsqueda.");
        } else {
            ui.weak(format!("{} resultados", self.hits.len()));
            let mut clicked = None;
            for (index, hit) in self.hits.iter().enumerate() {
                let is_selected = self
                    .selected_feature
                    .as_ref()
                    .is_some_and(|s| s.id == hit.id);
                let color = layer_def(&hit.layer_id)
                    .map(|d| hex_color(d.color))
                    .unwrap_or(theme::TEXT_MUTED);
                let sigm = &hit.props["_sigm"];
                let exp = sigm
                    .get("expediente")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let mpio = sigm
                    .get("municipios")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let subtitle = match (exp.is_empty(), mpio.is_empty()) {
                    (false, false) => format!("{exp} · {mpio}"),
                    (false, true) => exp.to_string(),
                    (true, false) => mpio.to_string(),
                    (true, true) => layer_name(&hit.layer_id).to_string(),
                };
                let frame = if is_selected {
                    egui::Frame::new()
                        .fill(theme::ACCENT_SOFT)
                        .stroke(egui::Stroke::new(1.0, theme::ACCENT))
                        .corner_radius(egui::CornerRadius::same(6))
                        .inner_margin(egui::Margin::symmetric(8, 6))
                } else {
                    egui::Frame::new()
                        .fill(theme::BG_SURFACE)
                        .stroke(egui::Stroke::new(1.0, theme::BORDER))
                        .corner_radius(egui::CornerRadius::same(6))
                        .inner_margin(egui::Margin::symmetric(8, 6))
                };
                let resp = frame
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let (dot, _) =
                                ui.allocate_exact_size(egui::vec2(7.0, 7.0), egui::Sense::hover());
                            ui.painter().circle_filled(dot.center(), 3.5, color);
                            ui.label(egui::RichText::new(feature_name(hit)).strong());
                        });
                        ui.weak(subtitle);
                    })
                    .response
                    .interact(egui::Sense::click());
                if resp.clicked() {
                    clicked = Some(index);
                }
                ui.add_space(2.0);
            }
            if let Some(index) = clicked {
                let hit = self.hits[index].clone();
                self.jump_to(hit.bbox);
                self.select_feature(Some(hit));
            }
        }

        ui.add_space(10.0);
        ui.separator();
        ui.add_space(6.0);
        ui.label(egui::RichText::new("Ir a coordenada").strong());
        ui.horizontal(|ui| {
            let w = (ui.available_width() - 48.0).max(80.0);
            let resp = ui.add(
                egui::TextEdit::singleline(&mut self.goto_input)
                    .hint_text("lat, lng  o  E, N CTM12")
                    .desired_width(w),
            );
            let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if ui.button("Ir").clicked() || enter {
                match self.parse_goto() {
                    Ok((lng, lat, zoom)) => {
                        self.jump = Some((lng, lat, zoom));
                        self.status = format!("Centrado en {lat:.4}, {lng:.4}");
                    }
                    Err(error) => self.toast(error.to_string(), ToastTone::Error),
                }
            }
        });

        ui.add_space(10.0);
        ui.separator();
        ui.add_space(6.0);
        ui.label(egui::RichText::new("Archivo PMTiles local").strong());
        if let Some(path) = self.pmtiles_path.clone() {
            ui.weak(
                path.file_name()
                    .map(|name| name.to_string_lossy().to_string())
                    .unwrap_or_default(),
            );
            if ui.button("Cerrar PMTiles").clicked() {
                self.set_basemap(self.basemap, ctx);
            }
        } else if ui
            .button("Abrir PMTiles…")
            .on_hover_text("Cargar archivo local .pmtiles (teselas ráster)")
            .clicked()
            && let Some(path) = rfd::FileDialog::new()
                .add_filter("PMTiles", &["pmtiles"])
                .pick_file()
        {
            self.open_pmtiles(path, ctx);
        }
    }

    fn draw_tab_my_data(&mut self, ui: &mut egui::Ui) {
        if self.tools.active == ActiveTool::DrawText {
            theme::card_frame().show(ui, |ui| {
                ui.label(egui::RichText::new("Texto de la nota").strong());
                let w = ui.available_width();
                ui.add(
                    egui::TextEdit::singleline(&mut self.tools.text_label)
                        .hint_text("Escribe el texto a colocar…")
                        .desired_width(w),
                );
                ui.weak("Haz clic en el mapa para insertar la etiqueta.");
            });
            ui.add_space(8.0);
        }

        theme::card_frame().show(ui, |ui| {
            ui.label(egui::RichText::new("Añadir coordenada manual").strong());
            ui.horizontal(|ui| {
                let w = (ui.available_width() - 62.0).max(100.0);
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut self.manual_coord_input)
                        .hint_text("lat, lng  o  E, N CTM12")
                        .desired_width(w),
                );
                let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if ui.button("Añadir").clicked() || enter {
                    match parse_coord_input(&self.manual_coord_input) {
                        Ok(point) => {
                            let prev = self.tools.active;
                            self.tools.set_active(ActiveTool::CaptureCoords);
                            self.tools.click(point);
                            self.tools.set_active(prev);
                            self.jump = Some((point.lng, point.lat, self.viewport.zoom.max(13.0)));
                            self.manual_coord_input.clear();
                            self.toast("Coordenada añadida", ToastTone::Success);
                        }
                        Err(error) => self.toast(error.to_string(), ToastTone::Error),
                    }
                }
            });
        });
        ui.add_space(8.0);

        if self.tools.is_empty() {
            ui.weak("Aquí aparecerán tus mediciones, dibujos, notas y coordenadas capturadas.");
            ui.add_space(6.0);
            ui.weak("Usa las herramientas de la barra superior para crear elementos en el mapa.");
            return;
        }

        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Elementos creados").strong());
            with_layout_right(ui, |ui| {
                if ui.small_button("Limpiar todo").clicked() {
                    self.tools.clear();
                    self.toast("Elementos eliminados", ToastTone::Info);
                }
            });
        });
        ui.weak(tools::MEASUREMENT_NOTE);
        ui.add_space(4.0);

        let mut toggle_shape = None;
        let mut remove_shape = None;
        let mut zoom_bbox = None;
        for shape in self.tools.shapes() {
            let metric = shape.metric_text(self.tools.unit);
            let area_outside_domain = shape
                .area_evaluation()
                .is_some_and(|evaluation| !evaluation.is_within_domain());
            theme::card_frame().show(ui, |ui| {
                ui.horizontal(|ui| {
                    let mut vis = shape.visible;
                    if ui.checkbox(&mut vis, "").changed() {
                        toggle_shape = Some(shape.id);
                    }
                    ui.vertical(|ui| {
                        ui.label(egui::RichText::new(&shape.name).strong());
                        if let Some(m) = metric {
                            if area_outside_domain {
                                ui.colored_label(theme::ACCENT, m);
                            } else {
                                ui.weak(m);
                            }
                        }
                    });
                    with_layout_right(ui, |ui| {
                        if ui.small_button("×").on_hover_text("Eliminar").clicked() {
                            remove_shape = Some(shape.id);
                        }
                        if let Some(bbox) = shape.bbox()
                            && ui
                                .small_button("Ir")
                                .on_hover_text("Centrar en mapa")
                                .clicked()
                        {
                            zoom_bbox = Some(bbox);
                        }
                    });
                });
            });
            ui.add_space(2.0);
        }
        if let Some(id) = toggle_shape {
            self.tools.toggle_shape(id);
        }
        if let Some(id) = remove_shape {
            self.tools.remove_shape(id);
        }
        if let Some(bbox) = zoom_bbox {
            self.jump_to(bbox);
        }

        if !self.tools.captures().is_empty() {
            ui.add_space(8.0);
            ui.label(egui::RichText::new("Coordenadas capturadas").strong());
            let mut toggle_cap = None;
            let mut remove_cap = None;
            let mut copy_text = None;
            let mut jump_pt = None;
            for (index, cap) in self.tools.captures().iter().enumerate() {
                let text = tools::format_coord(cap.point, self.coords_format);
                theme::card_frame().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let mut vis = cap.visible;
                        if ui.checkbox(&mut vis, "").changed() {
                            toggle_cap = Some(cap.id);
                        }
                        ui.label(format!("{}. {text}", index + 1));
                        with_layout_right(ui, |ui| {
                            if ui.small_button("×").on_hover_text("Eliminar").clicked() {
                                remove_cap = Some(cap.id);
                            }
                            if ui.small_button("Copiar").clicked() {
                                copy_text = Some(text.clone());
                            }
                            if ui.small_button("Ir").clicked() {
                                jump_pt = Some(cap.point);
                            }
                        });
                    });
                });
                ui.add_space(2.0);
            }
            if let Some(id) = toggle_cap {
                self.tools.toggle_capture(id);
            }
            if let Some(id) = remove_cap {
                self.tools.remove_capture(id);
            }
            if let Some(text) = copy_text {
                ui.ctx().copy_text(text);
                self.toast("Coordenada copiada", ToastTone::Success);
            }
            if let Some(pt) = jump_pt {
                self.jump = Some((pt.lng, pt.lat, 15.0));
            }
        }
    }

    fn draw_inspector(&mut self, ui: &mut egui::Ui) {
        let Some(feature) = self.selected_feature.clone() else {
            return;
        };
        let mut close = false;
        let mut pending_jump: Option<Bbox> = None;
        let mut copy_summary: Option<String> = None;
        egui::Panel::right("inspector_panel")
            .resizable(true)
            .default_size(320.0)
            .size_range(260.0..=460.0)
            .frame(
                egui::Frame::new()
                    .fill(theme::BG_PANEL)
                    .stroke(egui::Stroke::new(1.0, theme::BORDER))
                    .inner_margin(egui::Margin::same(12)),
            )
            .show(ui, |ui| {
                let sigm = &feature.props["_sigm"];
                let text = |key: &str| {
                    sigm.get(key)
                        .and_then(|value| value.as_str())
                        .unwrap_or_default()
                        .to_string()
                };
                let color = layer_def(&feature.layer_id)
                    .map(|d| hex_color(d.color))
                    .unwrap_or(theme::INFO);

                ui.horizontal(|ui| {
                    theme::badge(ui, layer_name(&feature.layer_id), color);
                    with_layout_right(ui, |ui| {
                        if ui.small_button("×").on_hover_text("Cerrar ficha").clicked() {
                            close = true;
                        }
                    });
                });
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new(feature_name(&feature))
                        .strong()
                        .size(16.0),
                );
                let declared = sigm.get("area_ha").and_then(|v| v.as_f64());
                match area_check::compare_area(declared, &feature.geom) {
                    Some(cmp) => {
                        ui.weak(format!("Área reportada por ANM: {:.2} ha", cmp.declared_ha))
                            .on_hover_text("Valor declarado por la ANM; no se sobrescribe.");
                        ui.weak(format!(
                            "Área de geometría descargada (calculada localmente): {:.2} ha",
                            cmp.computed_ha
                        ))
                        .on_hover_text(
                            "Área calculada sobre la geometría descargada, que puede venir simplificada por el servicio (maxAllowableOffset).",
                        );
                        match cmp.verdict {
                            area_check::AreaVerdict::Match => {
                                ui.weak("Coincide dentro de la tolerancia (1 % o 1 ha).");
                            }
                            area_check::AreaVerdict::Discrepancy => {
                                ui.colored_label(
                                    theme::ACCENT,
                                    format!(
                                        "Discrepancia: {:+.2} ha ({:+.2} %). La geometría simplificada no conserva necesariamente el área original; se conserva el valor ANM sin reemplazarlo.",
                                        cmp.diff_ha, cmp.diff_percent
                                    ),
                                )
                                .on_hover_text(
                                    "Área calculada sobre la geometría descargada, que puede venir simplificada por el servicio (maxAllowableOffset).",
                                );
                            }
                        }
                    }
                    None => {
                        if let Some(area) = declared.filter(|value| value.is_finite()) {
                            ui.weak(format!("Área reportada por ANM: {area:.2} ha"));
                            ui.weak("No se pudo calcular el área de la geometría descargada.");
                        }
                    }
                }
                ui.weak("El área ANM es un atributo de la fuente y no se sobrescribe.");
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button("Centrar en mapa").clicked() {
                        pending_jump = Some(feature.bbox);
                    }
                    if ui.button("Copiar resumen").clicked() {
                        copy_summary = Some(format!(
                            "{} | {} | Exp: {} | {}",
                            feature_name(&feature),
                            layer_name(&feature.layer_id),
                            text("expediente"),
                            text("municipios")
                        ));
                    }
                });
                ui.add_space(6.0);
                ui.separator();

                egui::ScrollArea::vertical()
                    .id_salt("inspector_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        egui::Grid::new("feature_fields")
                            .num_columns(2)
                            .spacing([10.0, 6.0])
                            .show(ui, |ui| {
                                for (label, key) in [
                                    ("Expediente", "expediente"),
                                    ("Modalidad", "modalidad"),
                                    ("Estado", "estado"),
                                    ("Clasificación", "clasificacion"),
                                    ("Etapa", "etapa"),
                                    ("Minerales", "minerales"),
                                    ("Titulares", "titulares"),
                                    ("Municipios", "municipios"),
                                    ("Departamentos", "departamentos"),
                                    ("Fecha", "fecha"),
                                ] {
                                    let value = text(key);
                                    if !value.is_empty() {
                                        ui.weak(label);
                                        ui.add(egui::Label::new(value).wrap());
                                        ui.end_row();
                                    }
                                }
                            });
                        ui.add_space(10.0);
                        ui.collapsing("Propiedades originales (JSON)", |ui| {
                            let raw = serde_json::to_string_pretty(&feature.props)
                                .unwrap_or_default();
                            ui.add(
                                egui::Label::new(egui::RichText::new(raw).monospace().small())
                                    .wrap(),
                            );
                        });
                    });
            });

        if close {
            self.select_feature(None);
        }
        if let Some(bbox) = pending_jump {
            self.jump_to(bbox);
        }
        if let Some(summary) = copy_summary {
            ui.ctx().copy_text(summary);
            self.toast("Resumen copiado", ToastTone::Success);
        }
    }

    fn draw_status_bar(&mut self, ui: &mut egui::Ui) {
        let mut copy_coords = None;
        let mut next_fmt = self.coords_format;
        egui::Panel::bottom("status_bar")
            .frame(
                egui::Frame::new()
                    .fill(theme::BG_PANEL)
                    .stroke(egui::Stroke::new(1.0, theme::BORDER))
                    .inner_margin(egui::Margin::symmetric(12, 4)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let dot_color = if self.syncing() {
                        theme::ACCENT
                    } else {
                        theme::SUCCESS
                    };
                    let (dot, _) =
                        ui.allocate_exact_size(egui::vec2(7.0, 7.0), egui::Sense::hover());
                    ui.painter().circle_filled(dot.center(), 3.2, dot_color);
                    ui.label(&self.status);
                    if let Some(hit) = &self.current_snap {
                        ui.separator();
                        theme::badge(
                            ui,
                            &format!("Ajuste: {} · {}", hit.kind.label(), hit.layer_label),
                            theme::ACCENT,
                        );
                    }
                    if let Some(info) = &self.db_info {
                        ui.separator();
                        ui.weak(format!("{} registros", info.feature_count));
                    }
                    with_layout_right(ui, |ui| {
                        ui.weak(self.attribution_text());
                        ui.separator();
                        egui::ComboBox::from_id_salt("coords_format")
                            .width(78.0)
                            .selected_text(match self.coords_format {
                                CoordsFormat::LatLngDec => "Decimal",
                                CoordsFormat::LatLngDms => "DMS",
                                CoordsFormat::Ctm12 => "CTM12",
                            })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut next_fmt,
                                    CoordsFormat::LatLngDec,
                                    "Decimal",
                                );
                                ui.selectable_value(&mut next_fmt, CoordsFormat::LatLngDms, "DMS");
                                ui.selectable_value(&mut next_fmt, CoordsFormat::Ctm12, "CTM12");
                            });
                        let coords = self.coords_label();
                        if ui
                            .add(
                                egui::Button::new(egui::RichText::new(&coords).monospace())
                                    .frame(false),
                            )
                            .on_hover_text("Clic para copiar coordenada")
                            .clicked()
                            && coords != "—"
                        {
                            copy_coords = Some(coords);
                        }
                        ui.separator();
                        ui.weak(format!("z {:.1}", self.map_memory.zoom()));
                    });
                });
            });
        self.set_coords_format(next_fmt);
        if let Some(text) = copy_coords {
            ui.ctx().copy_text(text);
            self.toast("Coordenada copiada", ToastTone::Success);
        }
    }

    fn draw_legal_notice(&mut self, ui: &mut egui::Ui) {
        egui::Panel::bottom("legal_notice_bar")
            .frame(
                egui::Frame::new()
                    .fill(theme::BG_PANEL)
                    .stroke(egui::Stroke::new(1.0, theme::BORDER))
                    .inner_margin(egui::Margin::symmetric(12, 3)),
            )
            .show(ui, |ui| {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(LEGAL_NOTICE)
                            .size(9.5)
                            .color(theme::TEXT_MUTED),
                    )
                    .wrap(),
                );
            });
    }

    fn draw_map_overlays(&mut self, ui: &mut egui::Ui, rect: egui::Rect) {
        if self.pending_shot.is_some() {
            return;
        }
        // Floating active-tool hint pill (top-center)
        if !self.tools.is_idle() {
            let tool = self.tools.active;
            let summary = self.tools.summary();
            let has_draft = self.tools.has_draft();
            let mut do_undo = false;
            let mut do_finish = false;
            let mut do_exit = false;
            let mut toggle_snap = false;
            let snap_on = self.snap_config.enabled;
            egui::Area::new(egui::Id::unique("tool_hint"))
                .fixed_pos(egui::pos2(rect.center().x - 220.0, rect.min.y + 12.0))
                .show(ui.ctx(), |ui| {
                    theme::overlay_frame().show(ui, |ui| {
                        ui.horizontal(|ui| {
                            theme::badge(ui, tool_label(tool), theme::INFO);
                            if let Some(s) = summary {
                                ui.monospace(s);
                            } else {
                                ui.weak(tool_hint(tool));
                            }
                            if ui
                                .selectable_label(snap_on, if snap_on { "Snap ON" } else { "Snap" })
                                .on_hover_text("Alternar ajuste (tecla S)")
                                .clicked()
                            {
                                toggle_snap = true;
                            }
                            if has_draft && ui.small_button("Deshacer").clicked() {
                                do_undo = true;
                            }
                            if has_draft && ui.small_button("Finalizar").clicked() {
                                do_finish = true;
                            }
                            if ui.small_button("Salir").clicked() {
                                do_exit = true;
                            }
                        });
                    });
                });
            if toggle_snap {
                self.snap_config.enabled = !self.snap_config.enabled;
                self.persist_snap();
            }
            if do_undo {
                self.tools.undo_draft_point();
            }
            if do_finish {
                self.tools.finish();
            }
            if do_exit {
                self.tools.set_active(ActiveTool::Pan);
                self.status = "Herramienta: Mover".to_string();
            }
        }

        // Live scale bar (bottom-left)
        let mpp = resolution_at_zoom(self.viewport.zoom, self.viewport.center.lat);
        if mpp.is_finite() && mpp > 0.0 {
            let targets = [
                50.0,
                100.0,
                200.0,
                500.0,
                1_000.0,
                2_000.0,
                5_000.0,
                10_000.0,
                20_000.0,
                50_000.0,
                100_000.0,
                200_000.0,
                500_000.0,
                1_000_000.0,
            ];
            let chosen = targets
                .iter()
                .copied()
                .find(|t| (45.0..=130.0).contains(&(t / mpp)))
                .unwrap_or(100_000.0);
            let width_px = (chosen / mpp).clamp(32.0, 160.0) as f32;
            let label = if chosen >= 1_000.0 {
                format!("{:.0} km", chosen / 1_000.0)
            } else {
                format!("{:.0} m", chosen)
            };
            let pos = egui::pos2(rect.min.x + 14.0, rect.max.y - 44.0);
            egui::Area::new(egui::Id::unique("map_scale_bar"))
                .fixed_pos(pos)
                .interactable(false)
                .show(ui.ctx(), |ui| {
                    theme::overlay_frame().show(ui, |ui| {
                        ui.label(egui::RichText::new(label).small().strong());
                        let (bar_rect, _) =
                            ui.allocate_exact_size(egui::vec2(width_px, 4.0), egui::Sense::hover());
                        ui.painter().rect_filled(bar_rect, 1.0, theme::TEXT_PRIMARY);
                        let half = egui::Rect::from_min_size(
                            bar_rect.min,
                            egui::vec2(width_px / 2.0, 4.0),
                        );
                        ui.painter().rect_filled(half, 1.0, theme::ACCENT);
                    });
                });
        }

        // Floating zoom & home controls (bottom-right)
        let ctrl_pos = egui::pos2(rect.max.x - 50.0, rect.max.y - 122.0);
        egui::Area::new(egui::Id::unique("map_nav_controls"))
            .fixed_pos(ctrl_pos)
            .show(ui.ctx(), |ui| {
                theme::overlay_frame().show(ui, |ui| {
                    ui.vertical(|ui| {
                        if ui
                            .add_sized([24.0, 24.0], egui::Button::new("+"))
                            .on_hover_text("Acercar")
                            .clicked()
                        {
                            let _ = self.map_memory.zoom_in();
                        }
                        if ui
                            .add_sized([24.0, 24.0], egui::Button::new("−"))
                            .on_hover_text("Alejar")
                            .clicked()
                        {
                            let _ = self.map_memory.zoom_out();
                        }
                        if ui
                            .add_sized([24.0, 24.0], egui::Button::new("⌂"))
                            .on_hover_text("Vista Colombia")
                            .clicked()
                        {
                            self.map_memory
                                .center_at(lon_lat(COLOMBIA_CENTER.0, COLOMBIA_CENTER.1));
                            let _ = self.map_memory.set_zoom(COLOMBIA_ZOOM);
                        }
                    });
                });
            });
    }
}

impl eframe::App for SigmApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.frame_ms = ui.ctx().input(|i| i.stable_dt) * 1000.0;
        self.poll_sync();
        self.arcgis.poll(ui.ctx());
        self.snap_cache.poll();
        self.poll_wayback(ui.ctx());

        self.draw_top_bar(ui);
        self.draw_sidebar(ui);
        self.draw_inspector(ui);
        self.draw_status_bar(ui);
        self.draw_legal_notice(ui);

        let mut map_area = egui::Rect::NOTHING;
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(theme::BG_BASE))
            .show(ui, |ui| {
                map_area = ui.max_rect();
                if let Some((lng, lat, zoom)) = self.jump.take() {
                    self.map_memory.center_at(lon_lat(lng, lat));
                    let _ = self.map_memory.set_zoom(zoom);
                }

                let polygons = &self.spike;
                let show_spike = self.show_spike;
                let arcgis = &self.arcgis;
                let styles = &self.styles;
                let tools_ref = &self.tools;
                let tool_active = !self.tools.is_idle();
                let snap_cfg = &self.snap_config;
                let remote_snap = &self.snap_cache.geoms;
                let coords_format = self.coords_format;
                let selected_geom = self.selected_geom.as_ref();
                let loaded = std::mem::take(&mut self.loaded);
                let mut anm_drawn = 0usize;
                let mut drawn = 0usize;
                let mut draw_ms = 0.0f32;
                let mut cursor = None;
                let mut snap_hit: Option<snap::SnapHit> = None;
                let mut tool_click: Option<sigm_core::geodesy::LatLng> = None;
                let mut tool_finish = false;
                let mut clicked_hit: Option<i64> = None;

                let mut map = Map::new(
                    Some(self.tiles.as_mut()),
                    &mut self.map_memory,
                    self.my_position,
                )
                .zoom_with_ctrl(false);
                if let Some(overlay) = self.overlay.as_mut() {
                    map = map.with_layer(overlay, 1.0);
                }
                map.show(ui, |ui, response, projector, _memory| {
                    if let Some(pos) = response.hover_pos() {
                        if tool_active && snap_cfg.enabled {
                            snap_hit = snap::find_snap(
                                snap_cfg,
                                pos,
                                projector,
                                &loaded,
                                tools_ref,
                                remote_snap,
                                layer_name,
                            );
                        }
                        if let Some(hit) = &snap_hit {
                            cursor = Some(lon_lat(hit.point.lng, hit.point.lat));
                        } else {
                            cursor = Some(projector.unproject(pos.to_vec2()));
                        }
                        if tool_active {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
                        }
                    }
                    let effective_hover = snap_hit
                        .as_ref()
                        .map(|h| h.screen)
                        .or_else(|| response.hover_pos());
                    let clip = projector.clip_rect();
                    let painter = ui.painter().with_clip_rect(clip);
                    arcgis.draw(&painter, projector, clip);
                    anm_drawn = features::draw(ui, projector, clip, &loaded, styles);
                    if let Some(geom) = selected_geom {
                        features::draw_highlight(&painter, projector, geom);
                    }
                    tools_ref.draw(ui, projector, clip, effective_hover, coords_format);
                    if let Some(hit) = &snap_hit {
                        snap::draw_indicator(&painter, hit);
                    }
                    if tool_active {
                        if response.clicked() {
                            if let Some(hit) = &snap_hit {
                                tool_click = Some(hit.point);
                            } else if let Some(pos) = response.interact_pointer_pos() {
                                let p = projector.unproject(pos.to_vec2());
                                tool_click = Some(sigm_core::geodesy::LatLng::new(p.y(), p.x()));
                            }
                        }
                        if response.secondary_clicked() {
                            tool_finish = true;
                        }
                    } else if response.clicked()
                        && let Some(pos) = response.interact_pointer_pos()
                    {
                        let point = projector.unproject(pos.to_vec2());
                        for feature in loaded.iter().rev() {
                            if features::contains(feature, point.x(), point.y()) {
                                clicked_hit = Some(feature.id);
                                break;
                            }
                        }
                    }
                    if show_spike {
                        let started = Instant::now();
                        let cull = clip.expand(64.0);
                        let fill = egui::Color32::from_rgba_unmultiplied(245, 158, 11, 55);
                        let stroke = egui::Stroke::new(0.8, theme::ACCENT);
                        for ring in polygons {
                            let first = projector.project(ring[0]);
                            if !cull.contains(egui::pos2(first.x, first.y)) {
                                continue;
                            }
                            let pts: Vec<egui::Pos2> = ring
                                .iter()
                                .map(|p| {
                                    let v = projector.project(*p);
                                    egui::pos2(v.x, v.y)
                                })
                                .collect();
                            painter.add(egui::Shape::convex_polygon(pts, fill, stroke));
                            drawn += 1;
                        }
                        draw_ms = started.elapsed().as_secs_f32() * 1000.0;
                        ui.ctx().request_repaint();
                    }
                });

                self.spike_drawn = drawn;
                self.draw_ms = draw_ms;
                self.cursor = cursor;
                self.current_snap = snap_hit;
                self.loaded = loaded;
                self.loaded_drawn = anm_drawn;
                if let Some(point) = tool_click {
                    self.tools.click(point);
                }
                if tool_finish {
                    self.tools.finish();
                }
                if let Some(id) = clicked_hit
                    && let Ok(Some(record)) = self.db.get_feature(id)
                {
                    self.select_feature(Some(record));
                }
                self.viewport.width_px = ui.max_rect().width();
                self.viewport.height_px = ui.max_rect().height();
                self.viewport.zoom = self.map_memory.zoom();
                let center = self.map_memory.detached().unwrap_or(self.my_position);
                self.viewport.center = sigm_core::geodesy::LatLng::new(center.y(), center.x());
                self.maybe_reload(ui.ctx());
                self.arcgis.maybe_fetch(&self.viewport, ui.ctx());
                self.snap_cache.maybe_fetch(
                    !self.tools.is_idle(),
                    &self.snap_config,
                    self.viewport.center,
                    self.viewport.zoom,
                    &self.arcgis.catalog,
                    &self.arcgis.visible,
                );
                self.map_rect = ui.max_rect();
                self.map_ppp = ui.ctx().pixels_per_point();
            });

        self.draw_map_overlays(ui, map_area);

        let ctx = ui.ctx().clone();
        self.poll_shot(&ctx);
        self.handle_shortcuts(&ctx);
        self.draw_snap_window(&ctx);
        self.draw_settings(&ctx);
        self.draw_projects(&ctx);
        self.draw_palette(&ctx);
        self.draw_export(&ctx);
        self.draw_print(&ctx);
        self.draw_toasts(&ctx);
        self.save_styles();

        let draw_ms = self.draw_ms;
        let frame_ms = self.frame_ms;
        let polygons = self.spike.len();
        if let Some(bench) = self.bench.as_mut() {
            bench.warmup += 1;
            if bench.warmup > 10 {
                bench.frames += 1;
                bench.draw_ms.push(draw_ms);
                bench.frame_ms.push(frame_ms);
            }
            if bench.frames >= 240 {
                let avg = |v: &[f32]| v.iter().sum::<f32>() / v.len().max(1) as f32;
                let max = |v: &[f32]| v.iter().copied().fold(0.0f32, f32::max);
                let text = format!(
                    "polygons={polygons}\nframes={}\ndraw_avg_ms={:.2}\ndraw_max_ms={:.2}\nframe_avg_ms={:.2}\nfps={:.1}\n",
                    bench.frames,
                    avg(&bench.draw_ms),
                    max(&bench.draw_ms),
                    avg(&bench.frame_ms),
                    1000.0 / avg(&bench.frame_ms).max(0.001)
                );
                let path = std::env::temp_dir().join("sigm-spike-bench.txt");
                let _ = std::fs::write(&path, text);
                self.bench = None;
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }
}

#[derive(Clone, Copy)]
enum PaletteAction {
    CenterColombia,
    CenterBogota,
    ZoomIn,
    ZoomOut,
    Tool(ActiveTool),
    SyncAll,
    Export,
    Print,
}

fn with_layout_right(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), add);
}

fn clamp_title(title: &mut String) {
    if title.chars().count() > 80 {
        *title = title.chars().take(80).collect();
    }
}

fn crop_shot(shot: &egui::ColorImage, rect: egui::Rect, ppp: f32) -> image::RgbaImage {
    let img_w = shot.size[0] as i64;
    let img_h = shot.size[1] as i64;
    let x0 = (rect.min.x * ppp).round().clamp(0.0, img_w as f32 - 1.0) as i64;
    let y0 = (rect.min.y * ppp).round().clamp(0.0, img_h as f32 - 1.0) as i64;
    let x1 = (rect.max.x * ppp).round().clamp(1.0, img_w as f32) as i64;
    let y1 = (rect.max.y * ppp).round().clamp(1.0, img_h as f32) as i64;
    let width = (x1 - x0).max(1) as u32;
    let height = (y1 - y0).max(1) as u32;
    let mut out = image::RgbaImage::new(width, height);
    for row in 0..height {
        for col in 0..width {
            let sx = (x0 + col as i64) as usize;
            let sy = (y0 + row as i64) as usize;
            let pixel = shot
                .pixels
                .get(sy * img_w as usize + sx)
                .copied()
                .unwrap_or(egui::Color32::BLACK);
            out.put_pixel(col, row, image::Rgba(pixel.to_array()));
        }
    }
    out
}

fn tool_label(tool: ActiveTool) -> &'static str {
    match tool {
        ActiveTool::Pan => "Mover",
        ActiveTool::MeasureDistance => "Medir distancia",
        ActiveTool::MeasureArea => "Medir área",
        ActiveTool::DrawPoint => "Punto",
        ActiveTool::DrawLine => "Línea",
        ActiveTool::DrawPolygon => "Polígono",
        ActiveTool::DrawText => "Nota",
        ActiveTool::CaptureCoords => "Coordenadas",
    }
}

fn tool_hint(tool: ActiveTool) -> &'static str {
    match tool {
        ActiveTool::MeasureDistance | ActiveTool::DrawLine => {
            "Clic para añadir vértice · clic derecho o Esc para terminar"
        }
        ActiveTool::MeasureArea | ActiveTool::DrawPolygon => {
            "Clic para añadir 3+ vértices · clic derecho o Esc para cerrar"
        }
        ActiveTool::DrawPoint => "Clic en el mapa para colocar un punto",
        ActiveTool::DrawText => "Clic en el mapa para colocar la nota",
        ActiveTool::CaptureCoords => "Clic en el mapa para capturar la coordenada",
        ActiveTool::Pan => "",
    }
}

fn layer_name(id: &str) -> &'static str {
    layer_def(id).map(|def| def.name).unwrap_or("Capa")
}

fn feature_name(feature: &FeatureRecord) -> String {
    let sigm = &feature.props["_sigm"];
    for key in ["nombre", "expediente"] {
        if let Some(value) = sigm.get(key).and_then(|value| value.as_str())
            && !value.is_empty()
        {
            return value.to_string();
        }
    }
    format!("#{}", feature.id)
}

fn zoom_for_bbox(bbox: Bbox) -> f64 {
    let span = (bbox.max_lng - bbox.min_lng).max(bbox.max_lat - bbox.min_lat);
    if span < 0.005 {
        15.0
    } else if span < 0.02 {
        13.0
    } else if span < 0.1 {
        11.0
    } else if span < 0.5 {
        9.0
    } else if span < 2.0 {
        7.0
    } else {
        5.0
    }
}

fn generate_spike(count: usize) -> Vec<[Position; 4]> {
    let cols = 160usize;
    let rows = count.div_ceil(cols);
    let mut out = Vec::with_capacity(cols * rows);
    let mut state: u64 = 0x2545_F491_4F6C_DD1D;
    let mut rnd = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 11) as f64 / (1u64 << 53) as f64
    };
    for row in 0..rows {
        for col in 0..cols {
            let lon = -79.0 + (col as f64 + 0.5) * (12.0 / cols as f64) + (rnd() - 0.5) * 0.01;
            let lat = -4.0 + (row as f64 + 0.5) * (16.0 / rows as f64) + (rnd() - 0.5) * 0.01;
            let h = 0.02;
            out.push([
                lon_lat(lon - h, lat - h),
                lon_lat(lon + h, lat - h),
                lon_lat(lon + h, lat + h),
                lon_lat(lon - h, lat + h),
            ]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_data_dir(tag: &str) -> PathBuf {
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("sigm-app-test-{}-{n}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("directorio temporal");
        dir
    }

    #[test]
    fn feature_limit_scales_with_zoom() {
        assert_eq!(max_features_for_zoom(5.0), 1_200);
        assert_eq!(max_features_for_zoom(8.0), 3_000);
        assert_eq!(max_features_for_zoom(10.0), 6_000);
        assert_eq!(max_features_for_zoom(14.0), MAX_FEATURES);
    }

    #[test]
    fn self_check_writes_report_and_fails_on_invalid_schema() {
        let dir = temp_data_dir("self-check-ok");
        let code = run_self_check_in(&dir);
        let report = std::fs::read_to_string(dir.join("self-check.txt")).expect("informe");
        assert_eq!(code, 0, "informe={report}");
        assert!(report.starts_with("status=ok"));
        assert!(report.contains("integrity=ok"));
        assert!(report.contains(&format!("schema={}", sigm_data::SCHEMA_VERSION)));

        let db = Db::open(dir.join("sigm.sqlite")).expect("db");
        db.execute_batch("PRAGMA user_version = 999;")
            .expect("version futura");
        drop(db);
        let code = run_self_check_in(&dir);
        let report = std::fs::read_to_string(dir.join("self-check.txt")).expect("informe");
        assert_eq!(code, 1, "informe={report}");
        assert!(report.starts_with("status=error"));
        assert!(report.contains("db=error"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn self_check_fails_when_report_cannot_be_written() {
        let dir = temp_data_dir("self-check-write");
        std::fs::create_dir_all(dir.join("self-check.txt")).expect("directorio informe");
        let code = run_self_check_in(&dir);
        assert_eq!(code, 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
