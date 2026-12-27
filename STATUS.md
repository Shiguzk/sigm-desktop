# SIGM Desktop — Estado de ejecución

**Actualizado:** 2026-12-27 (Rust 0.6.x: base 0.6.0 + estabilización 0.6.x integrada en `main`; sin release nuevo)
**Estado actual:** workspace **Rust 0.6.x** (5 crates, edition 2024). Las fases 1–7 de la estabilización 0.6.x están integradas en `main` sobre la base 0.6.0; la versión del workspace sigue siendo `0.6.0`.
**Historial heredado:** todo lo que aparece desde «Versión 0.4.1» hacia abajo (etapas M0–M6, app Electron/Node, SQLite de Electron, releases portables anteriores) es historial heredado de versiones anteriores y **no** describe la arquitectura ni el estado actual. La app actual es Rust nativo con `egui`/`eframe`.

## Estado 0.6.x actual

- Estabilización 0.6.x (fases 0–7) integrada en `main`: geometrías con agujeros y selección, caché ArcGIS completa/parcial recuperable, precisión geodésica delimitada (área con garantía solo con extensión ≤ 1° en lat y lng sin cruzar el antimeridiano; fuera de dominio es estimación sin garantía), validación estricta de GeoJSON, SQLite con versión real e integridad verificable, recuperación de archivos y hash SHA-256 con compatibilidad FNV-1a legada, CI/instalador y pie legal completo en exportaciones.
- Verificación de la estabilización (2026-12-27): `cargo fmt --all -- --check` OK, `cargo clippy --workspace --all-targets --all-features -- -D warnings` sin warnings y `cargo test --workspace --locked` con **183 pruebas OK, 0 fallos, 5 ignoradas**. Detalle en [`docs/VERIFICACION-ESTABILIZACION-0.6.x.md`](docs/VERIFICACION-ESTABILIZACION-0.6.x.md) y cambios en [`docs/NOTAS-ESTABILIZACION-0.6.x.md`](docs/NOTAS-ESTABILIZACION-0.6.x.md).
- Sin dependencias Cargo nuevas; `Cargo.toml` y `Cargo.lock` conservan la versión `0.6.0`.
- Mapas base (2026-12-27, rama `feat/basemaps`): 11 mapas públicos sin clave de API en `crates/sigm-app/src/basemaps.rs` (Esri Imagery, Esri Hybrid, Esri Street, OpenStreetMap, CARTO Claro, CARTO Voyager, Esri Topo, OpenTopoMap, Esri Terrain, Esri NatGeo y CARTO Oscuro). Se retiraron los endpoints no oficiales de Google; los slugs `google-satellite`, `google-hybrid` y `google-streets` se remapean a Esri. Mapa por defecto: `EsriHybrid`.

## Base 0.6.0 (historial inmediato)

La versión **0.6.0** está completa en el workspace Rust (5 crates, edition 2024), verificada localmente en Windows 11 x64 y en un runner Windows x64 limpio de GitHub Actions (`windows-latest`). La sección «Versión 0.4.1» y las siguientes describen versiones anteriores (incluidas M0–M6 y la app Electron) y se conservan como historial heredado.

| Etapa | Estado | Gate |
|---|---|---|
| 0.6.1 Geodesia elipsoidal y aviso legal verificable | Completada (sin smoke UI manual) | Cerrado |
| 0.6.2 Sincronización atómica y recuperable con estado por capa | Completada | Cerrado |
| 0.6.3 Pruebas de integración HTTP sin Internet | Completada | Cerrado |
| 0.6.4 Guía de uso y proyecto de ejemplo | Completada; verificación local con `cargo test` y fixture `seed_demo_fixture` | Cerrado |
| 0.6.5 Capturas PNG/GIF de la app real | 3 PNG 1360×840 y GIF 960×592 (12 frames) capturados de la app real con datos sintéticos; `docs/CAPTURAS.md` y `verify_assets.py` OK | Cerrado |
| 0.6.6 Instalador Windows x64 con CI | `--self-check`, versión 0.6.0, instalador, pruebas locales y CI; job `Instalador Windows x64` PASS en runner Windows x64 limpio de GitHub Actions (instalación silenciosa, self-check, GUI y desinstalación) | Cerrado |

