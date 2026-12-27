use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use eframe::egui;
use sigm_core::geodesy::{from_mercator, mercator_view_bbox, resolution_at_zoom};
use sigm_map::Viewport;
use sigm_sources::arcgis::{
    ArcgisClient, ArcgisLayerMeta, CatalogOutcome, CatalogSource, CatalogState,
    ServiceCatalogStatus, ServiceOrigin, build_dynamic_export_url,
};
use walkers::{Projector, lon_lat};

const REFRESH_MS: u128 = 350;
const MAX_TEXTURE: f32 = 2048.0;

pub struct ServiceImage {
    pub service_id: String,
    pub bbox_3857: [f64; 4],
    pub texture: egui::TextureHandle,
}

struct ImageJob {
    service_id: String,
    bbox_3857: [f64; 4],
    bytes: Option<Vec<u8>>,
}

pub struct ArcgisState {
    pub catalog: Vec<ArcgisLayerMeta>,
    pub visible: BTreeSet<(String, i64)>,
    pub images: Vec<ServiceImage>,
    pub error: Option<String>,
    pub loading_catalog: bool,
    pub loading_images: bool,
    pub opacity: f32,
    pub service_opacity: BTreeMap<String, f32>,
    pub catalog_source: CatalogSource,
    pub catalog_state: CatalogState,
    pub catalog_saved_at: Option<String>,
    pub catalog_complete: bool,
    pub catalog_failed_services: usize,
    pub catalog_cached_services: usize,
    pub catalog_last_complete_at: Option<String>,
    pub catalog_services: Vec<ServiceCatalogStatus>,
    catalog_rx: Option<Receiver<Result<CatalogOutcome, String>>>,
    image_rx: Option<Receiver<ImageJob>>,
    pending: usize,
    data_dir: PathBuf,
    last_view: Option<(f64, f64, f64, f32, f32)>,
    last_visible: BTreeSet<(String, i64)>,
    last_request: Instant,
    seeded: bool,
}

impl ArcgisState {
    pub fn new(data_dir: PathBuf) -> Self {
        Self {
            catalog: Vec::new(),
            visible: BTreeSet::new(),
            images: Vec::new(),
            error: None,
            loading_catalog: false,
            loading_images: false,
            opacity: 0.85,
            service_opacity: BTreeMap::new(),
            catalog_source: CatalogSource::Live,
            catalog_state: CatalogState::Failed,
            catalog_saved_at: None,
            catalog_complete: false,
            catalog_failed_services: 0,
            catalog_cached_services: 0,
            catalog_last_complete_at: None,
            catalog_services: Vec::new(),
            catalog_rx: None,
            image_rx: None,
            pending: 0,
            data_dir,
            last_view: None,
            last_visible: BTreeSet::new(),
            last_request: Instant::now() - Duration::from_secs(60),
            seeded: false,
        }
    }

    pub fn invalidate(&mut self) {
        self.last_view = None;
    }

    pub fn request_catalog(&mut self) {
        if self.catalog_rx.is_some() {
            return;
        }
        let (tx, rx) = channel();
        let dir = self.data_dir.clone();
        std::thread::spawn(move || {
            let result = ArcgisClient::new(&dir)
                .map(|client| client.fetch_catalog_with_status(true))
                .map_err(|error| error.to_string());
            let _ = tx.send(result);
        });
        self.catalog_rx = Some(rx);
        self.loading_catalog = true;
        self.error = None;
    }

