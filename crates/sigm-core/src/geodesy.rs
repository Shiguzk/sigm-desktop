use serde::{Deserialize, Serialize};

pub const METERS_PER_PIXEL_AT_ZOOM_0: f64 = 156_543.033_92;
pub const PIXELS_PER_METER: f64 = 3_779.527_559_055_118;
pub const EARTH_RADIUS_M: f64 = 6_378_137.0;
pub const CTM12_PROJ: &str = "+proj=tmerc +lat_0=4 +lon_0=-73 +k=0.9992 +x_0=5000000 +y_0=2000000 +ellps=GRS80 +towgs84=0,0,0,0,0,0,0 +units=m +no_defs +type=crs";

pub const GRS80_A: f64 = 6_378_137.0;
pub const GRS80_F: f64 = 1.0 / 298.257_222_101;

/// Radio de la esfera authálica equivalente al elipsoide GRS80.
pub const AUTHALIC_RADIUS_M: f64 = 6_371_007.180_883_517;
/// Error relativo máximo aceptado frente a área geodésica elipsoidal (0.01 %).
/// Solo se garantiza dentro del dominio validado de áreas.
pub const AREA_REL_TOLERANCE: f64 = 1e-4;
/// Extensión máxima (grados) del dominio validado para mediciones de área.
///
/// La extensión de un polígono es `max(lat_max - lat_min, lng_max - lng_min)`
/// sobre la envolvente lat/lng, sin envolver el antimeridiano. Dentro de este
/// dominio el área tiene una tolerancia relativa de `AREA_REL_TOLERANCE`
/// frente al área geodésica del elipsoide GRS80; fuera de él el valor es una
/// estimación sin garantía.
pub const AREA_VALIDATED_MAX_EXTENT_DEG: f64 = 1.0;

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
        Self {
            min_lng,
            min_lat,
            max_lng,
            max_lat,
        }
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

/// Aproximación esférica de referencia (Haversine). No se usa para mediciones.
pub fn haversine_m(a: LatLng, b: LatLng) -> f64 {
    let lat1 = a.lat.to_radians();
    let lat2 = b.lat.to_radians();
    let dlat = (b.lat - a.lat).to_radians();
    let dlng = (b.lng - a.lng).to_radians();
    let h = (dlat / 2.0).sin().powi(2) + lat1.cos() * lat2.cos() * (dlng / 2.0).sin().powi(2);
    2.0 * EARTH_RADIUS_M * h.sqrt().clamp(-1.0, 1.0).asin()
}

/// Distancia geodésica entre dos puntos sobre el elipsoide GRS80 (Vincenty inverso).
/// Si el algoritmo no converge (puntos casi antípodas) o produce un valor no finito,
/// devuelve la aproximación esférica de `haversine_m`.
pub fn geodesic_distance_m(a: LatLng, b: LatLng) -> f64 {
    if (a.lat - b.lat).abs() == 0.0 && (a.lng - b.lng).abs() == 0.0 {
        return 0.0;
    }
    let f = GRS80_F;
    let big_a_ell = GRS80_A;
    let big_b_ell = big_a_ell * (1.0 - f);
    let u1 = ((1.0 - f) * a.lat.to_radians().tan()).atan();
    let u2 = ((1.0 - f) * b.lat.to_radians().tan()).atan();
    let l = (b.lng - a.lng).to_radians();
    let (sin_u1, cos_u1) = (u1.sin(), u1.cos());
    let (sin_u2, cos_u2) = (u2.sin(), u2.cos());

    let mut lambda = l;
    let mut converged = false;

    for _ in 0..200 {
        let sin_lambda = lambda.sin();
        let cos_lambda = lambda.cos();
        let t1 = cos_u2 * sin_lambda;
        let t2 = cos_u1 * sin_u2 - sin_u1 * cos_u2 * cos_lambda;
        let sin_sigma = (t1 * t1 + t2 * t2).sqrt();
        if sin_sigma == 0.0 {
            return 0.0;
        }
        let cos_sigma = sin_u1 * sin_u2 + cos_u1 * cos_u2 * cos_lambda;
        let sigma = sin_sigma.atan2(cos_sigma);
        let sin_alpha = cos_u1 * cos_u2 * sin_lambda / sin_sigma;
        let cos2_alpha = 1.0 - sin_alpha * sin_alpha;
        let cos_2sigma_m = if cos2_alpha <= 1e-15 {
            0.0
        } else {
            cos_sigma - 2.0 * sin_u1 * sin_u2 / cos2_alpha
        };
        let c = f / 16.0 * cos2_alpha * (4.0 + f * (4.0 - 3.0 * cos2_alpha));
        let lambda_next = l
            + (1.0 - c)
                * f
                * sin_alpha
                * (sigma
                    + c * sin_sigma
                        * (cos_2sigma_m
                            + c * cos_sigma * (-1.0 + 2.0 * cos_2sigma_m * cos_2sigma_m)));
        if (lambda_next - lambda).abs() < 1e-12 {
            lambda = lambda_next;
            converged = true;
            break;
        }
        lambda = lambda_next;
    }
    if !converged || !lambda.is_finite() {
        return haversine_m(a, b);
    }

    let sin_lambda = lambda.sin();
    let cos_lambda = lambda.cos();
    let t1 = cos_u2 * sin_lambda;
    let t2 = cos_u1 * sin_u2 - sin_u1 * cos_u2 * cos_lambda;
    let sin_sigma = (t1 * t1 + t2 * t2).sqrt();
    if sin_sigma == 0.0 {
        return 0.0;
    }
    let cos_sigma = sin_u1 * sin_u2 + cos_u1 * cos_u2 * cos_lambda;
    let sigma = sin_sigma.atan2(cos_sigma);
    let sin_alpha = cos_u1 * cos_u2 * sin_lambda / sin_sigma;
    let cos2_alpha = 1.0 - sin_alpha * sin_alpha;
    let cos_2sigma_m = if cos2_alpha <= 1e-15 {
        0.0
    } else {
        cos_sigma - 2.0 * sin_u1 * sin_u2 / cos2_alpha
    };

    let u2_sq =
        cos2_alpha * (big_a_ell * big_a_ell - big_b_ell * big_b_ell) / (big_b_ell * big_b_ell);
    let big_a =
        1.0 + u2_sq / 16_384.0 * (4096.0 + u2_sq * (-768.0 + u2_sq * (320.0 - 175.0 * u2_sq)));
    let big_b = u2_sq / 1024.0 * (256.0 + u2_sq * (-128.0 + u2_sq * (74.0 - 47.0 * u2_sq)));
    let delta_sigma = big_b
        * sin_sigma
        * (cos_2sigma_m
            + big_b / 4.0
                * (cos_sigma * (-1.0 + 2.0 * cos_2sigma_m * cos_2sigma_m)
                    - big_b / 6.0
                        * cos_2sigma_m
                        * (-3.0 + 4.0 * sin_sigma * sin_sigma)
                        * (-3.0 + 4.0 * cos_2sigma_m * cos_2sigma_m)));
    let s = big_b_ell * big_a * (sigma - delta_sigma);
    if !s.is_finite() {
        haversine_m(a, b)
    } else {
        s.abs()
    }
}