### Verificación local 0.6.0 (2026-12-26)

- `cargo fmt --all -- --check`: OK.
- `cargo clippy --workspace --all-targets -- -D warnings`: OK, sin warnings (se corrigieron warnings preexistentes de estilos y se usó `#[expect(..., reason = "...")]` en dos firmas existentes).
- `cargo test --workspace --locked`: **111 pruebas OK, 0 fallos, 5 ignoradas** (app: 53 OK + 3 ignoradas; `tests/self_check.rs`: 1 OK; core: 20 OK; data: 8 OK; map: 2 OK; sources: 17 OK + 2 ignoradas; integración HTTP: 10 OK). Las 5 ignoradas son las pruebas live de ANM/ArcGIS y `seed_demo_fixture`.
- `cargo build --release -p sigm-app --locked`: OK; `target\release\sigm-desktop.exe` (23 915 008 bytes, SHA-256 `1d71c3ac355e84789b894d5cd04c7d22f095443c380fd6e236a40bca0cb2ef3f`).
- `powershell -ExecutionPolicy Bypass -File scripts\build_installer.ps1`: OK con Inno Setup 6.7.3; `dist\SIGM-Desktop-0.6.0-setup-x64.exe` y `dist\SHA256SUMS.txt` (hash final en `docs/INSTALADOR-VERIFICACION.md`).
- `powershell -ExecutionPolicy Bypass -File scripts\test_installer.ps1`: **PASS** en perfil limpio local y en runner Windows x64 limpio de GitHub Actions (instalación silenciosa, `--self-check` con `status=ok`, `version=0.6.0`, `schema=2`, `legal_notice=ok`, arranque GUI con captura `smoke.png`, desinstalación silenciosa y sin acceso directo residual).
- `--self-check` no requiere red ni GUI y escribe `<data_dir>\self-check.txt`; probado por `cargo test -p sigm-app --test self_check` y con el exe instalado.
- Evidencia completa: [`docs/VERIFICACION-0.6.0.md`](docs/VERIFICACION-0.6.0.md) y [`docs/INSTALADOR-VERIFICACION.md`](docs/INSTALADOR-VERIFICACION.md).

### Límites conocidos y pendientes

- **G6 cerrado con runner limpio**: Windows Sandbox no está disponible en el equipo local, por lo que la prueba en Windows x64 limpio se ejecutó en GitHub Actions `windows-latest` (workflow `CI`, job `Instalador Windows x64`), con instalación, self-check, GUI y desinstalación en PASS; evidencia en `docs/INSTALADOR-VERIFICACION.md`.
- CI remoto en verde en `main` (workflow `CI`: formato, clippy y pruebas; job de empaquetado en `workflow_dispatch`/tags).
- Las pruebas live de ANM y ArcGIS siguen `#[ignore]` y no se ejecutaron; las pruebas de integración HTTP son offline.
- Las capturas PNG/GIF (etapa 0.6.5) están en `docs/assets/` y verificadas (`scripts\verify_assets.py`); detalle en `docs/CAPTURAS.md`.
- Datos 0.5.0: la recuperación al iniciar migra automáticamente `data\anm\status.json` y los GeoJSON legados al formato versionado; el directorio de datos del usuario sigue siendo `co.sigm.desktop/v0.5` por compatibilidad.
- El instalador y el binario no están firmados; SmartScreen puede mostrar advertencia.

- Guía de uso: [`docs/GUIA-DE-USO.md`](docs/GUIA-DE-USO.md).
- Proyecto sintético de ejemplo: [`examples/proyecto-ejemplo.json`](examples/proyecto-ejemplo.json) y [`examples/demo/demo_data.json`](examples/demo/demo_data.json).
- Aviso legal literal en interfaz, PDF, exportaciones PNG/JPEG y `README.md`, tomado de `sigm_core::legal::LEGAL_NOTICE`.
- Licencia MIT solo para el código; datos, servicios y mapas base de terceros quedan fuera.

## Versión 0.4.1

