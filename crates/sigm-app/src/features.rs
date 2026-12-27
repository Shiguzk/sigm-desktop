use eframe::egui;
use serde_json::Value;
use sigm_core::geodesy::Bbox;
use sigm_data::FeatureRecord;
use walkers::{Projector, lon_lat};

pub struct Ring {
    pub points: Vec<[f64; 2]>,
    /// Triangulación del anillo aislado, con índices sobre `points`.
    pub indices: Vec<usize>,
}

/// Un componente de polígono: un anillo exterior y sus agujeros.
///
/// `outer` y `holes` son índices dentro de `LoadedFeature::rings`.
/// `indices` contiene triángulos sobre la concatenación de los puntos de
/// `outer` seguido de los puntos de cada agujero, en el orden de `holes`.
pub struct PolygonComponent {
    pub outer: usize,
    pub holes: Vec<usize>,
    pub indices: Vec<usize>,
}

pub struct LoadedFeature {
    pub id: i64,
    pub layer_id: String,
    pub color: egui::Color32,
    pub rings: Vec<Ring>,
    pub polygons: Vec<PolygonComponent>,
    pub points: Vec<[f64; 2]>,
    pub bbox: Bbox,
}

const POINT_EPS_DEG: f64 = 1e-9;
const DEGENERATE_AREA_REL_EPS: f64 = 1e-12;

pub fn parse(record: &FeatureRecord, color: egui::Color32) -> Option<LoadedFeature> {
    let kind = record.geom.get("type")?.as_str()?;
    let coords = record.geom.get("coordinates")?;
    let mut rings = Vec::new();
    let mut polygons = Vec::new();
    let mut points = Vec::new();

    match kind {
        "Point" => points.push(point(coords)?),
        "MultiPoint" => {
            for item in coords.as_array()? {
                if let Some(pt) = point(item) {
                    points.push(pt);
                }
            }
        }
        "Polygon" => parse_polygon(coords, &mut rings, &mut polygons)?,
        "MultiPolygon" => {
            for polygon in coords.as_array()? {
                parse_polygon(polygon, &mut rings, &mut polygons)?;
            }
        }
        _ => return None,
    }

    if polygons.is_empty() && points.is_empty() {
        return None;
    }

    Some(LoadedFeature {
        id: record.id,
        layer_id: record.layer_id.clone(),
        color,
        rings,
        polygons,
        points,
        bbox: record.bbox,
    })
}

fn point(value: &Value) -> Option<[f64; 2]> {
    let coords = value.as_array()?;
    let lng = coords.first()?.as_f64()?;
    let lat = coords.get(1)?.as_f64()?;
    (lng.is_finite() && lat.is_finite()).then_some([lng, lat])
}

/// Posición de anillo estricta: array con al menos dos números finitos y
/// coordenadas dentro de rango geográfico (lng en [-180, 180], lat en [-90, 90]).
fn ring_point(value: &Value) -> Option<[f64; 2]> {
    let coords = value.as_array()?;
    let lng = coords.first()?.as_f64()?;
    let lat = coords.get(1)?.as_f64()?;
    if !lng.is_finite() || !lat.is_finite() {
        return None;
    }
    ((-180.0..=180.0).contains(&lng) && (-90.0..=90.0).contains(&lat)).then_some([lng, lat])
}

fn normalized_key(value: f64) -> u64 {
    let value = if value == 0.0 { 0.0 } else { value };
    value.to_bits()
}

fn signed_area(points: &[[f64; 2]]) -> f64 {
    let Some(&[x0, y0]) = points.first() else {
        return 0.0;
    };
    let mut twice = 0.0;
    for i in 0..points.len() {
        let [ax, ay] = points[i];
        let [bx, by] = points[(i + 1) % points.len()];
        twice += (ax - x0) * (by - y0) - (bx - x0) * (ay - y0);
    }
    twice * 0.5
}

fn ring_has_area(points: &[[f64; 2]]) -> bool {
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for [x, y] in points {
        min_x = min_x.min(*x);
        min_y = min_y.min(*y);
        max_x = max_x.max(*x);
        max_y = max_y.max(*y);
    }
    let scale = (max_x - min_x).max(max_y - min_y);
    if !scale.is_finite() || scale <= 0.0 {
        return false;
    }
    let area = signed_area(points);
    area.is_finite() && area.abs() > scale * scale * DEGENERATE_AREA_REL_EPS
}

fn triangulate(flat: &[f64], holes: &[usize], vertex_count: usize) -> Vec<usize> {
    let Ok(raw) = earcutr::earcut(flat, holes, 2) else {
        return Vec::new();
    };
    let mut indices = Vec::with_capacity(raw.len());
    for tri in raw.as_chunks::<3>().0 {
        if tri.iter().all(|&index| index < vertex_count) {
            indices.extend_from_slice(tri);
        }
    }
    indices
}

fn triangulate_rings(rings: &[Ring]) -> Vec<usize> {
    let mut flat = Vec::new();
    let mut holes = Vec::new();
    for (index, ring) in rings.iter().enumerate() {
        if index > 0 {
            holes.push(flat.len() / 2);
        }
        for [lng, lat] in &ring.points {
            flat.push(*lng);
            flat.push(*lat);
        }
    }
    triangulate(&flat, &holes, flat.len() / 2)
}

fn parse_polygon(
    value: &Value,
    rings: &mut Vec<Ring>,
    polygons: &mut Vec<PolygonComponent>,
) -> Option<()> {
    let parts = value.as_array()?;
    let outer_value = parts.first()?;
    let outer = ring(outer_value)?;
    let mut component = Vec::with_capacity(parts.len());
    component.push(outer);
    for part in parts.iter().skip(1) {
        component.push(ring(part)?);
    }
    let indices = if component.len() == 1 {
        component[0].indices.clone()
    } else {
        triangulate_rings(&component)
    };
    let outer_index = rings.len();
    let holes = (1..component.len())
        .map(|offset| outer_index + offset)
        .collect();
    rings.extend(component);
    polygons.push(PolygonComponent {
        outer: outer_index,
        holes,
        indices,
    });
    Some(())
}

