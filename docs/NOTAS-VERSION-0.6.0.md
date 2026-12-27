# SIGM Desktop 0.6.0 - notas de versión

**Fecha:** 2026-12-26  
**Licencia:** MIT solo para el código fuente. Los datos, servicios y mapas base de terceros (ANM, Google, Esri, OpenStreetMap, CARTO, entre otros) se rigen por sus propios términos y no están cubiertos por la licencia MIT.

## Resumen

Versión 0.6.0 de SIGM Desktop: aplicación nativa de escritorio en Rust (5 crates, edición 2024) para consultar información minera pública de la ANM, sincronizar capas locales, medir sobre elipsoide GRS80, exportar mapas con aviso legal verificable y verificar la integridad de los datos locales.

## Cambios por etapa

- **0.6.1 Geodesia, precisión y aviso legal:**
  - CTM12 (EPSG:9377) con serie de Krüger/Karney de 6.º orden, validada contra vectores externos PROJ 9.8.1 con tolerancia ≤ 0,002 m; validación de dominio oficial (lat −4.23..15.51, lng −84.77..−66.87) y rechazo de entradas no finitas o fuera de rango.
  - Distancias geodésicas elipsoidales GRS80 (Vincenty) y áreas con aproximación authálica GRS80 (tolerancia relativa ≤ 0,01 % hasta 1° frente a área geodésica elipsoidal).
  - Contraste en la ficha entre el área reportada por la ANM (`_sigm.area_ha`) y el área de la geometría descargada calculada localmente; alerta explícita si difieren > 1 % o > 1 ha, sin reemplazar nunca el valor ANM.
  - Aviso legal exacto en la interfaz principal, pie del PDF, banda de las exportaciones PNG/JPEG (fuente bitmap propia sin dependencias) y README.
- **0.6.2 Sincronización, atomicidad y frescura:**
  - SQLite esquema v2 con tabla `layer_sync` (fuente, disponibilidad, versión de datos, último intento, última sincronización exitosa, último error, antigüedad, bytes y archivo).
  - Publicación transaccional por capa: descarga y validación estricta de esquema/geometrías, archivo GeoJSON versionado por hash inmutable, transacción SQLite única para datos + estado, rollback ante fallo y recuperación de huérfanos/temporales al iniciar. Migración automática de datos 0.5.0 (`status.json` + GeoJSON).
  - UI con estado de frescura por capa ("Sin datos locales", "Copia local · actualizada hace…", "Mostrando última versión válida…", "No disponible") y catálogo SIGM en vivo/caché/parcial con fecha de guardado.
- **0.6.3 Pruebas de integración HTTP:**
  - Servidor HTTP local basado en `std::net` y pruebas offline para 9 escenarios: respuesta correcta, HTTP 500, timeout, JSON malformado, esquema ArcGIS inesperado, una capa disponible y otra caída, datos incompletos, recuperación desde caché y fallo durante la persistencia.
  - Prueba clave: una sincronización fallida nunca destruye la última versión válida en SQLite ni su archivo versionado.
- **0.6.4 Guía y proyecto de ejemplo:**
  - `docs/GUIA-DE-USO.md` e importación de proyectos JSON; proyecto sintético `examples/proyecto-ejemplo.json` y datos 100 % sintéticos `examples/demo/demo_data.json` (sin información minera real).
- **0.6.5 Capturas:**
  - Capturas PNG de la app real y GIF de demostración en `docs/assets/`, verificados con `scripts/verify_assets.py`; detalle en `docs/CAPTURAS.md`.
- **0.6.6 Instalador y CI:**
  - Modo `--self-check` sin red ni GUI, versión 0.6.0, instalador Inno Setup Windows x64 por usuario (`dist/SIGM-Desktop-0.6.0-setup-x64.exe`) con `SHA256SUMS.txt`, scripts de construcción/prueba y workflow GitHub Actions (formato, clippy `-D warnings`, pruebas y job de empaquetado/prueba del instalador en runner Windows limpio).

## Verificación

- `cargo test --workspace --locked`: 111 pruebas OK, 0 fallos, 5 ignoradas (live ANM/ArcGIS y fixture demo).
- `cargo clippy --workspace --all-targets -- -D warnings`: sin warnings.
- `cargo build --release --workspace --locked`: OK.
- Instalador local: instalación silenciosa, `--self-check` (`status=ok`, `version=0.6.0`, `schema=2`, `legal_notice=ok`), apertura GUI, desinstalación limpia y sin accesos directos residuales (`docs/INSTALADOR-VERIFICACION.md`).
- Prueba del instalador en Windows x64 limpio (GitHub Actions `windows-latest`, run `52058573247`) y CI en verde: evidencia en `docs/VERIFICACION-0.6.0.md`.
- Instalador publicado: `SIGM-Desktop-0.6.0-setup-x64.exe`, 9 150 365 bytes, SHA-256 `1d6aa77dd94fe3b3f57a13e5233cc6d35b84910fb0b3adabbfcff8a57c10071b` (artefacto del job CI probado en runner Windows x64 limpio).
- Capturas: `py -3 scripts/verify_assets.py` → `assets OK`.

## Límites conocidos

- La app es un proyecto independiente sin afiliación con la ANM; no constituye certificación de títulos, derechos mineros, linderos, áreas ni situación jurídica.
- Las capas ANM se descargan con simplificación geométrica del servicio; el área de la geometría descargada puede diferir del área original reportada. El área local es una aproximación con tolerancia explícita y no sirve para efectos oficiales.
- Las pruebas live contra servicios ANM/ArcGIS permanecen ignoradas por defecto; las pruebas HTTP nuevas son offline.
- El directorio de datos por defecto conserva `co.sigm.desktop/v0.5` para migrar datos de la versión anterior.
- El mapa base requiere conexión para sus teselas; las capas locales, mediciones, ficha y aviso legal funcionan offline.

## Aviso legal

SIGM Desktop presenta información geográfica y minera obtenida de fuentes públicas y servicios externos. La información puede contener errores, diferencias de actualización o simplificaciones geométricas. Su visualización no constituye certificación de títulos, derechos mineros, linderos, áreas ni situación jurídica de los predios o concesiones. Para efectos oficiales, consulte las fuentes y autoridades competentes.
