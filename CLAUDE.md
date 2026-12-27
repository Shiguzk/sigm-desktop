# CLAUDE.md

Guía para agentes de código que trabajen en este repositorio. SIGM Desktop 0.5.0 es una aplicación nativa de escritorio en Rust (workspace de 5 crates) para consultar y analizar información minera pública de la ANM de Colombia.

## Comandos

```powershell
cargo test --workspace --locked
cargo build --release --workspace --locked
cargo run -p sigm-app
```

El binario de release queda en `target\release\sigm-desktop.exe`.

## Arquitectura

- `crates/sigm-core`: geodesía (Web Mercator, CTM12 EPSG:9377, distancias y áreas), tipos y tiempo.
- `crates/sigm-data`: SQLite local con `rusqlite` (features, búsqueda FTS5, proyectos y preferencias).
- `crates/sigm-sources`: clientes `reqwest` para servicios ANM/ArcGIS y catálogo de capas.
- `crates/sigm-map`: viewport y matemática de mapa.
- `crates/sigm-app`: binario `sigm-desktop` con `egui`/`eframe`; módulos `main.rs`, `anm_sync.rs`, `arcgis_layers.rs`, `basemaps.rs`, `features.rs`, `snap.rs`, `tools.rs`, `print.rs`, `pdf.rs`, `theme.rs`.

## Reglas para cambios

- No editar `Cargo.lock` a mano; usar `cargo` si hace falta actualizarlo.
- Evitar `.unwrap()` y `.expect()` fuera de pruebas; propagar errores con `?` o `map_err`.
- Mantener consistencia con el estilo existente; la interfaz y la documentación están en español.
- No agregar dependencias sin justificarlo en el PR.
- Nunca incluir secretos, rutas locales de usuario, correos personales, binarios, bases de datos ni datos descargados de la ANM.
- Los datos y servicios de terceros (ANM, proveedores de mapas base) no se empaquetan ni redistribuyen en el repositorio.
- Los reportes de pruebas o agentes no se versionan.

## Verificación antes de terminar

- Ejecutar `cargo test --workspace --locked` y `cargo build --release --workspace --locked`.
- Si el cambio toca la interfaz, ejecutar la app y verificar que abre y responde.
- Reportar los comandos ejecutados y su resultado real; no afirmar éxito sin salida exitosa.