fn ring(value: &Value) -> Option<Ring> {
    let coords = value.as_array()?;
    if coords.len() < 4 {
        return None;
    }
    let mut raw = Vec::with_capacity(coords.len());
    for item in coords {
        raw.push(ring_point(item)?);
    }
    // Mismo criterio que `anm_sync::validate_ring`: cierre exacto (primera ==
    // última), al menos 3 vértices distintos y sin posiciones repetidas
    // (comparación exacta normalizando -0.0). No se auto-cierra ni se deduplica.
    let (&first, rest) = raw.split_first()?;
    let (&last, vertices) = rest.split_last()?;
    if first != last {
        return None;
    }
    let mut seen = std::collections::BTreeSet::new();
    let mut repeated = false;
    seen.insert((normalized_key(first[0]), normalized_key(first[1])));
    for &[x, y] in vertices {
        if !seen.insert((normalized_key(x), normalized_key(y))) {
            repeated = true;
        }
    }
    if seen.len() < 3 || repeated {
        return None;
    }
    // El cierre duplicado solo se retira tras validar el anillo; earcut y el
    // dibujo trabajan con el contorno sin repetir el primer punto.
    raw.pop()?;
    let points = raw;
    if !ring_has_area(&points) {
        return None;
    }

    let mut flat = Vec::with_capacity(points.len() * 2);
    for [lng, lat] in &points {
        flat.push(*lng);
        flat.push(*lat);
    }
    let indices = triangulate(&flat, &[], points.len());
    Some(Ring { points, indices })
}

/// Dibuja un segmento como un quad en un `Mesh` compartido (sin picos miter
/// y en un único draw call por capa/lote).
#[inline]
fn push_segment_quad(
    mesh: &mut egui::Mesh,
    a: egui::Pos2,
    b: egui::Pos2,
    half_width: f32,
    color: egui::Color32,
) {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let len_sq = dx * dx + dy * dy;
    if len_sq < 0.25 {
        return;
    }
    let inv_len = len_sq.sqrt().recip() * half_width;
    let nx = -dy * inv_len;
    let ny = dx * inv_len;

    let base = mesh.vertices.len() as u32;
    let uv = egui::epaint::WHITE_UV;
    mesh.vertices.push(egui::epaint::Vertex {
        pos: egui::pos2(a.x + nx, a.y + ny),
        uv,
        color,
    });
    mesh.vertices.push(egui::epaint::Vertex {
        pos: egui::pos2(a.x - nx, a.y - ny),
        uv,
        color,
    });
    mesh.vertices.push(egui::epaint::Vertex {
        pos: egui::pos2(b.x - nx, b.y - ny),
        uv,
        color,
    });
    mesh.vertices.push(egui::epaint::Vertex {
        pos: egui::pos2(b.x + nx, b.y + ny),
        uv,
        color,
    });
    mesh.add_triangle(base, base + 1, base + 2);
    mesh.add_triangle(base, base + 2, base + 3);
}

#[inline]
fn push_closed_ring_quads(
    mesh: &mut egui::Mesh,
    pts: &[egui::Pos2],
    half_width: f32,
    color: egui::Color32,
    min_seg_sq: f32,
) {
    if pts.len() < 2 {
        return;
    }
    let mut prev = pts[0];
    let mut any = false;
    for &curr in &pts[1..] {
        if prev.distance_sq(curr) >= min_seg_sq {
            push_segment_quad(mesh, prev, curr, half_width, color);
            prev = curr;
            any = true;
        }
    }
    if any && prev.distance_sq(pts[0]) >= min_seg_sq {
        push_segment_quad(mesh, prev, pts[0], half_width, color);
    }
}

fn push_polygon_fill(
    mesh: &mut egui::Mesh,
    screen_pts: &[egui::Pos2],
    ring_ranges: &[std::ops::Range<usize>],
    polygon: &PolygonComponent,
    color: egui::Color32,
) {
    let Some(outer) = ring_ranges.get(polygon.outer) else {
        return;
    };
    if outer.len() < 3 || polygon.indices.len() < 3 {
        return;
    }
    let mut vertex_len = outer.len();
    for &hole in &polygon.holes {
        let Some(range) = ring_ranges.get(hole) else {
            return;
        };
        vertex_len += range.len();
    }
    if vertex_len < 3 {
        return;
    }
    let Ok(vertex_len_u32) = u32::try_from(vertex_len) else {
        return;
    };
    let Ok(base) = u32::try_from(mesh.vertices.len()) else {
        return;
    };
    if base > u32::MAX - vertex_len_u32 {
        return;
    }

    mesh.vertices.reserve(vertex_len);
    let uv = egui::epaint::WHITE_UV;
    for &pos in &screen_pts[outer.clone()] {
        mesh.vertices.push(egui::epaint::Vertex { pos, uv, color });
    }
    for &hole in &polygon.holes {
        let range = &ring_ranges[hole];
        for &pos in &screen_pts[range.clone()] {
            mesh.vertices.push(egui::epaint::Vertex { pos, uv, color });
        }
    }
    for tri in polygon.indices.as_chunks::<3>().0 {
        if tri.iter().all(|&index| index < vertex_len) {
            mesh.add_triangle(
                base + tri[0] as u32,
                base + tri[1] as u32,
                base + tri[2] as u32,
            );
        }
    }
}

fn project_rings(
    projector: &Projector,
    rings: &[Ring],
) -> (Vec<egui::Pos2>, Vec<std::ops::Range<usize>>) {
    let mut screen_pts = Vec::new();
    let mut ring_ranges = Vec::with_capacity(rings.len());
    for ring in rings {
        let start = screen_pts.len();
        for [lng, lat] in &ring.points {
            let v = projector.project(lon_lat(*lng, *lat));
            screen_pts.push(egui::pos2(v.x, v.y));
        }
        ring_ranges.push(start..screen_pts.len());
    }
    (screen_pts, ring_ranges)
}

