use eframe::egui;
use serde_json::Value;
use sigm_core::geodesy::Bbox;
use sigm_data::FeatureRecord;
use walkers::{Projector, lon_lat};

pub struct Ring {
    pub points: Vec<[f64; 2]>,
    pub indices: Vec<usize>,
}

pub struct LoadedFeature {
    pub id: i64,
    pub layer_id: String,
    pub color: egui::Color32,
    pub rings: Vec<Ring>,
    pub points: Vec<[f64; 2]>,
    pub bbox: Bbox,
}

pub fn parse(record: &FeatureRecord, color: egui::Color32) -> Option<LoadedFeature> {
    let kind = record.geom.get("type")?.as_str()?;
    let coords = record.geom.get("coordinates")?;
    let mut rings = Vec::new();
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
        "Polygon" => {
            if let Some(outer) = ring(coords) {
                rings.push(outer);
            }
        }
        "MultiPolygon" => {
            for polygon in coords.as_array()? {
                if let Some(outer) = ring(polygon) {
                    rings.push(outer);
                }
            }
        }
        _ => return None,
    }

    if rings.is_empty() && points.is_empty() {
        return None;
    }

    Some(LoadedFeature {
        id: record.id,
        layer_id: record.layer_id.clone(),
        color,
        rings,
        points,
        bbox: record.bbox,
    })
}

fn point(value: &Value) -> Option<[f64; 2]> {
    let coords = value.as_array()?;
    Some([coords.first()?.as_f64()?, coords.get(1)?.as_f64()?])
}

fn ring(value: &Value) -> Option<Ring> {
    let outer = value.as_array()?.first()?.as_array()?;
    let mut points = Vec::with_capacity(outer.len());
    for item in outer {
        if let Some(pt) = point(item) {
            points.push(pt);
        }
    }
    if points.len() < 3 {
        return None;
    }
    if points.first() == points.last() {
        points.pop();
    }
    points.dedup_by(|a, b| (a[0] - b[0]).abs() < 1e-9 && (a[1] - b[1]).abs() < 1e-9);
    if points.len() < 3 {
        return None;
    }

    let mut flat = Vec::with_capacity(points.len() * 2);
    for [lng, lat] in &points {
        flat.push(*lng);
        flat.push(*lat);
    }
    let indices = earcutr::earcut(&flat, &[], 2).unwrap_or_default();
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
    let mut pts_buf: Vec<egui::Pos2> = Vec::with_capacity(64);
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

        for ring in &feature.rings {
            pts_buf.clear();
            pts_buf.reserve(ring.points.len());
            for [lng, lat] in &ring.points {
                let v = projector.project(lon_lat(*lng, *lat));
                pts_buf.push(egui::pos2(v.x, v.y));
            }
            if pts_buf.len() < 3 {
                continue;
            }
            if draw_fill && ring.indices.len() >= 3 {
                let base = fill_mesh.vertices.len() as u32;
                let uv = egui::epaint::WHITE_UV;
                for &pos in &pts_buf {
                    fill_mesh.vertices.push(egui::epaint::Vertex {
                        pos,
                        uv,
                        color: fill,
                    });
                }
                for tri in ring.indices.as_chunks::<3>().0 {
                    fill_mesh.add_triangle(
                        base + tri[0] as u32,
                        base + tri[1] as u32,
                        base + tri[2] as u32,
                    );
                }
            }
            push_closed_ring_quads(&mut stroke_mesh, &pts_buf, half_w, color, min_seg_sq);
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

    for ring in &feature.rings {
        let pts: Vec<egui::Pos2> = ring
            .points
            .iter()
            .map(|[lng, lat]| {
                let v = projector.project(lon_lat(*lng, *lat));
                egui::pos2(v.x, v.y)
            })
            .collect();
        if pts.len() < 3 {
            continue;
        }
        if ring.indices.len() >= 3 {
            let base = fill_mesh.vertices.len() as u32;
            for &pos in &pts {
                fill_mesh.vertices.push(egui::epaint::Vertex {
                    pos,
                    uv: egui::epaint::WHITE_UV,
                    color: fill,
                });
            }
            for tri in ring.indices.as_chunks::<3>().0 {
                fill_mesh.add_triangle(
                    base + tri[0] as u32,
                    base + tri[1] as u32,
                    base + tri[2] as u32,
                );
            }
        }
        push_closed_ring_quads(&mut glow_mesh, &pts, 2.6, glow, 0.5);
        push_closed_ring_quads(&mut line_mesh, &pts, 1.2, line, 0.5);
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
    if !feature.bbox.contains(lng, lat) {
        return false;
    }
    if !feature.rings.is_empty() {
        return feature
            .rings
            .iter()
            .any(|ring| point_in_ring(&ring.points, lng, lat));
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

fn point_in_ring(points: &[[f64; 2]], lng: f64, lat: f64) -> bool {
    if points.len() < 3 {
        return false;
    }
    let mut inside = false;
    let mut j = points.len() - 1;
    for i in 0..points.len() {
        let xi = points[i][0];
        let yi = points[i][1];
        let xj = points[j][0];
        let yj = points[j][1];
        let intersect = (yi > lat) != (yj > lat) && (lng < (xj - xi) * (lat - yi) / (yj - yi) + xi);
        if intersect {
            inside = !inside;
        }
        j = i;
    }
    inside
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
}
