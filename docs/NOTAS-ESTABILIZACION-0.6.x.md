# Notas de estabilización 0.6.x — SIGM Desktop

**Fecha:** 2026-12-27  
**Base:** `main` sobre la versión 0.6.0 (workspace Rust, 5 crates, edition 2024). La versión del workspace **no cambia** en esta estabilización: sigue siendo `0.6.0` y no se publica un release nuevo.  
**Alcance:** correcciones de integridad, fiabilidad y limpieza (fases 0–7 del plan de estabilización 0.6.x), sin nuevas funcionalidades.

> Este documento resume únicamente cambios implementados y verificados en el repositorio. Las pruebas live de ANM/ArcGIS continúan `#[ignore]` y no se ejecutaron; no hubo verificación visual manual de la GUI.

## Fase 1 — Geometrías y polígonos (`fix(geometry)`)

Archivo: `crates/sigm-app/src/features.rs`.

- `LoadedFeature` conserva todos los anillos (exteriores y agujeros) y añade `polygons: Vec<PolygonComponent>`; `Ring` mantiene su API.
- `Polygon` y cada componente de `MultiPolygon` se triangulan con `earcutr::earcut` pasando los índices de todos los agujeros; se validan los índices devueltos.
- `draw` y `draw_highlight` rellenan con la triangulación por componente (respetando huecos) y dibujan los contornos de todos los anillos.
- `contains` clasifica por componente: incluye interior y borde exterior, excluye interior y borde de agujeros; coordenadas no finitas devuelven `false`.
- Geometrías inválidas o degeneradas se descartan sin pánico (anillos con menos de 3 puntos, colineales, área nula o autointersección simétrica; huecos y componentes inválidos se omiten; datos malformados devuelven `None`).
- Pruebas añadidas: 11 pruebas nuevas (polígonos con uno y varios agujeros, multipolígonos con huecos, selección dentro/fuera/agujero/borde, mallas de relleno y geometrías inválidas).

## Fase 2 — Caché ArcGIS (`fix(arcgis-cache)`)

Archivos: `crates/sigm-sources/src/arcgis.rs`, `crates/sigm-sources/tests/http_integration.rs`, `crates/sigm-app/src/arcgis_layers.rs`, `crates/sigm-app/src/main.rs`.

- Estados explícitos de catálogo: `LiveComplete`, `LivePartial`, `Failed`, `CacheComplete`, `CachePartial`; `CatalogOutcome` expone `state`, `cached_services`, `last_complete_at` y estado por servicio (`ServiceOrigin::Live/Cache/Unavailable` con fecha real).
- Caché persistente por servicio en `arcgis-catalog.json` (`services: BTreeMap<service_id, {saved_at, layers}>`), con migración automática del formato legado sin perder fechas ni datos.
- Una consulta parcial actualiza solo los servicios que respondieron y conserva la entrada y fecha de los fallidos; nunca reemplaza `saved_at`/`last_complete_at` de la última caché completa. La consulta completa actualiza todos y ambas fechas.
- Sin respuesta de red: `CacheComplete` si la caché cubre todos los servicios, `CachePartial` si cubre alguno, `Failed` si no hay caché utilizable. La caché en memoria (TTL) se reporta como `Cache`, no como consulta viva completa.
- Combinación sin duplicados por `(service_id, layer_id)`.
- `arcgis_layers.rs`: avisos diferenciados para catálogo parcial, caché completa y caché parcial; error solo en `Failed`; `main.rs` muestra el aviso y solo etiqueta «Catálogo en vivo» cuando `LiveComplete`.
- Pruebas: escenarios de integración HTTP offline para consulta completa, parcial, fallos, recuperación desde caché, preservación de fechas, deduplicación, migración de caché legada y TTL en memoria; pruebas unitarias de `catalog_warning`.

## Fase 3 — Precisión geodésica y límites (`fix(geodesy)`)

Archivos: `crates/sigm-core/src/geodesy.rs`, `crates/sigm-app/src/tools.rs`.