pub fn draw(
    ui: &egui::Ui,
    projector: &Projector,
    clip: egui::Rect,
    features: &[LoadedFeature],
    styles: &std::collections::HashMap<String, sigm_core::types::LayerStyle>,
) -> usize {
    let painter = ui.painter().with_clip_rect(clip);
    let cull = clip.expand(24.0);
    let mut drawn = 0usize;

    // Un solo Mesh para todos los rellenos y uno para todos los contornos:
    // pasa de cientos de miles de Shapes a 2 draw calls GPU por frame.
    let mut fill_mesh = egui::Mesh::default();
    let mut stroke_mesh = egui::Mesh::default();
    let mut point_markers: Vec<(egui::Pos2, egui::Color32)> = Vec::new();

    for feature in features {
        let Some(screen_rect) = screen_bbox(projector, feature.bbox) else {
            continue;
        };
        if !screen_rect.intersects(cull) {
            continue;
        }
        let max_dim = screen_rect.width().max(screen_rect.height());
        // Omitir polígonos subpíxel en zoom lejano.
        if !feature.rings.is_empty() && max_dim < 1.5 {
            continue;
        }

        let style = styles.get(&feature.layer_id);
        let color = style.map(|s| hex_color(&s.color)).unwrap_or(feature.color);
        let fill_alpha = style
            .map(|s| (s.opacity.clamp(0.0, 1.0) * 100.0).round() as u8)
            .unwrap_or(45);
        let width = style.map(|s| s.width.clamp(0.5, 6.0)).unwrap_or(1.1);
        let half_w = (width * 0.5).max(0.45);
        let fill =
            egui::Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), fill_alpha);
        let draw_fill = fill_alpha > 0 && max_dim >= 5.0;
        let min_seg_sq = if max_dim < 40.0 { 4.0 } else { 1.5 };

        let (screen_pts, ring_ranges) = project_rings(projector, &feature.rings);
        if draw_fill {
            for polygon in &feature.polygons {
                push_polygon_fill(&mut fill_mesh, &screen_pts, &ring_ranges, polygon, fill);
            }
        }
        for range in &ring_ranges {
            let pts = &screen_pts[range.clone()];
            if pts.len() < 3 {
                continue;
            }
            push_closed_ring_quads(&mut stroke_mesh, pts, half_w, color, min_seg_sq);
        }
        for [lng, lat] in &feature.points {
            let v = projector.project(lon_lat(*lng, *lat));
            let pos = egui::pos2(v.x, v.y);
            if cull.contains(pos) {
                point_markers.push((pos, color));
            }
        }
        drawn += 1;
    }

    if !fill_mesh.indices.is_empty() {
        painter.add(egui::Shape::mesh(fill_mesh));
    }
    if !stroke_mesh.indices.is_empty() {
        painter.add(egui::Shape::mesh(stroke_mesh));
    }
    for (pos, color) in point_markers {
        painter.circle_filled(pos, 3.5, color);
    }

    drawn
}

pub fn draw_highlight(painter: &egui::Painter, projector: &Projector, feature: &LoadedFeature) {
    let glow = egui::Color32::from_rgba_unmultiplied(56, 189, 248, 95);
    let line = egui::Color32::from_rgb(56, 189, 248);
    let fill = egui::Color32::from_rgba_unmultiplied(56, 189, 248, 35);
    let mut fill_mesh = egui::Mesh::default();
    let mut glow_mesh = egui::Mesh::default();
    let mut line_mesh = egui::Mesh::default();

    let (screen_pts, ring_ranges) = project_rings(projector, &feature.rings);
    for polygon in &feature.polygons {
        push_polygon_fill(&mut fill_mesh, &screen_pts, &ring_ranges, polygon, fill);
    }
    for range in &ring_ranges {
        let pts = &screen_pts[range.clone()];
        if pts.len() < 3 {
            continue;
        }
        push_closed_ring_quads(&mut glow_mesh, pts, 2.6, glow, 0.5);
        push_closed_ring_quads(&mut line_mesh, pts, 1.2, line, 0.5);
    }
    if !fill_mesh.indices.is_empty() {
        painter.add(egui::Shape::mesh(fill_mesh));
    }
    if !glow_mesh.indices.is_empty() {
        painter.add(egui::Shape::mesh(glow_mesh));
    }
    if !line_mesh.indices.is_empty() {
        painter.add(egui::Shape::mesh(line_mesh));
    }
    for [lng, lat] in &feature.points {
        let v = projector.project(lon_lat(*lng, *lat));
        let pos = egui::pos2(v.x, v.y);
        painter.circle_filled(
            pos,
            7.0,
            egui::Color32::from_rgba_unmultiplied(56, 189, 248, 70),
        );
        painter.circle_stroke(pos, 6.0, egui::Stroke::new(2.0, line));
    }
}

pub fn hex_color(raw: &str) -> egui::Color32 {
    let hex = raw.trim_start_matches('#');
    if hex.len() < 6 {
        return egui::Color32::GRAY;
    }
    let channel = |index: usize| u8::from_str_radix(&hex[index..index + 2], 16).unwrap_or(128);
    egui::Color32::from_rgb(channel(0), channel(2), channel(4))
}

fn screen_bbox(projector: &Projector, bbox: Bbox) -> Option<egui::Rect> {
    let sw = projector.project(lon_lat(bbox.min_lng, bbox.min_lat));
    let ne = projector.project(lon_lat(bbox.max_lng, bbox.max_lat));
    if !(sw.x.is_finite() && sw.y.is_finite() && ne.x.is_finite() && ne.y.is_finite()) {
        return None;
    }
    Some(egui::Rect::from_min_max(
        egui::pos2(sw.x.min(ne.x), sw.y.min(ne.y)),
        egui::pos2(sw.x.max(ne.x), sw.y.max(ne.y)),
    ))
}

