# Verificación técnica — Estabilización SIGM Desktop 0.6.x

**Fecha:** 2026-12-27  
**Repositorio:** `C:\Users\gusta\opensource-staging\sigm-desktop` (rama `main`, sin push)  
**Base:** versión `0.6.0` (workspace Rust 0.6.0 sin cambio de versión; sin release nuevo)  
**Entorno:** Windows, x64; `rustc 1.99.1 (58cf8f9c3 2026-10-13)`, `cargo 1.99.1 (5f94df478 2026-08-27)`  
**Estado:** comandos ejecutados con exit code 0.

## Comandos ejecutados

| Comando | Resultado |
|---|---|
| `cargo fmt --all` | exit 0 |
| `cargo fmt --all -- --check` | exit 0, sin diferencias |
| `cargo clippy --workspace --all-targets --all-features -- -D warnings` | exit 0, sin warnings |
| `cargo test --workspace --locked` | exit 0; **183 passed, 0 failed, 5 ignored** |
| `git diff --check` | exit 0 |

Notas de ejecución:

- Clippy 1.99 señaló inicialmente tres usos de `chunks_exact`/`chunks_exact_mut` en `crates/sigm-core/src/hash.rs` (`chunks_exact_to_as_chunks`); se sustituyeron por `as_chunks`/`as_chunks_mut` y la ejecución final quedó sin warnings.
- No se añadieron dependencias Cargo; `Cargo.toml` (versión `0.6.0`, `rust-version = "1.95"`) y `Cargo.lock` no se modificaron.

## Desglose de pruebas (`cargo test --workspace --locked`)

| Suite | Passed | Failed | Ignored |
|---|---:|---:|---:|
| `sigm-app` (unittests `src/main.rs`) | 102 | 0 | 3 |
| `sigm-app` (`tests/self_check.rs`) | 1 | 0 | 0 |
| `sigm-core` | 29 | 0 | 0 |
| `sigm-data` | 16 | 0 | 0 |
| `sigm-map` | 2 | 0 | 0 |
| `sigm-sources` (unittests) | 17 | 0 | 2 |
| `sigm-sources` (`tests/http_integration.rs`) | 16 | 0 | 0 |
| Doc-tests | 0 | 0 | 0 |
| **Total** | **183** | **0** | **5** |

Las 5 pruebas ignoradas se mantienen por diseño: 3 en `sigm-app` (`loads_seeded_departments`, `seed_demo_fixture`, `sync_departments_into_temp_db`) y 2 live en `sigm-sources` (`live_count_departments`, `live_catalog_and_export`). No se ejecutaron pruebas live ni smoke visual manual de la GUI.

Comparativa con la línea base 0.6.0 (commit `8e0eef9`): 111 passed, 0 failed, 5 ignored. Incremento de la estabilización: **+72 pruebas** (fases 1–7).

## Pruebas nuevas de la fase 7

- `sigm-core/src/hash.rs` (4 pruebas): vectores NIST de SHA-256 (`""`, `"abc"`, mensaje de 56 bytes y un millón de `a`), coherencia digest/hex, fronteras de padding y vectores de referencia FNV-1a 64 legado.
- `sigm-app/src/anm_sync.rs`:
  - `prepare_file_publishes_immutable_version_and_recover_cleans_partials`: comprueba el vector SHA-256 conocido de `abc`, longitud 64 y formato hexadecimal de `content_version`.
  - `prepare_file_rejects_same_size_existing_file_with_different_content`: regresión de archivo existente de igual tamaño con contenido distinto; se reemplaza por los bytes nuevos y no quedan temporales.
  - `recover_accepts_legacy_fnv1a64_version_and_rejects_tampering`: un archivo versionado con FNV-1a 64 de 0.6.0 valida y carga sin migración; si se altera, recovery lo marca como `HashMismatch`.
  - `recover_accepts_valid_referenced_file`: verifica que la publicación usa un `version_id` SHA-256 de 64 caracteres y que el nombre del archivo corresponde a esa versión.
  - `sync_success_publishes_versioned_file_and_state`: verifica que la sincronización real publica un archivo cuyo nombre y contenido coinciden con el SHA-256 calculado.
- `sigm-sources/src/arcgis.rs` y `tests/http_integration.rs`: la comprobación de `saved_at`/`last_complete_at` se contrasta con las fechas guardadas en `arcgis-catalog.json` en disco y con valor no vacío.

## Verificación de criterios de la fase 7

- **Hash de contenido:** SHA-256 puro en Rust en `sigm-core/src/hash.rs`, exportado desde `lib.rs`; `content_version` devuelve 64 hex; verificación y recuperación aceptan FNV-1a 64 legado (16 hex) para archivos existentes de 0.6.0.
- **`prepare_file`:** compara bytes completos del destino; prueba de regresión con igual tamaño y contenido distinto añadida.
- **Pruebas tautológicas:** auditoría del workspace sin patrones `assert_eq!(x, x)`; la comparación `saved_at` consigo mismo de `arcgis.rs` ya se había corregido en la fase 2; se reforzaron las aserciones de fechas contra el archivo en disco.
- **`main.rs`:** único ajuste funcional/visual en «Mis datos»: color de advertencia para métricas de área fuera de dominio o inválidas. Sin refactor masivo; decisión de organización documentada en `docs/NOTAS-ESTABILIZACION-0.6.x.md`.
- **Documentación:** `docs/NOTAS-ESTABILIZACION-0.6.x.md`, este archivo, `README.md`, `STATUS.md` y `docs/GUIA-DE-USO.md` actualizados; aviso legal de `README.md` y `docs/GUIA-DE-USO.md` conservado literal (verificado contra `sigm_core::legal::LEGAL_NOTICE`).
- **Fuera de alcance en fase 7:** no se reconstruyó el instalador, no se ejecutó el job CI `msrv` con Rust 1.95 localmente (toolchain local 1.99.1), no se ejecutaron pruebas live y no se hizo push.