/// Longitud de una polilínea sumando distancias geodésicas elipsoidales (GRS80).
pub fn path_length_m(points: &[LatLng]) -> f64 {
    points
        .windows(2)
        .map(|w| geodesic_distance_m(w[0], w[1]))
        .sum()
}

fn authalic_q(phi: f64, e: f64, e2: f64) -> f64 {
    let s = phi.sin();
    (1.0 - e2) * (s / (1.0 - e2 * s * s) - (1.0 / (2.0 * e)) * ((1.0 - e * s) / (1.0 + e * s)).ln())
}

/// Latitud authálica (radianes) a partir de latitud geodésica (radianes).
pub fn authalic_latitude(lat_rad: f64) -> f64 {
    let e2 = GRS80_F * (2.0 - GRS80_F);
    let e = e2.sqrt();
    let ratio = (authalic_q(lat_rad, e, e2) / authalic_q(std::f64::consts::FRAC_PI_2, e, e2))
        .clamp(-1.0, 1.0);
    ratio.asin()
}

/// Error que impide obtener un área válida de un polígono.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AreaGeometryError {
    /// El polígono tiene menos de tres vértices (sin cierre implícito).
    TooFewVertices,
    /// Alguna coordenada no es un número finito.
    NonFinite,
    /// Alguna latitud está fuera de \[-90, 90\] grados.
    LatitudeOutOfRange,
    /// Alguna longitud está fuera de \[-180, 180\] grados.
    LongitudeOutOfRange,
    /// El polígono tiene área nula (vértices coincidentes o alineados).
    Degenerate,
}

impl std::fmt::Display for AreaGeometryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AreaGeometryError::TooFewVertices => write!(f, "se requieren al menos 3 vértices"),
            AreaGeometryError::NonFinite => write!(f, "la coordenada no es un número finito"),
            AreaGeometryError::LatitudeOutOfRange => write!(f, "latitud fuera de [-90, 90]"),
            AreaGeometryError::LongitudeOutOfRange => write!(f, "longitud fuera de [-180, 180]"),
            AreaGeometryError::Degenerate => write!(f, "el polígono tiene área nula"),
        }
    }
}

impl std::error::Error for AreaGeometryError {}

/// Área calculada junto con la extensión que determina su dominio de precisión.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AreaMeasurement {
    /// Área aproximada sobre la esfera authálica GRS80 (m²).
    pub area_m2: f64,
    /// Extensión de la envolvente en latitud (grados).
    pub lat_extent_deg: f64,
    /// Extensión de la envolvente en longitud (grados).
    pub lng_extent_deg: f64,
    /// Máximo de las dos extensiones anteriores (grados).
    pub max_extent_deg: f64,
}

/// Resultado tipado de una medición de área.
///
/// Distingue tres estados: geometría válida dentro del dominio de precisión
/// garantizada (extensión ≤ 1°), geometría válida fuera de ese dominio (el área
/// sigue siendo utilizable como estimación, sin garantía) y geometría inválida.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AreaEvaluation {
    /// Polígono válido con extensión ≤ `AREA_VALIDATED_MAX_EXTENT_DEG`.
    WithinDomain(AreaMeasurement),
    /// Polígono válido con extensión > `AREA_VALIDATED_MAX_EXTENT_DEG`.
    OutOfDomain(AreaMeasurement),
    /// Polígono inválido; no existe área medible.
    Invalid(AreaGeometryError),
}

impl AreaEvaluation {
    /// Área en m² si la geometría es válida, dentro o fuera del dominio.
    pub fn area_m2(self) -> Option<f64> {
        match self {
            AreaEvaluation::WithinDomain(measurement)
            | AreaEvaluation::OutOfDomain(measurement) => Some(measurement.area_m2),
            AreaEvaluation::Invalid(_) => None,
        }
    }

    /// Medición completa si la geometría es válida.
    pub fn measurement(self) -> Option<AreaMeasurement> {
        match self {
            AreaEvaluation::WithinDomain(measurement)
            | AreaEvaluation::OutOfDomain(measurement) => Some(measurement),
            AreaEvaluation::Invalid(_) => None,
        }
    }

    /// Indica si la geometría está dentro del dominio con precisión garantizada.
    pub fn is_within_domain(self) -> bool {
        matches!(self, AreaEvaluation::WithinDomain(_))
    }

    /// Indica si la geometría es válida pero supera el dominio validado.
    pub fn is_out_of_domain(self) -> bool {
        matches!(self, AreaEvaluation::OutOfDomain(_))
    }

    /// Error de geometría cuando la evaluación es inválida.
    pub fn error(self) -> Option<AreaGeometryError> {
        match self {
            AreaEvaluation::Invalid(error) => Some(error),
            _ => None,
        }
    }
}

fn authalic_unit_vector(point: LatLng) -> [f64; 3] {
    let lat = authalic_latitude(point.lat.to_radians());
    let lng = point.lng.to_radians();
    let cos_lat = lat.cos();
    [cos_lat * lng.cos(), cos_lat * lng.sin(), lat.sin()]
}

