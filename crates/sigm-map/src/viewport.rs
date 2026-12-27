use sigm_core::geodesy::{LatLng, resolution_at_zoom};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Viewport {
    pub center: LatLng,
    pub zoom: f64,
    pub width_px: f32,
    pub height_px: f32,
}

impl Default for Viewport {
    fn default() -> Self {
        Self {
            center: LatLng::new(4.65, -74.1),
            zoom: 6.0,
            width_px: 1280.0,
            height_px: 800.0,
        }
    }
}

impl Viewport {
    pub fn resolution_m_per_px(&self) -> f64 {
        resolution_at_zoom(self.zoom, self.center.lat)
    }

    pub fn bounds_pad_deg(&self) -> f64 {
        let span_x = self.width_px as f64 * self.resolution_m_per_px();
        let span_y = self.height_px as f64 * self.resolution_m_per_px();
        let lat_pad = span_y / 2.0 / 111_320.0;
        let lng_pad = span_x / 2.0 / (111_320.0 * self.center.lat.to_radians().cos().max(1e-6));
        lat_pad.max(lng_pad)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_viewport_is_colombia() {
        let vp = Viewport::default();
        assert!(vp.center.lat > 0.0 && vp.center.lat < 12.0);
        assert!(vp.center.lng < -66.0 && vp.center.lng > -79.0);
        assert!(vp.resolution_m_per_px() > 0.0);
    }

    #[test]
    fn padding_grows_when_zoomed_out() {
        let near = Viewport {
            zoom: 12.0,
            ..Viewport::default()
        };
        let far = Viewport {
            zoom: 4.0,
            ..Viewport::default()
        };
        assert!(far.bounds_pad_deg() > near.bounds_pad_deg());
    }
}
