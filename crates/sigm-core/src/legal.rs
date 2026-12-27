/// Aviso legal mostrado en la interfaz principal, PDF, exportaciones PNG/JPEG y README.
pub const LEGAL_NOTICE: &str = "SIGM Desktop presenta información geográfica y minera obtenida de fuentes públicas y servicios externos. La información puede contener errores, diferencias de actualización o simplificaciones geométricas. Su visualización no constituye certificación de títulos, derechos mineros, linderos, áreas ni situación jurídica de los predios o concesiones. Para efectos oficiales, consulte las fuentes y autoridades competentes.";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legal_notice_is_complete() {
        assert!(LEGAL_NOTICE.starts_with("SIGM Desktop presenta información"));
        assert!(LEGAL_NOTICE.contains("no constituye certificación de títulos"));
        assert!(LEGAL_NOTICE.ends_with("consulte las fuentes y autoridades competentes."));
        assert_eq!(LEGAL_NOTICE.len(), 431); // 419 caracteres, 431 bytes UTF-8
    }
}