fn dot3(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// Ángulo sólido con signo del triángulo esférico (a, b, c) de lados geodésicos.
fn signed_solid_angle(a: [f64; 3], b: [f64; 3], c: [f64; 3]) -> f64 {
    let determinant = dot3(a, cross3(b, c));
    let denominator = 1.0 + dot3(a, b) + dot3(b, c) + dot3(c, a);
    2.0 * determinant.atan2(denominator)
}

/// Área sobre la esfera authálica por exceso esférico exacto (triangulación en abanico).
///
/// La fórmula anterior integraba `(lng2 - lng1) * (2 + sin(lat1) + sin(lat2))`,
/// que solo es exacta para aristas sobre meridianos o paralelos y subestimaba
/// triángulos con aristas diagonales (hasta ~0.9 % a 45° y ~10 % a 85° con
/// extensión de 1°). El exceso esférico con signo reduce el error frente al
/// área geodésica elipsoidal a ≤ 0.01 % dentro del dominio de 1°.
fn authalic_polygon_area_m2(points: &[LatLng]) -> f64 {
    let vectors: Vec<[f64; 3]> = points
        .iter()
        .map(|&point| authalic_unit_vector(point))
        .collect();
    let mut iter = vectors.iter();
    let Some(&origin) = iter.next() else {
        return 0.0;
    };
    let Some(&second) = iter.next() else {
        return 0.0;
    };
    let mut previous = second;
    let mut solid_angle = 0.0;
    for &current in iter {
        solid_angle += signed_solid_angle(origin, previous, current);
        previous = current;
    }
    (solid_angle * AUTHALIC_RADIUS_M * AUTHALIC_RADIUS_M).abs()
}

/// Evalúa el área de un polígono simple sobre la esfera authálica GRS80 (m²).
///
/// La extensión se mide como `max(lat_max - lat_min, lng_max - lng_min)` de la
/// envolvente lat/lng, sin envolver el antimeridiano. Si es ≤ 1°, el resultado
/// es `WithinDomain` y el error relativo frente al área geodésica elipsoidal
/// GRS80 es ≤ 0.01 % (`AREA_REL_TOLERANCE`); si supera 1°, es `OutOfDomain`
/// y el área sigue siendo utilizable como estimación, sin garantía de
/// precisión. Coordenadas no finitas o fuera de rango, menos de tres vértices
/// o área nula producen `Invalid`.
///
/// Las aristas se interpretan como geodésicas de la esfera authálica; en
/// polígonos cóncavos se usa triangulación en abanico con ángulos sólidos con
/// signo. No se corrigen auto-intersecciones ni cruces de antimeridiano: un
/// polígono que cruza el antimeridiano queda fuera del dominio.
pub fn evaluate_polygon_area(points: &[LatLng]) -> AreaEvaluation {
    if points.len() < 3 {
        return AreaEvaluation::Invalid(AreaGeometryError::TooFewVertices);
    }
    let mut min_lat = f64::INFINITY;
    let mut max_lat = f64::NEG_INFINITY;
    let mut min_lng = f64::INFINITY;
    let mut max_lng = f64::NEG_INFINITY;
    for point in points {
        if !point.lat.is_finite() || !point.lng.is_finite() {
            return AreaEvaluation::Invalid(AreaGeometryError::NonFinite);
        }
        if !(-90.0..=90.0).contains(&point.lat) {
            return AreaEvaluation::Invalid(AreaGeometryError::LatitudeOutOfRange);
        }
        if !(-180.0..=180.0).contains(&point.lng) {
            return AreaEvaluation::Invalid(AreaGeometryError::LongitudeOutOfRange);
        }
        min_lat = min_lat.min(point.lat);
        max_lat = max_lat.max(point.lat);
        min_lng = min_lng.min(point.lng);
        max_lng = max_lng.max(point.lng);
    }

    let lat_extent_deg = max_lat - min_lat;
    let lng_extent_deg = max_lng - min_lng;
    let max_extent_deg = lat_extent_deg.max(lng_extent_deg);
    let area_m2 = authalic_polygon_area_m2(points);
    let scale_m = max_extent_deg.to_radians() * AUTHALIC_RADIUS_M;
    // Descarta ruido de coma flotante en polígonos degenerados (p. ej. alineados
    // sobre un mismo meridiano), sin afectar polígonos reales de cualquier tamaño.
    let degenerate_eps_m2 = scale_m * scale_m * 1e-12;
    if !area_m2.is_finite() || area_m2 <= degenerate_eps_m2 {
        return AreaEvaluation::Invalid(AreaGeometryError::Degenerate);
    }

    let measurement = AreaMeasurement {
        area_m2,
        lat_extent_deg,
        lng_extent_deg,
        max_extent_deg,
    };
    if max_extent_deg <= AREA_VALIDATED_MAX_EXTENT_DEG {
        AreaEvaluation::WithinDomain(measurement)
    } else {
        AreaEvaluation::OutOfDomain(measurement)
    }
}

/// Área de un polígono simple sobre la esfera authálica GRS80 (m²).
///
/// Se mantiene por compatibilidad con consumidores que solo necesitan el valor
/// escalar. Devuelve 0.0 para geometrías inválidas y no distingue si el
/// polígono está dentro o fuera del dominio de precisión de 1°; usa
/// `evaluate_polygon_area` para conocer el estado de precisión.
pub fn polygon_area_m2(points: &[LatLng]) -> f64 {
    match evaluate_polygon_area(points) {
        AreaEvaluation::WithinDomain(measurement) | AreaEvaluation::OutOfDomain(measurement) => {
            measurement.area_m2
        }
        AreaEvaluation::Invalid(_) => 0.0,
    }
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GeodesyError {
    NonFinite,
    OutsideCtm12Domain,
    InvalidFormat,
}

impl std::fmt::Display for GeodesyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            GeodesyError::NonFinite => write!(f, "la coordenada no es un número finito"),
            GeodesyError::OutsideCtm12Domain => write!(
                f,
                "fuera del dominio CTM12 (lat -4.23..15.51, lng -84.77..-66.87)"
            ),
            GeodesyError::InvalidFormat => write!(f, "formato inválido; usa lat, lng o E, N CTM12"),
        }
    }
}

impl std::error::Error for GeodesyError {}

/// Extensión oficial de EPSG:9377: (min_lat, max_lat, min_lng, max_lng).
pub const CTM12_BOUNDS: (f64, f64, f64, f64) = (-4.23, 15.51, -84.77, -66.87);

