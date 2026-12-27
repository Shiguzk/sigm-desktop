use eframe::egui;
use sigm_core::geodesy::{
    AreaEvaluation, Bbox, LatLng, evaluate_polygon_area, format_ctm12, format_dms, path_length_m,
};
use sigm_core::types::{ActiveTool, CoordsFormat};
use walkers::{Projector, lon_lat};

/// Nota de tolerancia mostrada junto a las mediciones en "Mis datos".
pub const MEASUREMENT_NOTE: &str = "Mediciones sobre elipsoide GRS80. Áreas: esfera authálica (error ≤ 0,01 % solo con extensión ≤ 1° en latitud y longitud, sin cruzar el antimeridiano); fuera de ese dominio son estimaciones sin garantía. Distancias: Vincenty inverso (Haversine en puntos casi antípodas).";

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Unit {
    #[default]
    Auto,
    Kilometers,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Distance,
    Area,
    Point,
    Line,
    Polygon,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Distance => "Distancia",
            Kind::Area => "Área",
            Kind::Point => "Punto",
            Kind::Line => "Línea",
            Kind::Polygon => "Polígono",
        }
    }
}

pub struct Shape {
    pub id: u64,
    pub kind: Kind,
    pub name: String,
    pub points: Vec<LatLng>,
    pub label: Option<String>,
    pub visible: bool,
}

impl Shape {
    /// Evaluación tipada del área; `None` si la forma no es de tipo `Area`.
    pub fn area_evaluation(&self) -> Option<AreaEvaluation> {
        (self.kind == Kind::Area).then(|| evaluate_polygon_area(&self.points))
    }

    pub fn metric_text(&self, unit: Unit) -> Option<String> {
        match self.kind {
            Kind::Distance => Some(format_distance(path_length_m(&self.points), unit)),
            Kind::Area => self
                .area_evaluation()
                .map(|evaluation| format_area_evaluation(evaluation, unit)),
            _ => None,
        }
    }

    pub fn bbox(&self) -> Option<Bbox> {
        let first = self.points.first()?;
        let mut bbox = Bbox::new(first.lng, first.lat, first.lng, first.lat);
        for p in &self.points[1..] {
            bbox.min_lng = bbox.min_lng.min(p.lng);
            bbox.min_lat = bbox.min_lat.min(p.lat);
            bbox.max_lng = bbox.max_lng.max(p.lng);
            bbox.max_lat = bbox.max_lat.max(p.lat);
        }
        Some(bbox)
    }
}

pub struct CapturePoint {
    pub id: u64,
    pub point: LatLng,
    pub visible: bool,
}

pub struct Tools {
    pub active: ActiveTool,
    pub unit: Unit,
    pub text_label: String,
    draft: Vec<LatLng>,
    shapes: Vec<Shape>,
    captures: Vec<CapturePoint>,
    next_id: u64,
}

impl Default for Tools {
    fn default() -> Self {
        Self {
            active: ActiveTool::Pan,
            unit: Unit::Auto,
            text_label: "Nota".to_string(),
            draft: Vec::new(),
            shapes: Vec::new(),
            captures: Vec::new(),
            next_id: 1,
        }
    }
}

impl Tools {
    fn alloc_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    pub fn set_active(&mut self, tool: ActiveTool) {
        self.finish();
        self.active = tool;
    }

    pub fn is_idle(&self) -> bool {
        self.active == ActiveTool::Pan
    }

    pub fn has_draft(&self) -> bool {
        !self.draft.is_empty()
    }

    pub fn undo_draft_point(&mut self) {
        self.draft.pop();
    }