    pub fn poll(&mut self, ctx: &egui::Context) {
        let catalog_done = self.catalog_rx.as_ref().and_then(|rx| rx.try_recv().ok());
        if let Some(result) = catalog_done {
            self.catalog_rx = None;
            self.loading_catalog = false;
            self.apply_catalog_result(result);
        }

        let mut jobs = Vec::new();
        let mut disconnected = false;
        if let Some(rx) = &self.image_rx {
            loop {
                match rx.try_recv() {
                    Ok(job) => jobs.push(job),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        disconnected = true;
                        break;
                    }
                }
            }
        }
        if disconnected {
            self.image_rx = None;
            self.pending = 0;
            self.loading_images = false;
        }
        for job in jobs {
            self.pending = self.pending.saturating_sub(1);
            if let Some(bytes) = job.bytes {
                self.install(ctx, &job.service_id, job.bbox_3857, &bytes);
            }
        }
        if self.pending == 0 && self.loading_images {
            self.loading_images = false;
            ctx.request_repaint();
        }
    }

    fn apply_catalog_result(&mut self, result: Result<CatalogOutcome, String>) {
        match result {
            Ok(outcome) => {
                self.catalog_state = outcome.state;
                self.catalog_source = outcome.source;
                self.catalog_saved_at = outcome.saved_at.clone();
                self.catalog_complete = outcome.complete;
                self.catalog_failed_services = outcome.failed_services;
                self.catalog_cached_services = outcome.cached_services;
                self.catalog_last_complete_at = outcome.last_complete_at;
                self.catalog_services = outcome.services;
                if outcome.state == CatalogState::Failed {
                    self.error = Some(format!(
                        "No se pudo consultar el catálogo ArcGIS ({} servicios sin respuesta y sin caché).",
                        outcome.failed_services
                    ));
                } else {
                    self.error = None;
                }
                if !self.seeded && !outcome.layers.is_empty() {
                    for meta in &outcome.layers {
                        if meta.visible {
                            self.visible
                                .insert((meta.service_id.clone(), meta.layer_id));
                        }
                    }
                    self.seeded = true;
                    self.invalidate();
                }
                self.catalog = outcome.layers;
            }
            Err(error) => self.error = Some(error),
        }
    }

    pub fn catalog_warning(&self) -> Option<String> {
        let saved_at = self.catalog_saved_at.as_deref().unwrap_or("—");
        match self.catalog_state {
            CatalogState::LiveComplete => None,
            CatalogState::LivePartial => {
                let mut message = format!(
                    "Catálogo parcial: {} servicios sin respuesta.",
                    self.catalog_failed_services
                );
                if self.catalog_cached_services > 0 {
                    message.push_str(&format!(
                        " Se muestran datos en caché de {} servicios.",
                        self.catalog_cached_services
                    ));
                }
                Some(message)
            }
            CatalogState::CacheComplete => Some(format!(
                "Catálogo en caché (última actualización completa {saved_at}). No se pudo contactar ArcGIS; los datos mostrados pueden estar desactualizados."
            )),
            CatalogState::CachePartial => {
                let missing = self
                    .catalog_services
                    .iter()
                    .filter(|status| status.origin == ServiceOrigin::Unavailable)
                    .count();
                Some(format!(
                    "Catálogo en caché parcial (guardado {saved_at}). No se pudo contactar ArcGIS; faltan {missing} servicios y los datos pueden estar desactualizados."
                ))
            }
            CatalogState::Failed => None,
        }
    }

    fn install(
        &mut self,
        ctx: &egui::Context,
        service_id: &str,
        bbox_3857: [f64; 4],
        bytes: &[u8],
    ) {
        let Ok(image) = image::load_from_memory(bytes) else {
            return;
        };
        let rgba = image.to_rgba8();
        let size = [rgba.width() as usize, rgba.height() as usize];
        let color_image = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
        let texture = ctx.load_texture(
            format!("arcgis-{service_id}"),
            color_image,
            egui::TextureOptions::LINEAR,
        );
        if let Some(existing) = self
            .images
            .iter_mut()
            .find(|image| image.service_id == service_id)
        {
            existing.bbox_3857 = bbox_3857;
            existing.texture = texture;
        } else {
            self.images.push(ServiceImage {
                service_id: service_id.to_string(),
                bbox_3857,
                texture,
            });
        }
    }

    pub fn maybe_fetch(&mut self, viewport: &Viewport, ctx: &egui::Context) {
        if self.visible.is_empty() {
            if !self.images.is_empty() {
                self.images.clear();
            }
            self.last_visible.clear();
            self.last_view = None;
            return;
        }
        let visible_changed = self.last_visible != self.visible;
        if self.loading_images {
            return;
        }
        if !visible_changed && self.last_request.elapsed().as_millis() < REFRESH_MS {
            return;
        }
        let key = (
            (viewport.center.lat * 100_000.0).round() / 100_000.0,
            (viewport.center.lng * 100_000.0).round() / 100_000.0,
            (viewport.zoom * 100.0).round() / 100.0,
            viewport.width_px.round(),
            viewport.height_px.round(),
        );
        if !visible_changed && self.last_view == Some(key) {
            return;
        }
        self.last_view = Some(key);
        self.last_visible = self.visible.clone();
        self.last_request = Instant::now();

        let scale = resolution_at_zoom(viewport.zoom, viewport.center.lat) * 3_779.527_559_055_118;
        let bbox = mercator_view_bbox(
            viewport.center.lat,
            viewport.center.lng,
            viewport.zoom,
            viewport.width_px,
            viewport.height_px,
        );
        let ppp = ctx.pixels_per_point();
        let width = (viewport.width_px * ppp).clamp(256.0, MAX_TEXTURE);
        let height = (viewport.height_px * ppp).clamp(256.0, MAX_TEXTURE);

        let mut groups: BTreeMap<String, (String, Vec<i64>)> = BTreeMap::new();
        for meta in &self.catalog {
            if !self
                .visible
                .contains(&(meta.service_id.clone(), meta.layer_id))
            {
                continue;
            }
            if !scale_ok(meta, scale) {
                continue;
            }
            groups
                .entry(meta.service_id.clone())
                .or_insert_with(|| (meta.service_url.clone(), Vec::new()))
                .1
                .push(meta.layer_id);
        }
        // Limpiar imágenes de servicios que ya no están visibles en esta escala.
        self.images
            .retain(|img| groups.contains_key(&img.service_id));
        if groups.is_empty() {
            return;
        }

        let (tx, rx) = channel();
        self.pending = groups.len();
        self.loading_images = true;
        for (service_id, (url, ids)) in groups {
            let tx = tx.clone();
            std::thread::spawn(move || {
                let export = build_dynamic_export_url(
                    &service_id,
                    &url,
                    &ids,
                    bbox,
                    width as f64,
                    height as f64,
                );
                let bytes =
                    sigm_sources::arcgis::fetch_image(&export, Duration::from_secs(25)).ok();
                let _ = tx.send(ImageJob {
                    service_id,
                    bbox_3857: bbox,
                    bytes,
                });
            });
        }
        self.image_rx = Some(rx);
    }

    pub fn draw(&self, painter: &egui::Painter, projector: &Projector, clip: egui::Rect) {
        let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
        for image in &self.images {
            let sw = from_mercator(image.bbox_3857[0], image.bbox_3857[1]);
            let ne = from_mercator(image.bbox_3857[2], image.bbox_3857[3]);
            let nw_px = projector.project(lon_lat(sw.lng, ne.lat));
            let se_px = projector.project(lon_lat(ne.lng, sw.lat));
            let rect = egui::Rect::from_min_max(
                egui::pos2(nw_px.x, nw_px.y),
                egui::pos2(se_px.x, se_px.y),
            );
            if !rect.is_positive() {
                continue;
            }
            // Si la imagen quedó muy desfasada de escala respecto al zoom actual,
            // ocultarla mientras llega la nítida para evitar capas pixeladas/borrosas.
            let scale_ratio = rect.width() / clip.width().max(1.0);
            if !(0.55..=1.8).contains(&scale_ratio) {
                continue;
            }
            let alpha = self
                .service_opacity
                .get(&image.service_id)
                .copied()
                .unwrap_or(self.opacity)
                .clamp(0.05, 1.0);
            let tint = egui::Color32::from_white_alpha((alpha * 255.0) as u8);
            painter.image(image.texture.id(), rect, uv, tint);
        }
    }
}