const CTM12_K0: f64 = 0.9992;
const CTM12_LON0_DEG: f64 = -73.0;
const CTM12_LAT0_DEG: f64 = 4.0;
const CTM12_FALSE_EASTING: f64 = 5_000_000.0;
const CTM12_FALSE_NORTHING: f64 = 2_000_000.0;

const fn cpow(base: f64, exponent: u32) -> f64 {
    let mut result = 1.0;
    let mut index = 0;
    while index < exponent {
        result *= base;
        index += 1;
    }
    result
}

const CTM12_N: f64 = GRS80_F / (2.0 - GRS80_F);
const CTM12_A_SERIES: f64 = GRS80_A / (1.0 + CTM12_N)
    * (1.0 + cpow(CTM12_N, 2) / 4.0 + cpow(CTM12_N, 4) / 64.0 + cpow(CTM12_N, 6) / 256.0);
const CTM12_ALPHA: [f64; 6] = [
    CTM12_N / 2.0 - 2.0 * cpow(CTM12_N, 2) / 3.0
        + 5.0 * cpow(CTM12_N, 3) / 16.0
        + 41.0 * cpow(CTM12_N, 4) / 180.0
        - 127.0 * cpow(CTM12_N, 5) / 288.0
        + 7891.0 * cpow(CTM12_N, 6) / 37800.0,
    13.0 * cpow(CTM12_N, 2) / 48.0 - 3.0 * cpow(CTM12_N, 3) / 5.0
        + 557.0 * cpow(CTM12_N, 4) / 1440.0
        + 281.0 * cpow(CTM12_N, 5) / 630.0
        - 1983433.0 * cpow(CTM12_N, 6) / 1935360.0,
    61.0 * cpow(CTM12_N, 3) / 240.0 - 103.0 * cpow(CTM12_N, 4) / 140.0
        + 15061.0 * cpow(CTM12_N, 5) / 26880.0
        + 167603.0 * cpow(CTM12_N, 6) / 181440.0,
    49561.0 * cpow(CTM12_N, 4) / 161280.0 - 179.0 * cpow(CTM12_N, 5) / 168.0
        + 6601661.0 * cpow(CTM12_N, 6) / 7257600.0,
    34729.0 * cpow(CTM12_N, 5) / 80640.0 - 3418889.0 * cpow(CTM12_N, 6) / 1995840.0,
    212378941.0 * cpow(CTM12_N, 6) / 319334400.0,
];
const CTM12_BETA: [f64; 6] = [
    CTM12_N / 2.0 - 2.0 * cpow(CTM12_N, 2) / 3.0 + 37.0 * cpow(CTM12_N, 3) / 96.0
        - cpow(CTM12_N, 4) / 360.0
        - 81.0 * cpow(CTM12_N, 5) / 512.0
        + 96199.0 * cpow(CTM12_N, 6) / 604800.0,
    cpow(CTM12_N, 2) / 48.0 + cpow(CTM12_N, 3) / 15.0 - 437.0 * cpow(CTM12_N, 4) / 1440.0
        + 46.0 * cpow(CTM12_N, 5) / 105.0
        - 1118711.0 * cpow(CTM12_N, 6) / 3870720.0,
    17.0 * cpow(CTM12_N, 3) / 480.0
        - 37.0 * cpow(CTM12_N, 4) / 840.0
        - 209.0 * cpow(CTM12_N, 5) / 4480.0
        + 5569.0 * cpow(CTM12_N, 6) / 90720.0,
    4397.0 * cpow(CTM12_N, 4) / 161280.0
        - 11.0 * cpow(CTM12_N, 5) / 504.0
        - 830251.0 * cpow(CTM12_N, 6) / 7257600.0,
    4583.0 * cpow(CTM12_N, 5) / 161280.0 - 108847.0 * cpow(CTM12_N, 6) / 3991680.0,
    20648693.0 * cpow(CTM12_N, 6) / 638668800.0,
];

fn sinh_cosh(x: f64) -> (f64, f64) {
    (x.sinh(), x.cosh())
}

fn taup_of_phi(phi: f64, e: f64) -> Result<f64, GeodesyError> {
    let tau = phi.tan();
    let arg = e * (e * tau / (1.0 + tau * tau).sqrt()).atanh();
    let sig = arg.sinh();
    let taup = tau * (1.0 + sig * sig).sqrt() - sig * (1.0 + tau * tau).sqrt();
    if taup.is_finite() {
        Ok(taup)
    } else {
        Err(GeodesyError::NonFinite)
    }
}

fn xi_eta_prime(taup: f64, lam: f64) -> Result<(f64, f64), GeodesyError> {
    let cos_lam = lam.cos();
    let xip = taup.atan2(cos_lam);
    let denom = (taup * taup + cos_lam * cos_lam).sqrt();
    let etap = (lam.sin() / denom).asinh();
    if xip.is_finite() && etap.is_finite() {
        Ok((xip, etap))
    } else {
        Err(GeodesyError::NonFinite)
    }
}

fn ctm12_xi0() -> Result<f64, GeodesyError> {
    let e2 = GRS80_F * (2.0 - GRS80_F);
    let e = e2.sqrt();
    let taup0 = taup_of_phi(CTM12_LAT0_DEG.to_radians(), e)?;
    let (xip0, _) = xi_eta_prime(taup0, 0.0)?;
    let mut xi0 = xip0;
    for j in 1..=6 {
        xi0 += CTM12_ALPHA[j - 1] * (2.0 * j as f64 * xip0).sin();
    }
    Ok(xi0)
}