- Área por exceso esférico exacto sobre la esfera authálica GRS80 mediante triangulación en abanico con ángulos sólidos con signo; frente a GeographicLib `PolygonArea` (elipsoide GRS80) el error relativo quedó ≤ 0,001 % en los vectores probados, con tolerancia documentada `AREA_REL_TOLERANCE = 1e-4` (0,01 %).
- Dominio validado: extensión ≤ 1° en latitud y ≤ 1° en longitud sobre la envolvente lat/lng, **sin envolver el antimeridiano** (`AREA_VALIDATED_MAX_EXTENT_DEG = 1.0`).
- Resultado tipado `AreaEvaluation::{WithinDomain, OutOfDomain, Invalid}` con `AreaMeasurement` y `AreaGeometryError` (`TooFewVertices`, `NonFinite`, `LatitudeOutOfRange`, `LongitudeOutOfRange`, `Degenerate`). `polygon_area_m2` conserva su firma y devuelve `0.0` en geometrías inválidas.
- `Shape::area_evaluation()` y `format_area_evaluation()`: dentro del dominio muestra el valor; fuera de dominio añade `(fuera de dominio, sin garantía)`; inválida muestra `Área inválida: <motivo>`. `MEASUREMENT_NOTE` documenta el dominio y las limitaciones.
- Pruebas: 18 vectores de referencia de GeographicLib dentro del dominio, límites de dominio (incluido cruce de antimeridiano), estimaciones fuera de dominio, rechazo de geometrías inválidas y coherencia entre evaluación tipada y wrapper escalar; en `tools.rs`, anotaciones de texto/estado y nota de medición.

## Fase 4 — Validación estricta de GeoJSON (`fix(geojson)`)

Archivo: `crates/sigm-app/src/anm_sync.rs`.

- `validate_ring`: mínimo 4 posiciones, cierre `primera == última`, al menos 3 vértices distintos y rechazo de posiciones repetidas (excepto el cierre).
- `validate_rings`, `validate_polygons`, `validate_lines`: validación de anillos exteriores e interiores, polígonos/multipolígonos no vacíos y líneas sin exigir cierre.
- `validate_collection` se ejecuta antes de serializar, escribir archivo y publicar en SQLite; un GeoJSON inválido no se persiste y no reemplaza la versión válida previa.
- Pruebas: anillo válido con agujero, anillo sin cierre, menos de 4 posiciones, posiciones repetidas, menos de 3 vértices distintos, agujero inválido, estructura Polygon/MultiPolygon inválida, colección mixta, datos ANM válidos (incluidos 3D) y sincronización que rechaza geometría inválida conservando la versión previa.

## Fase 5 — SQLite, versiones y recuperación (`fix(database)`, `fix(recovery)`)

Archivos: `crates/sigm-data/src/db.rs`, `crates/sigm-app/src/anm_sync.rs`, `crates/sigm-app/src/main.rs`.

### Base de datos

- `SCHEMA_VERSION = 2` se persiste con `PRAGMA user_version`; migraciones ordenadas: v1 esquema base y v2 columna `resync_reason` en `layer_sync`.
- `Db::open`/`open_in_memory` leen la versión real, rechazan versiones futuras o negativas con `DbError::IncompatibleSchema` sin tocar la base y migran versiones anteriores en transacciones por paso. Bases 0.6.0 con `user_version = 0` migran conservando datos.
- `Db::info()` devuelve la versión real; `Db::integrity_check()` ejecuta `PRAGMA integrity_check` y devuelve `DbError::Integrity` si no reporta `ok`.
- Métodos `mark_layer_resync`, `clear_layer_resync`, `layer_resync_reason`; publicar o guardar sincronización limpia la marca; `record_layer_failure` no restaura disponibilidad mientras exista marca.
- `--self-check` informa versión real, `integrity=ok/error`, esquema, capas afectadas y devuelve código 1 si la versión/integridad no son válidas o falla la escritura del informe.

### Recuperación y verificación de archivos

