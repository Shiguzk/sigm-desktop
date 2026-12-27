mod support;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use serde_json::json;
use sigm_sources::anm::{AnmClient, AnmError, layer_def};
use sigm_sources::arcgis::{ArcgisClient, CatalogSource};
use support::{MockServer, Reply};

fn temp_dir(tag: &str) -> std::path::PathBuf {
    static SEQ: AtomicUsize = AtomicUsize::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("sigm-http-test-{}-{n}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn anm_collection(names: &[&str]) -> String {
    json!({
        "type": "FeatureCollection",
        "features": (names.iter().enumerate().map(|(i, name)| json!({
            "id": i,
            "geometry": {"type": "Polygon", "coordinates": [[[-74.05, 4.55], [-73.95, 4.55], [-73.95, 4.65], [-74.05, 4.65], [-74.05, 4.55]]]},
            "properties": {"NOMBRE": name}
        })).collect::<Vec<_>>())
    })
    .to_string()
}

fn arcgis_service_json() -> String {
    json!({
        "layers": [{
            "id": 1,
            "name": "Capa de prueba",
            "geometryType": "esriGeometryPolygon",
            "defaultVisibility": true
        }]
    })
    .to_string()
}

#[test]
fn anm_fetch_layer_correct_response() {
    let server = MockServer::start(|line: &str| {
        if line.contains("returnCountOnly=true") {
            Reply::ok(r#"{"count":2}"#)
        } else {
            Reply::ok(anm_collection(&["A", "B"]))
        }
    });
    let client = AnmClient::with_options(server.url(), Duration::from_secs(2), 1, Duration::ZERO)
        .expect("cliente");
    let collection = client
        .fetch_layer(layer_def("departamento").expect("def"), |_| {})
        .expect("collection");
    assert_eq!(collection.features.len(), 2);
    assert_eq!(collection.kind, "FeatureCollection");
}

#[test]
fn anm_http_500_retries_and_fails() {
    let hits = Arc::new(AtomicUsize::new(0));
    let counter = hits.clone();
    let server = MockServer::start(move |_line: &str| {
        counter.fetch_add(1, Ordering::Relaxed);
        Reply::status(500, "error interno")
    });
    let client = AnmClient::with_options(server.url(), Duration::from_secs(2), 2, Duration::ZERO)
        .expect("cliente");
    let def = layer_def("departamento").expect("def");
    let error = client.count_layer(def).expect_err("debe fallar");
    match error {
        AnmError::Http(message) => assert!(message.contains("HTTP 500"), "{message}"),
        other => panic!("error inesperado: {other}"),
    }
    assert_eq!(hits.load(Ordering::Relaxed), 2);
}

#[test]
fn anm_timeout_is_error() {
    let server = MockServer::start(|_line: &str| Reply::Delay(Duration::from_millis(400)));
    let client =
        AnmClient::with_options(server.url(), Duration::from_millis(100), 1, Duration::ZERO)
            .expect("cliente");
    let def = layer_def("departamento").expect("def");
    let started = Instant::now();
    assert!(client.count_layer(def).is_err());
    assert!(started.elapsed() < Duration::from_secs(2));
}

#[test]
fn anm_malformed_json_is_error() {
    let server = MockServer::start(|_line: &str| Reply::ok("esto no es json"));
    let client = AnmClient::with_options(server.url(), Duration::from_secs(2), 1, Duration::ZERO)
        .expect("cliente");
    let def = layer_def("departamento").expect("def");
    let error = client.count_layer(def).expect_err("debe fallar");
    match error {
        AnmError::Http(message) => assert!(message.to_lowercase().contains("json"), "{message}"),
        other => assert!(other.to_string().to_lowercase().contains("json"), "{other}"),
    }
}

#[test]
fn anm_incomplete_pagination_is_error() {
    let server = MockServer::start(|line: &str| {
        if line.contains("returnCountOnly=true") {
            Reply::ok(r#"{"count":5}"#)
        } else {
            Reply::ok(anm_collection(&["A", "B"]))
        }
    });
    let client = AnmClient::with_options(server.url(), Duration::from_secs(2), 1, Duration::ZERO)
        .expect("cliente");
    let def = layer_def("departamento").expect("def");
    let error = client.fetch_layer(def, |_| {}).expect_err("debe fallar");
    assert!(matches!(
        error,
        AnmError::Incomplete {
            expected: 5,
            received: 2
        }
    ));
}

#[test]
fn arcgis_unexpected_schema_is_error() {
    let dir = temp_dir("arcgis-schema");
    let server = MockServer::start(|_line: &str| {
        Reply::ok(r#"{"error":{"code":500,"message":"fallo de servicio"}}"#)
    });
    let client = ArcgisClient::with_config(&dir, Some(&server.url()), Duration::from_secs(1))
        .expect("cliente");
    let outcome = client.fetch_catalog_with_status(true);
    assert!(outcome.layers.is_empty());
    assert_eq!(outcome.failed_services, 4);
    assert!(!outcome.complete);
    assert_eq!(outcome.source, CatalogSource::Live);

    let server_missing = MockServer::start(|_line: &str| Reply::ok(r#"{"foo":1}"#));
    let dir2 = temp_dir("arcgis-schema-missing");
    let client2 =
        ArcgisClient::with_config(&dir2, Some(&server_missing.url()), Duration::from_secs(1))
            .expect("cliente");
    let outcome2 = client2.fetch_catalog_with_status(true);
    assert!(outcome2.layers.is_empty());
    assert_eq!(outcome2.failed_services, 4);
    assert!(!outcome2.complete);
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&dir2);
}

#[test]
fn arcgis_correct_response_caches_catalog() {
    let dir = temp_dir("arcgis-ok");
    let server = MockServer::start(|_line: &str| Reply::ok(arcgis_service_json()));
    let client = ArcgisClient::with_config(&dir, Some(&server.url()), Duration::from_secs(1))
        .expect("cliente");
    let outcome = client.fetch_catalog_with_status(true);
    assert_eq!(outcome.layers.len(), 4);
    assert!(outcome.complete);
    assert_eq!(outcome.source, CatalogSource::Live);
    assert!(outcome.saved_at.is_some());
    assert!(dir.join("arcgis-catalog.json").exists());
    assert!(!dir.join("arcgis-catalog.json.tmp").exists());
    assert!(
        outcome
            .layers
            .iter()
            .all(|l| l.service_url.starts_with(&server.url()))
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn arcgis_http_500_without_cache() {
    let dir = temp_dir("arcgis-500");
    let server = MockServer::start(|_line: &str| Reply::status(500, "caido"));
    let client = ArcgisClient::with_config(&dir, Some(&server.url()), Duration::from_secs(1))
        .expect("cliente");
    let outcome = client.fetch_catalog_with_status(true);
    assert!(outcome.layers.is_empty());
    assert_eq!(outcome.failed_services, 4);
    assert!(!outcome.complete);
    assert!(outcome.saved_at.is_none());
    assert!(!dir.join("arcgis-catalog.json").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn arcgis_cache_fallback_when_services_down() {
    let dir = temp_dir("arcgis-fallback");
    let down = Arc::new(AtomicBool::new(false));
    let flag = down.clone();
    let server = MockServer::start(move |_line: &str| {
        if flag.load(Ordering::Relaxed) {
            Reply::status(500, "caido")
        } else {
            Reply::ok(arcgis_service_json())
        }
    });
    let first = ArcgisClient::with_config(&dir, Some(&server.url()), Duration::from_secs(1))
        .expect("cliente");
    let initial = first.fetch_catalog_with_status(true);
    assert_eq!(initial.source, CatalogSource::Live);
    down.store(true, Ordering::Relaxed);
    let second = ArcgisClient::with_config(&dir, Some(&server.url()), Duration::from_secs(1))
        .expect("cliente");
    let outcome = second.fetch_catalog_with_status(true);
    assert_eq!(outcome.source, CatalogSource::Cache);
    assert_eq!(outcome.layers.len(), 4);
    assert!(outcome.saved_at.is_some());
    assert_eq!(outcome.failed_services, 4);
    assert!(!outcome.complete);
    assert!(!dir.join("arcgis-catalog.json.tmp").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn arcgis_timeout_fails_without_cache() {
    let dir = temp_dir("arcgis-timeout");
    let server = MockServer::start(|_line: &str| Reply::Delay(Duration::from_millis(400)));
    let client = ArcgisClient::with_config(&dir, Some(&server.url()), Duration::from_millis(100))
        .expect("cliente");
    let outcome = client.fetch_catalog_with_status(true);
    assert!(outcome.layers.is_empty());
    assert_eq!(outcome.failed_services, 4);
    assert!(!outcome.complete);
    let _ = std::fs::remove_dir_all(&dir);
}
