use std::collections::HashMap;

use serde_json::Value;
use sigm_core::types::LayerStyle;

#[derive(Debug, Clone)]
pub struct ProjectFile {
    pub name: String,
    pub scene: Value,
}

/// Valida y normaliza un archivo de proyecto (escena JSON con `name` opcional).
pub fn parse_project_file(raw: &str) -> Result<ProjectFile, String> {
    let value: Value =
        serde_json::from_str(raw).map_err(|error| format!("JSON inválido: {error}"))?;
    let object = value
        .as_object()
        .ok_or("el proyecto debe ser un objeto JSON")?;
    let center = object
        .get("center")
        .and_then(Value::as_array)
        .ok_or("falta center [lat, lng]")?;
    let lat = center
        .first()
        .and_then(Value::as_f64)
        .ok_or("center[0] debe ser latitud numérica")?;
    let lng = center
        .get(1)
        .and_then(Value::as_f64)
        .ok_or("center[1] debe ser longitud numérica")?;
    if !lat.is_finite()
        || !lng.is_finite()
        || !(-90.0..=90.0).contains(&lat)
        || !(-180.0..=180.0).contains(&lng)
    {
        return Err("centro fuera de rango WGS84".into());
    }
    if center.len() != 2 {
        return Err("center debe tener exactamente [lat, lng]".into());
    }
    let zoom = object
        .get("zoom")
        .and_then(Value::as_f64)
        .ok_or("falta zoom numérico")?;
    if !zoom.is_finite() || !(0.0..=24.0).contains(&zoom) {
        return Err("zoom fuera de rango (0..24)".into());
    }
    if let Some(visible) = object.get("visible") {
        let list = visible
            .as_array()
            .ok_or("visible debe ser una lista de capas")?;
        if !list.iter().all(Value::is_string) {
            return Err("visible debe contener solo nombres de capa".into());
        }
    }
    if let Some(styles) = object.get("styles") {
        serde_json::from_value::<HashMap<String, LayerStyle>>(styles.clone())
            .map_err(|error| format!("styles inválido: {error}"))?;
    }
    if let Some(basemap) = object.get("basemap") {
        if !basemap.is_string() {
            return Err("basemap debe ser texto".into());
        }
    }
    let name = object
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or("Proyecto importado")
        .to_string();
    let mut scene = value;
    if let Some(map) = scene.as_object_mut() {
        map.remove("name");
    }
    Ok(ProjectFile { name, scene })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn example_project_file_is_valid() {
        let raw = include_str!("../../../examples/proyecto-ejemplo.json");
        let parsed = parse_project_file(raw).expect("ejemplo válido");
        assert!(parsed.name.contains("Ejemplo"));
        assert!(parsed.scene.get("name").is_none());
        assert_eq!(parsed.scene["basemap"], "osm");
        assert_eq!(parsed.scene["visible"][0], "titulo-vigente");
        let center = parsed.scene["center"].as_array().expect("center");
        assert_eq!(center.len(), 2);
        assert!((center[0].as_f64().unwrap_or_default() - 4.60971).abs() < 1e-6);
        assert!((parsed.scene["zoom"].as_f64().unwrap_or_default() - 10.2).abs() < 1e-6);
    }

    #[test]
    fn rejects_invalid_projects() {
        assert!(parse_project_file("no json").is_err());
        assert!(parse_project_file("[]").is_err());
        assert!(parse_project_file(r#"{"zoom":8}"#).is_err());
        assert!(parse_project_file(r#"{"center":[4.6,-74.0]}"#).is_err());
        assert!(parse_project_file(r#"{"center":["a",-74.0],"zoom":8}"#).is_err());
        assert!(parse_project_file(r#"{"center":[95.0,-74.0],"zoom":8}"#).is_err());
        assert!(parse_project_file(r#"{"center":[4.6,-74.0],"zoom":-1}"#).is_err());
        assert!(parse_project_file(r#"{"center":[4.6,-74.0],"zoom":8,"visible":"x"}"#).is_err());
        assert!(
            parse_project_file(
                r##"{"center":[4.6,-74.0],"zoom":8,"styles":{"x":{"color":"#fff"}}}"##
            )
            .is_err()
        );
    }
}