| Cambio | Resultado |
|---|---|
| Capas de contexto | 121 capas de `General_Base`, `Exclusive_Restriction`, `Cuadricula` y `Celda` |
| Cuadrícula | Corregida: proyección Mercator exacta + `dynamicLayers` |
| Zonas de minería | Hachurado diagonal rojo sobre las áreas excluibles |
| Apariencia ANM | Estilo editable por capa: relleno, borde, opacidades y grosor |
| Identificadores | Interruptor para mostrar u ocultar `CELL_KEY_ID` |
| Activación por defecto | Cuadrículas y áreas excluibles activas al primer arranque |
| Snap | Alcanza capas de contexto, incluida la cuadrícula y la celda |
| Benchmark M0 | FPS medido en reposo, paneo y zoom; historial exportable |
| Proyectos M4 | Guardar/abrir/exportar la escena completa en SQLite |
| Preferencias | Persistidas en SQLite con migración desde `localStorage` |
| Resiliencia | Catálogo en caché en disco y aviso si la ANM no responde |
| Sin conexión | Imágenes de capas, catálogo y teselas ya vistas quedan en disco |
| Release | `release/0.4.1/SIGM Desktop-0.4.1-portable.exe`; 0.1.0–0.3.0 intactas |

Detalle en [`docs/NOTAS-VERSION-0.4.1.md`](docs/NOTAS-VERSION-0.4.1.md).

## Versión 0.3.0

| Cambio | Resultado |
|---|---|
| Importar | GPX, KML y KMZ además de CSV y GeoJSON |
| Medidas en el mapa | Distancia sobre la línea; área y perímetro sobre el polígono |
| Estilo por figura | Cada medición, dibujo y capa importada tiene su propia apariencia |
| Mapas base | 8 actuales de alta resolución; retirados históricos y tiempo real |
| Apariencia | Opacidad de relleno y de borde independientes |
| Release | `release/0.3.0/SIGM Desktop-0.3.0-portable.exe`; 0.1.0 y 0.2.0 intactas |

Detalle en [`docs/NOTAS-VERSION-0.3.0.md`](docs/NOTAS-VERSION-0.3.0.md).

### Versión 0.2.0

| Cambio | Resultado |
|---|---|
| Medir distancia / área | Corregido: el menú ya no se cierra al pulsar la opción |
| Snap | Incluye dibujos, importadas, mediciones y coordenadas |
| Exportar | Flujo independiente de impresión (PNG/JPEG 1×–3× con pie) |
| Apariencia | Color interior, borde, opacidad, grosor y punto por capa |
| Importar | CSV y GeoJSON reales; formatos falsos retirados |
| Release | `release/0.2.0/SIGM Desktop-0.2.0-portable.exe` |

Detalle en [`docs/NOTAS-VERSION-0.2.0.md`](docs/NOTAS-VERSION-0.2.0.md).

## Verificado

| Área | Resultado |
|---|---|
| Entorno | Node 24.20.0 · npm 11.16.0 · Electron 45 · Windows x64 |
| Build | `npm run typecheck` y `npm run build` sin errores |
| SQLite | `node:sqlite` 3.53.4 · FTS5 ✓ · R-Tree ✓ · **19.885 registros** (19.877 ANM + 8 demo) |
| Ventana | `contextIsolation` + `sandbox` + `nodeIntegration: false` + CSP |
| Mapa | MapLibre 6.15 · 11 mapas base en 3 categorías · canvas y worker OK |
| Datos ANM | 4/4 capas sincronizadas: 19.877 features en 29,6 s, sin errores |
| Búsqueda | FTS5 sobre ANM · `oro` = 6.013 coincidencias · filtros del lado servidor |
| Filtros | 16 estados · 24 modalidades · 73 departamentos distintos |
| CTM12 | EPSG:9377; origen (-73, 4) → E 5.000.000 / N 2.000.000; round-trip exacto |
| PMTiles | Lectura local v3 validada: fixture 468 B (1 tesela, 49 B) y Florencia 6,6 MB |
| Snap | RBush + `nearestPointOnLine`; prueba en smoke: mismo píxel cambia de coordenada al activar ajuste |
| Impresión | Diálogo 11×17 / 8.5×11 / A4, orientación y escala 1:500–1:12.000.000; hoja a sangre y **leyenda con mediciones, dibujos y coordenadas** verificadas con emulación `@media print` |
| Portable | `SIGM Desktop.exe` reconstruido: 115.558.737 B (SHA-256 `64C2B26E…`); smoke del portable y UI smoke sobre `release\win-unpacked` OK |
| Smoke test | API, SQLite, ANM, Wayback, filtros, PMTiles, medición guardada, leyenda de impresión y 5 capturas OK |

