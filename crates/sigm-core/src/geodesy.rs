use serde::{Deserialize, Serialize};

pub const METERS_PER_PIXEL_AT_ZOOM_0: f64 = 156_543.033_92;
pub const PIXELS_PER_METER: f64 = 3_779.527_559_055_118;
pub const EARTH_RADIUS_M: f64 = 6_378_137.0;
pub const CTM12_PROJ: &str = "+proj=tmerc +lat_0=4 +lon_0=-73 +k=0.9992 +x_0=5000000 +y_0=2000000 +ellps=GRS80 +towgs84=0,0,0,0,0,0,0 +units=m +no_defs +type=crs";

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LatLng {
    pub lat: f64,
    pub lng: f64,
}

impl LatLng {
    pub const fn new(lat: f64, lng: f64) -> Self {
        Self { lat, lng }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Bbox {
    pub min_lng: f64,
    pub min_lat: f64,
    pub max_lng: f64,
    pub max_lat: f64,
}

impl Bbox {
    pub const fn new(min_lng: f64, min_lat: f64, max_lng: f64, max_lat: f64) -> Self {
        Self { min_lng, min_lat, max_lng, max_lat }
    }

    pub fn contains(&self, lng: f64, lat: f64) -> bool {
        lng >= self.min_lng && lng <= self.max_lng && lat >= self.min_lat && lat <= self.max_lat
    }

    pub fn center(&self) -> LatLng {
        LatLng::new(
            (self.min_lat + self.max_lat) / 2.0,
            (self.min_lng + self.max_lng) / 2.0,
        )
    }
}

pub fn haversine_m(a: LatLng, b: LatLng) -> f64 {
    let lat1 = a.lat.to_radians();
    let lat2 = b.lat.to_radians();
    let dlat = (b.lat - a.lat).to_radians();
    let dlng = (b.lng - a.lng).to_radians();
    let h = (dlat / 2.0).sin().powi(2) + lat1.cos() * lat2.cos() * (dlng / 2.0).sin().powi(2);
    2.0 * EARTH_RADIUS_M * h.sqrt().clamp(-1.0, 1.0).asin()
}

pub fn path_length_m(points: &[LatLng]) -> f64 {
    points.windows(2).map(|w| haversine_m(w[0], w[1])).sum()
}

pub fn polygon_area_m2(points: &[LatLng]) -> f64 {
    if points.len() < 3 {
        return 0.0;
    }
    let mut total = 0.0;
    for index in 0..points.len() {
        let a = points[index];
        let b = points[(index + 1) % points.len()];
        total += (b.lng - a.lng).to_radians()
            * (2.0 + a.lat.to_radians().sin() + b.lat.to_radians().sin());
    }
    (total * EARTH_RADIUS_M * EARTH_RADIUS_M / 2.0).abs()
}

pub fn resolution_at_zoom(zoom: f64, latitude_deg: f64) -> f64 {
    METERS_PER_PIXEL_AT_ZOOM_0 * latitude_deg.to_radians().cos() / 2f64.powf(zoom)
}

pub fn format_dms(value: f64, positive: &str, negative: &str) -> String {
    let hemi = if value >= 0.0 { positive } else { negative };
    let abs = value.abs();
    let deg = abs.floor();
    let minutes_full = (abs - deg) * 60.0;
    let min = minutes_full.floor();
    let sec = (minutes_full - min) * 60.0;
    format!("{deg}° {min:02}' {sec:05.2}\" {hemi}")
}

const GRS80_A: f64 = 6_378_137.0;
const GRS80_F: f64 = 1.0 / 298.257_222_101;
const CTM12_K0: f64 = 0.9992;
const CTM12_LON0_DEG: f64 = -73.0;
const CTM12_LAT0_DEG: f64 = 4.0;
const CTM12_FALSE_EASTING: f64 = 5_000_000.0;
const CTM12_FALSE_NORTHING: f64 = 2_000_000.0;

fn ctm12_eccentricity() -> (f64, f64) {
    let e2 = GRS80_F * (2.0 - GRS80_F);
    let ep2 = e2 / (1.0 - e2);
    (e2, ep2)
}

fn meridian_arc(phi: f64, e2: f64) -> f64 {
    let e4 = e2 * e2;
    let e6 = e4 * e2;
    GRS80_A
        * ((1.0 - e2 / 4.0 - 3.0 * e4 / 64.0 - 5.0 * e6 / 256.0) * phi
            - (3.0 * e2 / 8.0 + 3.0 * e4 / 32.0 + 45.0 * e6 / 1024.0) * (2.0 * phi).sin()
            + (15.0 * e4 / 256.0 + 45.0 * e6 / 1024.0) * (4.0 * phi).sin()
            - (35.0 * e6 / 3072.0) * (6.0 * phi).sin())
}

pub fn to_ctm12(lat: f64, lng: f64) -> (f64, f64) {
    let (e2, ep2) = ctm12_eccentricity();
    let phi = lat.to_radians();
    let lam = lng.to_radians();
    let lam0 = CTM12_LON0_DEG.to_radians();
    let sin_phi = phi.sin();
    let cos_phi = phi.cos();
    let tan_phi = phi.tan();

    let n = GRS80_A / (1.0 - e2 * sin_phi * sin_phi).sqrt();
    let t = tan_phi * tan_phi;
    let c = ep2 * cos_phi * cos_phi;
    let a = cos_phi * (lam - lam0);
    let m = meridian_arc(phi, e2) - meridian_arc(CTM12_LAT0_DEG.to_radians(), e2);

    let a2 = a * a;
    let a3 = a2 * a;
    let a4 = a2 * a2;
    let a5 = a4 * a;
    let a6 = a3 * a3;

    let easting = CTM12_FALSE_EASTING
        + CTM12_K0
            * n
            * (a + (1.0 - t + c) * a3 / 6.0
                + (5.0 - 18.0 * t + t * t + 72.0 * c - 58.0 * ep2) * a5 / 120.0);
    let northing = CTM12_FALSE_NORTHING
        + CTM12_K0
            * (m + n
                * tan_phi
                * (a2 / 2.0
                    + (5.0 - t + 9.0 * c + 4.0 * c * c) * a4 / 24.0
                    + (61.0 - 58.0 * t + t * t + 600.0 * c - 330.0 * ep2) * a6 / 720.0));

    (easting, northing)
}

pub fn from_ctm12(easting: f64, northing: f64) -> LatLng {
    let (e2, ep2) = ctm12_eccentricity();
    let e1 = (1.0 - (1.0 - e2).sqrt()) / (1.0 + (1.0 - e2).sqrt());
    let e1_2 = e1 * e1;
    let e1_3 = e1_2 * e1;
    let e1_4 = e1_2 * e1_2;

    let m = (northing - CTM12_FALSE_NORTHING) / CTM12_K0
        + meridian_arc(CTM12_LAT0_DEG.to_radians(), e2);
    let mu = m / (GRS80_A * (1.0 - e2 / 4.0 - 3.0 * e2 * e2 / 64.0 - 5.0 * e2 * e2 * e2 / 256.0));

    let phi1 = mu
        + (3.0 * e1 / 2.0 - 27.0 * e1_3 / 32.0) * (2.0 * mu).sin()
        + (21.0 * e1_2 / 16.0 - 55.0 * e1_4 / 32.0) * (4.0 * mu).sin()
        + (151.0 * e1_3 / 96.0) * (6.0 * mu).sin()
        + (1097.0 * e1_4 / 512.0) * (8.0 * mu).sin();

    let sin_phi1 = phi1.sin();
    let cos_phi1 = phi1.cos();
    let tan_phi1 = phi1.tan();
    let c1 = ep2 * cos_phi1 * cos_phi1;
    let t1 = tan_phi1 * tan_phi1;
    let n1 = GRS80_A / (1.0 - e2 * sin_phi1 * sin_phi1).sqrt();
    let r1 = GRS80_A * (1.0 - e2) / (1.0 - e2 * sin_phi1 * sin_phi1).powf(1.5);
    let d = (easting - CTM12_FALSE_EASTING) / (n1 * CTM12_K0);

    let d2 = d * d;
    let d3 = d2 * d;
    let d4 = d2 * d2;
    let d5 = d4 * d;
    let d6 = d3 * d3;

    let lat = phi1
        - (n1 * tan_phi1 / r1)
            * (d2 / 2.0
                - (5.0 + 3.0 * t1 + 10.0 * c1 - 4.0 * c1 * c1 - 9.0 * ep2) * d4 / 24.0
                + (61.0 + 90.0 * t1 + 298.0 * c1 + 45.0 * t1 * t1 - 252.0 * ep2 - 3.0 * c1 * c1)
                    * d6
                    / 720.0);
    let lng = CTM12_LON0_DEG.to_radians()
        + (d - (1.0 + 2.0 * t1 + c1) * d3 / 6.0
            + (5.0 - 2.0 * c1 + 28.0 * t1 - 3.0 * c1 * c1 + 8.0 * ep2 + 24.0 * t1 * t1) * d5
                / 120.0)
            / cos_phi1;

    LatLng::new(lat.to_degrees(), lng.to_degrees())
}

fn thousands(value: i64) -> String {
    let digits = value.unsigned_abs().to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, ch) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            out.push('.');
        }
        out.push(ch);
    }
    if value < 0 { format!("-{out}") } else { out }
}