pub fn to_ctm12(lat: f64, lng: f64) -> Result<(f64, f64), GeodesyError> {
    if !lat.is_finite() || !lng.is_finite() {
        return Err(GeodesyError::NonFinite);
    }
    let (min_lat, max_lat, min_lng, max_lng) = CTM12_BOUNDS;
    if lat < min_lat || lat > max_lat || lng < min_lng || lng > max_lng {
        return Err(GeodesyError::OutsideCtm12Domain);
    }
    let e2 = GRS80_F * (2.0 - GRS80_F);
    let e = e2.sqrt();
    let phi = lat.to_radians();
    let lam = (lng - CTM12_LON0_DEG).to_radians();
    let taup = taup_of_phi(phi, e)?;
    let (xip, etap) = xi_eta_prime(taup, lam)?;
    let mut xi = xip;
    let mut eta = etap;
    for j in 1..=6 {
        let angle = 2.0 * j as f64 * etap;
        let (sinh, cosh) = sinh_cosh(angle);
        xi += CTM12_ALPHA[j - 1] * (2.0 * j as f64 * xip).sin() * cosh;
        eta += CTM12_ALPHA[j - 1] * (2.0 * j as f64 * xip).cos() * sinh;
    }
    let easting = CTM12_FALSE_EASTING + CTM12_K0 * CTM12_A_SERIES * eta;
    let northing = CTM12_FALSE_NORTHING + CTM12_K0 * CTM12_A_SERIES * (xi - ctm12_xi0()?);
    Ok((easting, northing))
}

pub fn from_ctm12(easting: f64, northing: f64) -> Result<LatLng, GeodesyError> {
    if !easting.is_finite() || !northing.is_finite() {
        return Err(GeodesyError::NonFinite);
    }
    let e2 = GRS80_F * (2.0 - GRS80_F);
    let e = e2.sqrt();
    let xi = (northing - CTM12_FALSE_NORTHING) / (CTM12_K0 * CTM12_A_SERIES) + ctm12_xi0()?;
    let eta = (easting - CTM12_FALSE_EASTING) / (CTM12_K0 * CTM12_A_SERIES);
    let mut xip = xi;
    let mut etap = eta;
    for j in 1..=6 {
        let angle = 2.0 * j as f64 * eta;
        let (sinh, cosh) = sinh_cosh(angle);
        xip -= CTM12_BETA[j - 1] * (2.0 * j as f64 * xi).sin() * cosh;
        etap -= CTM12_BETA[j - 1] * (2.0 * j as f64 * xi).cos() * sinh;
    }
    let sin_etap = etap.sinh();
    let taup = xip.sin() / (sin_etap * sin_etap + xip.cos() * xip.cos()).sqrt();
    let lam = sin_etap.atan2(xip.cos());
    if !taup.is_finite() || !lam.is_finite() {
        return Err(GeodesyError::OutsideCtm12Domain);
    }
    let mut tau = taup;
    for _ in 0..10 {
        let evaluate = |t: f64| -> f64 {
            let tau_sq = 1.0 + t * t;
            let arg = e * t / tau_sq.sqrt();
            let sig = (e * arg.atanh()).sinh();
            t * (1.0 + sig * sig).sqrt() - sig * tau_sq.sqrt()
        };
        let current = evaluate(tau);
        let dtau = 1e-7 * tau.abs().max(1.0);
        let derivative = (evaluate(tau + dtau) - current) / dtau;
        tau -= (current - taup) / derivative;
    }
    let lat = tau.atan().to_degrees();
    let lng = (lam + CTM12_LON0_DEG.to_radians()).to_degrees();
    let (min_lat, max_lat, min_lng, max_lng) = CTM12_BOUNDS;
    // Tolerancia de 1e-6 grados para absorber el redondeo de coordenadas en el borde.
    const EDGE_EPS: f64 = 1e-6;
    if !lat.is_finite()
        || !lng.is_finite()
        || lat < min_lat - EDGE_EPS
        || lat > max_lat + EDGE_EPS
        || lng < min_lng - EDGE_EPS
        || lng > max_lng + EDGE_EPS
    {
        return Err(GeodesyError::OutsideCtm12Domain);
    }
    Ok(LatLng::new(lat, lng))
}

/// Interpreta "lat, lng" (decimal) o "E, N" (CTM12).
pub fn parse_coord_input(raw: &str) -> Result<LatLng, GeodesyError> {
    let compact = raw.trim().replace(' ', "");
    let (first, second) = compact.split_once(',').ok_or(GeodesyError::InvalidFormat)?;
    let a: f64 = first.parse().map_err(|_| GeodesyError::InvalidFormat)?;
    let b: f64 = second.parse().map_err(|_| GeodesyError::InvalidFormat)?;
    if !a.is_finite() || !b.is_finite() {
        return Err(GeodesyError::NonFinite);
    }
    if a.abs() <= 90.0 && b.abs() <= 180.0 {
        return Ok(LatLng::new(a, b));
    }
    if a.abs() >= 1000.0 && b.abs() >= 1000.0 {
        return from_ctm12(a, b);
    }
    Err(GeodesyError::InvalidFormat)
}

fn thousands(value: i64) -> String {
    let digits = value.unsigned_abs().to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, ch) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push('.');
        }
        out.push(ch);
    }
    if value < 0 { format!("-{out}") } else { out }
}