## Funcionalidad implementada

### M1 — Shell y catálogo

- Layout definitivo: toolbar, panel de capas, inspector (Filtros/Resultados/Ficha/Lab), status bar.
- Catálogo de 20 grupos / 49 capas con conteos, buscador y estados visuales.
- Búsqueda FTS5 con fallback LIKE, tolerancia básica a tildes y ficha de atributos.
- Filtros combinables por estado, modalidad, departamento y mineral/titular/expediente.
  Los filtros se aplican en SQLite sobre todo el catálogo, no solo sobre la página visible.
- Preferencias persistidas en `localStorage` (`sigm.prefs.v1`): mapa base, fecha, año,
  release de Wayback, paneles y pestaña del inspector.
- Barra de estado con SQLite/FTS5/R-Tree, registros ANM, coordenadas, zoom, FPS y versión.
- Paleta de comandos (Ctrl+K): búsqueda rápida de mapas base, herramientas, vistas y acciones con navegación por teclado.
- Modal de configuración: estado de base de datos local, botón para abrir directorio de datos en explorador, estado de capas ANM e información del runtime.

### M4 — Herramientas (medición, dibujo, coordenadas, exportación e impresión)

- Medición interactiva: distancia geodésica y área/perímetro en tiempo real con Turf.
  El botón **Guardar medición** la conserva en **Mis capas**; al cambiar de herramienta se
  autoguarda si tiene los puntos mínimos.
- Dibujo interactivo: punto, línea y polígono sobre el mapa, con guardado de figuras y exportación a GeoJSON.
- **Mis capas**: lista por elemento (mediciones con valor, dibujos y coordenadas con formato
  activo), con visibilidad individual, eliminar y "ir a coordenada". Contadores por categoría.
- **Persistencia de trabajo** en `localStorage` (`sigm.work.v1`): mediciones, dibujos,
  coordenadas y visibilidad de capas sobreviven al reinicio. Verificado en smoke (Distancia 1
  reaparece tras reiniciar).
- **Captura de coordenadas**: herramienta dedicada (`Ctrl+K` → "Coordenadas" o botón en toolbar) para:
  - Capturar coordenadas al hacer clic en el mapa (con soporte de *snapping* a vértices y bordes de capas ANM).
  - Entrada manual de lat/long con validación de rango.
  - Selector de formato: Lat/Long decimal (por defecto), DMS o CTM12 (EPSG:9377).
  - Etiqueta numerada sobre cada punto capturado: `1. lat 4.600000 - long -74.100000`.
  - Lista de coordenadas capturadas con exportación a CSV/GeoJSON y "ir a coordenada".
- **Ajuste (Snap) real**: índice espacial RBush construido una sola vez con las 19.877 features;
  consulta por ventana de 12 px alrededor del cursor, filtro por capas visibles y por capa
  seleccionada, y modos vértice / borde / ambos con punto más cercano real (`nearestPointOnLine`).
  Funciona en captura de coordenadas, medición y dibujo, tanto en `mousemove` como en `click`.
  En el smoke, el mismo píxel devuelve `4.59600, -73.95700` con snap y `4.59047, -73.96610` sin snap.
- **Impresión configurable**: diálogo previo con diseño (11 × 17 in, 8.5 × 11 in, A4), orientación
  (vertical/horizontal) y escala (actual o fija de 1:500 a 1:12.000.000). Inyecta `@page` con el
  tamaño elegido, oculta toda la UI, ajusta el mapa a la página y restaura centro/zoom al cerrar.
  La hoja impresa incluye mapa a sangre, barra de escala, atribución Esri, etiqueta de escala
  (`print-only`) y una **leyenda React** (`#sigm-print-legend`) con coordenadas capturadas
  visibles, mediciones guardadas (distancia/área), medición en curso, dibujos guardados y dibujo
  en curso. La leyenda se renderiza dentro del mapa, no se inyecta imperativamente en `body`.
- Exportación de resultados: botones directos en la pestaña Resultados para exportar la consulta a CSV o GeoJSON nativo con selector de archivo de Electron (`dialog.showSaveDialog`).