    pub fn click(&mut self, point: LatLng) {
        match self.active {
            ActiveTool::Pan => {}
            ActiveTool::MeasureDistance
            | ActiveTool::MeasureArea
            | ActiveTool::DrawPolygon
            | ActiveTool::DrawLine => self.draft.push(point),
            ActiveTool::DrawPoint => {
                let id = self.alloc_id();
                let count = self.shapes.iter().filter(|s| s.kind == Kind::Point).count() + 1;
                self.shapes.push(Shape {
                    id,
                    kind: Kind::Point,
                    name: format!("Punto {count}"),
                    points: vec![point],
                    label: None,
                    visible: true,
                });
            }
            ActiveTool::DrawText => {
                let id = self.alloc_id();
                let text = self.text_label.trim();
                let label = if text.is_empty() {
                    "Nota".to_string()
                } else {
                    text.to_string()
                };
                self.shapes.push(Shape {
                    id,
                    kind: Kind::Point,
                    name: label.clone(),
                    points: vec![point],
                    label: Some(label),
                    visible: true,
                });
            }
            ActiveTool::CaptureCoords => {
                let id = self.alloc_id();
                self.captures.push(CapturePoint {
                    id,
                    point,
                    visible: true,
                });
            }
        }
    }

    pub fn finish(&mut self) {
        if self.draft.is_empty() {
            return;
        }
        let points = std::mem::take(&mut self.draft);
        let kind = match self.active {
            ActiveTool::MeasureDistance => Kind::Distance,
            ActiveTool::MeasureArea => Kind::Area,
            ActiveTool::DrawLine => Kind::Line,
            ActiveTool::DrawPolygon => Kind::Polygon,
            _ => Kind::Line,
        };
        let enough = match kind {
            Kind::Area | Kind::Polygon => points.len() >= 3,
            _ => points.len() >= 2,
        };
        if enough {
            let id = self.alloc_id();
            let count = self.shapes.iter().filter(|s| s.kind == kind).count() + 1;
            self.shapes.push(Shape {
                id,
                kind,
                name: format!("{} {count}", kind.label()),
                points,
                label: None,
                visible: true,
            });
        }
    }

    pub fn clear(&mut self) {
        self.draft.clear();
        self.shapes.clear();
        self.captures.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.draft.is_empty() && self.shapes.is_empty() && self.captures.is_empty()
    }

    pub fn shapes(&self) -> &[Shape] {
        &self.shapes
    }

    pub fn captures(&self) -> &[CapturePoint] {
        &self.captures
    }

    pub fn toggle_shape(&mut self, id: u64) {
        if let Some(shape) = self.shapes.iter_mut().find(|s| s.id == id) {
            shape.visible = !shape.visible;
        }
    }

    pub fn remove_shape(&mut self, id: u64) {
        self.shapes.retain(|s| s.id != id);
    }

    pub fn toggle_capture(&mut self, id: u64) {
        if let Some(cap) = self.captures.iter_mut().find(|c| c.id == id) {
            cap.visible = !cap.visible;
        }
    }

    pub fn remove_capture(&mut self, id: u64) {
        self.captures.retain(|c| c.id != id);
    }

    /// (mediciones, dibujos, coordenadas capturadas) visibles para la leyenda de impresión.
    pub fn counts(&self) -> (usize, usize, usize) {
        let measurements = self
            .shapes
            .iter()
            .filter(|shape| shape.visible && matches!(shape.kind, Kind::Distance | Kind::Area))
            .count();
        let drawings = self
            .shapes
            .iter()
            .filter(|shape| {
                shape.visible && matches!(shape.kind, Kind::Point | Kind::Line | Kind::Polygon)
            })
            .count();
        let captures = self.captures.iter().filter(|c| c.visible).count();
        (measurements, drawings, captures)
    }

    pub fn summary(&self) -> Option<String> {
        if self.draft.len() >= 2 {
            return Some(match self.active {
                ActiveTool::MeasureDistance => {
                    format_distance(path_length_m(&self.draft), self.unit)
                }
                ActiveTool::MeasureArea if self.draft.len() >= 3 => {
                    format_area_evaluation(evaluate_polygon_area(&self.draft), self.unit)
                }
                _ => format!("{} vértices", self.draft.len()),
            });
        }
        if let Some(last) = self.shapes.last() {
            return Some(match last.kind {
                Kind::Distance => format_distance(path_length_m(&last.points), self.unit),
                Kind::Area => {
                    format_area_evaluation(evaluate_polygon_area(&last.points), self.unit)
                }
                Kind::Point => last.name.clone(),
                Kind::Line => last.name.clone(),
                Kind::Polygon => last.name.clone(),
            });
        }
        None
    }

