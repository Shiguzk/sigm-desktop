use image::{Rgba, RgbaImage};
use sigm_core::legal::LEGAL_NOTICE;

use crate::bitmap_font::{GLYPH_H, draw_text, wrap_text_px};

pub const FOOTER_BG: Rgba<u8> = Rgba([15, 20, 28, 240]);
pub const FOOTER_ACCENT: Rgba<u8> = Rgba([245, 158, 11, 255]);
pub const FOOTER_TEXT: Rgba<u8> = Rgba([235, 240, 248, 255]);

/// Altura necesaria para el texto legal (y metadatos opcionales) en una imagen de ancho `width`.
pub fn footer_height(width: u32, include_meta: bool) -> u32 {
    let scale = if width >= 2400 { 2 } else { 1 };
    let max_text_w = width.saturating_sub(24);
    let lines = wrap_text_px(LEGAL_NOTICE, max_text_w, scale).len() as u32;
    let line_h = (GLYPH_H as u32 + 2) * scale;
    let meta = if include_meta { line_h + 2 } else { 0 };
    (12 + meta + lines * line_h).max(32)
}

/// Dibuja la banda de pie con el aviso legal (siempre) y metadatos opcionales.
pub fn draw_footer(
    img: &mut RgbaImage,
    title: &str,
    attribution: &str,
    generated_at: &str,
    include_meta: bool,
) {
    let width = img.width();
    let height = img.height();
    if width == 0 || height == 0 {
        return;
    }
    let band_h = footer_height(width, include_meta).min(height / 2).max(24);
    let scale = if width >= 2400 { 2 } else { 1 };
    let top = height - band_h;
    for y in top..height {
        for x in 0..width {
            img.put_pixel(x, y, FOOTER_BG);
        }
    }
    for x in 0..width {
        img.put_pixel(x, top, FOOTER_ACCENT);
    }
    let margin_x = 10 * scale;
    let line_h = (GLYPH_H as u32 + 2) * scale;
    let mut y = top + 8;
    if include_meta {
        let meta = format!("{title} · {attribution} · {generated_at}");
        let meta_lines = wrap_text_px(&meta, width.saturating_sub(margin_x * 2), scale);
        for line in meta_lines.iter().take(2) {
            draw_text(img, margin_x, y, line, scale, FOOTER_TEXT);
            y += line_h;
        }
    }
    let notice_lines = wrap_text_px(LEGAL_NOTICE, width.saturating_sub(margin_x * 2), scale);
    for line in notice_lines {
        if y + (GLYPH_H as u32) * scale > height {
            break;
        }
        draw_text(img, margin_x, y, &line, scale, FOOTER_TEXT);
        y += line_h;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn footer_always_draws_legal_text() {
        let mut img = RgbaImage::from_pixel(900, 500, Rgba([10, 20, 30, 255]));
        draw_footer(&mut img, "Mapa", "ANM", "2026-12-26", false);
        let top_unchanged =
            (0..400).all(|y| (0..900).all(|x| *img.get_pixel(x, y) == Rgba([10, 20, 30, 255])));
        assert!(top_unchanged);
        let lit = (400..500)
            .flat_map(|y| (0..900).map(move |x| (x, y)))
            .filter(|(x, y)| img.get_pixel(*x, *y)[0] > 200)
            .count();
        assert!(lit > 300, "pixeles de texto={lit}");
    }

    #[test]
    fn narrow_image_keeps_notice_inside_bounds() {
        let mut img = RgbaImage::from_pixel(400, 300, Rgba([10, 20, 30, 255]));
        draw_footer(&mut img, "Mapa", "ANM", "2026-12-26", true);
        let lit = img.pixels().filter(|p| p[0] > 200).count();
        assert!(lit > 100, "pixeles de texto={lit}");
        assert!(footer_height(400, true) <= 150);
    }
}
