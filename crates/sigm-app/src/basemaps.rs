use walkers::{
    TileId,
    sources::{Attribution, TileSource},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BasemapId {
    GoogleSatellite,
    GoogleHybrid,
    GoogleStreets,
    EsriImagery,
    EsriHybrid,
    Osm,
    Topo,
    Dark,
}

pub struct BasemapDef {
    pub id: BasemapId,
    pub name: &'static str,
    pub hint: &'static str,
    pub attribution: &'static str,
    pub tiles: &'static [&'static str],
    pub max_zoom: u8,
    pub tile_size: u32,
}

pub const ESRI_REFERENCE_TILES: &[&str] = &[
    "https://services.arcgisonline.com/ArcGIS/rest/services/Reference/World_Boundaries_and_Places/MapServer/tile/{z}/{y}/{x}",
];

pub const BASEMAPS: [BasemapDef; 8] = [
    BasemapDef {
        id: BasemapId::GoogleSatellite,
        name: "Satélite HD",
        hint: "Google · hasta 1 m/píxel",
        attribution: "Imágenes © Google",
        tiles: &[
            "https://mt0.google.com/vt/lyrs=s&x={x}&y={y}&z={z}",
            "https://mt1.google.com/vt/lyrs=s&x={x}&y={y}&z={z}",
            "https://mt2.google.com/vt/lyrs=s&x={x}&y={y}&z={z}",
            "https://mt3.google.com/vt/lyrs=s&x={x}&y={y}&z={z}",
        ],
        max_zoom: 21,
        tile_size: 256,
    },
    BasemapDef {
        id: BasemapId::GoogleHybrid,
        name: "Satélite + vías",
        hint: "Google · imágenes con etiquetas",
        attribution: "Imágenes © Google",
        tiles: &[
            "https://mt0.google.com/vt/lyrs=y&x={x}&y={y}&z={z}",
            "https://mt1.google.com/vt/lyrs=y&x={x}&y={y}&z={z}",
            "https://mt2.google.com/vt/lyrs=y&x={x}&y={y}&z={z}",
            "https://mt3.google.com/vt/lyrs=y&x={x}&y={y}&z={z}",
        ],
        max_zoom: 21,
        tile_size: 256,
    },
    BasemapDef {
        id: BasemapId::GoogleStreets,
        name: "Calles (Google)",
        hint: "Google · vial y POI detallados",
        attribution: "Datos de mapa © Google",
        tiles: &[
            "https://mt0.google.com/vt/lyrs=m&x={x}&y={y}&z={z}",
            "https://mt1.google.com/vt/lyrs=m&x={x}&y={y}&z={z}",
            "https://mt2.google.com/vt/lyrs=m&x={x}&y={y}&z={z}",
            "https://mt3.google.com/vt/lyrs=m&x={x}&y={y}&z={z}",
        ],
        max_zoom: 21,
        tile_size: 256,
    },
    BasemapDef {
        id: BasemapId::EsriImagery,
        name: "Satélite detallado",
        hint: "Esri World Imagery · 0,3 m/zona",
        attribution: "Esri, Maxar, Earthstar Geographics",
        tiles: &[
            "https://services.arcgisonline.com/ArcGIS/rest/services/World_Imagery/MapServer/tile/{z}/{y}/{x}",
        ],
        max_zoom: 19,
        tile_size: 256,
    },
    BasemapDef {
        id: BasemapId::EsriHybrid,
        name: "Satélite + límites",
        hint: "Esri Imagery + referencias",
        attribution: "Esri, Maxar, Earthstar Geographics",
        tiles: &[
            "https://services.arcgisonline.com/ArcGIS/rest/services/World_Imagery/MapServer/tile/{z}/{y}/{x}",
        ],
        max_zoom: 19,
        tile_size: 256,
    },
    BasemapDef {
        id: BasemapId::Osm,
        name: "OpenStreetMap",
        hint: "Colaborativo y actualizado",
        attribution: "© OpenStreetMap contributors",
        tiles: &["https://tile.openstreetmap.org/{z}/{x}/{y}.png"],
        max_zoom: 19,
        tile_size: 256,
    },
    BasemapDef {
        id: BasemapId::Topo,
        name: "Topográfico",
        hint: "Esri World Topo · relieve",
        attribution: "Esri, HERE, Garmin, FAO, NOAA, USGS",
        tiles: &[
            "https://services.arcgisonline.com/ArcGIS/rest/services/World_Topo_Map/MapServer/tile/{z}/{y}/{x}",
        ],
        max_zoom: 18,
        tile_size: 256,
    },
    BasemapDef {
        id: BasemapId::Dark,
        name: "Oscuro",
        hint: "CARTO Dark Matter · contraste",
        attribution: "© CARTO, © OpenStreetMap contributors",
        tiles: &[
            "https://a.basemaps.cartocdn.com/dark_all/{z}/{x}/{y}.png",
            "https://b.basemaps.cartocdn.com/dark_all/{z}/{x}/{y}.png",
            "https://c.basemaps.cartocdn.com/dark_all/{z}/{x}/{y}.png",
        ],
        max_zoom: 20,
        tile_size: 256,
    },
];