    pub fn draw(
        &self,
        ui: &egui::Ui,
        projector: &Projector,
        clip: egui::Rect,
        hover: Option<egui::Pos2>,
        coords_format: CoordsFormat,
    ) {
        let painter = ui.painter().with_clip_rect(clip);
        for shape in &self.shapes {
            if !shape.visible {
                continue;
            }
            let (color, fill) = style_for(shape.kind);
            let closed = matches!(shape.kind, Kind::Area | Kind::Polygon);
            draw_geometry(&painter, projector, &shape.points, closed, color, fill);
            if let Some(label) = &shape.label
                && let Some(pos) = first_screen(projector, &shape.points)
            {
                draw_pill(&painter, pos + egui::vec2(8.0, -8.0), label, color);
            }
            label_shape(&painter, projector, shape, self.unit);
        }

        for (index, cap) in self.captures.iter().enumerate() {
            if !cap.visible {
                continue;
            }
            if let Some(pos) = screen_pos(projector, cap.point) {
                let color = egui::Color32::from_rgb(56, 189, 248);
                painter.circle_filled(pos, 3.0, color);
                painter.circle_stroke(pos, 6.5, egui::Stroke::new(1.5, color));
                painter.line_segment(
                    [pos - egui::vec2(10.0, 0.0), pos + egui::vec2(10.0, 0.0)],
                    egui::Stroke::new(1.0, color),
                );
                painter.line_segment(
                    [pos - egui::vec2(0.0, 10.0), pos + egui::vec2(0.0, 10.0)],
                    egui::Stroke::new(1.0, color),
                );
                let text = format!("{}. {}", index + 1, format_coord(cap.point, coords_format));
                draw_pill(&painter, pos + egui::vec2(10.0, -10.0), &text, color);
            }
        }

        if self.draft.is_empty() {
            return;
        }
        let (color, fill) = style_for(match self.active {
            ActiveTool::MeasureDistance => Kind::Distance,
            ActiveTool::MeasureArea => Kind::Area,
            ActiveTool::DrawPolygon => Kind::Polygon,
            _ => Kind::Line,
        });
        let mut points = self.draft.clone();
        if let Some(pos) = hover {
            let projected = projector.unproject(pos.to_vec2());
            points.push(LatLng::new(projected.y(), projected.x()));
        }
        let closed = matches!(
            self.active,
            ActiveTool::MeasureArea | ActiveTool::DrawPolygon
        );
        draw_geometry(&painter, projector, &points, closed, color, fill);

        let label = match self.active {
            ActiveTool::MeasureDistance => format_distance(path_length_m(&points), self.unit),
            ActiveTool::MeasureArea if points.len() >= 3 => {
                format_area_evaluation(evaluate_polygon_area(&points), self.unit)
            }
            _ => String::new(),
        };
        if !label.is_empty()
            && let Some(pos) = points.last().and_then(|p| screen_pos(projector, *p))
        {
            draw_pill(&painter, pos + egui::vec2(12.0, -12.0), &label, color);
        }
    }
}

pub fn format_coord(point: LatLng, format: CoordsFormat) -> String {
    match format {
        CoordsFormat::LatLngDec => format!("{:.5}, {:.5}", point.lat, point.lng),
        CoordsFormat::LatLngDms => format!(
            "{} {}",
            format_dms(point.lat, "N", "S"),
            format_dms(point.lng, "E", "W")
        ),
        CoordsFormat::Ctm12 => format_ctm12(point.lat, point.lng),
    }
}

