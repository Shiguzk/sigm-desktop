use walkers::{
    TileId,
    sources::{Attribution, TileSource},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BasemapId {
    EsriImagery,
    EsriHybrid,
    EsriStreet,
    Osm,
    CartoLight,
    CartoVoyager,
    Topo,
    OpenTopoMap,
    EsriTerrain,
    EsriNatGeo,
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

pub const BASEMAPS: [BasemapDef; 11] = [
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
        id: BasemapId::EsriStreet,
        name: "Calles (Esri)",
        hint: "Esri World Street Map · vial y POI",
        attribution: "Esri, HERE, Garmin, © OpenStreetMap contributors",
        tiles: &[
            "https://services.arcgisonline.com/ArcGIS/rest/services/World_Street_Map/MapServer/tile/{z}/{y}/{x}",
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
        id: BasemapId::CartoLight,
        name: "Claro",
        hint: "CARTO Positron · minimalista",
        attribution: "© CARTO, © OpenStreetMap contributors",
        tiles: &[
            "https://a.basemaps.cartocdn.com/light_all/{z}/{x}/{y}.png",
            "https://b.basemaps.cartocdn.com/light_all/{z}/{x}/{y}.png",
            "https://c.basemaps.cartocdn.com/light_all/{z}/{x}/{y}.png",
        ],
        max_zoom: 20,
        tile_size: 256,
    },
    BasemapDef {
        id: BasemapId::CartoVoyager,
        name: "Voyager",
        hint: "CARTO Voyager · calles y POI",
        attribution: "© CARTO, © OpenStreetMap contributors",
        tiles: &[
            "https://a.basemaps.cartocdn.com/rastertiles/voyager/{z}/{x}/{y}.png",
            "https://b.basemaps.cartocdn.com/rastertiles/voyager/{z}/{x}/{y}.png",
            "https://c.basemaps.cartocdn.com/rastertiles/voyager/{z}/{x}/{y}.png",
        ],
        max_zoom: 20,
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
        id: BasemapId::OpenTopoMap,
        name: "OpenTopoMap",
        hint: "Topográfico abierto · curvas y senderos",
        attribution: "Map data © OpenStreetMap contributors, SRTM · estilo © OpenTopoMap (CC-BY-SA)",
        tiles: &["https://{s}.tile.opentopomap.org/{z}/{x}/{y}.png"],
        max_zoom: 17,
        tile_size: 256,
    },
    BasemapDef {
        id: BasemapId::EsriTerrain,
        name: "Relieve",
        hint: "Esri World Terrain · base física",
        attribution: "Esri, USGS, NOAA, NASA, NGA",
        tiles: &[
            "https://services.arcgisonline.com/ArcGIS/rest/services/World_Terrain_Base/MapServer/tile/{z}/{y}/{x}",
        ],
        max_zoom: 13,
        tile_size: 256,
    },
    BasemapDef {
        id: BasemapId::EsriNatGeo,
        name: "NatGeo",
        hint: "Esri NatGeo · estilo National Geographic",
        attribution: "National Geographic, Esri, Garmin, HERE, USGS, NASA, NOAA",
        tiles: &[
            "https://services.arcgisonline.com/ArcGIS/rest/services/NatGeo_World_Map/MapServer/tile/{z}/{y}/{x}",
        ],
        max_zoom: 16,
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
            .unwrap_or(&BASEMAPS[0])
    }

    pub fn label(self) -> &'static str {
        self.def().name
    }

    pub fn slug(self) -> &'static str {
        match self {
            BasemapId::EsriImagery => "esri-imagery",
            BasemapId::EsriHybrid => "esri-hybrid",
            BasemapId::EsriStreet => "esri-street",
            BasemapId::Osm => "osm",
            BasemapId::CartoLight => "carto-light",
            BasemapId::CartoVoyager => "carto-voyager",
            BasemapId::Topo => "topo",
            BasemapId::OpenTopoMap => "opentopomap",
            BasemapId::EsriTerrain => "esri-terrain",
            BasemapId::EsriNatGeo => "esri-natgeo",
            BasemapId::Dark => "dark",
        }
    }

    pub fn from_slug(slug: &str) -> Option<Self> {
        let canonical = match slug {
            "google-satellite" => "esri-imagery",
            "google-hybrid" => "esri-hybrid",
            "google-streets" => "esri-street",
            other => other,
        };
        BASEMAPS
            .iter()
            .map(|def| def.id)
            .find(|id| id.slug() == canonical)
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
        let tile_index = tile.x as usize + tile.y as usize;
        let index = tile_index % self.def.tiles.len();
        let subdomain = ["a", "b", "c"][tile_index % 3];
        self.def.tiles[index]
            .replace("{z}", &tile.zoom.to_string())
            .replace("{x}", &tile.x.to_string())
            .replace("{y}", &tile.y.to_string())
            .replace("{s}", subdomain)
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
        let tile_index = tile.x as usize + tile.y as usize;
        let index = tile_index % self.tiles.len();
        let subdomain = ["a", "b", "c"][tile_index % 3];
        self.tiles[index]
            .replace("{z}", &tile.zoom.to_string())
            .replace("{x}", &tile.x.to_string())
            .replace("{y}", &tile.y.to_string())
            .replace("{s}", subdomain)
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
    use std::collections::HashSet;

    #[test]
    fn basemaps_have_varied_unique_definitions() {
        let count = BASEMAPS.len();
        assert!(
            count >= 10,
            "se esperaban al menos 10 mapas base, hay {count}"
        );

        let ids: HashSet<u8> = BASEMAPS.iter().map(|def| def.id as u8).collect();
        assert_eq!(ids.len(), count, "hay ids de mapa base duplicados");

        let slugs: HashSet<&str> = BASEMAPS.iter().map(|def| def.id.slug()).collect();
        assert_eq!(slugs.len(), count, "hay slugs de mapa base duplicados");

        for def in &BASEMAPS {
            assert!(
                !def.attribution.trim().is_empty(),
                "{} no tiene atribución",
                def.name
            );
            assert!(def.max_zoom > 0, "{} no define max_zoom", def.name);
            assert!(!def.tiles.is_empty(), "{} no define teselas", def.name);
            for tile in def.tiles {
                assert!(
                    tile.starts_with("https://"),
                    "{} usa una URL sin https: {tile}",
                    def.name
                );
                assert!(
                    !tile.to_ascii_lowercase().contains("google"),
                    "{} aún usa Google: {tile}",
                    def.name
                );
                assert!(tile.contains("{z}"), "{} sin {{z}}: {tile}", def.name);
                assert!(
                    tile.contains("{x}") && tile.contains("{y}"),
                    "{} sin {{x}}/{{y}}: {tile}",
                    def.name
                );
            }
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
    fn new_basemaps_generate_expected_urls() {
        assert_eq!(
            source(BasemapId::EsriStreet).tile_url(TileId {
                x: 3,
                y: 5,
                zoom: 7,
            }),
            "https://services.arcgisonline.com/ArcGIS/rest/services/World_Street_Map/MapServer/tile/7/5/3"
        );
        assert_eq!(
            source(BasemapId::CartoLight).tile_url(TileId {
                x: 3,
                y: 5,
                zoom: 7,
            }),
            "https://c.basemaps.cartocdn.com/light_all/7/3/5.png"
        );
        assert_eq!(
            source(BasemapId::CartoVoyager).tile_url(TileId {
                x: 3,
                y: 5,
                zoom: 7,
            }),
            "https://c.basemaps.cartocdn.com/rastertiles/voyager/7/3/5.png"
        );
        assert_eq!(
            source(BasemapId::EsriNatGeo).tile_url(TileId {
                x: 3,
                y: 5,
                zoom: 7,
            }),
            "https://services.arcgisonline.com/ArcGIS/rest/services/NatGeo_World_Map/MapServer/tile/7/5/3"
        );
        assert_eq!(
            source(BasemapId::EsriTerrain).tile_url(TileId {
                x: 3,
                y: 5,
                zoom: 7,
            }),
            "https://services.arcgisonline.com/ArcGIS/rest/services/World_Terrain_Base/MapServer/tile/7/5/3"
        );
    }

    #[test]
    fn open_topo_map_replaces_subdomain() {
        let source = source(BasemapId::OpenTopoMap);
        assert_eq!(
            source.tile_url(TileId {
                x: 0,
                y: 0,
                zoom: 5,
            }),
            "https://a.tile.opentopomap.org/5/0/0.png"
        );
        assert_eq!(
            source.tile_url(TileId {
                x: 1,
                y: 0,
                zoom: 5,
            }),
            "https://b.tile.opentopomap.org/5/1/0.png"
        );
        assert_eq!(
            source.tile_url(TileId {
                x: 1,
                y: 1,
                zoom: 5,
            }),
            "https://c.tile.opentopomap.org/5/1/1.png"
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

    #[test]
    fn legacy_google_slugs_map_to_esri_equivalents() {
        assert_eq!(
            BasemapId::from_slug("google-satellite"),
            Some(BasemapId::EsriImagery)
        );
        assert_eq!(
            BasemapId::from_slug("google-hybrid"),
            Some(BasemapId::EsriHybrid)
        );
        assert_eq!(
            BasemapId::from_slug("google-streets"),
            Some(BasemapId::EsriStreet)
        );
    }
}