pub fn contains(feature: &LoadedFeature, lng: f64, lat: f64) -> bool {
    if !lng.is_finite() || !lat.is_finite() || !feature.bbox.contains(lng, lat) {
        return false;
    }
    if !feature.polygons.is_empty() {
        return feature
            .polygons
            .iter()
            .any(|polygon| polygon_contains(feature, polygon, lng, lat));
    }
    if !feature.rings.is_empty() {
        return feature
            .rings
            .iter()
            .any(|ring| classify_point_in_ring(&ring.points, lng, lat) != RingPosition::Outside);
    }
    for point in &feature.points {
        let dx = (point[0] - lng) * 111_000.0 * lat.to_radians().cos();
        let dy = (point[1] - lat) * 111_000.0;
        if dx * dx + dy * dy < 40.0 * 40.0 {
            return true;
        }
    }
    false
}

fn polygon_contains(
    feature: &LoadedFeature,
    polygon: &PolygonComponent,
    lng: f64,
    lat: f64,
) -> bool {
    let Some(outer) = feature.rings.get(polygon.outer) else {
        return false;
    };
    if classify_point_in_ring(&outer.points, lng, lat) == RingPosition::Outside {
        return false;
    }
    for &hole in &polygon.holes {
        let Some(hole_ring) = feature.rings.get(hole) else {
            return false;
        };
        if classify_point_in_ring(&hole_ring.points, lng, lat) != RingPosition::Outside {
            return false;
        }
    }
    true
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RingPosition {
    Outside,
    Inside,
    Boundary,
}

fn classify_point_in_ring(points: &[[f64; 2]], lng: f64, lat: f64) -> RingPosition {
    if points.len() < 3 {
        return RingPosition::Outside;
    }
    let mut inside = false;
    let mut j = points.len() - 1;
    for i in 0..points.len() {
        let [xi, yi] = points[i];
        let [xj, yj] = points[j];
        if point_on_segment(xi, yi, xj, yj, lng, lat) {
            return RingPosition::Boundary;
        }
        let intersects = (yi > lat) != (yj > lat) && lng < (xj - xi) * (lat - yi) / (yj - yi) + xi;
        if intersects {
            inside = !inside;
        }
        j = i;
    }
    if inside {
        RingPosition::Inside
    } else {
        RingPosition::Outside
    }
}

fn point_on_segment(ax: f64, ay: f64, bx: f64, by: f64, px: f64, py: f64) -> bool {
    let eps = POINT_EPS_DEG;
    if px < ax.min(bx) - eps
        || px > ax.max(bx) + eps
        || py < ay.min(by) - eps
        || py > ay.max(by) + eps
    {
        return false;
    }
    let dx = bx - ax;
    let dy = by - ay;
    let len_sq = dx * dx + dy * dy;
    if len_sq == 0.0 {
        return (px - ax).abs() <= eps && (py - ay).abs() <= eps;
    }
    let cross = (px - ax) * dy - (py - ay) * dx;
    cross * cross <= eps * eps * len_sq
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(geom: Value) -> FeatureRecord {
        FeatureRecord::new(
            "titulo-vigente",
            Value::Null,
            geom,
            Bbox::new(-74.2, 4.5, -74.0, 4.7),
        )
    }

    #[test]
    fn parses_polygon_outer_ring() {
        let geom = serde_json::json!({
            "type": "Polygon",
            "coordinates": [[[-74.2, 4.5], [-74.0, 4.5], [-74.0, 4.7], [-74.2, 4.5]]]
        });
        let loaded = parse(&record(geom), egui::Color32::RED).expect("feature");
        assert_eq!(loaded.rings.len(), 1);
        assert_eq!(loaded.rings[0].points.len(), 3);
        assert_eq!(loaded.rings[0].indices.len(), 3);
        assert!(loaded.points.is_empty());
    }

    #[test]
    fn concave_ring_triangulates_without_holes() {
        let geom = serde_json::json!({
            "type": "Polygon",
            "coordinates": [[
                [-74.20, 4.50], [-74.10, 4.50], [-74.10, 4.55],
                [-74.15, 4.52], [-74.15, 4.60], [-74.20, 4.60], [-74.20, 4.50]
            ]]
        });
        let loaded = parse(&record(geom), egui::Color32::RED).expect("feature");
        let ring = &loaded.rings[0];
        assert_eq!(ring.indices.len(), (ring.points.len() - 2) * 3);
        assert!(ring.indices.as_chunks::<3>().0.iter().all(|tri| {
            tri[0] < ring.points.len() && tri[1] < ring.points.len() && tri[2] < ring.points.len()
        }));
    }

    #[test]
    fn parses_multipolygon_and_points() {
        let multi = serde_json::json!({
            "type": "MultiPolygon",
            "coordinates": [
                [[[-74.2, 4.5], [-74.0, 4.5], [-74.0, 4.7], [-74.2, 4.5]]],
                [[[-73.9, 4.5], [-73.8, 4.5], [-73.8, 4.7], [-73.9, 4.5]]]
            ]
        });
        assert_eq!(
            parse(&record(multi), egui::Color32::RED)
                .unwrap()
                .rings
                .len(),
            2
        );

        let point = serde_json::json!({"type": "Point", "coordinates": [-73.1, 3.9]});
        assert_eq!(
            parse(&record(point), egui::Color32::RED)
                .unwrap()
                .points
                .len(),
            1
        );

        let line =
            serde_json::json!({"type": "LineString", "coordinates": [[-73.1, 3.9], [-73.2, 4.0]]});
        assert!(parse(&record(line), egui::Color32::RED).is_none());
    }

    type Pt = [f64; 2];

    fn polygon_json(rings: &[Vec<Pt>]) -> Value {
        let coordinates: Vec<Value> = rings
            .iter()
            .map(|ring| {
                Value::Array(
                    ring.iter()
                        .map(|[lng, lat]| serde_json::json!([lng, lat]))
                        .collect(),
                )
            })
            .collect();
        serde_json::json!({"type": "Polygon", "coordinates": coordinates})
    }

    fn multipolygon_json(polygons: &[Vec<Vec<Pt>>]) -> Value {
        let coordinates: Vec<Value> = polygons
            .iter()
            .map(|rings| {
                Value::Array(
                    rings
                        .iter()
                        .map(|ring| {
                            Value::Array(
                                ring.iter()
                                    .map(|[lng, lat]| serde_json::json!([lng, lat]))
                                    .collect(),
                            )
                        })
                        .collect(),
                )
            })
            .collect();
        serde_json::json!({"type": "MultiPolygon", "coordinates": coordinates})
    }

    fn outer_square() -> Vec<Pt> {
        vec![
            [-74.20, 4.50],
            [-74.10, 4.50],
            [-74.10, 4.60],
            [-74.20, 4.60],
            [-74.20, 4.50],
        ]
    }

    fn outer_big() -> Vec<Pt> {
        vec![
            [-74.20, 4.50],
            [-74.05, 4.50],
            [-74.05, 4.65],
            [-74.20, 4.65],
            [-74.20, 4.50],
        ]
    }

    fn hole_one() -> Vec<Pt> {
        vec![
            [-74.18, 4.52],
            [-74.14, 4.52],
            [-74.14, 4.56],
            [-74.18, 4.56],
            [-74.18, 4.52],
        ]
    }

    fn hole_two() -> Vec<Pt> {
        vec![
            [-74.11, 4.58],
            [-74.08, 4.58],
            [-74.08, 4.61],
            [-74.11, 4.61],
            [-74.11, 4.58],
        ]
    }

    fn component_vertices(loaded: &LoadedFeature, polygon: &PolygonComponent) -> Vec<Pt> {
        let mut vertices = loaded.rings[polygon.outer].points.clone();
        for &hole in &polygon.holes {
            vertices.extend_from_slice(&loaded.rings[hole].points);
        }
        vertices
    }

    fn component_area(loaded: &LoadedFeature, polygon: &PolygonComponent) -> f64 {
        let vertices = component_vertices(loaded, polygon);
        assert!(!polygon.indices.is_empty());
        assert_eq!(polygon.indices.len() % 3, 0);
        let mut area = 0.0;
        for tri in polygon.indices.as_chunks::<3>().0 {
            assert!(tri.iter().all(|&index| index < vertices.len()));
            let a = vertices[tri[0]];
            let b = vertices[tri[1]];
            let c = vertices[tri[2]];
            area += ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])).abs() * 0.5;
        }
        area
    }

    fn assert_area(actual: f64, expected: f64) {
        let tolerance = expected.abs().max(1e-12) * 1e-9;
        assert!(
            (actual - expected).abs() <= tolerance,
            "area {actual} != esperada {expected}"
        );
    }

    fn expected_area(outer: &[Pt], holes: &[&[Pt]]) -> f64 {
        let mut area = signed_area(outer).abs();
        for hole in holes {
            area -= signed_area(hole).abs();
        }
        area
    }

    #[test]
    fn polygon_with_one_hole_preserves_inner_ring() {
        let loaded = parse(
            &record(polygon_json(&[outer_square(), hole_one()])),
            egui::Color32::RED,
        )
        .expect("feature");
        assert_eq!(loaded.rings.len(), 2);
        assert_eq!(loaded.rings[0].points.len(), 4);
        assert_eq!(loaded.rings[1].points.len(), 4);
        assert_eq!(loaded.polygons.len(), 1);
        let polygon = &loaded.polygons[0];
        assert_eq!(polygon.outer, 0);
        assert_eq!(polygon.holes, vec![1]);
        assert_eq!(polygon.indices.len() % 3, 0);
        assert_area(
            component_area(&loaded, polygon),
            expected_area(&outer_square(), &[&hole_one()]),
        );
    }

    #[test]
    fn polygon_with_multiple_holes_preserves_all_rings() {
        let loaded = parse(
            &record(polygon_json(&[outer_big(), hole_one(), hole_two()])),
            egui::Color32::RED,
        )
        .expect("feature");
        assert_eq!(loaded.rings.len(), 3);
        assert_eq!(loaded.polygons.len(), 1);
        let polygon = &loaded.polygons[0];
        assert_eq!(polygon.outer, 0);
        assert_eq!(polygon.holes, vec![1, 2]);
        assert_area(
            component_area(&loaded, polygon),
            expected_area(&outer_big(), &[&hole_one(), &hole_two()]),
        );
        assert!(contains(&loaded, -74.16, 4.57));
        assert!(!contains(&loaded, -74.16, 4.54));
        assert!(!contains(&loaded, -74.095, 4.595));
        assert!(contains(&loaded, -74.13, 4.60));
    }

    #[test]
    fn multipolygon_simple_components_parse_and_select_independently() {
        let left = vec![
            [-74.20, 4.50],
            [-74.15, 4.50],
            [-74.15, 4.55],
            [-74.20, 4.55],
            [-74.20, 4.50],
        ];
        let right = vec![
            [-74.10, 4.50],
            [-74.05, 4.50],
            [-74.05, 4.55],
            [-74.10, 4.55],
            [-74.10, 4.50],
        ];
        let loaded = parse(
            &record(multipolygon_json(&[
                vec![left.clone()],
                vec![right.clone()],
            ])),
            egui::Color32::RED,
        )
        .expect("feature");
        assert_eq!(loaded.rings.len(), 2);
        assert_eq!(loaded.polygons.len(), 2);
        assert!(
            loaded
                .polygons
                .iter()
                .all(|polygon| polygon.holes.is_empty())
        );
        for (index, expected) in [left, right].iter().enumerate() {
            assert_eq!(loaded.polygons[index].outer, index);
            assert_area(
                component_area(&loaded, &loaded.polygons[index]),
                signed_area(expected).abs(),
            );
        }
        assert!(contains(&loaded, -74.18, 4.52));
        assert!(contains(&loaded, -74.08, 4.52));
        assert!(!contains(&loaded, -74.125, 4.52));
        assert!(!contains(&loaded, -74.30, 4.52));
    }

    #[test]
    fn multipolygon_with_holes_preserves_holes_per_component() {
        let left = outer_square();
        let left_hole = hole_one();
        let right = vec![
            [-74.09, 4.50],
            [-74.02, 4.50],
            [-74.02, 4.60],
            [-74.09, 4.60],
            [-74.09, 4.50],
        ];
        let right_hole = vec![
            [-74.07, 4.53],
            [-74.04, 4.53],
            [-74.04, 4.57],
            [-74.07, 4.57],
            [-74.07, 4.53],
        ];
        let loaded = parse(
            &record(multipolygon_json(&[
                vec![left.clone(), left_hole.clone()],
                vec![right.clone(), right_hole.clone()],
            ])),
            egui::Color32::RED,
        )
        .expect("feature");
        assert_eq!(loaded.rings.len(), 4);
        assert_eq!(loaded.polygons.len(), 2);
        assert_eq!(loaded.polygons[0].outer, 0);
        assert_eq!(loaded.polygons[0].holes, vec![1]);
        assert_eq!(loaded.polygons[1].outer, 2);
        assert_eq!(loaded.polygons[1].holes, vec![3]);
        assert_area(
            component_area(&loaded, &loaded.polygons[0]),
            expected_area(&left, &[&left_hole]),
        );
        assert_area(
            component_area(&loaded, &loaded.polygons[1]),
            expected_area(&right, &[&right_hole]),
        );
        assert!(contains(&loaded, -74.19, 4.51));
        assert!(!contains(&loaded, -74.16, 4.54));
        assert!(contains(&loaded, -74.085, 4.51));
        assert!(!contains(&loaded, -74.055, 4.55));
    }

    #[test]
    fn multipolygon_with_multiple_components_triangulates_all() {
        let first = vec![
            [-74.20, 4.62],
            [-74.17, 4.62],
            [-74.17, 4.65],
            [-74.20, 4.65],
            [-74.20, 4.62],
        ];
        let second = outer_square();
        let second_hole = hole_one();
        let third = vec![
            [-74.09, 4.50],
            [-74.05, 4.50],
            [-74.05, 4.54],
            [-74.09, 4.54],
            [-74.09, 4.50],
        ];
        let loaded = parse(
            &record(multipolygon_json(&[
                vec![first.clone()],
                vec![second.clone(), second_hole.clone()],
                vec![third.clone()],
            ])),
            egui::Color32::RED,
        )
        .expect("feature");
        assert_eq!(loaded.polygons.len(), 3);
        assert_eq!(loaded.rings.len(), 4);
        let expected = [
            signed_area(&first).abs(),
            expected_area(&second, &[&second_hole]),
            signed_area(&third).abs(),
        ];
        for (index, area) in expected.iter().enumerate() {
            assert_area(component_area(&loaded, &loaded.polygons[index]), *area);
        }
        assert!(contains(&loaded, -74.185, 4.635));
        assert!(contains(&loaded, -74.195, 4.505));
        assert!(!contains(&loaded, -74.16, 4.54));
        assert!(contains(&loaded, -74.07, 4.52));
        assert!(!contains(&loaded, -74.095, 4.52));
        assert!(!contains(&loaded, -74.15, 4.61));
    }

    #[test]
    fn selects_inside_outer_area() {
        let loaded =
            parse(&record(polygon_json(&[outer_square()])), egui::Color32::RED).expect("feature");
        assert!(contains(&loaded, -74.15, 4.55));
        assert!(contains(&loaded, -74.195, 4.505));
        assert!(contains(&loaded, -74.15, 4.50));
        assert!(!contains(&loaded, -74.25, 4.55));
        assert!(!contains(&loaded, f64::NAN, 4.55));
    }

    #[test]
    fn does_not_select_inside_hole() {
        let loaded = parse(
            &record(polygon_json(&[outer_square(), hole_one()])),
            egui::Color32::RED,
        )
        .expect("feature");
        assert!(contains(&loaded, -74.195, 4.505));
        assert!(contains(&loaded, -74.15, 4.505));
        assert!(!contains(&loaded, -74.16, 4.54));
        assert!(!contains(&loaded, -74.169, 4.531));
    }

    #[test]
    fn does_not_select_on_hole_boundary() {
        let loaded = parse(
            &record(polygon_json(&[outer_square(), hole_one()])),
            egui::Color32::RED,
        )
        .expect("feature");
        assert!(!contains(&loaded, -74.16, 4.52));
        assert!(!contains(&loaded, -74.18, 4.52));
        assert!(!contains(&loaded, -74.14, 4.54));
        assert!(!contains(&loaded, -74.16, 4.56));
        assert!(!contains(&loaded, -74.18, 4.56));
        assert!(contains(&loaded, -74.16, 4.515));
        assert!(contains(&loaded, -74.16, 4.565));
    }

    fn screen_polygon(loaded: &LoadedFeature) -> (Vec<egui::Pos2>, Vec<std::ops::Range<usize>>) {
        let mut screen_pts = Vec::new();
        let mut ranges = Vec::new();
        for ring in &loaded.rings {
            let start = screen_pts.len();
            for [lng, lat] in &ring.points {
                screen_pts.push(egui::pos2(
                    ((lng + 74.2) * 1000.0) as f32,
                    ((lat - 4.5) * 1000.0) as f32,
                ));
            }
            ranges.push(start..screen_pts.len());
        }
        (screen_pts, ranges)
    }

    #[test]
    fn fill_mesh_respects_holes() {
        let loaded = parse(
            &record(polygon_json(&[outer_square(), hole_one()])),
            egui::Color32::RED,
        )
        .expect("feature");
        let (screen_pts, ranges) = screen_polygon(&loaded);
        let mut mesh = egui::Mesh::default();
        push_polygon_fill(
            &mut mesh,
            &screen_pts,
            &ranges,
            &loaded.polygons[0],
            egui::Color32::RED,
        );
        assert_eq!(mesh.vertices.len(), 8);
        assert_eq!(mesh.indices.len() % 3, 0);
        assert!(!mesh.indices.is_empty());
        let mut area = 0.0_f64;
        for tri in mesh.indices.as_chunks::<3>().0 {
            assert!(
                tri.iter()
                    .all(|&index| (index as usize) < mesh.vertices.len())
            );
            let a = mesh.vertices[tri[0] as usize].pos;
            let b = mesh.vertices[tri[1] as usize].pos;
            let c = mesh.vertices[tri[2] as usize].pos;
            area += f64::from((b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)).abs() * 0.5;
            let cx = f64::from(a.x + b.x + c.x) / 3.0;
            let cy = f64::from(a.y + b.y + c.y) / 3.0;
            let inside_hole = cx > 20.01 && cx < 59.99 && cy > 20.01 && cy < 59.99;
            assert!(
                !inside_hole,
                "triángulo {tri:?} cubre el agujero (centro {cx},{cy})"
            );
        }
        assert!((area - 8400.0).abs() < 0.01, "área de relleno {area}");
    }

    #[test]
    fn fill_mesh_respects_multiple_holes_and_components() {
        let right = vec![
            [-74.045, 4.50],
            [-74.015, 4.50],
            [-74.015, 4.53],
            [-74.045, 4.53],
            [-74.045, 4.50],
        ];
        let loaded = parse(
            &record(multipolygon_json(&[
                vec![outer_big(), hole_one(), hole_two()],
                vec![right.clone()],
            ])),
            egui::Color32::RED,
        )
        .expect("feature");
        let (screen_pts, ranges) = screen_polygon(&loaded);
        let mut mesh = egui::Mesh::default();
        for polygon in &loaded.polygons {
            push_polygon_fill(&mut mesh, &screen_pts, &ranges, polygon, egui::Color32::RED);
        }
        let mut area = 0.0_f64;
        for tri in mesh.indices.as_chunks::<3>().0 {
            assert!(
                tri.iter()
                    .all(|&index| (index as usize) < mesh.vertices.len())
            );
            let a = mesh.vertices[tri[0] as usize].pos;
            let b = mesh.vertices[tri[1] as usize].pos;
            let c = mesh.vertices[tri[2] as usize].pos;
            area += f64::from((b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)).abs() * 0.5;
            let cx = f64::from(a.x + b.x + c.x) / 3.0;
            let cy = f64::from(a.y + b.y + c.y) / 3.0;
            let inside_first = cx > 20.01 && cx < 59.99 && cy > 20.01 && cy < 59.99;
            let inside_second = cx > 90.01 && cx < 119.99 && cy > 80.01 && cy < 109.99;
            assert!(!inside_first, "triángulo {tri:?} cubre primer agujero");
            assert!(!inside_second, "triángulo {tri:?} cubre segundo agujero");
        }
        let expected =
            expected_area(&outer_big(), &[&hole_one(), &hole_two()]) + signed_area(&right).abs();
        assert!(
            (area - expected * 1_000_000.0).abs() < 0.05,
            "área de relleno {area} != {}",
            expected * 1_000_000.0
        );
    }

    #[test]
    fn handles_invalid_and_degenerate_geometries() {
        let invalid_cases = [
            serde_json::json!({"type": "Polygon", "coordinates": []}),
            serde_json::json!({"type": "Polygon", "coordinates": [[]]}),
            serde_json::json!({"type": "Polygon", "coordinates": [[[-74.1, 4.5], [-74.0, 4.5]]]}),
            serde_json::json!({
                "type": "Polygon",
                "coordinates": [[[-74.1, 4.5], [-74.05, 4.5], [-74.0, 4.5], [-74.1, 4.5]]]
            }),
            serde_json::json!({
                "type": "Polygon",
                "coordinates": [[[-74.1, 4.5], [-74.1, 4.5], [-74.1, 4.5], [-74.1, 4.5]]]
            }),
            serde_json::json!({
                "type": "Polygon",
                "coordinates": [[[-74.1, 4.5], [-74.0, 4.6], [-74.0, 4.5], [-74.1, 4.6], [-74.1, 4.5]]]
            }),
            serde_json::json!({"type": "Polygon", "coordinates": 42}),
            serde_json::json!({"type": "Polygon", "coordinates": null}),
            serde_json::json!({"type": "Polygon"}),
            serde_json::json!({"type": "MultiPolygon", "coordinates": []}),
            serde_json::json!({"type": "MultiPolygon", "coordinates": [null, 3, []]}),
            serde_json::json!({
                "type": "Polygon",
                "coordinates": [[
                    "no-es-punto", [-74.1, 4.5], [-74.0, 4.5]
                ]]
            }),
        ];
        for geom in invalid_cases {
            let parsed = parse(&record(geom.clone()), egui::Color32::RED);
            assert!(parsed.is_none(), "geometría inválida aceptada: {geom}");
        }

        let invalid_hole = polygon_json(&[
            outer_square(),
            vec![[-74.16, 4.54], [-74.15, 4.54]],
            vec![[-74.17, 4.53], [-74.17, 4.53], [-74.17, 4.53]],
        ]);
        assert!(
            parse(&record(invalid_hole.clone()), egui::Color32::RED).is_none(),
            "polígono con agujero inválido aceptado: {invalid_hole}"
        );

        let mixed_multi = serde_json::json!({
            "type": "MultiPolygon",
            "coordinates": [
                [[[-74.1, 4.5], [-74.0, 4.5]]],
                [[[-74.20, 4.50], [-74.10, 4.50], [-74.10, 4.60], [-74.20, 4.60], [-74.20, 4.50]]],
                [[[-74.08, 4.50], [-74.06, 4.50], [-74.06, 4.52]]],
                null
            ]
        });
        assert!(
            parse(&record(mixed_multi.clone()), egui::Color32::RED).is_none(),
            "multipolígono con componente inválido aceptado: {mixed_multi}"
        );
    }

    #[test]
    fn parses_valid_closed_polygon_and_strips_closure() {
        let loaded = parse(
            &record(polygon_json(&[outer_square(), hole_one()])),
            egui::Color32::RED,
        )
        .expect("polígono válido con cierre");
        assert_eq!(loaded.rings.len(), 2);
        assert_eq!(loaded.rings[0].points.len(), 4);
        assert_eq!(loaded.rings[1].points.len(), 4);
        assert_ne!(loaded.rings[0].points[0], loaded.rings[0].points[3]);
        assert_eq!(loaded.rings[0].indices.len(), 6);
        assert!(contains(&loaded, -74.19, 4.51));
        assert!(!contains(&loaded, -74.16, 4.54));
    }

    #[test]
    fn rejects_malformed_rings_strictly() {
        let open_square = vec![
            [-74.20, 4.50],
            [-74.10, 4.50],
            [-74.10, 4.60],
            [-74.20, 4.60],
        ];
        let mut repeated_consecutive = outer_square();
        repeated_consecutive.insert(2, [-74.10, 4.50]);
        let mut repeated_inner = outer_square();
        repeated_inner.insert(2, [-74.20, 4.50]);
        let two_distinct = vec![
            [-74.20, 4.50],
            [-74.10, 4.50],
            [-74.20, 4.50],
            [-74.20, 4.50],
        ];
        let three_positions = vec![[-74.20, 4.50], [-74.10, 4.50], [-74.20, 4.50]];
        let collinear_closed = vec![
            [-74.20, 4.50],
            [-74.15, 4.50],
            [-74.10, 4.50],
            [-74.20, 4.50],
        ];
        let malformed = [
            ("sin cierre", polygon_json(&[open_square])),
            ("menos de 4 posiciones", polygon_json(&[three_positions])),
            (
                "repetidas consecutivas",
                polygon_json(&[repeated_consecutive]),
            ),
            ("repetidas interiores", polygon_json(&[repeated_inner])),
            ("menos de 3 distintos", polygon_json(&[two_distinct])),
            ("colineal sin área", polygon_json(&[collinear_closed])),
        ];
        for (name, geom) in malformed {
            assert!(
                parse(&record(geom.clone()), egui::Color32::RED).is_none(),
                "anillo {name} aceptado: {geom}"
            );
        }

        let bad_positions = [
            serde_json::json!([
                ["no-es-posicion", 4.5],
                [-74.10, 4.50],
                [-74.10, 4.60],
                [-74.20, 4.50]
            ]),
            serde_json::json!([[-74.20], [-74.10, 4.50], [-74.10, 4.60], [-74.20, 4.50]]),
            serde_json::json!([
                [-74.20, 4.50],
                [-74.10, 4.50],
                [-180.01, 4.60],
                [-74.20, 4.50]
            ]),
            serde_json::json!([
                [-74.20, 4.50],
                [-74.10, 4.50],
                [-74.10, 90.01],
                [-74.20, 4.50]
            ]),
            serde_json::json!([[-74.20, 4.50], [-74.10, 4.50], ["x", 4.60], [-74.20, 4.50]]),
            serde_json::json!([null, [-74.10, 4.50], [-74.10, 4.60], [-74.20, 4.50]]),
        ];
        for ring_coords in bad_positions {
            let geom = serde_json::json!({"type": "Polygon", "coordinates": [ring_coords]});
            assert!(
                parse(&record(geom.clone()), egui::Color32::RED).is_none(),
                "posición inválida aceptada: {geom}"
            );
        }

        let geom = serde_json::json!({
            "type": "Polygon",
            "coordinates": [[
                [-74.20, 4.50, 2600.0], [-74.10, 4.50], [-74.10, 4.60], [-74.20, 4.50]
            ]]
        });
        let loaded = parse(&record(geom), egui::Color32::RED).expect("posición con altitud");
        assert_eq!(loaded.rings[0].points.len(), 3);
    }

    #[test]
    fn rejects_polygon_with_invalid_hole() {
        let invalid_holes = [
            vec![[-74.16, 4.54], [-74.15, 4.54]],
            vec![[-74.17, 4.53], [-74.17, 4.53], [-74.17, 4.53]],
            vec![
                [-74.18, 4.52],
                [-74.14, 4.52],
                [-74.14, 4.56],
                [-74.18, 4.56],
            ],
            vec![
                [-74.18, 4.52],
                [-74.14, 4.52],
                [-74.14, 4.56],
                [-74.14, 4.56],
                [-74.18, 4.52],
            ],
        ];
        for hole in invalid_holes {
            let geom = polygon_json(&[outer_square(), hole.clone()]);
            assert!(
                parse(&record(geom.clone()), egui::Color32::RED).is_none(),
                "agujero inválido aceptado: {geom}"
            );
            let geom = polygon_json(&[outer_big(), hole_one(), hole]);
            assert!(
                parse(&record(geom.clone()), egui::Color32::RED).is_none(),
                "agujero inválido aceptado tras agujero válido: {geom}"
            );
        }
    }

    #[test]
    fn rejects_multipolygon_with_invalid_component() {
        let invalid_components = [
            serde_json::json!(null),
            serde_json::json!(3),
            serde_json::json!([]),
            serde_json::json!([null]),
            serde_json::json!([[
                [-74.20, 4.50],
                [-74.10, 4.50],
                [-74.10, 4.60],
                [-74.20, 4.60]
            ]]),
            serde_json::json!([
                [
                    [-74.20, 4.50],
                    [-74.10, 4.50],
                    [-74.10, 4.60],
                    [-74.20, 4.50]
                ],
                [[-74.18, 4.52], [-74.14, 4.52]]
            ]),
        ];
        for bad in invalid_components {
            let geom = serde_json::json!({
                "type": "MultiPolygon",
                "coordinates": [
                    [[[-74.20, 4.50], [-74.10, 4.50], [-74.10, 4.60], [-74.20, 4.50]]],
                    bad
                ]
            });
            assert!(
                parse(&record(geom.clone()), egui::Color32::RED).is_none(),
                "componente inválido aceptado: {geom}"
            );
        }
        let valid_multi = multipolygon_json(&[vec![outer_square()]]);
        let loaded = parse(&record(valid_multi), egui::Color32::RED).expect("multi válido");
        assert_eq!(loaded.polygons.len(), 1);
        assert_eq!(loaded.rings.len(), 1);
    }
}