fn style_for(kind: Kind) -> (egui::Color32, egui::Color32) {
    let color = match kind {
        Kind::Distance => egui::Color32::from_rgb(56, 189, 248),
        Kind::Area => egui::Color32::from_rgb(245, 158, 11),
        Kind::Point | Kind::Line | Kind::Polygon => egui::Color32::from_rgb(167, 139, 250),
    };
    let fill = egui::Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 52);
    (color, fill)
}

fn draw_geometry(
    painter: &egui::Painter,
    projector: &Projector,
    points: &[LatLng],
    closed: bool,
    color: egui::Color32,
    fill: egui::Color32,
) {
    let screen: Vec<egui::Pos2> = points
        .iter()
        .filter_map(|point| screen_pos(projector, *point))
        .collect();
    if closed && screen.len() >= 3 {
        let mut flat = Vec::with_capacity(screen.len() * 2);
        for p in &screen {
            flat.push(p.x as f64);
            flat.push(p.y as f64);
        }
        if let Ok(indices) = earcutr::earcut(&flat, &[], 2)
            && indices.len() >= 3
        {
            let mut mesh = egui::Mesh::default();
            mesh.vertices.reserve(screen.len());
            for pos in &screen {
                mesh.vertices.push(egui::epaint::Vertex {
                    pos: *pos,
                    uv: egui::epaint::WHITE_UV,
                    color: fill,
                });
            }
            for tri in indices.as_chunks::<3>().0 {
                mesh.add_triangle(tri[0] as u32, tri[1] as u32, tri[2] as u32);
            }
            painter.add(egui::Shape::mesh(mesh));
        }
        painter.add(egui::Shape::closed_line(
            screen.clone(),
            egui::Stroke::new(2.0, color),
        ));
    } else if screen.len() >= 2 {
        painter.add(egui::Shape::line(
            screen.clone(),
            egui::Stroke::new(2.0, color),
        ));
    }
    for pos in &screen {
        painter.circle_filled(*pos, 4.0, color);
        painter.circle_stroke(
            *pos,
            4.0,
            egui::Stroke::new(1.0, egui::Color32::from_rgb(15, 23, 42)),
        );
    }
}

fn draw_pill(painter: &egui::Painter, pos: egui::Pos2, text: &str, accent: egui::Color32) {
    let font = egui::FontId::proportional(11.5);
    let galley = painter.layout_no_wrap(text.to_string(), font, egui::Color32::WHITE);
    let pad = egui::vec2(6.0, 3.0);
    let rect = egui::Rect::from_min_size(
        egui::pos2(pos.x, pos.y - galley.size().y - pad.y * 2.0),
        galley.size() + pad * 2.0,
    );
    painter.rect_filled(
        rect,
        4.0,
        egui::Color32::from_rgba_unmultiplied(15, 23, 42, 220),
    );
    painter.rect_stroke(
        rect,
        4.0,
        egui::Stroke::new(1.0, accent.gamma_multiply(0.75)),
        egui::StrokeKind::Inside,
    );
    painter.galley(rect.min + pad, galley, egui::Color32::WHITE);
}

fn label_shape(painter: &egui::Painter, projector: &Projector, shape: &Shape, unit: Unit) {
    let (text, anchor) = match shape.kind {
        Kind::Distance => (
            format_distance(path_length_m(&shape.points), unit),
            shape.points.last().copied(),
        ),
        Kind::Area => (
            format_area_evaluation(evaluate_polygon_area(&shape.points), unit),
            centroid(&shape.points),
        ),
        _ => return,
    };
    let Some(anchor) = anchor.and_then(|point| screen_pos(projector, point)) else {
        return;
    };
    let (color, _) = style_for(shape.kind);
    draw_pill(painter, anchor + egui::vec2(8.0, -8.0), &text, color);
}

