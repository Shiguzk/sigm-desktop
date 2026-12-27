# Verificación técnica — SIGM Desktop 0.6.0

**Fecha:** 2026-12-26  
**Entorno:** Windows 11 Pro, versión 10.0.26300, x64, host `NALEE`  
**Toolchain:** `rustc 1.99.1 (58cf8f9c3 2026-10-13)`, `cargo 1.99.1 (5f94df478 2026-08-27)`  
**Workspace:** `E:\Dev\sigm-desktop` (5 crates, edition 2024)

## Resumen de gates

| Etapa | Estado | Evidencia |
|---|---|---|
| 0.6.1 Geodesia elipsoidal y aviso legal verificable | Completada (sin smoke UI manual) | `docs/superpowers/plans/briefs/report-0.6.1.md`; vectores PROJ 9.8.1 y umbrales de tolerancia en `crates/sigm-core/src/geodesy.rs` |
| 0.6.2 Sincronización atómica y recuperable con estado por capa | Completada | `report-0.6.2.md`; esquema SQLite v2 con `layer_sync`, `AnmStore` versionado y recuperación |
| 0.6.3 Pruebas de integración HTTP sin Internet | Completada | `report-0.6.3.md`; 10 pruebas offline en `crates/sigm-sources/tests/http_integration.rs` y 9 en `sigm-app` |
| 0.6.4 Guía de uso y proyecto de ejemplo | Completada | `report-0.6.4.md`; `docs/GUIA-DE-USO.md`, `examples/proyecto-ejemplo.json`, `seed_demo_fixture` |
| 0.6.5 Capturas PNG/GIF de la app real | Completada | `docs/CAPTURAS.md`; 3 PNG 1360×840 y GIF 960×592 (12 frames, 2,96 MB) capturados con `scripts/capture_demo.ps1` y verificados con `scripts/verify_assets.py` (`assets OK`) |
| 0.6.6 Instalador Windows x64 con CI | Completada (G6: perfil limpio local + runner Windows x64 limpio de GitHub Actions) | Esta página, `docs/INSTALADOR-VERIFICACION.md` y runs de CI 52056997198 / 52057599211 |

## Verificación ejecutada el 2026-12-26

Todos los comandos se ejecutaron en `E:\Dev\sigm-desktop` con exit code 0.

| Comando | Resultado |
|---|---|
| `cargo fmt --all` / `cargo fmt --all -- --check` | OK, sin diferencias |
| `cargo check --workspace` | OK; `Cargo.lock` actualizado solo con las versiones de los 5 crates del workspace |
| `cargo test -p sigm-app --test self_check` | 1 passed, 0 failed |
| `cargo test --workspace --locked` | 111 passed, 0 failed, 5 ignored |
| `cargo clippy --workspace --all-targets -- -D warnings` | OK, 0 warnings |
| `cargo build --release -p sigm-app --locked` | OK; `target\release\sigm-desktop.exe` = 23 915 008 bytes |
| `powershell -ExecutionPolicy Bypass -File scripts\build_installer.ps1` | OK; `dist\SIGM-Desktop-0.6.0-setup-x64.exe` = 9 223 152 bytes, SHA-256 `a909b19d648c3149f624147fb9db0ad6006e0f2495da7c0afdf7a46e88bcab45` (build local final con README definitivo) |
| `powershell -ExecutionPolicy Bypass -File scripts\test_installer.ps1` | **PASS**, exit 0 (perfil limpio local) |
| `target\release\sigm-desktop.exe --self-check` con `SIGM_DATA_DIR` limpio | exit 0; `self-check.txt` con `status=ok`, `version=0.6.0`, `schema=2`, `legal_notice=ok` |

### Desglose de pruebas (`cargo test --workspace --locked`)

| Suite | Passed | Failed | Ignored |
|---|---:|---:|---:|
| `sigm-app` (unittests `src/main.rs`) | 53 | 0 | 3 |
| `sigm-app` (`tests/self_check.rs`) | 1 | 0 | 0 |
| `sigm-core` | 20 | 0 | 0 |
| `sigm-data` | 8 | 0 | 0 |
| `sigm-map` | 2 | 0 | 0 |
| `sigm-sources` (unittests) | 17 | 0 | 2 |
| `sigm-sources` (`tests/http_integration.rs`) | 10 | 0 | 0 |
| Doc-tests | 0 | 0 | 0 |
| **Total** | **111** | **0** | **5** |

Las 5 pruebas ignoradas son las live de ANM/ArcGIS (`live_count_departments`, `live_catalog_and_export`, dos pruebas live de la app) y `seed_demo_fixture`. No se ejecutaron pruebas live ni `scripts\capture_demo.ps1`.

### Versión y `Cargo.lock`

`Cargo.toml` pasó de `0.5.0` a `0.6.0` en `[workspace.package]`. Se comparó `Cargo.lock` antes y después de `cargo check --workspace`: solo cambiaron 5 líneas `version = "0.5.0"` → `version = "0.6.0"`, correspondientes a `sigm-app`, `sigm-core`, `sigm-data`, `sigm-map` y `sigm-sources`. No apareció ninguna dependencia externa nueva ni se editó el lock a mano.