pub fn format_ctm12(lat: f64, lng: f64) -> String {
    match to_ctm12(lat, lng) {
        Ok((easting, northing)) => format!(
            "E: {} - N: {}",
            thousands(easting.round() as i64),
            thousands(northing.round() as i64)
        ),
        Err(_) => "Fuera de dominio CTM12".to_string(),
    }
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

    const CTM12_VECTORS: [(f64, f64, f64, f64); 11] = [
        (4.0, -73.0, 5_000_000.0, 2_000_000.0),
        (4.60971, -74.08175, 4_880_056.016_1, 2_067_459.131_9),
        (6.2442, -75.5812, 4_714_489.067_2, 2_248_672.284_3),
        (3.4516, -76.5320, 4_607_593.527_9, 1_940_135.887_4),
        (10.9685, -74.7813, 4_805_431.917_0, 2_770_636.416_5),
        (-4.2153, -69.9406, 5_339_544.705_9, 1_091_643.421_6),
        (12.5847, -81.7006, 4_052_005.022_6, 2_964_475.198_7),
        (4.0, -84.77, 3_684_730.927_3, 2_009_525.895_9),
        (4.0, -66.87, 5_681_490.083_5, 2_002_550.429_6),
        (-4.23, -73.0, 5_000_000.000_0, 1_090_686.010_8),
        (15.51, -73.0, 5_000_000.000_0, 3_272_098.893_0),
    ];

    #[test]
    fn ctm12_matches_proj_reference_vectors() {
        for (lat, lng, east, north) in CTM12_VECTORS {
            let (e, n) = to_ctm12(lat, lng).expect("vector dentro de dominio");
            assert!(
                (e - east).abs() <= 0.002,
                "E {e} vs {east} en ({lat},{lng})"
            );
            assert!(
                (n - north).abs() <= 0.002,
                "N {n} vs {north} en ({lat},{lng})"
            );
            let back = from_ctm12(east, north).expect("inverso");
            assert!((back.lat - lat).abs() < 1e-8, "lat {} vs {lat}", back.lat);
            assert!((back.lng - lng).abs() < 1e-8, "lng {} vs {lng}", back.lng);
        }
    }

    #[test]
    fn ctm12_rejects_out_of_domain_and_non_finite() {
        for (lat, lng) in [(-4.24, -73.0), (4.0, -84.78), (15.52, -73.0), (4.0, -66.86)] {
            assert!(matches!(
                to_ctm12(lat, lng),
                Err(GeodesyError::OutsideCtm12Domain)
            ));
        }
        for (lat, lng) in [
            (f64::NAN, -73.0),
            (4.0, f64::INFINITY),
            (f64::NEG_INFINITY, 4.0),
        ] {
            assert!(matches!(to_ctm12(lat, lng), Err(GeodesyError::NonFinite)));
        }
        assert!(matches!(
            from_ctm12(f64::NAN, 2_000_000.0),
            Err(GeodesyError::NonFinite)
        ));
        assert!(matches!(
            from_ctm12(3_683_597.537_8, 2_009_542.381_4),
            Err(GeodesyError::OutsideCtm12Domain)
        ));
        assert!(matches!(
            from_ctm12(5_000_000.0, 1_089_581.092_2),
            Err(GeodesyError::OutsideCtm12Domain)
        ));
    }

    #[test]
    fn parses_lat_lng_and_ctm12_inputs() {
        let p = parse_coord_input("4.60971, -74.08175").expect("lat,lng");
        assert!((p.lat - 4.60971).abs() < 1e-9 && (p.lng + 74.08175).abs() < 1e-9);
        let p = parse_coord_input("5000000, 2000000").expect("CTM12 origen");
        assert!((p.lat - 4.0).abs() < 1e-8 && (p.lng + 73.0).abs() < 1e-8);
        assert!(matches!(
            parse_coord_input("abc, 1"),
            Err(GeodesyError::InvalidFormat)
        ));
        assert!(matches!(
            parse_coord_input("NaN, 4"),
            Err(GeodesyError::NonFinite)
        ));
        assert!(matches!(
            parse_coord_input("3683597.5378, 2009542.3814"),
            Err(GeodesyError::OutsideCtm12Domain)
        ));
        assert!(matches!(
            parse_coord_input("91, 4"),
            Err(GeodesyError::InvalidFormat)
        ));
    }

    #[test]
    fn geodesic_distances_match_grs80_reference() {
        let bogota = LatLng::new(4.60971, -74.08175);
        let medellin = LatLng::new(6.2442, -75.5812);
        let barranquilla = LatLng::new(10.9685, -74.7813);
        let cali = LatLng::new(3.4516, -76.5320);
        for (a, b, expected) in [
            (bogota, medellin, 245_524.543_1),
            (bogota, barranquilla, 707_470.997_6),
            (bogota, cali, 300_717.282_7),
        ] {
            let d = geodesic_distance_m(a, b);
            assert!((d - expected).abs() <= 0.02, "d={d} esperado={expected}");
            assert!((geodesic_distance_m(b, a) - d).abs() <= 0.01);
        }
        assert_eq!(geodesic_distance_m(bogota, bogota), 0.0);
    }

    #[test]
    fn path_length_uses_ellipsoid() {
        let rect = [
            LatLng::new(4.0, -74.0),
            LatLng::new(4.0, -73.99),
            LatLng::new(4.01, -73.99),
            LatLng::new(4.01, -74.0),
            LatLng::new(4.0, -74.0),
        ];
        let perimeter = path_length_m(&rect);
        assert!((perimeter - 4_432.583).abs() <= 0.05, "{perimeter}");
        let triangle = [
            LatLng::new(4.0, -74.0),
            LatLng::new(4.0, -73.99),
            LatLng::new(4.01, -74.0),
            LatLng::new(4.0, -74.0),
        ];
        assert!((path_length_m(&triangle) - 3_783.456).abs() <= 0.05);
    }

    #[test]
    fn polygon_area_matches_ellipsoidal_reference_within_tolerance() {
        let rect = [
            LatLng::new(4.0, -74.0),
            LatLng::new(4.0, -73.99),
            LatLng::new(4.01, -73.99),
            LatLng::new(4.01, -74.0),
        ];
        let triangle = [
            LatLng::new(4.0, -74.0),
            LatLng::new(4.0, -73.99),
            LatLng::new(4.01, -74.0),
        ];
        let square = [
            LatLng::new(4.0, -74.0),
            LatLng::new(4.0, -73.0),
            LatLng::new(5.0, -73.0),
            LatLng::new(5.0, -74.0),
        ];
        for (points, expected) in [
            (&rect[..], 1_227_981.484),
            (&triangle[..], 613_994.469),
            (&square[..], 12_272_294_888.735),
        ] {
            let area = polygon_area_m2(points);
            let relative = (area - expected).abs() / expected;
            assert!(
                relative <= AREA_REL_TOLERANCE,
                "area={area} esperado={expected} rel={relative}"
            );
        }
        assert_eq!(polygon_area_m2(&rect[..2]), 0.0);
        assert!((AUTHALIC_RADIUS_M - 6_371_007.180_883_517).abs() < 1e-6);
    }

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
        assert!(
            (area - 1_227_981.484).abs() / 1_227_981.484 <= AREA_REL_TOLERANCE,
            "{area}"
        );
        assert_eq!(polygon_area_m2(&points[..2]), 0.0);
    }

    #[test]
    fn path_length_sums_segments() {
        let p = [
            LatLng::new(4.0, -74.0),
            LatLng::new(4.1, -74.0),
            LatLng::new(4.2, -74.0),
        ];
        let total = path_length_m(&p);
        assert!((total - 22_115.991).abs() < 0.05, "{total}");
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
        let (east, north) = to_ctm12(lat, lng).expect("dentro de dominio");
        assert!((4_700_000.0..5_000_000.0).contains(&east), "east={east}");
        assert!((2_000_000.0..2_200_000.0).contains(&north), "north={north}");
        let back = from_ctm12(east, north).expect("inverso");
        assert!((back.lat - lat).abs() < 1e-7, "lat={}", back.lat);
        assert!((back.lng - lng).abs() < 1e-7, "lng={}", back.lng);
    }

    #[test]
    fn ctm12_origin_is_false_origin() {
        let (east, north) = to_ctm12(CTM12_LAT0_DEG, CTM12_LON0_DEG).expect("origen");
        assert!((east - CTM12_FALSE_EASTING).abs() < 1e-6);
        assert!((north - CTM12_FALSE_NORTHING).abs() < 1e-6);
    }

    #[test]
    fn ctm12_format_uses_thousands_separator() {
        let text = format_ctm12(4.6097, -74.0817);
        assert!(text.starts_with("E: 4."), "{text}");
        assert!(text.contains(" - N: 2."), "{text}");
    }

    #[test]
    fn ctm12_format_reports_out_of_domain() {
        assert_eq!(format_ctm12(40.0, -100.0), "Fuera de dominio CTM12");
    }

    fn rect(lat: f64, lng: f64, dlat: f64, dlng: f64) -> Vec<LatLng> {
        vec![
            LatLng::new(lat, lng),
            LatLng::new(lat, lng + dlng),
            LatLng::new(lat + dlat, lng + dlng),
            LatLng::new(lat + dlat, lng),
        ]
    }

    fn triangle(lat: f64, lng: f64, dlat: f64, dlng: f64) -> Vec<LatLng> {
        vec![
            LatLng::new(lat, lng),
            LatLng::new(lat, lng + dlng),
            LatLng::new(lat + dlat, lng),
        ]
    }

    fn assert_area_matches(label: &str, points: &[LatLng], expected_m2: f64, tolerance: f64) {
        let evaluation = evaluate_polygon_area(points);
        let measurement = evaluation
            .measurement()
            .unwrap_or_else(|| panic!("{label}: geometría inválida: {evaluation:?}"));
        let relative = (measurement.area_m2 - expected_m2).abs() / expected_m2;
        assert!(
            relative <= tolerance,
            "{label}: area={} esperado={expected_m2} rel={relative}",
            measurement.area_m2
        );
    }

    #[test]
    fn area_reference_vectors_within_one_degree() {
        // Valores independientes de GeographicLib PolygonArea sobre GRS80
        // (a=6378137, f=1/298.257222101) con aristas geodésicas.
        let cases: Vec<(&str, Vec<LatLng>, f64)> = vec![
            (
                "rect 0.01° en 4°",
                rect(4.0, -74.0, 0.01, 0.01),
                1_227_981.484,
            ),
            (
                "rect 0.01° en ecuador",
                rect(0.0, 0.0, 0.01, 0.01),
                1_230_907.205,
            ),
            (
                "rect 0.01° con anillo cerrado",
                vec![
                    LatLng::new(4.0, -74.0),
                    LatLng::new(4.0, -73.99),
                    LatLng::new(4.01, -73.99),
                    LatLng::new(4.01, -74.0),
                    LatLng::new(4.0, -74.0),
                ],
                1_227_981.484,
            ),
            (
                "rect 1° en ecuador",
                rect(0.0, 0.0, 1.0, 1.0),
                12_308_778_361.064,
            ),
            (
                "rect 1° en 4°",
                rect(4.0, -74.0, 1.0, 1.0),
                12_272_294_888.735,
            ),
            (
                "rect 1° en 45°",
                rect(45.0, -74.0, 1.0, 1.0),
                8_686_379_301.743,
            ),
            (
                "rect 1° en 60°",
                rect(60.0, 25.0, 1.0, 1.0),
                6_122_943_163.175,
            ),
            (
                "rect 1° en 70°",
                rect(70.0, -150.0, 1.0, 1.0),
                4_157_942_715.154,
            ),
            (
                "rect 1° en 80°",
                rect(80.0, -60.0, 1.0, 1.0),
                2_058_174_639.583,
            ),
            (
                "rect 1° en -33.9°",
                rect(-33.9, 151.0, 1.0, 1.0),
                10_317_915_162.326,
            ),
            (
                "rect 0.999° en 4°",
                rect(4.0, -74.0, 0.999, 0.999),
                12_247_770_448.558,
            ),
            (
                "rect 0.99° en 70°",
                rect(70.0, -150.0, 0.99, 0.99),
                4_076_205_433.750,
            ),
            (
                "rect 1° x 0.01° en 70°",
                rect(70.0, -150.0, 1.0, 0.01),
                41_581_184.889,
            ),
            (
                "triángulo 1° en ecuador",
                triangle(0.0, 0.0, 1.0, 1.0),
                6_154_854_786.518,
            ),
            (
                "triángulo 1° en 45°",
                triangle(45.0, -74.0, 1.0, 1.0),
                4_381_633_642.763,
            ),
            (
                "triángulo 1° en 70°",
                triangle(70.0, -150.0, 1.0, 1.0),
                2_130_167_365.539,
            ),
            (
                "triángulo 1° en 85°",
                triangle(85.0, -74.0, 1.0, 1.0),
                543_596_298.801,
            ),
            (
                "polígono cóncavo en 4°",
                vec![
                    LatLng::new(4.0, -74.0),
                    LatLng::new(4.0, -73.98),
                    LatLng::new(4.01, -73.98),
                    LatLng::new(4.01, -73.99),
                    LatLng::new(4.02, -73.99),
                    LatLng::new(4.02, -74.0),
                ],
                3_683_922.322,
            ),
        ];
        for (label, points, expected) in &cases {
            let evaluation = evaluate_polygon_area(points);
            assert!(
                evaluation.is_within_domain(),
                "{label}: se esperaba WithinDomain, fue {evaluation:?}"
            );
            assert_area_matches(label, points, *expected, AREA_REL_TOLERANCE);
        }
    }

    #[test]
    fn area_domain_boundary_is_one_degree_in_either_axis() {
        let within = evaluate_polygon_area(&rect(4.0, -74.0, 1.0, 1.0));
        let measurement = within.measurement().expect("medición válida");
        assert_eq!(measurement.lat_extent_deg, 1.0);
        assert_eq!(measurement.lng_extent_deg, 1.0);
        assert_eq!(measurement.max_extent_deg, 1.0);
        assert!(within.is_within_domain());

        let near = evaluate_polygon_area(&rect(4.0, -74.0, 0.999_9, 0.999_9));
        assert!(near.is_within_domain());

        for (dlat, dlng) in [(1.000_1, 0.5), (0.5, 1.000_1), (1.01, 1.01), (2.0, 2.0)] {
            let outside = evaluate_polygon_area(&rect(4.0, -74.0, dlat, dlng));
            let measurement = outside.measurement().expect("medición fuera de dominio");
            assert!(outside.is_out_of_domain());
            assert_eq!(outside.error(), None);
            assert!(measurement.max_extent_deg > AREA_VALIDATED_MAX_EXTENT_DEG);
            assert!(measurement.area_m2 > 0.0);
        }

        let crossing_antimeridian = vec![
            LatLng::new(0.0, 179.5),
            LatLng::new(0.0, -179.5),
            LatLng::new(0.5, -179.5),
            LatLng::new(0.5, 179.5),
        ];
        let evaluation = evaluate_polygon_area(&crossing_antimeridian);
        assert!(evaluation.is_out_of_domain());
        assert!(
            evaluation
                .measurement()
                .is_some_and(|m| m.lng_extent_deg > 300.0)
        );
    }

    #[test]
    fn area_out_of_domain_remains_usable_as_estimate() {
        let cases = [
            (rect(4.0, -74.0, 2.0, 2.0), 49_056_391_735.033),
            (rect(0.0, 0.0, 5.0, 5.0), 307_541_813_537.497),
            (rect(60.0, 25.0, 5.0, 5.0), 143_429_416_883.333),
        ];
        for (points, expected) in &cases {
            let evaluation = evaluate_polygon_area(points);
            assert!(evaluation.is_out_of_domain());
            let area = evaluation.area_m2().expect("área fuera de dominio");
            let relative = (area - expected).abs() / expected;
            assert!(
                relative <= 1e-3,
                "area={area} esperado={expected} rel={relative}"
            );
        }
        let large = evaluate_polygon_area(&rect(4.0, -74.0, 2.0, 2.0));
        assert_eq!(
            polygon_area_m2(&rect(4.0, -74.0, 2.0, 2.0)),
            large.area_m2().expect("estimación")
        );
    }

    #[test]
    fn area_rejects_invalid_geometry() {
        let short = [LatLng::new(4.0, -74.0), LatLng::new(4.1, -74.0)];
        assert_eq!(
            evaluate_polygon_area(&short),
            AreaEvaluation::Invalid(AreaGeometryError::TooFewVertices)
        );
        assert_eq!(evaluate_polygon_area(&[]).area_m2(), None);

        let non_finite = [
            LatLng::new(4.0, -74.0),
            LatLng::new(f64::NAN, -73.9),
            LatLng::new(4.1, -73.9),
        ];
        assert_eq!(
            evaluate_polygon_area(&non_finite),
            AreaEvaluation::Invalid(AreaGeometryError::NonFinite)
        );
        let infinite = [
            LatLng::new(4.0, -74.0),
            LatLng::new(4.0, f64::INFINITY),
            LatLng::new(4.1, -73.9),
        ];
        assert_eq!(
            evaluate_polygon_area(&infinite),
            AreaEvaluation::Invalid(AreaGeometryError::NonFinite)
        );

        let bad_lat = [
            LatLng::new(4.0, -74.0),
            LatLng::new(90.5, -73.9),
            LatLng::new(4.1, -73.9),
        ];
        assert_eq!(
            evaluate_polygon_area(&bad_lat),
            AreaEvaluation::Invalid(AreaGeometryError::LatitudeOutOfRange)
        );
        let bad_lng = [
            LatLng::new(4.0, -74.0),
            LatLng::new(4.0, 180.5),
            LatLng::new(4.1, -73.9),
        ];
        assert_eq!(
            evaluate_polygon_area(&bad_lng),
            AreaEvaluation::Invalid(AreaGeometryError::LongitudeOutOfRange)
        );

        let degenerate_meridian = [
            LatLng::new(4.0, -74.0),
            LatLng::new(4.5, -74.0),
            LatLng::new(5.0, -74.0),
        ];
        let evaluation = evaluate_polygon_area(&degenerate_meridian);
        assert_eq!(
            evaluation,
            AreaEvaluation::Invalid(AreaGeometryError::Degenerate)
        );
        assert_eq!(evaluation.error(), Some(AreaGeometryError::Degenerate));
        assert!(!evaluation.is_within_domain());
        assert!(!evaluation.is_out_of_domain());
        assert_eq!(polygon_area_m2(&degenerate_meridian), 0.0);

        let duplicates = [
            LatLng::new(4.0, -74.0),
            LatLng::new(4.0, -74.0),
            LatLng::new(4.0, -74.0),
        ];
        assert_eq!(
            evaluate_polygon_area(&duplicates),
            AreaEvaluation::Invalid(AreaGeometryError::Degenerate)
        );
        assert_eq!(polygon_area_m2(&non_finite), 0.0);
        assert_eq!(polygon_area_m2(&bad_lat), 0.0);
    }

    #[test]
    fn area_typed_status_matches_scalar_wrapper() {
        let small = rect(4.0, -74.0, 0.01, 0.01);
        let evaluation = evaluate_polygon_area(&small);
        assert!(evaluation.is_within_domain());
        assert!((polygon_area_m2(&small) - evaluation.area_m2().expect("área")) < 1e-9);

        let big = rect(4.0, -74.0, 2.0, 2.0);
        assert!(evaluate_polygon_area(&big).is_out_of_domain());
        assert!(
            (polygon_area_m2(&big) - evaluate_polygon_area(&big).area_m2().expect("área")) < 1e-6
        );

        let short = [LatLng::new(4.0, -74.0), LatLng::new(4.1, -74.0)];
        assert_eq!(polygon_area_m2(&short), 0.0);
        assert!(matches!(
            evaluate_polygon_area(&short),
            AreaEvaluation::Invalid(AreaGeometryError::TooFewVertices)
        ));
    }
}