### M2 — Datos núcleo y mapas base (parcial)

- Ingesta real desde `SIGM/TenureLayers/MapServer`:
  - Título vigente: 6.253 polígonos.
  - Solicitud vigente: 8.094 polígonos.
  - Subcontrato: 324 polígonos.
  - Frentes ARE: 5.206 puntos.
- Descarga paginada, simplificación, caché GeoJSON, estado en disco y progreso por capa.
- Ingesta en SQLite (`anm_records` + `anm_fts`) con IDs estables y centroides para R-Tree.
- Render de las 4 capas ANM con visibilidad, opacidad, popups y selección.
- Mapas base actuales: Satelital, Claro, Topográfico, OSM, OpenTopoMap, Oscuro.
- Mapas base históricos: Esri Wayback (197 releases, 2014-02-20 → 2026-09-24) y
  Sentinel-2 anual 2016–2025 (EOX cloudless).
- Mapas base de tiempo real: VIIRS NOAA-20 diario, MODIS Terra diario y GOES-East GeoColor.
- Controles temporales: slider de releases Wayback, slider de año Sentinel-2 y selector de
  fecha GIBS con atajos (hoy, ayer, hace 7 días).
- Persistencia de la selección temporal entre reinicios.
- PMTiles: lectura validada; render de capas PMTiles y packs departamentales aún pendientes.

## Cambios técnicos relevantes

### Worker de MapLibre en producción

MapLibre 6 deriva el worker de `import.meta.url` y solo lo crea si la URL es `http(s)`. Bajo
`file://` devolvía `""`, y `new Worker("")` cargaba `index.html` como módulo.

Solución: `electron.vite.config.ts` expone `virtual:maplibre-worker`; `map/worker.ts` crea un
`Blob` y llama `setWorkerUrl(URL.createObjectURL(blob))`. No se usó `?raw` porque el `#` de la
ruta rompe la resolución de assets de Vite.

### ANM sin CORS en renderer

`annamineria.anm.gov.co` no envía cabeceras CORS. La descarga y la consulta ArcGIS se ejecutan
en el proceso principal con `fetch` de Node; el renderer solo recibe GeoJSON/estado por IPC.
Wayback también se resuelve en main porque su configuración S3 no expone CORS.

### Búsqueda y filtros

- `anm_records` guarda atributos normalizados y centroides; `anm_fts` es FTS5 external-content.
- `searchTitulos(query, limit, filters)` combina MATCH con cláusulas AND y devuelve el total real.
- `getFilterOptions()` entrega valores distintos de todo el catálogo para los selectores.
- El resultado vacío prioriza Título → Solicitud → Subcontrato → Frentes ARE.

### Mapas base temporales

- `map/basemaps.ts` centraliza IDs, categorías, URLs, fechas y atribución.
- Wayback: `waybackconfig.json` (197 releases), plantilla de tesela `{release}/{z}/{y}/{x}`.
- Sentinel-2: 2016 usa `s2cloudless_3857`; 2017+ usa `s2cloudless-{año}_3857`.
- GIBS: URL diaria `.../default/{fecha}/GoogleMapsCompatible_Level9/{z}/{y}/{x}.jpg`.
- GOES-East: fecha sin hora y `Level7`; responde PNG.
- VIIRS NOAA-20 se prefiere sobre SNPP porque SNPP tiene vacíos de cobertura.

## Métricas

- Búsqueda FTS de `oro`: **35,9 ms** en el smoke (6.013 coincidencias).
- Filtro `estado=Activo`: **6.356** coincidencias; `oro + Activo`: **1.650**.
- Sincronización ANM completa: **29,6 s**, 19.877 features, 23,3 MB de GeoJSON.
- FPS en reposo con mapa base: **~60 fps** (medición informal del smoke).
- Generación de espiga sintética: harness listo en **Lab** (10k/50k/100k/250k).
  La medición formal de FPS bajo carga sigue pendiente.

## Limitaciones conocidas

- La ruta del proyecto contiene `#`; Vite advierte. El workaround del worker evita el fallo,
  pero se recomienda mover el proyecto a una ruta sin `#`.
- `npm install` tarda ~7 min; Electron se instaló manualmente con
  `node node_modules/electron/install.js`.