fn screen_pos(projector: &Projector, point: LatLng) -> Option<egui::Pos2> {
    let v = projector.project(lon_lat(point.lng, point.lat));
    if v.x.is_finite() && v.y.is_finite() {
        Some(egui::pos2(v.x, v.y))
    } else {
        None
    }
}

fn first_screen(projector: &Projector, points: &[LatLng]) -> Option<egui::Pos2> {
    points
        .first()
        .and_then(|point| screen_pos(projector, *point))
}

fn centroid(points: &[LatLng]) -> Option<LatLng> {
    if points.is_empty() {
        return None;
    }
    let lat = points.iter().map(|point| point.lat).sum::<f64>() / points.len() as f64;
    let lng = points.iter().map(|point| point.lng).sum::<f64>() / points.len() as f64;
    Some(LatLng::new(lat, lng))
}

pub fn format_distance(meters: f64, unit: Unit) -> String {
    match unit {
        Unit::Auto if meters >= 1000.0 => format!("{:.2} km", meters / 1000.0),
        Unit::Auto => format!("{:.0} m", meters),
        Unit::Kilometers => format!("{:.3} km", meters / 1000.0),
    }
}

pub fn format_area(m2: f64, _unit: Unit) -> String {
    if m2 >= 1_000_000.0 {
        format!("{:.3} km²", m2 / 1_000_000.0)
    } else if m2 >= 10_000.0 {
        format!("{:.2} ha", m2 / 10_000.0)
    } else {
        format!("{:.0} m²", m2)
    }
}

