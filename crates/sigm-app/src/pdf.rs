//! Generador mínimo de PDF (una página, imagen JPEG + texto Helvetica).
//!
//! No depende de fuentes embebidas: usa las fuentes base-14 de los visores PDF
//! con codificación WinAnsi, suficiente para títulos, leyendas y notas.

#[derive(Clone, Copy)]
pub struct Color {
    pub r: f64,
    pub g: f64,
    pub b: f64,
}

impl Color {
    pub const BLACK: Color = Color {
        r: 0.0,
        g: 0.0,
        b: 0.0,
    };
    pub const WHITE: Color = Color {
        r: 1.0,
        g: 1.0,
        b: 1.0,
    };
    pub const GRAY: Color = Color {
        r: 0.45,
        g: 0.45,
        b: 0.45,
    };

    pub fn new(r: f64, g: f64, b: f64) -> Self {
        Self { r, g, b }
    }
}

enum Op {
    Text {
        x: f64,
        y: f64,
        size: f64,
        text: String,
        bold: bool,
        color: Color,
    },
    Rect {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        color: Color,
    },
    Image {
        jpeg: Vec<u8>,
        px_w: u32,
        px_h: u32,
        x: f64,
        y: f64,
        w: f64,
        h: f64,
    },
}

pub struct PdfPage {
    width_pt: f64,
    height_pt: f64,
    ops: Vec<Op>,
}

impl PdfPage {
    pub fn new(width_in: f64, height_in: f64) -> Self {
        Self {
            width_pt: width_in * 72.0,
            height_pt: height_in * 72.0,
            ops: Vec::new(),
        }
    }

    pub fn text(&mut self, x: f64, y: f64, size: f64, text: &str, bold: bool, color: Color) {
        self.ops.push(Op::Text {
            x,
            y,
            size,
            text: text.to_string(),
            bold,
            color,
        });
    }

    pub fn rect(&mut self, x: f64, y: f64, w: f64, h: f64, color: Color) {
        self.ops.push(Op::Rect { x, y, w, h, color });
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "firma de dibujo de imagen PDF existente"
    )]
    pub fn image(&mut self, jpeg: Vec<u8>, px_w: u32, px_h: u32, x: f64, y: f64, w: f64, h: f64) {
        self.ops.push(Op::Image {
            jpeg,
            px_w,
            px_h,
            x,
            y,
            w,
            h,
        });
    }

    pub fn finish(self) -> Vec<u8> {
        // Orden de objetos: 1 catálogo, 2 páginas, 3 página, 4 contenido,
        // 5 Helvetica, 6 Helvetica-Bold, 7+ imágenes XObject.
        let image_count = self
            .ops
            .iter()
            .filter(|op| matches!(op, Op::Image { .. }))
            .count();
        let total = 6 + image_count;

        let mut objects: Vec<Vec<u8>> = vec![Vec::new(); total];
        objects[0] = b"<< /Type /Catalog /Pages 2 0 R >>".to_vec();
        objects[1] = b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec();

        let mut content = String::new();
        let mut image_index = 0usize;
        for op in &self.ops {
            match op {
                Op::Text {
                    x,
                    y,
                    size,
                    text,
                    bold,
                    color,
                } => {
                    let font = if *bold { "/F2" } else { "/F1" };
                    content.push_str(&format!(
                        "{r:.3} {g:.3} {b:.3} rg BT {font} {size:.2} Tf {x:.2} {y:.2} Td ({text}) Tj ET\n",
                        r = color.r,
                        g = color.g,
                        b = color.b,
                        font = font,
                        size = size,
                        x = x,
                        y = y,
                        text = escape_pdf_text(text),
                    ));
                }
                Op::Rect { x, y, w, h, color } => {
                    content.push_str(&format!(
                        "{r:.3} {g:.3} {b:.3} rg {x:.2} {y:.2} {w:.2} {h:.2} re f\n",
                        r = color.r,
                        g = color.g,
                        b = color.b,
                        x = x,
                        y = y,
                        w = w,
                        h = h,
                    ));
                }
                Op::Image {
                    px_w,
                    px_h,
                    x,
                    y,
                    w,
                    h,
                    ..
                } => {
                    let index = image_index;
                    image_index += 1;
                    let _ = (px_w, px_h);
                    content.push_str(&format!(
                        "q {w:.2} 0 0 {h:.2} {x:.2} {y:.2} cm /Im{index} Do Q\n",
                        w = w,
                        h = h,
                        x = x,
                        y = y,
                    ));
                }
            }
        }
        let content = content.into_bytes();

        let mut page = format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {:.2} {:.2}] /Resources << /Font << /F1 5 0 R /F2 6 0 R >>",
            self.width_pt, self.height_pt
        );
        if image_count > 0 {
            page.push_str(" /XObject <<");
            for index in 0..image_count {
                page.push_str(&format!(" /Im{index} {} 0 R", 7 + index));
            }
            page.push_str(" >>");
        }
        page.push_str(" >> /Contents 4 0 R >>");
        objects[2] = page.into_bytes();

        let mut stream = format!("<< /Length {} >>\nstream\n", content.len()).into_bytes();
        stream.extend_from_slice(&content);
        stream.extend_from_slice(b"endstream");
        objects[3] = stream;

        objects[4] =
            b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>"
                .to_vec();
        objects[5] =
            b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>"
                .to_vec();

        image_index = 0;
        for op in &self.ops {
            let Op::Image {
                jpeg, px_w, px_h, ..
            } = op
            else {
                continue;
            };
            let mut body = format!(
                "<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>\nstream\n",
                px_w,
                px_h,
                jpeg.len()
            )
            .into_bytes();
            body.extend_from_slice(jpeg);
            body.extend_from_slice(b"\nendstream");
            objects[6 + image_index] = body;
            image_index += 1;
        }

        let mut out = Vec::with_capacity(64 * 1024);
        out.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");
        let mut offsets = Vec::with_capacity(objects.len() + 1);
        for (index, body) in objects.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
            out.extend_from_slice(body);
            out.extend_from_slice(b"\nendobj\n");
        }
        let xref_pos = out.len();
        out.extend_from_slice(format!("xref\n0 {}\n", objects.len() + 1).as_bytes());
        out.extend_from_slice(b"0000000000 65535 f \n");
        for offset in &offsets {
            out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{}\n%%EOF\n",
                objects.len() + 1,
                xref_pos
            )
            .as_bytes(),
        );
        out
    }
}

