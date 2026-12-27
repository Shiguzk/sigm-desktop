//! Hoja de impresión: diseños de página, escalas gráficas y composición del PDF.

use crate::pdf::{Color, PdfPage};
use sigm_core::legal::LEGAL_NOTICE;

/// Ajusta texto a líneas usando ancho aproximado de Helvetica (0.5 * tamaño por carácter).
pub fn wrap_text(text: &str, size: f64, max_width: f64) -> Vec<String> {
    let max_chars = ((max_width / (size * 0.5)).floor() as usize).max(20);
    let mut lines: Vec<String> = Vec::new();
    let mut current = String::new();
    for word in text.split_whitespace() {
        let extra = if current.is_empty() { 0 } else { 1 };
        if !current.is_empty() && current.chars().count() + extra + word.chars().count() > max_chars
        {
            lines.push(std::mem::take(&mut current));
        }
        if !current.is_empty() {
            current.push(' ');
        }
        current.push_str(word);
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PrintLayout {
    Tabloid,
    Letter,
    A4,
    A3,
}

impl PrintLayout {
    pub fn all() -> [PrintLayout; 4] {
        [
            PrintLayout::Tabloid,
            PrintLayout::Letter,
            PrintLayout::A4,
            PrintLayout::A3,
        ]
    }

    pub fn name(self) -> &'static str {
        match self {
            PrintLayout::Tabloid => "11 × 17 in",
            PrintLayout::Letter => "Carta (8.5 × 11 in)",
            PrintLayout::A4 => "A4 (210 × 297 mm)",
            PrintLayout::A3 => "A3 (297 × 420 mm)",
        }
    }

    /// Tamaño en pulgadas sin rotar.
    pub fn size_in(self) -> (f64, f64) {
        match self {
            PrintLayout::Tabloid => (11.0, 17.0),
            PrintLayout::Letter => (8.5, 11.0),
            PrintLayout::A4 => (210.0 / 25.4, 297.0 / 25.4),
            PrintLayout::A3 => (297.0 / 25.4, 420.0 / 25.4),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Orientation {
    Portrait,
    Landscape,
}

pub fn page_size_in(layout: PrintLayout, orientation: Orientation) -> (f64, f64) {
    let (w, h) = layout.size_in();
    match orientation {
        Orientation::Portrait => (w, h),
        Orientation::Landscape => (h, w),
    }
}

pub const PRINT_SCALES: [u64; 33] = [
    500, 1000, 1500, 2000, 2500, 3000, 4000, 5000, 7500, 10000, 15000, 20000, 25000, 30000, 40000,
    50000, 75000, 100000, 150000, 200000, 250000, 300000, 400000, 500000, 750000, 1000000, 1500000,
    2000000, 3000000, 5000000, 7500000, 10000000, 12000000,
];

pub fn zoom_for_scale(scale: f64, lat: f64) -> f64 {
    let mpp0 = sigm_core::geodesy::METERS_PER_PIXEL_AT_ZOOM_0;
    let ppm = sigm_core::geodesy::PIXELS_PER_METER;
    ((mpp0 * lat.to_radians().cos() * ppm) / scale.max(1.0)).log2()
}

pub fn scale_for_zoom(zoom: f64, lat: f64) -> f64 {
    let mpp0 = sigm_core::geodesy::METERS_PER_PIXEL_AT_ZOOM_0;
    let ppm = sigm_core::geodesy::PIXELS_PER_METER;
    (mpp0 * lat.to_radians().cos() * ppm) / 2f64.powf(zoom)
}

pub fn format_scale(scale: f64) -> String {
    if !scale.is_finite() || scale <= 0.0 {
        return "—".to_string();
    }
    format!("1:{:.0}", scale)
}

#[derive(Clone, Copy, Debug)]
pub struct LegendOptions {
    pub anm_layers: bool,
    pub measurements: bool,
    pub drawings: bool,
    pub coords: bool,
}

impl Default for LegendOptions {
    fn default() -> Self {
        Self {
            anm_layers: true,
            measurements: true,
            drawings: true,
            coords: true,
        }
    }
}

pub struct SheetData<'a> {
    pub title: &'a str,
    pub map_jpeg: Vec<u8>,
    pub map_px: (u32, u32),
    /// Centro del mapa (lat, lng) y zoom capturados.
    pub center: (f64, f64),
    pub zoom: f64,
    /// Capas ANM visibles: (nombre, color hex).
    pub layers: Vec<(&'a str, &'a str)>,
    pub measurements: usize,
    pub drawings: usize,
    pub captures: usize,
    pub coords_label: &'a str,
    pub attribution: &'a str,
    pub legend: LegendOptions,
    pub scale_label: String,
    pub generated_at: &'a str,
}

pub fn build_sheet(layout: PrintLayout, orientation: Orientation, data: &SheetData<'_>) -> Vec<u8> {
    let (page_w, page_h) = page_size_in(layout, orientation);
    let mut page = PdfPage::new(page_w, page_h);
    let w_pt = page_w * 72.0;
    let h_pt = page_h * 72.0;
    let mut margin = 30.0;

    page.rect(0.0, 0.0, w_pt, h_pt, Color::WHITE);

    // Aviso legal en la parte inferior, envuelto en varias líneas.
    let notice_size = 7.0;
    let notice_line_h = 8.6;
    let footer_block_h = |margin: f64| {
        let lines = wrap_text(LEGAL_NOTICE, notice_size, w_pt - margin * 2.0).len() as f64;
        margin + lines * notice_line_h + 22.0
    };
    if h_pt - margin - 6.0 - 26.0 - footer_block_h(margin) < 72.0 {
        margin = 26.0;
    }

    // Encabezado
    let title_y = h_pt - margin - 6.0;
    page.text(margin, title_y, 17.0, data.title, true, Color::BLACK);
    let subtitle = format!(
        "Centro {} · zoom {:.1} · {}",
        coords_text(data.center, data.zoom),
        data.zoom,
        data.scale_label
    );
    page.text(margin, title_y - 15.0, 9.0, &subtitle, false, Color::GRAY);

    // Aviso legal en la parte inferior, envuelto en varias líneas.
    let notice_lines = wrap_text(LEGAL_NOTICE, notice_size, w_pt - margin * 2.0);
    let mut notice_y = margin;
    for line in &notice_lines {
        page.text(margin, notice_y, notice_size, line, false, Color::GRAY);
        notice_y += notice_line_h;
    }

    // Pie: coordenadas y generación encima del aviso legal.
    let coords_footer = format!("Coordenadas: {}", data.coords_label);
    let coords_w = (coords_footer.chars().count() as f64) * 4.4;
    let coords_x = (w_pt - margin - coords_w).max(margin);
    let coords_y = notice_y + 2.0;
    page.text(coords_x, coords_y, 8.0, &coords_footer, false, Color::GRAY);
    let footer_y = coords_y + 10.0;
    page.text(
        margin,
        footer_y,
        8.0,
        &format!(
            "Generado {} · Fuente: {}",
            data.generated_at, data.attribution
        ),
        false,
        Color::GRAY,
    );

    // Área del mapa (conservando proporción para no distorsionar escala ni geometrías)
    let map_top = title_y - 26.0;
    let map_bottom = footer_y + 10.0;
    let area_w = w_pt - margin * 2.0;
    let area_h = (map_top - map_bottom).max(72.0);
    let src_w = data.map_px.0.max(1) as f64;
    let src_h = data.map_px.1.max(1) as f64;
    let fit = (area_w / src_w).min(area_h / src_h);
    let placed_w = src_w * fit;
    let placed_h = src_h * fit;
    let map_x = margin + (area_w - placed_w) / 2.0;
    let map_y = map_bottom + (area_h - placed_h) / 2.0;

    page.rect(
        map_x - 1.0,
        map_y - 1.0,
        placed_w + 2.0,
        placed_h + 2.0,
        Color::GRAY,
    );
    page.image(
        data.map_jpeg.clone(),
        data.map_px.0,
        data.map_px.1,
        map_x,
        map_y,
        placed_w,
        placed_h,
    );

    // Leyenda superpuesta (esquina inferior izquierda del mapa)
    draw_legend(
        &mut page,
        data,
        map_x + 8.0,
        map_y + 8.0,
        placed_w,
        placed_h,
    );

    // Barra de escala (esquina inferior derecha del mapa)
    draw_scale_bar(
        &mut page,
        data,
        map_x + placed_w - 8.0,
        map_y + 10.0,
        placed_w,
    );

    page.finish()
}

fn draw_legend(page: &mut PdfPage, data: &SheetData<'_>, x: f64, y: f64, map_w: f64, map_h: f64) {
    let mut lines: Vec<(Option<&str>, String)> = Vec::new();
    if data.legend.anm_layers {
        for (name, color) in &data.layers {
            lines.push((Some(color), (*name).to_string()));
        }
    }
    if data.legend.measurements {
        lines.push((None, format!("Mediciones: {}", data.measurements)));
    }
    if data.legend.drawings {
        lines.push((None, format!("Dibujos: {}", data.drawings)));
    }
    if data.legend.coords {
        lines.push((
            None,
            format!("Coordenadas: {} ({})", data.coords_label, data.captures),
        ));
    }
    if lines.is_empty() {
        return;
    }

    let max_lines = 14;
    let truncated = lines.len() > max_lines;
    lines.truncate(max_lines);

    let line_h = 11.0;
    let box_w = 150.0f64.min(map_w - 16.0);
    let box_h = 14.0 + lines.len() as f64 * line_h + if truncated { line_h } else { 0.0 };
    let box_x = x;
    let box_y = y;
    if box_y + box_h > y + map_h - 8.0 {
        return;
    }

    page.rect(box_x, box_y, box_w, box_h, Color::WHITE);
    page.text(
        box_x + 6.0,
        box_y + box_h - 11.0,
        8.5,
        "Leyenda",
        true,
        Color::BLACK,
    );

    let mut row_y = box_y + box_h - 22.0;
    for (color, label) in &lines {
        if let Some(hex) = color {
            let rgb = hex_rgb(hex);
            page.rect(box_x + 6.0, row_y, 9.0, 7.0, rgb);
        }
        page.text(box_x + 19.0, row_y, 8.0, label, false, Color::BLACK);
        row_y -= line_h;
    }
    if truncated {
        page.text(box_x + 6.0, row_y, 8.0, "…", false, Color::GRAY);
    }
}

fn draw_scale_bar(
    page: &mut PdfPage,
    data: &SheetData<'_>,
    right_x: f64,
    y: f64,
    placed_map_w_pt: f64,
) {
    let mpp = sigm_core::geodesy::resolution_at_zoom(data.zoom, data.center.0);
    if !mpp.is_finite() || mpp <= 0.0 {
        return;
    }
    let targets = [
        50.0,
        100.0,
        200.0,
        500.0,
        1_000.0,
        2_000.0,
        5_000.0,
        10_000.0,
        20_000.0,
        50_000.0,
        100_000.0,
        200_000.0,
        500_000.0,
        1_000_000.0,
    ];
    let map_px = data.map_px.0.max(1) as f64;
    let pt_per_px = placed_map_w_pt / map_px;

    let mut chosen = targets[0];
    for target in targets {
        let length_pt = (target / mpp) * pt_per_px;
        if (30.0..=110.0).contains(&length_pt) {
            chosen = target;
            break;
        }
        chosen = target;
    }
    let length_pt = (chosen / mpp) * pt_per_px;
    if !length_pt.is_finite() || length_pt <= 1.0 {
        return;
    }

    let label = if chosen >= 1_000.0 {
        format!("{:.0} km", chosen / 1_000.0)
    } else {
        format!("{:.0} m", chosen)
    };
    let bar_x = right_x - length_pt;
    let pad = 6.0;
    page.rect(
        bar_x - pad,
        y - pad,
        length_pt + pad * 2.0,
        22.0,
        Color::WHITE,
    );
    page.rect(bar_x, y, length_pt, 4.0, Color::BLACK);
    page.rect(bar_x, y, length_pt / 3.0, 4.0, Color::GRAY);
    page.text(
        bar_x,
        y + 7.0,
        8.0,
        &format!("0 — {label}"),
        false,
        Color::BLACK,
    );
}

fn coords_text(center: (f64, f64), _zoom: f64) -> String {
    let (lat, lng) = center;
    format!("{lat:.4}, {lng:.4}")
}

fn hex_rgb(hex: &str) -> Color {
    let raw = hex.trim_start_matches('#');
    if raw.len() < 6 {
        return Color::GRAY;
    }
    let channel = |index: usize| {
        u8::from_str_radix(&raw[index..index + 2], 16)
            .map(|value| f64::from(value) / 255.0)
            .unwrap_or(0.5)
    };
    Color::new(channel(0), channel(2), channel(4))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_sizes_follow_orientation() {
        let (w, h) = page_size_in(PrintLayout::Letter, Orientation::Portrait);
        assert!((w - 8.5).abs() < 1e-9 && (h - 11.0).abs() < 1e-9);
        let (w, h) = page_size_in(PrintLayout::Letter, Orientation::Landscape);
        assert!((w - 11.0).abs() < 1e-9 && (h - 8.5).abs() < 1e-9);
        let (w, h) = page_size_in(PrintLayout::A4, Orientation::Portrait);
        assert!((w - 8.2677).abs() < 1e-3 && (h - 11.6929).abs() < 1e-3);
    }

    #[test]
    fn scale_roundtrip_is_stable() {
        let scale = scale_for_zoom(10.0, 4.6);
        let zoom = zoom_for_scale(scale, 4.6);
        assert!((zoom - 10.0).abs() < 1e-6);
        assert_eq!(format_scale(scale), format!("1:{scale:.0}"));
    }

    #[test]
    fn sheet_builds_valid_pdf() {
        let data = SheetData {
            title: "Mapa minero",
            map_jpeg: vec![0xFF, 0xD8, 0xFF, 0xD9],
            map_px: (800, 600),
            center: (4.6097, -74.0817),
            zoom: 8.0,
            layers: vec![("Títulos vigentes", "#f59e0b"), ("Veredas", "#38bdf8")],
            measurements: 2,
            drawings: 1,
            captures: 3,
            coords_label: "4.6097, -74.0817",
            attribution: "ANM / Esri",
            legend: LegendOptions::default(),
            scale_label: "1:25.000".to_string(),
            generated_at: "2026-11-11",
        };
        let pdf = build_sheet(PrintLayout::Letter, Orientation::Landscape, &data);
        let text = String::from_utf8_lossy(&pdf);
        assert!(text.starts_with("%PDF-1.4"));
        assert!(text.contains("Mapa minero"));
        assert!(text.contains("Leyenda"));
        assert!(text.contains("Títulos vigentes"));
        assert!(text.contains("/Subtype /Image"));
        assert!(text.contains("no constituye certificaci"));
        assert!(text.contains("SIGM Desktop presenta informaci"));
    }

    #[test]
    fn notice_wrap_preserves_all_words() {
        let lines = wrap_text(LEGAL_NOTICE, 7.0, 500.0);
        assert!(lines.len() >= 3);
        assert_eq!(lines.join(" "), LEGAL_NOTICE);
        assert!(lines.iter().all(|line| line.chars().count() <= 500));
    }

    #[test]
    fn sheet_a4_portrait_includes_notice_and_map() {
        let data = SheetData {
            title: "Mapa minero",
            map_jpeg: vec![0xFF, 0xD8, 0xFF, 0xD9],
            map_px: (800, 600),
            center: (4.6097, -74.0817),
            zoom: 8.0,
            layers: vec![("Títulos vigentes", "#f59e0b")],
            measurements: 1,
            drawings: 0,
            captures: 0,
            coords_label: "4.6097, -74.0817",
            attribution: "ANM / Esri",
            legend: LegendOptions::default(),
            scale_label: "1:25.000".to_string(),
            generated_at: "2026-11-11",
        };
        let pdf = build_sheet(PrintLayout::A4, Orientation::Portrait, &data);
        let text = String::from_utf8_lossy(&pdf);
        assert!(text.starts_with("%PDF-1.4"));
        assert!(text.contains("/Subtype /Image"));
        assert!(text.contains("no constituye certificaci"));
        assert!(text.contains("SIGM Desktop presenta informaci"));
        let notice_lines = wrap_text(LEGAL_NOTICE, 7.0, 595.28 - 60.0);
        assert!(notice_lines.len() >= 3 && notice_lines.len() <= 5);
        let map_top = 841.89 - 30.0 - 6.0 - 26.0;
        let map_bottom = 30.0 + notice_lines.len() as f64 * 8.6 + 22.0;
        assert!(map_top - map_bottom > 72.0);
    }
}