impl BasemapId {
    pub fn def(self) -> &'static BasemapDef {
        BASEMAPS
            .iter()
            .find(|def| def.id == self)
            .expect("basemap definido")
    }

    pub fn label(self) -> &'static str {
        self.def().name
    }

    pub fn slug(self) -> &'static str {
        match self {
            BasemapId::GoogleSatellite => "google-satellite",
            BasemapId::GoogleHybrid => "google-hybrid",
            BasemapId::GoogleStreets => "google-streets",
            BasemapId::EsriImagery => "esri-imagery",
            BasemapId::EsriHybrid => "esri-hybrid",
            BasemapId::Osm => "osm",
            BasemapId::Topo => "topo",
            BasemapId::Dark => "dark",
        }
    }

    pub fn from_slug(slug: &str) -> Option<Self> {
        BASEMAPS
            .iter()
            .map(|def| def.id)
            .find(|id| id.slug() == slug)
    }
}

pub fn source(id: BasemapId) -> XyzSource {
    XyzSource { def: id.def() }
}

pub struct XyzSource {
    def: &'static BasemapDef,
}

impl TileSource for XyzSource {
    fn tile_url(&self, tile: TileId) -> String {
        let index = (tile.x as usize + tile.y as usize) % self.def.tiles.len();
        self.def.tiles[index]
            .replace("{z}", &tile.zoom.to_string())
            .replace("{x}", &tile.x.to_string())
            .replace("{y}", &tile.y.to_string())
            .replace("{s}", ["a", "b", "c"][index % 3])
    }

    fn attribution(&self) -> Attribution {
        Attribution {
            text: self.def.attribution,
            url: "",
            logo_light: None,
            logo_dark: None,
        }
    }

    fn tile_size(&self) -> u32 {
        self.def.tile_size
    }

    fn max_zoom(&self) -> u8 {
        self.def.max_zoom
    }
}

pub fn esri_reference_source() -> XyzSource {
    static DEF: BasemapDef = BasemapDef {
        id: BasemapId::EsriHybrid,
        name: "Referencias Esri",
        hint: "",
        attribution: "Esri, HERE, Garmin",
        tiles: ESRI_REFERENCE_TILES,
        max_zoom: 19,
        tile_size: 256,
    };
    XyzSource { def: &DEF }
}

/// Fuente con plantillas dinámicas (Wayback, PMTiles remotos, etc.).
pub struct TemplateSource {
    pub tiles: Vec<String>,
    pub attribution: &'static str,
    pub max_zoom: u8,
}

impl TemplateSource {
    pub fn single(tile_url: impl Into<String>) -> Self {
        Self {
            tiles: vec![tile_url.into()],
            attribution: "Esri, Maxar, Earthstar Geographics",
            max_zoom: 19,
        }
    }
}

impl TileSource for TemplateSource {
    fn tile_url(&self, tile: TileId) -> String {
        if self.tiles.is_empty() {
            return String::new();
        }
        let index = (tile.x as usize + tile.y as usize) % self.tiles.len();
        self.tiles[index]
            .replace("{z}", &tile.zoom.to_string())
            .replace("{x}", &tile.x.to_string())
            .replace("{y}", &tile.y.to_string())
            .replace("{s}", ["a", "b", "c"][index % 3])
    }

    fn attribution(&self) -> Attribution {
        Attribution {
            text: self.attribution,
            url: "",
            logo_light: None,
            logo_dark: None,
        }
    }

    fn tile_size(&self) -> u32 {
        256
    }

    fn max_zoom(&self) -> u8 {
        self.max_zoom
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn basemaps_have_unique_ids_and_templates() {
        let mut ids: Vec<BasemapId> = BASEMAPS.iter().map(|def| def.id).collect();
        let count = ids.len();
        ids.sort_by_key(|id| *id as u8);
        ids.dedup();
        assert_eq!(ids.len(), count);
        assert_eq!(count, 8);
        for def in &BASEMAPS {
            assert!(def.tiles.iter().all(|t| t.contains("{z}")));
            assert!(
                def.tiles
                    .iter()
                    .all(|t| t.contains("{x}") && t.contains("{y}"))
            );
        }
    }

    #[test]
    fn tile_url_replaces_placeholders() {
        let url = source(BasemapId::EsriImagery).tile_url(TileId {
            x: 3,
            y: 5,
            zoom: 7,
        });
        assert_eq!(
            url,
            "https://services.arcgisonline.com/ArcGIS/rest/services/World_Imagery/MapServer/tile/7/5/3"
        );
    }

    #[test]
    fn template_source_replaces_wayback_placeholders() {
        let source = TemplateSource::single("https://a/{z}/{y}/{x}");
        assert_eq!(
            source.tile_url(TileId {
                x: 2,
                y: 4,
                zoom: 9
            }),
            "https://a/9/4/2"
        );
    }

    #[test]
    fn basemap_slugs_roundtrip() {
        for def in BASEMAPS.iter() {
            assert_eq!(BasemapId::from_slug(def.id.slug()), Some(def.id));
        }
        assert_eq!(BasemapId::from_slug("nope"), None);
    }
}