- `annamineria.anm.gov.co` no permite CORS en renderer; todo pasa por IPC/main.
- Esri World Imagery no es cacheable para offline; usar Protomaps/IGAC/Sentinel.
- El ejecutable portable es unsigned; SmartScreen puede advertir. No hay icono `.ico` propio.
- El fixture PMTiles es de prueba (z0, cobertura 0–1°). Los packs reales llegan en M2/M3.
- Preferencias (`sigm.prefs.v1`) y trabajo del usuario (`sigm.work.v1`) en `localStorage`,
  no en SQLite como preveía el plan. El trabajo no está ligado a un proyecto/escena todavía.
- El popup/selección al hacer clic en el mapa ya no fuerza zoom 13; los resultados sí vuelan.
- Con 19.877 features en GeoJSON el primer render nacional tarda unos segundos; PMTiles debe
  reemplazar este camino para volúmenes mayores.
- **Fix**: Cambio de basemap mantiene capas ANM superpuestas (`map.moveLayer('basemap', 1)`).
- **Fix**: Solo se renderiza el basemap seleccionado; no hay precarga de los demás.
- El portable usa `%APPDATA%\sigm-desktop` (distinto de `%APPDATA%\Electron` en desarrollo).
  En el primer arranque solo se siembra Título vigente; el resto se descarga con **Sincronizar**.
- El smoke del portable escribe capturas en su carpeta temporal de extracción, que se borra al
  salir. Para capturas estables usar `release\win-unpacked\SIGM Desktop.exe` con `-WorkingDirectory`
  en la raíz del proyecto.
- El smoke inicial espera 12 s para que carguen los 23 MB de GeoJSON; el arranque real muestra
  los datos progresivamente.
- El ajuste (snap) usa una ventana de 12 px y prioriza candidatos por distancia a su bbox; en
  zoom muy bajo puede haber más de 60 candidatos y se evalúan solo los más cercanos.
- La escala fija se calcula para la latitud del centro del mapa (Web Mercator). En 1:500–1:2.000
  el ráster satelital se sobre-amplía (máximo nativo ~z18) y puede verse borroso.
- La impresión usa 96 dpi CSS; el tamaño físico depende de que el controlador de impresora respete
  el `@page` elegido. Los diseños disponibles son 11 × 17, 8.5 × 11 y A4.
- Medir FPS sintético 10k–250k con paneo/zoom automatizado.

## Próximos pasos

1. ~~Rebuild del portable y smoke del ejecutable empaquetado.~~ Verificado: 19.885 registros,
   4/4 capas, snap, medición guardada, leyenda de impresión y capturas UI; portable final
   115.558.737 B.
2. Render de PMTiles (protocolo MapLibre) y primer pack núcleo.
3. Preferencias en SQLite (migrar de localStorage).
4. Pack builder (tippecanoe/Docker) para paquetes departamentales offline.
5. ~~Mejora del snap a bordes (punto más cercano real en geometría).~~ Implementado con RBush +
   `nearestPointOnLine` y verificado en smoke.
6. ~~Plantillas de impresión oficiales (A3/A4/Letter) con leyenda y escala.~~ Implementado:
   11 × 17, 8.5 × 11, A4, orientación y escala 1:500–1:12.000.000.
7. ~~Leyenda de impresión con elementos del usuario.~~ Corregido: leyenda React con mediciones,
   dibujos y coordenadas; pendiente título editable (opcional).
8. Corregir colisión de IDs en `anm_records` (servicios que comparten `layerId`) y añadir
   `nombre`, bbox y R-Tree propio antes de ingerir las 6 capas núcleo restantes.

## Comandos

```powershell
npm run dev          # desarrollo
npm run build        # typecheck + build
npm run dist         # instalador NSIS
npm run dist:portable
```

Smoke test:

```powershell
$env:SIGM_SMOKE='1'; npx electron out/main/index.js
```

Smoke con capturas de coordenadas, snap, diálogo de impresión y hoja de impresión:

```powershell
$env:SIGM_SMOKE='1'; $env:SIGM_SMOKE_UI='1'; npx electron out/main/index.js
```

Sincronización ANM completa (sin UI):

```powershell
$env:SIGM_SYNC_TEST='1'; npx electron out/main/index.js
```