- `AnmStore::recover` enumera las versiones referenciadas en `layer_sync`, verifica por capa el nombre esperado `{layer}.{version_id}.geojson`, existencia, lectura, parseo GeoJSON, `validate_collection` y correspondencia de hash con `version_id`.
- Detecta faltantes, corruptos, hash incorrecto e inconsistencias de versión (`RecoveryIssueKind`), marca la capa afectada para resincronización (`unavailable`, `resync_reason`, `last_error`) conservando filas, versión y archivo referenciado, y limpia la marca si el archivo vuelve a ser válido. `load_geojson` no carga capas marcadas como no disponibles.
- Mantiene la limpieza de temporales de staging y huérfanos no referenciados; una publicación interrumpida antes del commit en SQLite deja el archivo nuevo como huérfano y conserva la versión anterior referenciada.
- Valida archivos legados antes de migrarlos; si son inválidos no los migra y reporta el problema.
- `prepare_file` compara el contenido completo del archivo existente (no solo el tamaño): si es idéntico reutiliza la versión y elimina el temporal; si difiere reemplaza el destino con el contenido nuevo.
- `run_sync` conserva `kept_previous = false` cuando la capa estaba marcada para resincronización.
- Pruebas añadidas en `db.rs`: versión nueva y persistida, reapertura, migración desde `user_version = 0` y `1`, rechazo de versiones futuras/negativas, rollback de migración fallida, base dañada detectada por `integrity_check` y self-check. En `anm_sync.rs`: archivo válido, faltante, corrupto, hash incorrecto, versión inconsistente, huérfanos, staging parcial, publicación interrumpida, cierre inesperado, resincronización de solo capas afectadas y reparación verificada.

## Fase 6 — CI, instalador y exportación (`fix(ci)`, `fix(export)`)

Archivos: `.github/workflows/ci.yml`, `scripts/test_installer.ps1`, `crates/sigm-app/src/export_footer.rs`.

- CI e instalador: eliminado el fallback `-SkipGui`; `test_installer.ps1` usa `-Mode Full` (GUI obligatoria) o `-Mode InstallOnly`; `Full` captura `smoke.png` y conserva diagnósticos en fallo; `-SimulateGuiFailure` verifica exit 1 sin ocultar el fallo. CI separa instalación/desinstalación del smoke GUI obligatorio, añade job `msrv` (Rust 1.95 declarado en `Cargo.toml`) y sube artefactos de diagnóstico en fallo.
- Pie legal de exportaciones: `footer_height` calcula con el ancho real y reserva hasta 2 líneas de metadatos; `draw_footer` adapta margen, banda y escala (2→1), reduce líneas de metadatos y usa interlineado compacto antes de recortar, con fallback seguro en imágenes diminutas. El aviso legal completo se conserva en PNG/JPEG.
- Pruebas añadidas en `export_footer.rs`: PNG/JPEG grandes y pequeños con encode/decode real, imágenes estrechas, metadatos de 1 y 2 líneas, alturas ajustadas, imágenes diminutas sin pánico y verificación de aviso legal completo.
- Verificación registrada en la fase 6 (worktree): instalador `SIGM-Desktop-0.6.0-setup-x64.exe` construido y probado en modo Full e InstallOnly; fallo GUI simulado con exit 1 esperado. Esa ejecución no se repitió en la fase 7 ni se hizo push.

## Fase 7 — Limpieza técnica y cierre (`chore(stabilization)`, `docs`)