fn escape_pdf_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 4);
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '(' => out.push_str("\\("),
            ')' => out.push_str("\\)"),
            '\n' | '\r' | '\t' => out.push(' '),
            _ => out.push(winansi_char(ch)),
        }
    }
    out
}

/// Mapea a WinAnsi (compatible con Latin-1 para los acentos del español).
fn winansi_char(ch: char) -> char {
    match ch {
        '\u{2013}' => '\u{96}',
        '\u{2014}' => '\u{97}',
        '\u{2018}' => '\u{91}',
        '\u{2019}' => '\u{92}',
        '\u{201C}' => '\u{93}',
        '\u{201D}' => '\u{94}',
        '\u{2026}' => '\u{85}',
        '\u{20AC}' => '\u{80}',
        '\u{2022}' => '\u{95}',
        other if (other as u32) <= 0xFF => other,
        _ => '?',
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_minimal_pdf_with_image_and_text() {
        let mut page = PdfPage::new(8.5, 11.0);
        page.rect(0.0, 0.0, 8.5 * 72.0, 11.0 * 72.0, Color::WHITE);
        page.text(
            72.0,
            720.0,
            18.0,
            "Mapa minero (prueba)",
            true,
            Color::BLACK,
        );
        page.text(
            72.0,
            700.0,
            10.0,
            "1:25.000 · 2026-11-11",
            false,
            Color::GRAY,
        );
        page.image(vec![0xFF, 0xD8, 0xFF, 0xD9], 4, 2, 72.0, 72.0, 300.0, 150.0);

        let bytes = page.finish();
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.starts_with("%PDF-1.4"));
        assert!(text.contains("/Subtype /Image"));
        assert!(text.contains("Mapa minero \\(prueba\\)"));
        assert!(text.contains("startxref"));
        assert!(text.contains("/BaseFont /Helvetica-Bold"));
        assert!(text.contains("/Type /Pages"));
        // La tabla xref debe declarar todos los objetos (6 + 1 imagen), sin huecos vacíos.
        assert!(text.contains("xref\n0 8\n"));
        assert!(!text.contains("5 0 obj\n\nendobj"));
    }

    #[test]
    fn escapes_parentheses_and_backslashes() {
        assert_eq!(escape_pdf_text("a(b)c\\d"), "a\\(b\\)c\\\\d");
        assert_eq!(winansi_char('\u{F1}'), '\u{F1}');
        assert_eq!(winansi_char('\u{2013}'), '\u{96}');
    }
}
