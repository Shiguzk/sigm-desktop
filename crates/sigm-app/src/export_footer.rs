use image::{Rgba, RgbaImage};
use sigm_core::legal::LEGAL_NOTICE;

use crate::bitmap_font::{GLYPH_H, draw_text, text_width, wrap_text_px};

pub const FOOTER_BG: Rgba<u8> = Rgba([15, 20, 28, 240]);
pub const FOOTER_ACCENT: Rgba<u8> = Rgba([245, 158, 11, 255]);
pub const FOOTER_TEXT: Rgba<u8> = Rgba([235, 240, 248, 255]);

const TOP_PAD: u32 = 8;
const BOTTOM_PAD: u32 = 4;
const MARGIN_X_PER_SCALE: u32 = 10;
const MAX_META_LINES: usize = 2;

fn char_width(scale: u32) -> u32 {
    text_width(" ", scale).max(1)
}

fn normal_line_height(scale: u32) -> u32 {
    (GLYPH_H as u32 + 2) * scale
}

fn compact_line_height(scale: u32) -> u32 {
    (GLYPH_H as u32) * scale
}

fn preferred_scale(width: u32) -> u32 {
    if width >= 2400 { 2 } else { 1 }
}

fn margin_for(width: u32, scale: u32) -> u32 {
    let half_room = width.saturating_sub(char_width(scale)) / 2;
    (MARGIN_X_PER_SCALE * scale).min(half_room)
}

fn text_area_width(width: u32, margin_x: u32) -> u32 {
    width.saturating_sub(margin_x.saturating_mul(2))
}

fn required_height(lines: usize, line_h: u32) -> u32 {
    TOP_PAD + (lines as u32).saturating_mul(line_h) + BOTTOM_PAD
}