/// Formatea un área e indica sin ambigüedad si está fuera del dominio validado
/// o si la geometría es inválida.
pub fn format_area_evaluation(evaluation: AreaEvaluation, unit: Unit) -> String {
    match evaluation {
        AreaEvaluation::WithinDomain(measurement) => format_area(measurement.area_m2, unit),
        AreaEvaluation::OutOfDomain(measurement) => {
            format!(
                "{} (fuera de dominio, sin garantía)",
                format_area(measurement.area_m2, unit)
            )
        }
        AreaEvaluation::Invalid(error) => format!("Área inválida: {error}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distance_formats_in_auto_units() {
        assert_eq!(format_distance(250.0, Unit::Auto), "250 m");
        assert_eq!(format_distance(2_500.0, Unit::Auto), "2.50 km");
        assert_eq!(format_distance(2_500.0, Unit::Kilometers), "2.500 km");
    }

    #[test]
    fn area_formats_in_hectares_and_km2() {
        assert_eq!(format_area(5_000.0, Unit::Auto), "5000 m²");
        assert_eq!(format_area(25_000.0, Unit::Auto), "2.50 ha");
        assert_eq!(format_area(2_500_000.0, Unit::Auto), "2.500 km²");
    }

    #[test]
    fn measure_requires_enough_points() {
        let mut tools = Tools::default();
        tools.set_active(ActiveTool::MeasureArea);
        tools.click(LatLng::new(4.0, -74.0));
        tools.click(LatLng::new(4.0, -73.9));
        tools.finish();
        assert!(tools.summary().is_none());
        tools.click(LatLng::new(4.0, -74.0));
        tools.click(LatLng::new(4.0, -73.9));
        tools.click(LatLng::new(4.1, -73.9));
        tools.finish();
        assert!(tools.summary().is_some());
    }

    #[test]
    fn distance_draft_reports_length() {
        let mut tools = Tools::default();
        tools.set_active(ActiveTool::MeasureDistance);
        tools.click(LatLng::new(4.6097, -74.0817));
        tools.click(LatLng::new(4.6097, -74.0));
        let text = tools.summary().expect("summary");
        assert!(text.ends_with("km") || text.ends_with('m'));
    }

    #[test]
    fn ctm12_format_coord_reports_out_of_domain() {
        let text = format_coord(LatLng::new(40.0, -100.0), CoordsFormat::Ctm12);
        assert_eq!(text, "Fuera de dominio CTM12");
    }

    #[test]
    fn metric_text_uses_authalic_ellipsoidal_area() {
        let square = Shape {
            id: 1,
            kind: Kind::Area,
            name: "Cuadrado 1°".to_string(),
            points: vec![
                LatLng::new(4.0, -74.0),
                LatLng::new(4.0, -73.0),
                LatLng::new(5.0, -73.0),
                LatLng::new(5.0, -74.0),
            ],
            label: None,
            visible: true,
        };
        assert_eq!(
            square.metric_text(Unit::Auto).as_deref(),
            Some("12272.293 km²")
        );
        assert!(
            square
                .area_evaluation()
                .is_some_and(|evaluation| evaluation.is_within_domain())
        );
    }

    #[test]
    fn metric_text_flags_out_of_domain_and_invalid_areas() {
        let large = Shape {
            id: 2,
            kind: Kind::Area,
            name: "Cuadrado 2°".to_string(),
            points: vec![
                LatLng::new(4.0, -74.0),
                LatLng::new(4.0, -72.0),
                LatLng::new(6.0, -72.0),
                LatLng::new(6.0, -74.0),
            ],
            label: None,
            visible: true,
        };
        assert!(
            large
                .area_evaluation()
                .is_some_and(|evaluation| evaluation.is_out_of_domain())
        );
        let text = large.metric_text(Unit::Auto).expect("metric");
        assert!(text.contains("fuera de dominio"), "{text}");
        assert!(text.contains("sin garantía"), "{text}");

        let invalid = Shape {
            id: 3,
            kind: Kind::Area,
            name: "Inválido".to_string(),
            points: vec![LatLng::new(4.0, -74.0), LatLng::new(4.1, -74.0)],
            label: None,
            visible: true,
        };
        assert!(
            invalid
                .area_evaluation()
                .is_some_and(|evaluation| evaluation.error().is_some())
        );
        let text = invalid.metric_text(Unit::Auto).expect("metric");
        assert!(text.starts_with("Área inválida"), "{text}");

        let distance = Shape {
            id: 4,
            kind: Kind::Distance,
            name: "Distancia 1".to_string(),
            points: vec![LatLng::new(4.0, -74.0), LatLng::new(4.1, -74.0)],
            label: None,
            visible: true,
        };
        assert!(distance.area_evaluation().is_none());
    }

    #[test]
    fn measurement_note_documents_domain_and_limits() {
        assert!(MEASUREMENT_NOTE.contains("≤ 1°"));
        assert!(MEASUREMENT_NOTE.contains("sin garantía"));
        assert!(MEASUREMENT_NOTE.contains("antimeridiano"));
    }

    #[test]
    fn summary_annotates_out_of_domain_area_draft_and_shape() {
        let mut tools = Tools::default();
        tools.set_active(ActiveTool::MeasureArea);
        tools.click(LatLng::new(4.0, -74.0));
        tools.click(LatLng::new(4.0, -72.0));
        tools.click(LatLng::new(6.0, -72.0));
        let draft = tools.summary().expect("summary draft");
        assert!(draft.contains("fuera de dominio"), "{draft}");
        tools.finish();
        let shape = tools.summary().expect("summary shape");
        assert!(shape.contains("fuera de dominio"), "{shape}");
    }

    #[test]
    fn toggle_and_remove_shapes_and_captures() {
        let mut tools = Tools::default();
        tools.set_active(ActiveTool::DrawPoint);
        tools.click(LatLng::new(4.6, -74.1));
        tools.set_active(ActiveTool::CaptureCoords);
        tools.click(LatLng::new(4.7, -74.2));
        assert_eq!(tools.counts(), (0, 1, 1));
        let shape_id = tools.shapes()[0].id;
        let cap_id = tools.captures()[0].id;
        tools.toggle_shape(shape_id);
        tools.toggle_capture(cap_id);
        assert_eq!(tools.counts(), (0, 0, 0));
        tools.remove_shape(shape_id);
        tools.remove_capture(cap_id);
        assert!(tools.is_empty());
    }
}
