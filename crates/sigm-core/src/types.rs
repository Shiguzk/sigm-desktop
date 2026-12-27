use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum CoordsFormat {
    #[default]
    #[serde(rename = "latlng-dec")]
    LatLngDec,
    #[serde(rename = "latlng-dms")]
    LatLngDms,
    #[serde(rename = "ctm12")]
    Ctm12,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ActiveTool {
    #[default]
    Pan,
    MeasureDistance,
    MeasureArea,
    DrawPoint,
    DrawLine,
    DrawPolygon,
    DrawText,
    CaptureCoords,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LayerStyle {
    pub color: String,
    pub opacity: f32,
    pub width: f32,
}

impl Default for LayerStyle {
    fn default() -> Self {
        Self {
            color: "#f59e0b".to_string(),
            opacity: 0.8,
            width: 2.0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToastMessage {
    pub text: String,
    pub tone: ToastTone,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ToastTone {
    #[default]
    Info,
    Success,
    Error,
}