/// Envuelve texto respetando el ancho real disponible, sin el minimo de 8 caracteres de
/// `wrap_text_px`. Parte palabras largas para que ninguna linea sobresalga del area.
fn wrap_text_to_width(text: &str, max_width: u32, scale: u32) -> Vec<String> {
    let max_chars = (max_width / char_width(scale)) as usize;
    if max_chars == 0 {
        return Vec::new();
    }
    let fits_builtin = max_chars >= 8
        && text
            .split_whitespace()
            .all(|word| word.chars().count() <= max_chars);
    if fits_builtin {
        return wrap_text_px(text, max_width, scale);
    }
    let mut lines: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut current_len = 0usize;
    for word in text.split_whitespace() {
        let word_len = word.chars().count();
        if word_len > max_chars {
            if !current.is_empty() {
                lines.push(std::mem::take(&mut current));
                current_len = 0;
            }
            let mut chunk = String::new();
            let mut chunk_len = 0usize;
            for ch in word.chars() {
                if chunk_len == max_chars {
                    lines.push(std::mem::take(&mut chunk));
                    chunk_len = 0;
                }
                chunk.push(ch);
                chunk_len += 1;
            }
            if !chunk.is_empty() {
                current = chunk;
                current_len = chunk_len;
            }
            continue;
        }
        let needed = if current.is_empty() {
            word_len
        } else {
            current_len + 1 + word_len
        };
        if !current.is_empty() && needed > max_chars {
            lines.push(std::mem::take(&mut current));
            current_len = 0;
        }
        if !current.is_empty() {
            current.push(' ');
            current_len += 1;
        }
        current.push_str(word);
        current_len += word_len;
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}

fn meta_text(title: &str, attribution: &str, generated_at: &str) -> String {
    format!("{title} · {attribution} · {generated_at}")
}

/// Altura necesaria para el texto legal (y hasta dos lineas de metadatos opcionales) en una
/// imagen de ancho `width`. Es una cota superior: `draw_footer` ajusta la banda al numero
/// real de lineas de metadatos y puede compactarla si la altura de la imagen es limitada.
pub fn footer_height(width: u32, include_meta: bool) -> u32 {
    let scale = preferred_scale(width);
    let margin_x = margin_for(width, scale);
    let max_text_w = text_area_width(width, margin_x);
    let notice_lines = wrap_text_to_width(LEGAL_NOTICE, max_text_w, scale);
    let meta_lines = if include_meta { MAX_META_LINES } else { 0 };
    required_height(meta_lines + notice_lines.len(), normal_line_height(scale)).max(32)
}

struct FooterLayout {
    scale: u32,
    margin_x: u32,
    line_h: u32,
    meta_lines: Vec<String>,
    notice_lines: Vec<String>,
    band_h: u32,
}

fn try_layout(
    width: u32,
    height: u32,
    include_meta: bool,
    meta: &str,
    compact: bool,
) -> Option<FooterLayout> {
    let preferred = preferred_scale(width);
    let scales: Vec<u32> = if preferred > 1 {
        vec![preferred, 1]
    } else {
        vec![1]
    };
    let meta_limits: Vec<usize> = if include_meta {
        (0..=MAX_META_LINES).rev().collect()
    } else {
        vec![0]
    };
    // Primero se conserva el margen normal; solo si no cabe se reduce a cero.
    for zero_margin in [false, true] {
        for &meta_limit in &meta_limits {
            for &scale in &scales {
                let margin_x = if zero_margin {
                    0
                } else {
                    margin_for(width, scale)
                };
                let max_text_w = text_area_width(width, margin_x);
                let notice_lines = wrap_text_to_width(LEGAL_NOTICE, max_text_w, scale);
                if notice_lines.is_empty() {
                    continue;
                }
                let meta_lines: Vec<String> = if meta_limit == 0 {
                    Vec::new()
                } else {
                    wrap_text_to_width(meta, max_text_w, scale)
                        .into_iter()
                        .take(meta_limit)
                        .collect()
                };
                let line_h = if compact {
                    compact_line_height(scale)
                } else {
                    normal_line_height(scale)
                };
                let needed = required_height(meta_lines.len() + notice_lines.len(), line_h);
                if needed <= height {
                    return Some(FooterLayout {
                        scale,
                        margin_x,
                        line_h,
                        meta_lines,
                        notice_lines,
                        band_h: needed,
                    });
                }
            }
        }
    }
    None
}

fn build_layout(width: u32, height: u32, include_meta: bool, meta: &str) -> FooterLayout {
    for compact in [false, true] {
        if let Some(layout) = try_layout(width, height, include_meta, meta, compact) {
            return layout;
        }
    }
    // Ultimo recurso: ni siquiera con interlineado compacto cabe el aviso completo.
    // Se dibuja lo que quepa dentro de la imagen, sin salir de sus limites.
    let scale = 1;
    let line_h = compact_line_height(scale);
    let notice_lines = wrap_text_to_width(LEGAL_NOTICE, width, scale);
    let needed = required_height(notice_lines.len(), line_h);
    FooterLayout {
        scale,
        margin_x: 0,
        line_h,
        meta_lines: Vec::new(),
        notice_lines,
        band_h: needed.min(height),
    }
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
    let meta = if include_meta {
        meta_text(title, attribution, generated_at)
    } else {
        String::new()
    };
    let layout = build_layout(width, height, include_meta, &meta);
    let max_band_h = footer_height(width, include_meta).min(height);
    let band_h = layout.band_h.min(max_band_h);
    let top = height - band_h;
    for y in top..height {
        for x in 0..width {
            img.put_pixel(x, y, FOOTER_BG);
        }
    }
    for x in 0..width {
        img.put_pixel(x, top, FOOTER_ACCENT);
    }
    let glyph_h = (GLYPH_H as u32) * layout.scale;
    let mut y = top + TOP_PAD;
    for line in &layout.meta_lines {
        if y + glyph_h > height {
            break;
        }
        draw_text(img, layout.margin_x, y, line, layout.scale, FOOTER_TEXT);
        y += layout.line_h;
    }
    for line in &layout.notice_lines {
        if y + glyph_h > height {
            break;
        }
        draw_text(img, layout.margin_x, y, line, layout.scale, FOOTER_TEXT);
        y += layout.line_h;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bitmap_font::text_width;
    use image::{DynamicImage, ImageFormat};
    use std::io::Cursor;

    const BG: Rgba<u8> = Rgba([10, 20, 30, 255]);
    const DATE: &str = "2026-12-27";

    fn is_text_pixel(pixel: &Rgba<u8>) -> bool {
        pixel[0] > 180 && pixel[2] > 180
    }

    fn count_lit_rect(img: &RgbaImage, x: u32, y: u32, w: u32, h: u32) -> usize {
        let mut count = 0;
        let x_end = x.saturating_add(w).min(img.width());
        let y_end = y.saturating_add(h).min(img.height());
        for py in y..y_end {
            for px in x..x_end {
                if is_text_pixel(img.get_pixel(px, py)) {
                    count += 1;
                }
            }
        }
        count
    }

    fn count_text_pixels(img: &RgbaImage) -> usize {
        img.pixels().filter(|pixel| is_text_pixel(pixel)).count()
    }

    fn render_and_check(
        label: &str,
        width: u32,
        height: u32,
        title: &str,
        attribution: &str,
        include_meta: bool,
    ) -> (RgbaImage, FooterLayout) {
        let meta = meta_text(title, attribution, DATE);
        let layout = build_layout(width, height, include_meta, &meta);
        let expected: String = LEGAL_NOTICE
            .chars()
            .filter(|ch| !ch.is_whitespace())
            .collect();
        let actual: String = layout
            .notice_lines
            .iter()
            .flat_map(|line| line.chars())
            .filter(|ch| !ch.is_whitespace())
            .collect();
        assert_eq!(actual, expected, "{label}: el aviso legal no esta completo");
        assert!(
            layout.notice_lines.iter().all(|line| !line.is_empty()),
            "{label}: hay lineas legales vacias"
        );
        let max_text_w = text_area_width(width, layout.margin_x);
        assert!(max_text_w > 0, "{label}: area de texto nula");
        for line in &layout.notice_lines {
            assert!(
                text_width(line, layout.scale) <= max_text_w,
                "{label}: linea legal excede el ancho: {line:?}"
            );
        }
        let total_lines = layout.meta_lines.len() + layout.notice_lines.len();
        let needed = required_height(total_lines, layout.line_h);
        assert!(
            needed <= height,
            "{label}: banda requerida {needed} supera altura {height}"
        );
        assert_eq!(layout.band_h, needed, "{label}: band_h inconsistente");

        let mut img = RgbaImage::from_pixel(width, height, BG);
        draw_footer(&mut img, title, attribution, DATE, include_meta);
        let top = height - layout.band_h;
        assert_eq!(
            *img.get_pixel(0, top),
            FOOTER_ACCENT,
            "{label}: falta linea de acento en la banda"
        );
        assert_eq!(
            *img.get_pixel(0, top - 1),
            BG,
            "{label}: la banda invade pixeles fuera de su altura"
        );

        let mut y = top + TOP_PAD;
        for (index, line) in layout.meta_lines.iter().enumerate() {
            let lit = count_lit_rect(
                &img,
                layout.margin_x,
                y,
                text_width(line, layout.scale),
                (GLYPH_H as u32) * layout.scale,
            );
            assert!(lit > 0, "{label}: linea de metadatos {index} no dibujada");
            y += layout.line_h;
        }
        for (index, line) in layout.notice_lines.iter().enumerate() {
            let lit = count_lit_rect(
                &img,
                layout.margin_x,
                y,
                text_width(line, layout.scale),
                (GLYPH_H as u32) * layout.scale,
            );
            assert!(lit > 0, "{label}: linea legal {index} no dibujada");
            y += layout.line_h;
        }
        let last_bottom = y - layout.line_h + (GLYPH_H as u32) * layout.scale;
        assert!(
            last_bottom <= height,
            "{label}: ultima linea legal fuera de la imagen ({last_bottom} > {height})"
        );
        (img, layout)
    }

    fn encode(img: &RgbaImage, format: ImageFormat) -> Vec<u8> {
        let mut cursor = Cursor::new(Vec::new());
        let dynamic = match format {
            ImageFormat::Jpeg => {
                DynamicImage::ImageRgb8(DynamicImage::ImageRgba8(img.clone()).to_rgb8())
            }
            _ => DynamicImage::ImageRgba8(img.clone()),
        };
        dynamic
            .write_to(&mut cursor, format)
            .expect("codificar imagen de prueba");
        cursor.into_inner()
    }

    fn two_line_meta() -> (&'static str, &'static str) {
        (
            "Mapa de concesiones mineras, derechos especiales y areas de reserva del territorio nacional",
            "Fuente: Autoridad Nacional de Mineria, servicios externos de informacion geografica y cartografia oficial",
        )
    }

    #[test]
    fn footer_always_draws_legal_text() {
        let mut img = RgbaImage::from_pixel(900, 500, BG);
        draw_footer(&mut img, "Mapa", "ANM", "2026-12-26", false);
        let top_unchanged = (0..400).all(|y| (0..900).all(|x| *img.get_pixel(x, y) == BG));
        assert!(top_unchanged);
        let lit = (400..500)
            .flat_map(|y| (0..900).map(move |x| (x, y)))
            .filter(|(x, y)| img.get_pixel(*x, *y)[0] > 200)
            .count();
        assert!(lit > 300, "pixeles de texto={lit}");
    }

    #[test]
    fn narrow_image_keeps_notice_inside_bounds() {
        let mut img = RgbaImage::from_pixel(400, 300, BG);
        draw_footer(&mut img, "Mapa", "ANM", "2026-12-26", true);
        let lit = img.pixels().filter(|p| p[0] > 200).count();
        assert!(lit > 100, "pixeles de texto={lit}");
        assert!(footer_height(400, true) <= 150);
    }

    #[test]
    fn png_large_keeps_complete_legal_notice() {
        let (title, attribution) = two_line_meta();
        let (img, layout) = render_and_check("PNG grande", 3000, 2000, title, attribution, true);
        assert_eq!(layout.scale, 2, "PNG grande debe mantener escala 2");
        assert_eq!(layout.meta_lines.len(), 2);
        let bytes = encode(&img, ImageFormat::Png);
        let decoded = image::load_from_memory_with_format(&bytes, ImageFormat::Png)
            .expect("decodificar PNG")
            .to_rgba8();
        assert_eq!(decoded.dimensions(), (3000, 2000));
        assert_eq!(count_text_pixels(&decoded), count_text_pixels(&img));
    }

    #[test]
    fn png_small_keeps_complete_legal_notice() {
        let (title, attribution) = two_line_meta();
        let (img, layout) = render_and_check("PNG pequeno", 320, 200, title, attribution, true);
        assert_eq!(layout.meta_lines.len(), 2);
        assert!(
            layout.band_h > 200 / 2,
            "imagen pequena necesita banda mayor que height/2"
        );
        let bytes = encode(&img, ImageFormat::Png);
        let decoded = image::load_from_memory_with_format(&bytes, ImageFormat::Png)
            .expect("decodificar PNG")
            .to_rgba8();
        assert_eq!(decoded.dimensions(), (320, 200));
        assert_eq!(count_text_pixels(&decoded), count_text_pixels(&img));
    }

    #[test]
    fn jpeg_large_keeps_complete_legal_notice() {
        let (title, attribution) = two_line_meta();
        let (img, layout) = render_and_check("JPEG grande", 2400, 1600, title, attribution, true);
        assert_eq!(layout.scale, 2);
        let before = count_text_pixels(&img);
        let bytes = encode(&img, ImageFormat::Jpeg);
        let decoded = image::load_from_memory_with_format(&bytes, ImageFormat::Jpeg)
            .expect("decodificar JPEG")
            .to_rgb8();
        assert_eq!(decoded.dimensions(), (2400, 1600));
        let after = decoded
            .pixels()
            .filter(|p| p[0] > 180 && p[2] > 150)
            .count();
        assert!(
            after > before / 2,
            "JPEG grande perdio texto visible: antes={before}, despues={after}"
        );
    }

    #[test]
    fn jpeg_small_keeps_complete_legal_notice() {
        let (title, attribution) = two_line_meta();
        let (img, _layout) = render_and_check("JPEG pequeno", 480, 320, title, attribution, true);
        let before = count_text_pixels(&img);
        let bytes = encode(&img, ImageFormat::Jpeg);
        let decoded = image::load_from_memory_with_format(&bytes, ImageFormat::Jpeg)
            .expect("decodificar JPEG")
            .to_rgb8();
        assert_eq!(decoded.dimensions(), (480, 320));
        let after = decoded
            .pixels()
            .filter(|p| p[0] > 180 && p[2] > 150)
            .count();
        assert!(
            after > before / 2,
            "JPEG pequeno perdio texto visible: antes={before}, despues={after}"
        );
    }

    #[test]
    fn narrow_images_keep_complete_legal_notice() {
        let (title, attribution) = two_line_meta();
        let (_, wide_narrow) = render_and_check("estrecha 180", 180, 900, "Mapa", "ANM", true);
        assert!(wide_narrow.margin_x > 0);
        let (_, very_narrow) = render_and_check("estrecha 80", 80, 700, title, attribution, true);
        assert_eq!(very_narrow.margin_x, 0);
        assert!(very_narrow.meta_lines.len() <= 2);
        // Una imagen estrecha pero suficientemente alta conserva el aviso completo.
        let (_, narrow_short) =
            render_and_check("estrecha 120", 120, 800, title, attribution, false);
        assert!(!narrow_short.notice_lines.is_empty());
    }

    #[test]
    fn metadata_one_line_is_measured() {
        let (img, layout) = render_and_check("metadatos 1 linea", 900, 400, "Mapa", "ANM", true);
        assert_eq!(layout.meta_lines.len(), 1);
        assert_eq!(layout.band_h, required_height(1 + 4, layout.line_h));
        assert!(count_text_pixels(&img) > 0);
    }

    #[test]
    fn metadata_two_lines_are_measured() {
        let (title, attribution) = two_line_meta();
        let (img, layout) =
            render_and_check("metadatos 2 lineas", 900, 400, title, attribution, true);
        assert_eq!(layout.meta_lines.len(), 2);
        assert_eq!(layout.band_h, required_height(2 + 4, layout.line_h));
        let (_, one_line) = render_and_check("comparacion 1 linea", 900, 400, "Mapa", "ANM", true);
        assert_eq!(
            layout.band_h,
            one_line.band_h + layout.line_h,
            "dos lineas de metadatos deben reservar una linea mas"
        );
        assert!(count_text_pixels(&img) > 0);
        assert!(footer_height(900, true) >= layout.band_h);
    }

    #[test]
    fn tight_height_expands_band_or_compacts_without_cutting_notice() {
        let (title, attribution) = two_line_meta();
        // 320x200: la banda supera height/2; el aviso completo debe caber.
        let (_, small) = render_and_check("320x200", 320, 200, title, attribution, true);
        assert!(small.band_h > 100);
        // 320x150: se reduce espacio de metadatos/margen antes de cortar el aviso.
        let (_, tight) = render_and_check("320x150", 320, 150, title, attribution, true);
        assert!(tight.band_h <= 150);
        // 300x140: entra en modo compacto con el aviso completo.
        let (_, compact) = render_and_check("300x140", 300, 140, title, attribution, false);
        assert_eq!(compact.line_h, compact_line_height(compact.scale));
        assert!(compact.notice_lines.len() >= 12);
        // 3000x80: baja a escala 1 para conservar metadatos y aviso completo.
        let (_, wide_short) = render_and_check("3000x80", 3000, 80, title, attribution, true);
        assert_eq!(wide_short.scale, 1);
        assert!(!wide_short.meta_lines.is_empty());
        assert_eq!(wide_short.notice_lines.len(), 1);
    }

    #[test]
    fn tiny_images_never_panic_or_exceed_bounds() {
        for (width, height) in [(0, 0), (1, 1), (7, 10), (30, 20), (60, 40), (300, 60)] {
            let mut img = RgbaImage::from_pixel(width, height, BG);
            draw_footer(&mut img, "Mapa", "ANM", DATE, true);
            assert_eq!(img.dimensions(), (width, height));
        }
    }
}