pub fn format_ctm12(lat: f64, lng: f64) -> String {
    let (easting, northing) = to_ctm12(lat, lng);
    format!(
        "E: {} – N: {}",
        thousands(easting.round() as i64),
        thousands(northing.round() as i64)
    )
}

pub fn to_mercator(lat: f64, lng: f64) -> (f64, f64) {
    let x = EARTH_RADIUS_M.to_radians() * lng;
    let lat_rad = lat.clamp(-85.051_128_78, 85.051_128_78).to_radians();
    let y = EARTH_RADIUS_M * (std::f64::consts::FRAC_PI_4 + lat_rad / 2.0).tan().ln();
    (x, y)
}

pub fn from_mercator(x: f64, y: f64) -> LatLng {
    let lng = x / EARTH_RADIUS_M.to_radians();
    let lat = (2.0 * (y / EARTH_RADIUS_M).exp().atan() - std::f64::consts::FRAC_PI_2).to_degrees();
    LatLng::new(lat, lng)
}

/// Envolvente EPSG:3857 (min_x, min_y, max_x, max_y) de una vista de mapa.
pub fn mercator_view_bbox(
    center_lat: f64,
    center_lng: f64,
    zoom: f64,
    width_px: f32,
    height_px: f32,
) -> [f64; 4] {
    let resolution = resolution_at_zoom(zoom, center_lat);
    let (cx, cy) = to_mercator(center_lat, center_lng);
    let half_w = width_px as f64 * resolution / 2.0;
    let half_h = height_px as f64 * resolution / 2.0;
    [cx - half_w, cy - half_h, cx + half_w, cy + half_h]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn haversine_bogota_short_span() {
        let a = LatLng::new(4.6097, -74.0817);
        let b = LatLng::new(4.7110, -74.0721);
        let d = haversine_m(a, b);
        assert!((d - 11_270.0).abs() < 250.0, "{d}");
    }

    #[test]
    fn polygon_area_matches_rectangle() {
        let points = [
            LatLng::new(4.0, -74.0),
            LatLng::new(4.0, -73.99),
            LatLng::new(4.01, -73.99),
            LatLng::new(4.01, -74.0),
        ];
        let area = polygon_area_m2(&points);
        assert!((area - 1_230_000.0).abs() < 30_000.0, "{area}");
        assert_eq!(polygon_area_m2(&points[..2]), 0.0);
    }

    #[test]
    fn path_length_sums_segments() {
        let p = [LatLng::new(4.0, -74.0), LatLng::new(4.1, -74.0), LatLng::new(4.2, -74.0)];
        let total = path_length_m(&p);
        assert!((total - 22_240.0).abs() < 500.0, "{total}");
    }

    #[test]
    fn mercator_roundtrip_and_zoom0_span() {
        let (x, y) = to_mercator(4.6097, -74.0817);
        let back = from_mercator(x, y);
        assert!((back.lat - 4.6097).abs() < 1e-9);
        assert!((back.lng + 74.0817).abs() < 1e-9);

        let bbox = mercator_view_bbox(0.0, 0.0, 0.0, 256.0, 256.0);
        assert!((bbox[2] - bbox[0] - 256.0 * METERS_PER_PIXEL_AT_ZOOM_0).abs() < 1.0);
        assert!((bbox[3] - bbox[1] - 256.0 * METERS_PER_PIXEL_AT_ZOOM_0).abs() < 1.0);
    }

    #[test]
    fn dms_formatting_rounds_seconds() {
        assert_eq!(format_dms(4.5, "N", "S"), "4° 30' 00.00\" N");
        assert_eq!(format_dms(-74.25, "E", "W"), "74° 15' 00.00\" W");
    }

    #[test]
    fn resolution_matches_zoom_zero() {
        assert!((resolution_at_zoom(0.0, 0.0) - METERS_PER_PIXEL_AT_ZOOM_0).abs() < 1e-6);
    }

    #[test]
    fn ctm12_roundtrip_bogota() {
        let (lat, lng) = (4.6097, -74.0817);
        let (east, north) = to_ctm12(lat, lng);
        assert!((4_700_000.0..5_000_000.0).contains(&east), "east={east}");
        assert!((2_000_000.0..2_200_000.0).contains(&north), "north={north}");
        let back = from_ctm12(east, north);
        assert!((back.lat - lat).abs() < 1e-7, "lat={}", back.lat);
        assert!((back.lng - lng).abs() < 1e-7, "lng={}", back.lng);
    }

    #[test]
    fn ctm12_origin_is_false_origin() {
        let (east, north) = to_ctm12(CTM12_LAT0_DEG, CTM12_LON0_DEG);
        assert!((east - CTM12_FALSE_EASTING).abs() < 1e-6);
        assert!((north - CTM12_FALSE_NORTHING).abs() < 1e-6);
    }

    #[test]
    fn ctm12_format_uses_thousands_separator() {
        let text = format_ctm12(4.6097, -74.0817);
        assert!(text.starts_with("E: 4."), "{text}");
        assert!(text.contains(" – N: 2."), "{text}");
    }
}
