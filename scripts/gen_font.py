"""Genera crates/sigm-app/src/bitmap_font.rs con glifos 6x10 desde una fuente monoespaciada de Windows."""
from pathlib import Path
from PIL import Image, ImageDraw, ImageFont

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "crates" / "sigm-app" / "src" / "bitmap_font.rs"
W, H = 6, 10
CHARS = [chr(c) for c in range(32, 127)] + list("áéíóúüñÁÉÍÓÚÜÑ¿¡—–·…")
FONTS = [r"C:\Windows\Fonts\consola.ttf", r"C:\Windows\Fonts\lucon.ttf", r"C:\Windows\Fonts\arial.ttf"]
font_path = next((p for p in FONTS if Path(p).exists()), None)
if font_path is None:
    raise SystemExit("No se encontró fuente TrueType de Windows")
font = ImageFont.truetype(font_path, 9)

rows = []
for ch in CHARS:
    img = Image.new("L", (W, H), 0)
    draw = ImageDraw.Draw(img)
    draw.text((0, 0), ch, font=font, fill=255)
    data = []
    for y in range(H):
        bits = 0
        for x in range(W):
            if img.getpixel((x, y)) >= 110:
                bits |= 1 << x
        data.append(bits)
    if ch == " ":
        data = [0] * H
    rows.append((ch, data))

lines = [
    "//! Fuente bitmap 6x10 generada por scripts/gen_font.py. No editar a mano.",
    "",
    f"pub const GLYPH_W: usize = {W};",
    f"pub const GLYPH_H: usize = {H};",
    "",
    "pub const GLYPHS: &[(char, [u8; GLYPH_H])] = &[",
]
for ch, data in rows:
    esc = "\\'" if ch == "'" else ("\\\\" if ch == "\\" else ch)
    arr = ", ".join(str(b) for b in data)
    lines.append(f"    ('{esc}', [{arr}]),")
lines += [
    "];",
    "",
    "pub fn glyph(ch: char) -> Option<&'static [u8; GLYPH_H]> {",
    "    GLYPHS",
    "        .iter()",
    "        .find(|(key, _)| *key == ch)",
    "        .map(|(_, rows)| rows)",
    "}",
]

RUST_EXTRA = r'''
pub fn text_width(text: &str, scale: u32) -> u32 {
    text.chars().count() as u32 * (GLYPH_W as u32 + 1) * scale
}

pub fn wrap_text_px(text: &str, max_width: u32, scale: u32) -> Vec<String> {
    let char_w = text_width(" ", scale);
    let max_chars = (max_width / char_w.max(1)).max(8) as usize;
    let mut lines: Vec<String> = Vec::new();
    let mut current = String::new();
    for word in text.split_whitespace() {
        let extra = usize::from(!current.is_empty());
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

pub fn draw_text(
    img: &mut image::RgbaImage,
    x: u32,
    y: u32,
    text: &str,
    scale: u32,
    color: image::Rgba<u8>,
) {
    let mut cursor = x;
    for ch in text.chars() {
        let rows = glyph(ch).or_else(|| glyph('?'));
        if let Some(rows) = rows {
            for (row_index, bits) in rows.iter().enumerate() {
                for col in 0..GLYPH_W {
                    if bits & (1 << col) == 0 {
                        continue;
                    }
                    for dy in 0..scale {
                        for dx in 0..scale {
                            let px = cursor + col as u32 * scale + dx;
                            let py = y + row_index as u32 * scale + dy;
                            if px < img.width() && py < img.height() {
                                img.put_pixel(px, py, color);
                            }
                        }
                    }
                }
            }
        }
        cursor += (GLYPH_W as u32 + 1) * scale;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sigm_core::legal::LEGAL_NOTICE;

    #[test]
    fn all_legal_notice_chars_have_glyphs() {
        for ch in LEGAL_NOTICE.chars().filter(|ch| !ch.is_whitespace()) {
            assert!(glyph(ch).is_some(), "falta glifo para {ch:?}");
        }
    }

    #[test]
    fn wrap_preserves_notice_words() {
        let lines = wrap_text_px(LEGAL_NOTICE, 600, 1);
        assert!(lines.len() >= 2);
        assert_eq!(lines.join(" "), LEGAL_NOTICE);
    }

    #[test]
    fn draws_visible_pixels() {
        let mut img = image::RgbaImage::from_pixel(200, 40, image::Rgba([0, 0, 0, 255]));
        draw_text(&mut img, 4, 4, "SIGM", 1, image::Rgba([255, 255, 255, 255]));
        let lit = img.pixels().filter(|p| p[0] > 200).count();
        assert!(lit > 20, "pixeles={lit}");
    }
}
'''
lines.append(RUST_EXTRA)
OUT.write_text("\n".join(lines), encoding="utf-8")
print(f"generado {OUT} con {len(rows)} glifos desde {font_path}")