### Modo `--self-check`

- Implementado en `crates/sigm-app/src/main.rs` (`run_self_check() -> i32`): no usa red ni GUI; abre/crea SQLite, valida `schema=2`, ejecuta `AnmStore::ensure` + `recover`, valida `LEGAL_NOTICE` y construye `AnmClient`/`ArcgisClient`; escribe `<data_dir>/self-check.txt` y devuelve 0 o 1.
- Prueba de integración: `crates/sigm-app/tests/self_check.rs`.
- Reporte del exe release con directorio limpio:

```text
status=ok
version=0.6.0
data_dir=E:\Temp\opencode\sigm-selfcheck-manual
db=E:\Temp\opencode\sigm-selfcheck-manual\sigm.sqlite
legal_notice=ok
schema=2
recovery=ok staging=0 orphans=0 migrated=0
anm_client=ok
arcgis_client=ok
```

### Aviso legal

`LEGAL_NOTICE` literal (419 caracteres) verificado por lectura UTF-8: presente en `README.md` = `True` y en `docs/GUIA-DE-USO.md` = `True`. La sección `## Aviso legal` de `README.md` no se modificó.

### Correcciones de clippy

`cargo clippy --workspace --all-targets -- -D warnings` reportó warnings preexistentes en código de etapas anteriores. Se corrigieron con cambios mínimos y sin dependencias nuevas:

- Aplicación mecánica de `cargo clippy --fix --allow-no-vcs --workspace --all-targets` (colapso de `if` anidados, agrupación de dígitos en literales de prueba, `is_multiple_of`, `chunks_exact`, closure redundante): `sigm-core/src/geodesy.rs` (parcial), `sigm-data/src/db.rs`, `sigm-sources/src/anm.rs`, `sigm-sources/src/arcgis.rs`, `sigm-app/src/tools.rs`, `sigm-app/src/main.rs`, `sigm-app/src/features.rs`, `sigm-app/src/anm_sync.rs`, `sigm-app/src/project_file.rs`.
- Ajustes manuales: agrupación de dígitos en `geodesy.rs` y `arcgis_layers.rs`; `#[expect(clippy::too_many_arguments, reason = "firma de dibujo de imagen PDF existente")]` en `pdf.rs`; alias `type LayerGroupRows` en `main.rs`.
- No se añadió `#[allow]` ni `.unwrap()`/`.expect()` en producción.

## CI y runner Windows x64 limpio (G6)

- **Run 52056997198** (push a main, commit `95a3f5a`): **success** (5m11s). Job `Test (Windows x64)`: formato, clippy -D warnings y 111 pruebas OK.
- **Run 52057591578** (push a main, commit `7e0f0df`): **success**. Job `Test (Windows x64)` en verde.
- **Run 52057599211** (`workflow_dispatch` sobre main, commit `7e0f0df`): **success** (7m). Jobs:
  - `Test (Windows x64)`: 1m45s, formato + clippy + pruebas OK.
  - `Instalador Windows x64`: 5m36s. Compiló el release, construyó el instalador con Inno Setup y ejecutó en el runner **Windows x64 limpio** `scripts\test_installer.ps1`: **PASS** con instalación silenciosa, verificación de archivos y hash, `--self-check` (`status=ok`, `version=0.6.0`, `schema=2`, `legal_notice=ok`), smoke GUI con `smoke.png` de 779 558 bytes, desinstalación silenciosa y sin accesos directos residuales. No se usó el fallback `-SkipGui`.
  - Artefacto subido: `SIGM-Desktop-0.6.0-setup-x64` (instalador 9 152 354 bytes, SHA-256 `4a7843b340176f2ecd7748e3c18f92b13740182810bb98fa711d1210329a695b`; exe instalado SHA-256 `f18beea24ab30dbb8dc25a7bb3395225af04f92d9addf691120950ccd282daab`, distinto al build local por diferencias de toolchain/entorno del runner).

- **Run 52058573247** (`workflow_dispatch` sobre main, commit `024b2b6`): **success**. Job `Test (Windows x64)` OK y job `Instalador Windows x64` (3m19s) PASS en runner limpio con GUI (`smoke.png` 779 633 bytes). Artefacto final: 9 150 365 bytes, SHA-256 `1d6aa77dd94fe3b3f57a13e5233cc6d35b84910fb0b3adabbfcff8a57c10071b`; exe instalado SHA-256 `ee130791b450a70584da00133a62b2ccd474491e4b659b3fb4ddfb7a163fcbe5`; descargado y hash verificado.

### Estado de G6

La prueba en Windows x64 limpio se cumplió en un runner hospedado de GitHub Actions (`windows-latest`), que es una VM Windows x64 limpia. El equipo local no tiene `WindowsSandbox.exe` ni permisos de Hyper-V, por lo que la evidencia limpia proviene del runner; la prueba local de perfil limpio también pasó (ver `docs/INSTALADOR-VERIFICACION.md`). Las 5 pruebas `#[ignore]` (live ANM/ArcGIS y `seed_demo_fixture`) siguen sin ejecutarse por diseño.
