use serde_json::Value;
use sigm_core::geodesy::{LatLng, polygon_area_m2};

/// Diferencia relativa a partir de la cual se muestra alerta (1 %).
pub const AREA_DIFF_REL_THRESHOLD: f64 = 0.01;
/// Diferencia absoluta a partir de la cual se muestra alerta (1 ha).
pub const AREA_DIFF_ABS_THRESHOLD_HA: f64 = 1.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AreaVerdict {
    Match,
    Discrepancy,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AreaComparison {
    pub declared_ha: f64,
    pub computed_ha: f64,
    pub diff_ha: f64,
    pub diff_percent: f64,
    pub verdict: AreaVerdict,
}

pub fn is_discrepancy(declared_ha: f64, computed_ha: f64) -> bool {
    let diff = (computed_ha - declared_ha).abs();
    let relative = if declared_ha > 0.0 {
        diff / declared_ha
    } else {
        f64::INFINITY
    };
    relative > AREA_DIFF_REL_THRESHOLD || diff > AREA_DIFF_ABS_THRESHOLD_HA
}

fn ring_points(ring: &Value) -> Option<Vec<LatLng>> {
    let items = ring.as_array()?;
    let mut points = Vec::with_capacity(items.len());
    for item in items {
        let pair = item.as_array()?;
        let lng = pair.first()?.as_f64()?;
        let lat = pair.get(1)?.as_f64()?;
        if !lng.is_finite()
            || !lat.is_finite()
            || !(-180.0..=180.0).contains(&lng)
            || !(-90.0..=90.0).contains(&lat)
        {
            return None;
        }
        points.push(LatLng::new(lat, lng));
    }
    (points.len() >= 3).then_some(points)
}

fn polygon_rings_area(polygon: &Value) -> Option<f64> {
    let rings = polygon.as_array()?;
    let outer = ring_points(rings.first()?)?;
    let mut area = polygon_area_m2(&outer);
    for hole in rings.iter().skip(1) {
        let hole_points = ring_points(hole)?;
        area -= polygon_area_m2(&hole_points);
    }
    Some(area.max(0.0))
}

/// Área de la geometría descargada (Polygon/MultiPolygon), en m².
pub fn geometry_area_m2(geom: &Value) -> Option<f64> {
    match geom.get("type")?.as_str()? {
        "Polygon" => polygon_rings_area(geom.get("coordinates")?),
        "MultiPolygon" => {
            let polygons = geom.get("coordinates")?.as_array()?;
            let mut total = 0.0;
            for polygon in polygons {
                total += polygon_rings_area(polygon)?;
            }
            Some(total)
        }
        _ => None,
    }
}

/// Compara el área declarada por la ANM (`_sigm.area_ha`) con la calculada sobre la geometría descargada.
/// Nunca modifica el valor declarado.
pub fn compare_area(declared_ha: Option<f64>, geom: &Value) -> Option<AreaComparison> {
    let declared = declared_ha.filter(|value| value.is_finite() && *value >= 0.0)?;
    let computed_ha = geometry_area_m2(geom)? / 10_000.0;
    let diff_ha = computed_ha - declared;
    let diff_percent = if declared > 0.0 {
        diff_ha / declared * 100.0
    } else if computed_ha > 0.0 {
        f64::INFINITY
    } else {
        0.0
    };
    let verdict = if is_discrepancy(declared, computed_ha) {
        AreaVerdict::Discrepancy
    } else {
        AreaVerdict::Match
    };
    Some(AreaComparison {
        declared_ha: declared,
        computed_ha,
        diff_ha,
        diff_percent,
        verdict,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn rect_geom() -> serde_json::Value {
        json!({
            "type": "Polygon",
            "coordinates": [[[-74.0, 4.0], [-73.99, 4.0], [-73.99, 4.01], [-74.0, 4.01], [-74.0, 4.0]]]
        })
    }

    #[test]
    fn computes_area_from_downloaded_polygon() {
        let area = geometry_area_m2(&rect_geom()).expect("area");
        assert!(
            (area - 1_227_981.484).abs() / 1_227_981.484 <= 1e-4,
            "{area}"
        );
    }

    #[test]
    fn subtracts_holes_and_sums_multipolygon() {
        let with_hole = json!({
            "type": "Polygon",
            "coordinates": [
                [[-74.0, 4.0], [-73.98, 4.0], [-73.98, 4.02], [-74.0, 4.02], [-74.0, 4.0]],
                [[-73.995, 4.005], [-73.99, 4.005], [-73.99, 4.01], [-73.995, 4.01], [-73.995, 4.005]]
            ]
        });
        let outer = json!({"type": "Polygon", "coordinates": [[[-74.0, 4.0], [-73.98, 4.0], [-73.98, 4.02], [-74.0, 4.02], [-74.0, 4.0]]]});
        let hole = json!({"type": "Polygon", "coordinates": [[[-73.995, 4.005], [-73.99, 4.005], [-73.99, 4.01], [-73.995, 4.01], [-73.995, 4.005]]]});
        let multi = json!({"type": "MultiPolygon", "coordinates": [outer["coordinates"], outer["coordinates"]]});
        let a = geometry_area_m2(&with_hole).unwrap();
        let b = geometry_area_m2(&outer).unwrap() - geometry_area_m2(&hole).unwrap();
        assert!((a - b).abs() < 1.0, "{a} vs {b}");
        let m = geometry_area_m2(&multi).unwrap();
        let one = geometry_area_m2(&outer).unwrap();
        assert!((m - 2.0 * one).abs() < 1.0);
        assert!(geometry_area_m2(&json!({"type": "Point", "coordinates": [-74.0, 4.0]})).is_none());
    }

    #[test]
    fn compare_marks_discrepancy_without_replacing_declared_area() {
        let geom = rect_geom();
        let computed_ha = geometry_area_m2(&geom).unwrap() / 10_000.0;
        let cmp = compare_area(Some(computed_ha), &geom).unwrap();
        assert_eq!(cmp.verdict, AreaVerdict::Match);
        assert_eq!(cmp.declared_ha, computed_ha);

        let cmp = compare_area(Some(100.0), &geom).unwrap();
        assert_eq!(cmp.declared_ha, 100.0);
        assert!((cmp.computed_ha - computed_ha).abs() < 1e-6);
        assert_eq!(cmp.verdict, AreaVerdict::Discrepancy);
        assert!(cmp.diff_ha > 0.0);
        assert!(compare_area(None, &geom).is_none());
        assert!(compare_area(Some(f64::NAN), &geom).is_none());
    }

    #[test]
    fn discrepancy_thresholds_are_explicit() {
        assert!(!is_discrepancy(100.0, 100.5));
        assert!(is_discrepancy(100.0, 101.5));
        assert!(is_discrepancy(10_000.0, 9_990.0));
        assert!(is_discrepancy(0.5, 0.6));
        assert!(!is_discrepancy(100.0, 100.0));
    }
}