- **Hash de contenido SHA-256:** nuevo módulo `crates/sigm-core/src/hash.rs` (exportado en `lib.rs`) con SHA-256 puro en Rust (FIPS 180-4), `sha256`, `sha256_hex`, y helpers legados `fnv1a64_hex`/`is_legacy_fnv1a64_hex`. Vectores de prueba NIST: cadena vacía, `abc`, mensaje de 56 bytes y un millón de `a`, además de fronteras de padding y vectores FNV-1a.
- **Versiones de contenido:** `anm_sync::content_version` devuelve SHA-256 hexadecimal de 64 caracteres para versiones nuevas. La verificación de archivos y recuperación acepta también versiones legadas FNV-1a 64 (16 hex) calculando FNV para esos IDs, de modo que bases y archivos existentes de 0.6.0 siguen validando sin migración destructiva; contenido alterado con ID legado también se detecta como `HashMismatch`. Pruebas: NIST en `content_version`, publicación real de sincronización con versión SHA-256 coherente con el archivo, recuperación de versión legada FNV válida y rechazo de su alteración.
- **`prepare_file`:** confirmada la comparación de bytes exactos de la fase 5; añadida prueba de regresión con archivo existente del mismo tamaño y contenido distinto (se reemplaza por los bytes nuevos y no queda temporal en staging).
- **Pruebas tautológicas:** la comparación `assert_eq!(cached.saved_at, cached.saved_at)` de `arcgis.rs` ya había sido corregida en la fase 2 (commit `3bb05c9`). La auditoría del workspace no encontró ningún `assert_eq!(x, x)`. Se reforzaron aserciones débiles: en `arcgis.rs` y `http_integration.rs` la fecha `saved_at` se contrasta con el archivo `arcgis-catalog.json` en disco y no vacía; en `anm_sync.rs` se sustituyó la recomputación trivial del hash por un vector conocido y comprobaciones de longitud/formato.
- **`main.rs`:** ajuste visual mínimo en «Mis datos»: la métrica de área se muestra con `theme::ACCENT` (color de advertencia) cuando la evaluación está fuera de dominio o es inválida, según el snippet de la fase 3. Sin otros cambios de comportamiento. Decisión de organización: `main.rs` (~3,6 mil líneas) concentra la UI y la orquestación de la app; no se divide en esta fase para no introducir riesgo funcional durante el cierre. Los módulos ya separados (`anm_sync`, `arcgis_layers`, `tools`, `features`, `print`, `export_footer`, `project_file`, `snap`, `basemaps`, `theme`, etc.) concentran la lógica de dominio; una separación posterior de paneles/estado queda como trabajo de una versión funcional futura (0.7.0).
- **Documentación:** este archivo, `docs/VERIFICACION-ESTABILIZACION-0.6.x.md`, actualización de `README.md`, `STATUS.md` y `docs/GUIA-DE-USO.md` (nota de dominio de mediciones, SHA-256 con compatibilidad FNV legada, recuperación y estados de catálogo).

## Límites conocidos tras la estabilización

- La garantía de área (0,01 %) aplica solo a polígonos simples con extensión ≤ 1° en latitud y longitud sin cruzar el antimeridiano; fuera de ese dominio el valor es una estimación sin garantía. No se detectan auto-intersecciones.
- Un archivo referenciado corrupto o con hash incorrecto permanece en disco hasta la resincronización; la capa queda no disponible y no se carga.
- Las pruebas live de ANM/ArcGIS no se ejecutaron; las pruebas de integración HTTP son offline.
- El job `msrv` (Rust 1.95) no se ejecutó localmente (toolchain local 1.99.1); queda a cargo de CI.
- No se regeneró el instalador ni se publicó release en la fase 7; la versión del workspace y `Cargo.lock` no cambiaron.
- `main.rs` no se refactorizó; la UI fue validada por compilación, clippy y pruebas, sin smoke visual manual en esta fase.

## Correcciones posteriores (2026-12-27)

- Caché ArcGIS en memoria: fechas reales de catálogo/caché preservadas (sin usar la hora de una consulta parcial como fecha de caché).
- Parser de geometrías: rechazo estricto de anillos malformados sin reconstrucción silenciosa; un anillo/componente inválido invalida el Polygon/MultiPolygon.
- Exportación PNG/JPEG: si el aviso legal no cabe, se amplía el lienzo para conservar el texto legal completo.
- Mapas base: 11 mapas públicos variados sin API key; retirados los mapas Google duplicados con alias legacy; por defecto Esri Hybrid.
