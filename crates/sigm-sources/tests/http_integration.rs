mod support;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use serde_json::json;
use sigm_sources::anm::{AnmClient, AnmError, layer_def};
use sigm_sources::arcgis::{ArcgisClient, CatalogSource, CatalogState, ServiceOrigin};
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

fn service_in_request(line: &str) -> &'static str {
    if line.contains("/General_Base/") {
        "General_Base"
    } else if line.contains("/Exclusive_Restriction/") {
        "Exclusive_Restriction"
    } else if line.contains("/Cuadricula/") {
        "Cuadricula"
    } else if line.contains("/Celda/") {
        "Celda"
    } else {
        "unknown"
    }
}

fn arcgis_named_service_json(prefix: &str, service: &str, layer_id: i64) -> String {
    json!({
        "layers": [{
            "id": layer_id,
            "name": format!("{prefix} {service}"),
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
    assert_eq!(outcome.state, CatalogState::Failed);
    assert_eq!(outcome.cached_services, 0);

    let server_missing = MockServer::start(|_line: &str| Reply::ok(r#"{"foo":1}"#));
    let dir2 = temp_dir("arcgis-schema-missing");
    let client2 =
        ArcgisClient::with_config(&dir2, Some(&server_missing.url()), Duration::from_secs(1))
            .expect("cliente");
    let outcome2 = client2.fetch_catalog_with_status(true);
    assert!(outcome2.layers.is_empty());
    assert_eq!(outcome2.failed_services, 4);
    assert!(!outcome2.complete);
    assert_eq!(outcome2.state, CatalogState::Failed);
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
    assert_eq!(outcome.state, CatalogState::LiveComplete);
    assert_eq!(outcome.cached_services, 0);
    let saved_at = outcome.saved_at.as_deref().expect("saved_at");
    assert!(!saved_at.is_empty());
    let stored: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(dir.join("arcgis-catalog.json")).expect("leer cache"),
    )
    .expect("json cache");
    assert_eq!(stored["saved_at"].as_str(), Some(saved_at));
    assert_eq!(
        stored["last_complete_at"].as_str(),
        outcome.last_complete_at.as_deref()
    );
    assert_eq!(outcome.last_complete_at.as_deref(), Some(saved_at));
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
    assert_eq!(outcome.state, CatalogState::Failed);
    assert_eq!(outcome.cached_services, 0);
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
    assert_eq!(initial.state, CatalogState::LiveComplete);
    down.store(true, Ordering::Relaxed);
    let second = ArcgisClient::with_config(&dir, Some(&server.url()), Duration::from_secs(1))
        .expect("cliente");
    let outcome = second.fetch_catalog_with_status(true);
    assert_eq!(outcome.source, CatalogSource::Cache);
    assert_eq!(outcome.state, CatalogState::CacheComplete);
    assert_eq!(outcome.layers.len(), 4);
    assert_eq!(outcome.saved_at, initial.saved_at);
    assert_eq!(outcome.last_complete_at, initial.last_complete_at);
    assert_eq!(outcome.failed_services, 4);
    assert_eq!(outcome.cached_services, 4);
    assert!(!outcome.complete);
    assert!(
        outcome
            .layers
            .iter()
            .zip(&initial.layers)
            .all(|(cached, original)| cached.synced_at == original.synced_at)
    );
    assert!(
        outcome
            .services
            .iter()
            .all(|status| status.origin == ServiceOrigin::Cache)
    );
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
    assert_eq!(outcome.state, CatalogState::Failed);
    let _ = std::fs::remove_dir_all(&dir);
}

fn read_cache_json(dir: &std::path::Path) -> serde_json::Value {
    let text = std::fs::read_to_string(dir.join("arcgis-catalog.json")).expect("cache");
    serde_json::from_str(&text).expect("cache json")
}

fn write_cache_json(dir: &std::path::Path, value: &serde_json::Value) {
    std::fs::write(
        dir.join("arcgis-catalog.json"),
        serde_json::to_string(value).expect("json"),
    )
    .expect("write cache");
}

fn arcgis_duplicate_service_json(service: &str) -> String {
    json!({
        "layers": [
            {
                "id": 1,
                "name": format!("Capa {service} A"),
                "geometryType": "esriGeometryPolygon",
                "defaultVisibility": true
            },
            {
                "id": 1,
                "name": format!("Capa {service} B"),
                "geometryType": "esriGeometryPolygon",
                "defaultVisibility": true
            }
        ]
    })
    .to_string()
}

#[test]
fn arcgis_one_service_failure_is_partial_without_cache() {
    let dir = temp_dir("arcgis-one-fail");
    let server = MockServer::start(|line: &str| {
        let service = service_in_request(line);
        if service == "Exclusive_Restriction" {
            Reply::status(500, "caido")
        } else {
            Reply::ok(arcgis_named_service_json("Capa", service, 1))
        }
    });
    let client = ArcgisClient::with_config(&dir, Some(&server.url()), Duration::from_secs(1))
        .expect("cliente");
    let outcome = client.fetch_catalog_with_status(true);
    assert_eq!(outcome.state, CatalogState::LivePartial);
    assert_eq!(outcome.source, CatalogSource::Live);
    assert!(!outcome.complete);
    assert_eq!(outcome.failed_services, 1);
    assert_eq!(outcome.cached_services, 0);
    assert_eq!(outcome.layers.len(), 3);
    assert!(
        outcome
            .layers
            .iter()
            .all(|layer| layer.service_id != "Exclusive_Restriction")
    );
    assert_eq!(
        outcome
            .services
            .iter()
            .filter(|status| status.origin == ServiceOrigin::Unavailable)
            .count(),
        1
    );
    assert_eq!(
        outcome
            .services
            .iter()
            .filter(|status| status.origin == ServiceOrigin::Live)
            .count(),
        3
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn arcgis_several_services_fail_then_partial_cache_is_recovered_after_restart() {
    let dir = temp_dir("arcgis-several-fail");
    let first_server = MockServer::start(|line: &str| {
        let service = service_in_request(line);
        if service == "General_Base" || service == "Celda" {
            Reply::status(500, "caido")
        } else {
            Reply::ok(arcgis_named_service_json("Capa", service, 1))
        }
    });
    let first = ArcgisClient::with_config(&dir, Some(&first_server.url()), Duration::from_secs(1))
        .expect("cliente");
    let partial = first.fetch_catalog_with_status(true);
    assert_eq!(partial.state, CatalogState::LivePartial);
    assert_eq!(partial.failed_services, 2);
    assert_eq!(partial.cached_services, 0);
    assert_eq!(partial.layers.len(), 2);
    assert!(!partial.complete);

    let down = MockServer::start(|_line: &str| Reply::status(500, "caido"));
    let restarted = ArcgisClient::with_config(&dir, Some(&down.url()), Duration::from_secs(1))
        .expect("cliente");
    let recovered = restarted.fetch_catalog_with_status(true);
    assert_eq!(recovered.state, CatalogState::CachePartial);
    assert_eq!(recovered.source, CatalogSource::Cache);
    assert!(!recovered.complete);
    assert_eq!(recovered.failed_services, 4);
    assert_eq!(recovered.cached_services, 2);
    assert_eq!(recovered.layers.len(), 2);
    assert_eq!(
        recovered
            .services
            .iter()
            .filter(|status| status.origin == ServiceOrigin::Unavailable)
            .count(),
        2
    );
    assert_eq!(
        recovered
            .services
            .iter()
            .filter(|status| status.origin == ServiceOrigin::Cache)
            .count(),
        2
    );
    assert_eq!(
        recovered
            .layers
            .iter()
            .map(|layer| layer.synced_at.as_str())
            .collect::<Vec<_>>(),
        partial
            .layers
            .iter()
            .map(|layer| layer.synced_at.as_str())
            .collect::<Vec<_>>()
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn arcgis_partial_query_preserves_complete_cache_and_dates_then_total_outage_recovers() {
    let dir = temp_dir("arcgis-partial-preserves");
    let first_server = MockServer::start(|line: &str| {
        let service = service_in_request(line);
        Reply::ok(arcgis_named_service_json("Capa", service, 1))
    });
    let first = ArcgisClient::with_config(&dir, Some(&first_server.url()), Duration::from_secs(1))
        .expect("cliente");
    let complete = first.fetch_catalog_with_status(true);
    assert_eq!(complete.state, CatalogState::LiveComplete);
    assert_eq!(complete.layers.len(), 4);

    let mut raw = read_cache_json(&dir);
    let original_saved_at = "2020-01-02T03:04:05Z";
    let original_complete_at = "2020-01-01T00:00:00Z";
    let old_date = "2019-12-31T10:00:00Z";
    raw["saved_at"] = json!(original_saved_at);
    raw["last_complete_at"] = json!(original_complete_at);
    raw["services"]["General_Base"]["saved_at"] = json!(old_date);
    for layer in raw["services"]["General_Base"]["layers"]
        .as_array_mut()
        .expect("layers")
    {
        layer["synced_at"] = json!(old_date);
    }
    for layer in raw["layers"].as_array_mut().expect("layers") {
        if layer["service_id"] == "General_Base" {
            layer["synced_at"] = json!(old_date);
        }
    }
    write_cache_json(&dir, &raw);

    let partial_server = MockServer::start(|line: &str| {
        let service = service_in_request(line);
        if service == "General_Base" {
            Reply::status(500, "caido")
        } else {
            Reply::ok(arcgis_named_service_json("Nueva", service, 2))
        }
    });
    let second =
        ArcgisClient::with_config(&dir, Some(&partial_server.url()), Duration::from_secs(1))
            .expect("cliente");
    let partial = second.fetch_catalog_with_status(true);
    assert_eq!(partial.state, CatalogState::LivePartial);
    assert_eq!(partial.source, CatalogSource::Live);
    assert!(!partial.complete);
    assert_eq!(partial.failed_services, 1);
    assert_eq!(partial.cached_services, 1);
    assert_eq!(partial.layers.len(), 4);
    assert_eq!(partial.saved_at.as_deref(), Some(original_saved_at));
    assert_eq!(
        partial.last_complete_at.as_deref(),
        Some(original_complete_at)
    );
    let preserved = partial
        .layers
        .iter()
        .find(|layer| layer.service_id == "General_Base")
        .expect("capa en caché");
    assert_eq!(preserved.name, "Capa General_Base");
    assert_eq!(preserved.layer_id, 1);
    assert_eq!(preserved.synced_at, old_date);
    assert!(
        partial
            .layers
            .iter()
            .filter(|layer| layer.service_id != "General_Base")
            .all(|layer| layer.name.starts_with("Nueva") && layer.layer_id == 2)
    );
    assert_eq!(
        partial
            .services
            .iter()
            .find(|status| status.service_id == "General_Base")
            .and_then(|status| status.updated_at.as_deref()),
        Some(old_date)
    );

    let after_partial = read_cache_json(&dir);
    assert_eq!(after_partial["saved_at"].as_str(), Some(original_saved_at));
    assert_eq!(
        after_partial["last_complete_at"].as_str(),
        Some(original_complete_at)
    );
    assert_eq!(
        after_partial["services"]["General_Base"]["saved_at"].as_str(),
        Some(old_date)
    );
    assert_eq!(
        after_partial["services"]["General_Base"]["layers"][0]["synced_at"].as_str(),
        Some(old_date)
    );

    let memory_outage = second.fetch_catalog_with_status(false);
    assert_eq!(memory_outage.state, CatalogState::CachePartial);
    assert_eq!(memory_outage.source, CatalogSource::Cache);
    assert!(!memory_outage.complete);
    assert_eq!(memory_outage.saved_at.as_deref(), Some(original_saved_at));
    assert_eq!(
        memory_outage.last_complete_at.as_deref(),
        Some(original_complete_at)
    );
    assert_eq!(memory_outage.layers.len(), 4);
    let memory_general = memory_outage
        .services
        .iter()
        .find(|status| status.service_id == "General_Base")
        .expect("General_Base en memoria");
    assert_eq!(memory_general.origin, ServiceOrigin::Cache);
    assert_eq!(memory_general.updated_at.as_deref(), Some(old_date));
    for status in memory_outage
        .services
        .iter()
        .filter(|status| status.service_id != "General_Base")
    {
        let live_status = partial
            .services
            .iter()
            .find(|live| live.service_id == status.service_id)
            .expect("servicio en parcial");
        assert_eq!(status.origin, ServiceOrigin::Cache);
        assert_eq!(status.updated_at, live_status.updated_at);
        assert_ne!(status.updated_at.as_deref(), Some(original_saved_at));
    }

    let down = MockServer::start(|_line: &str| Reply::status(500, "caido"));
    let restarted = ArcgisClient::with_config(&dir, Some(&down.url()), Duration::from_secs(1))
        .expect("cliente");
    let outage = restarted.fetch_catalog_with_status(true);
    assert_eq!(outage.state, CatalogState::CacheComplete);
    assert_eq!(outage.source, CatalogSource::Cache);
    assert!(!outage.complete);
    assert_eq!(outage.failed_services, 4);
    assert_eq!(outage.cached_services, 4);
    assert_eq!(outage.layers.len(), 4);
    assert_eq!(outage.saved_at.as_deref(), Some(original_saved_at));
    assert_eq!(
        outage.last_complete_at.as_deref(),
        Some(original_complete_at)
    );
    let cached_general = outage
        .layers
        .iter()
        .find(|layer| layer.service_id == "General_Base")
        .expect("General_Base en caché");
    assert_eq!(cached_general.synced_at, old_date);
    assert_eq!(cached_general.name, "Capa General_Base");
    assert!(
        outage
            .layers
            .iter()
            .filter(|layer| layer.service_id == "Cuadricula")
            .all(|layer| layer.name == "Nueva Cuadricula")
    );
    assert_eq!(
        outage
            .services
            .iter()
            .find(|status| status.service_id == "General_Base")
            .and_then(|status| status.updated_at.as_deref()),
        Some(old_date)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn arcgis_combine_does_not_duplicate_layers() {
    let dir = temp_dir("arcgis-dedup");
    let server = MockServer::start(|line: &str| {
        Reply::ok(arcgis_duplicate_service_json(service_in_request(line)))
    });
    let client = ArcgisClient::with_config(&dir, Some(&server.url()), Duration::from_secs(1))
        .expect("cliente");
    let complete = client.fetch_catalog_with_status(true);
    assert_eq!(complete.state, CatalogState::LiveComplete);
    assert_eq!(complete.layers.len(), 4);
    let unique: std::collections::BTreeSet<_> = complete
        .layers
        .iter()
        .map(|layer| (layer.service_id.clone(), layer.layer_id))
        .collect();
    assert_eq!(unique.len(), complete.layers.len());

    let mut raw = read_cache_json(&dir);
    let duplicate = raw["services"]["General_Base"]["layers"][0].clone();
    raw["services"]["General_Base"]["layers"]
        .as_array_mut()
        .expect("layers")
        .push(duplicate.clone());
    raw["layers"]
        .as_array_mut()
        .expect("layers")
        .push(duplicate);
    write_cache_json(&dir, &raw);

    let partial_server = MockServer::start(|line: &str| {
        let service = service_in_request(line);
        if service == "General_Base" {
            Reply::status(500, "caido")
        } else {
            Reply::ok(arcgis_named_service_json("Nueva", service, 2))
        }
    });
    let second =
        ArcgisClient::with_config(&dir, Some(&partial_server.url()), Duration::from_secs(1))
            .expect("cliente");
    let partial = second.fetch_catalog_with_status(true);
    assert_eq!(partial.state, CatalogState::LivePartial);
    assert_eq!(partial.layers.len(), 4);
    let unique: std::collections::BTreeSet<_> = partial
        .layers
        .iter()
        .map(|layer| (layer.service_id.clone(), layer.layer_id))
        .collect();
    assert_eq!(unique.len(), partial.layers.len());
    assert_eq!(
        partial
            .services
            .iter()
            .find(|status| status.service_id == "General_Base")
            .map(|status| status.layer_count),
        Some(1)
    );

    let down = MockServer::start(|_line: &str| Reply::status(500, "caido"));
    let restarted = ArcgisClient::with_config(&dir, Some(&down.url()), Duration::from_secs(1))
        .expect("cliente");
    let recovered = restarted.fetch_catalog_with_status(true);
    assert_eq!(recovered.state, CatalogState::CacheComplete);
    assert_eq!(recovered.layers.len(), 4);
    let unique: std::collections::BTreeSet<_> = recovered
        .layers
        .iter()
        .map(|layer| (layer.service_id.clone(), layer.layer_id))
        .collect();
    assert_eq!(unique.len(), recovered.layers.len());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn arcgis_legacy_cache_is_normalized_and_preserves_dates_after_restart() {
    let dir = temp_dir("arcgis-legacy");
    let server = MockServer::start(|line: &str| {
        Reply::ok(arcgis_named_service_json(
            "Capa",
            service_in_request(line),
            1,
        ))
    });
    let client = ArcgisClient::with_config(&dir, Some(&server.url()), Duration::from_secs(1))
        .expect("cliente");
    let complete = client.fetch_catalog_with_status(true);
    assert_eq!(complete.state, CatalogState::LiveComplete);

    let mut raw = read_cache_json(&dir);
    let old_saved_at = "2019-05-05T00:00:00Z";
    let old_layer_date = "2019-05-04T12:30:00Z";
    raw["saved_at"] = json!(old_saved_at);
    raw.as_object_mut().expect("objeto").remove("services");
    raw.as_object_mut()
        .expect("objeto")
        .remove("last_complete_at");
    for layer in raw["layers"].as_array_mut().expect("layers") {
        layer["synced_at"] = json!(old_layer_date);
    }
    write_cache_json(&dir, &raw);

    let down = MockServer::start(|_line: &str| Reply::status(500, "caido"));
    let restarted = ArcgisClient::with_config(&dir, Some(&down.url()), Duration::from_secs(1))
        .expect("cliente");
    let recovered = restarted.fetch_catalog_with_status(true);
    assert_eq!(recovered.state, CatalogState::CacheComplete);
    assert_eq!(recovered.source, CatalogSource::Cache);
    assert_eq!(recovered.layers.len(), 4);
    assert_eq!(recovered.saved_at.as_deref(), Some(old_saved_at));
    assert_eq!(recovered.cached_services, 4);
    assert!(
        recovered
            .layers
            .iter()
            .all(|layer| layer.synced_at == old_layer_date)
    );
    assert!(recovered.services.iter().all(|status| {
        status.origin == ServiceOrigin::Cache
            && status.updated_at.as_deref() == Some(old_layer_date)
    }));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn arcgis_memory_cache_is_reported_as_cache_not_fresh_complete() {
    let dir = temp_dir("arcgis-memory");
    let hits = Arc::new(AtomicUsize::new(0));
    let counter = hits.clone();
    let server = MockServer::start(move |line: &str| {
        counter.fetch_add(1, Ordering::Relaxed);
        Reply::ok(arcgis_named_service_json(
            "Capa",
            service_in_request(line),
            1,
        ))
    });
    let client = ArcgisClient::with_config(&dir, Some(&server.url()), Duration::from_secs(1))
        .expect("cliente");
    let first = client.fetch_catalog_with_status(true);
    assert_eq!(first.state, CatalogState::LiveComplete);
    assert_eq!(first.source, CatalogSource::Live);
    assert!(first.complete);
    let requests_after_live = hits.load(Ordering::Relaxed);
    assert_eq!(requests_after_live, 4);

    let second = client.fetch_catalog_with_status(false);
    assert_eq!(hits.load(Ordering::Relaxed), requests_after_live);
    assert_eq!(second.state, CatalogState::CacheComplete);
    assert_eq!(second.source, CatalogSource::Cache);
    assert!(!second.complete);
    assert_eq!(second.saved_at, first.saved_at);
    assert_eq!(second.last_complete_at, first.last_complete_at);
    assert_eq!(second.layers.len(), first.layers.len());
    assert!(
        second
            .layers
            .iter()
            .zip(&first.layers)
            .all(|(cached, live)| cached.synced_at == live.synced_at && cached.name == live.name)
    );
    assert!(
        second
            .services
            .iter()
            .all(|status| status.origin == ServiceOrigin::Cache)
    );
    assert_eq!(second.services.len(), first.services.len());
    for status in &second.services {
        let live = first
            .services
            .iter()
            .find(|item| item.service_id == status.service_id)
            .expect("servicio en vivo");
        assert_eq!(status.updated_at, live.updated_at);
        assert_eq!(status.updated_at, first.saved_at);
    }
    assert_eq!(read_cache_json(&dir)["saved_at"], json!(first.saved_at));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn arcgis_memory_cache_after_partial_keeps_real_catalog_and_per_service_dates() {
    let dir = temp_dir("arcgis-memory-partial");
    let live_server = MockServer::start(|line: &str| {
        Reply::ok(arcgis_named_service_json(
            "Capa",
            service_in_request(line),
            1,
        ))
    });
    let first = ArcgisClient::with_config(&dir, Some(&live_server.url()), Duration::from_secs(1))
        .expect("cliente");
    let complete = first.fetch_catalog_with_status(true);
    assert_eq!(complete.state, CatalogState::LiveComplete);

    let catalog_date = "2020-01-02T03:04:05Z";
    let complete_date = "2020-01-01T00:00:00Z";
    let general_old_date = "2019-12-31T10:00:00Z";
    let mut raw = read_cache_json(&dir);
    raw["saved_at"] = json!(catalog_date);
    raw["last_complete_at"] = json!(complete_date);
    raw["services"]["General_Base"]["saved_at"] = json!(general_old_date);
    for layer in raw["services"]["General_Base"]["layers"]
        .as_array_mut()
        .expect("layers")
    {
        layer["synced_at"] = json!(general_old_date);
    }
    for layer in raw["layers"].as_array_mut().expect("layers") {
        if layer["service_id"] == "General_Base" {
            layer["synced_at"] = json!(general_old_date);
        }
    }
    write_cache_json(&dir, &raw);

    let partial_server = MockServer::start(|line: &str| {
        let service = service_in_request(line);
        if service == "General_Base" {
            Reply::status(500, "caido")
        } else {
            Reply::ok(arcgis_named_service_json("Nueva", service, 2))
        }
    });
    let client =
        ArcgisClient::with_config(&dir, Some(&partial_server.url()), Duration::from_secs(1))
            .expect("cliente");
    let partial = client.fetch_catalog_with_status(true);
    assert_eq!(partial.state, CatalogState::LivePartial);
    assert_eq!(partial.saved_at.as_deref(), Some(catalog_date));
    assert_eq!(partial.last_complete_at.as_deref(), Some(complete_date));

    let memory = client.fetch_catalog_with_status(false);
    assert_eq!(memory.state, CatalogState::CachePartial);
    assert_eq!(memory.source, CatalogSource::Cache);
    assert!(!memory.complete);
    assert_eq!(memory.failed_services, 1);
    assert_eq!(memory.cached_services, partial.cached_services);
    assert_eq!(memory.saved_at.as_deref(), Some(catalog_date));
    assert_eq!(memory.last_complete_at.as_deref(), Some(complete_date));
    assert_eq!(memory.services.len(), partial.services.len());
    for status in &memory.services {
        let expected = partial
            .services
            .iter()
            .find(|item| item.service_id == status.service_id)
            .expect("servicio en parcial");
        assert_eq!(status.origin, ServiceOrigin::Cache);
        assert_eq!(status.updated_at, expected.updated_at);
        assert_eq!(status.layer_count, expected.layer_count);
    }
    let general = memory
        .services
        .iter()
        .find(|status| status.service_id == "General_Base")
        .expect("General_Base");
    assert_eq!(general.updated_at.as_deref(), Some(general_old_date));
    assert!(
        memory
            .services
            .iter()
            .filter(|status| status.service_id != "General_Base")
            .all(|status| status.updated_at.as_deref() != Some(catalog_date))
    );
    let stored = read_cache_json(&dir);
    assert_eq!(stored["saved_at"].as_str(), Some(catalog_date));
    assert_eq!(stored["last_complete_at"].as_str(), Some(complete_date));
    assert_eq!(
        stored["services"]["General_Base"]["saved_at"].as_str(),
        Some(general_old_date)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn arcgis_memory_cache_partial_without_previous_cache_keeps_partial_saved_at() {
    let dir = temp_dir("arcgis-memory-partial-only");
    let server = MockServer::start(|line: &str| {
        let service = service_in_request(line);
        if service == "Exclusive_Restriction" {
            Reply::status(500, "caido")
        } else {
            Reply::ok(arcgis_named_service_json("Capa", service, 1))
        }
    });
    let client = ArcgisClient::with_config(&dir, Some(&server.url()), Duration::from_secs(1))
        .expect("cliente");
    let partial = client.fetch_catalog_with_status(true);
    assert_eq!(partial.state, CatalogState::LivePartial);
    assert!(!partial.complete);
    let saved_at = partial.saved_at.clone().expect("saved_at parcial");
    assert!(!saved_at.is_empty());
    assert!(partial.last_complete_at.is_none());
    let stored = read_cache_json(&dir);
    assert_eq!(stored["saved_at"].as_str(), Some(saved_at.as_str()));
    assert!(stored["last_complete_at"].is_null());

    let memory = client.fetch_catalog_with_status(false);
    assert_eq!(memory.state, CatalogState::CachePartial);
    assert_eq!(memory.source, CatalogSource::Cache);
    assert!(!memory.complete);
    assert_eq!(memory.saved_at.as_deref(), Some(saved_at.as_str()));
    assert!(memory.last_complete_at.is_none());
    assert_eq!(memory.layers.len(), 3);
    for status in &memory.services {
        if status.service_id == "Exclusive_Restriction" {
            assert_eq!(status.origin, ServiceOrigin::Unavailable);
            assert!(status.updated_at.is_none());
        } else {
            assert_eq!(status.origin, ServiceOrigin::Cache);
            assert_eq!(status.updated_at.as_deref(), Some(saved_at.as_str()));
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}