fn scale_ok(meta: &ArcgisLayerMeta, scale: f64) -> bool {
    (meta.min_scale <= 0.0 || scale <= meta.min_scale)
        && (meta.max_scale <= 0.0 || scale >= meta.max_scale)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sigm_sources::arcgis::ArcgisGeometry;

    fn meta(min_scale: f64, max_scale: f64) -> ArcgisLayerMeta {
        ArcgisLayerMeta {
            service_id: "Cuadricula".into(),
            service_name: "Cuadrícula".into(),
            service_url: "https://example.com/MapServer".into(),
            layer_id: 1,
            name: "Capa".into(),
            group: "cuadricula".into(),
            group_label: "Cuadrícula".into(),
            geometry: ArcgisGeometry::Polygon,
            min_scale,
            max_scale,
            visible: true,
            color: None,
            fields: Vec::new(),
            copyright: String::new(),
            synced_at: String::new(),
        }
    }

    fn catalog_outcome(
        state: CatalogState,
        source: CatalogSource,
        saved_at: Option<&str>,
    ) -> CatalogOutcome {
        CatalogOutcome {
            layers: vec![meta(0.0, 0.0)],
            source,
            state,
            saved_at: saved_at.map(str::to_string),
            failed_services: 0,
            cached_services: 0,
            complete: state == CatalogState::LiveComplete,
            last_complete_at: if state == CatalogState::LiveComplete {
                saved_at.map(str::to_string)
            } else {
                None
            },
            services: Vec::new(),
        }
    }

    #[test]
    fn catalog_warning_distinguishes_live_partial_cached_and_failed() {
        let mut state = ArcgisState::new(PathBuf::from("."));

        state.apply_catalog_result(Ok(catalog_outcome(
            CatalogState::LiveComplete,
            CatalogSource::Live,
            Some("2026-01-01T00:00:00Z"),
        )));
        assert_eq!(state.catalog_state, CatalogState::LiveComplete);
        assert!(state.catalog_complete);
        assert!(state.catalog_warning().is_none());
        assert!(state.error.is_none());

        let mut partial = catalog_outcome(
            CatalogState::LivePartial,
            CatalogSource::Live,
            Some("2026-01-02T00:00:00Z"),
        );
        partial.failed_services = 1;
        partial.cached_services = 1;
        state.apply_catalog_result(Ok(partial));
        assert_eq!(state.catalog_state, CatalogState::LivePartial);
        assert!(!state.catalog_complete);
        assert_eq!(state.catalog_failed_services, 1);
        assert_eq!(state.catalog_cached_services, 1);
        let warning = state.catalog_warning().expect("advertencia parcial");
        assert!(warning.contains("parcial"), "{warning}");
        assert!(warning.contains("caché"), "{warning}");

        let mut cache = catalog_outcome(
            CatalogState::CacheComplete,
            CatalogSource::Cache,
            Some("2025-12-01T00:00:00Z"),
        );
        cache.complete = false;
        cache.failed_services = 4;
        cache.cached_services = 4;
        cache.services = vec![ServiceCatalogStatus {
            service_id: "General_Base".into(),
            origin: ServiceOrigin::Cache,
            updated_at: Some("2025-12-01T00:00:00Z".into()),
            layer_count: 1,
        }];
        state.apply_catalog_result(Ok(cache));
        assert_eq!(state.catalog_state, CatalogState::CacheComplete);
        assert_eq!(state.catalog_source, CatalogSource::Cache);
        assert!(!state.catalog_complete);
        assert_eq!(
            state.catalog_saved_at.as_deref(),
            Some("2025-12-01T00:00:00Z")
        );
        let warning = state.catalog_warning().expect("advertencia caché");
        assert!(warning.contains("caché"), "{warning}");
        assert!(warning.contains("desactualizados"), "{warning}");
        assert!(state.error.is_none());

        let mut partial_cache = catalog_outcome(
            CatalogState::CachePartial,
            CatalogSource::Cache,
            Some("2025-12-01T00:00:00Z"),
        );
        partial_cache.complete = false;
        partial_cache.failed_services = 4;
        partial_cache.cached_services = 2;
        partial_cache.services = vec![
            ServiceCatalogStatus {
                service_id: "General_Base".into(),
                origin: ServiceOrigin::Cache,
                updated_at: Some("2025-12-01T00:00:00Z".into()),
                layer_count: 1,
            },
            ServiceCatalogStatus {
                service_id: "Celda".into(),
                origin: ServiceOrigin::Unavailable,
                updated_at: None,
                layer_count: 0,
            },
        ];
        state.apply_catalog_result(Ok(partial_cache));
        let warning = state.catalog_warning().expect("advertencia caché parcial");
        assert!(warning.contains("caché parcial"), "{warning}");
        assert!(warning.contains("faltan 1 servicios"), "{warning}");

        let mut failed = catalog_outcome(CatalogState::Failed, CatalogSource::Live, None);
        failed.layers.clear();
        failed.failed_services = 4;
        state.apply_catalog_result(Ok(failed));
        assert_eq!(state.catalog_state, CatalogState::Failed);
        assert!(state.catalog_warning().is_none());
        assert!(
            state
                .error
                .as_deref()
                .is_some_and(|error| error.contains("sin caché")),
            "{:?}",
            state.error
        );
    }

    #[test]
    fn cached_catalog_keeps_original_date_and_is_not_complete() {
        let mut state = ArcgisState::new(PathBuf::from("."));
        let mut cached = catalog_outcome(
            CatalogState::CacheComplete,
            CatalogSource::Cache,
            Some("2025-12-01T00:00:00Z"),
        );
        cached.complete = false;
        cached.last_complete_at = Some("2025-12-01T00:00:00Z".into());
        state.apply_catalog_result(Ok(cached));
        assert_eq!(state.catalog_state, CatalogState::CacheComplete);
        assert!(!state.catalog_complete);
        assert_eq!(
            state.catalog_saved_at.as_deref(),
            Some("2025-12-01T00:00:00Z")
        );
        assert_eq!(
            state.catalog_last_complete_at.as_deref(),
            Some("2025-12-01T00:00:00Z")
        );
        assert!(state.catalog_warning().is_some());
    }

    #[test]
    fn scale_filter_respects_limits() {
        assert!(scale_ok(&meta(0.0, 0.0), 50_000.0));
        assert!(scale_ok(&meta(100_000.0, 0.0), 50_000.0));
        assert!(!scale_ok(&meta(10_000.0, 0.0), 50_000.0));
        assert!(scale_ok(&meta(0.0, 10_000.0), 50_000.0));
        assert!(!scale_ok(&meta(0.0, 100_000.0), 50_000.0));
    }
}
