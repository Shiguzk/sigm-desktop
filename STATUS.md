# SIGM Desktop — Estado de la versión 0.5.0

**Actualizado:** 2026-12-26  
**Versión:** 0.5.0 (Rust nativo)  
**Estado:** experimental, en desarrollo activo  
**Plataforma verificada:** Windows x64  

## Funcionalidad implementada

| Área | Implementación |
|---|---|
| Mapa nativo | Interfaz `egui`/`eframe` con `walkers`; 8 mapas base (Google, Esri, OSM, CARTO) y capa de referencia Esri |
| Datos ANM locales | Sincronización asíncrona de capas públicas de la ANM a SQLite embebido (`rusqlite`) con caché GeoJSON y progreso |
| Búsqueda | Búsqueda de texto completo con FTS5 y búsqueda espacial por extensión (`bbox`) |
| Capas en línea | Servicios ArcGIS REST de la ANM (`General_Base`, `Exclusive_Restriction`, `Cuadricula`, `Celda`) con estilos, opacidad y orden de dibujo |
| Herramientas | Medición de distancia y área, dibujo de punto/línea/polígono, captura de coordenadas (decimal, DMS, CTM12 EPSG:9377) |
| Snap | Ajuste configurable a vértices y bordes con tolerancia, filtro por capas y soporte para capas locales y en línea |
| Persistencia | Proyectos/escenas, preferencias, estilos y visibilidad en SQLite |
| Exportación | Imagen PNG/JPEG con título y banda de pie |
| Impresión | Hoja PDF con tamaño de página, orientación, escala, leyenda y capas/dibujos/coordenadas opcionales |
| Navegación | Paleta de comandos, atajos de teclado, búsqueda de registros e "ir a coordenada" |
| Histórico | Consulta de releases de Esri Wayback |

## Verificación reciente

| Área | Resultado |
|---|---|
| Pruebas | `cargo test --workspace --locked`: 53 OK, 0 fallos, 2 ignoradas |
| Build release | `cargo build --release --workspace --locked`: correcto |
| Smoke test | El ejecutable release abre la ventana "SIGM Desktop" y responde |
| Código | Workspace con 5 crates (`sigm-core`, `sigm-data`, `sigm-sources`, `sigm-map`, `sigm-app`) |

Las 2 pruebas ignoradas dependen de servicios en vivo de la ANM/ArcGIS o de una base local sembrada mediante `SIGM_DATA_DIR`.

## Límites conocidos

- Proyecto experimental en desarrollo: no es todavía una aplicación de producción.
- No incluye instalador, firma de código ni empaquetado distribuible; por ahora se compila desde la fuente.
- Solo se verificó en Windows x64.
- Requiere internet para descargar capas de la ANM, consultar servicios ArcGIS y cargar mapas base; la disponibilidad depende de servicios públicos de terceros.
- La extensión y calidad de los datos dependen de lo que publique la ANM en sus servicios.
- Los datos de la ANM y de los mapas base no se redistribuyen con el código.

## Estructura del workspace

| Crate | Rol |
|---|---|
| `sigm-core` | Geodesía (Web Mercator, CTM12, distancias y áreas), tipos y utilidades de tiempo |
| `sigm-data` | Persistencia SQLite local, búsqueda FTS5, proyectos y preferencias |
| `sigm-sources` | Clientes de servicios ANM/ArcGIS y catálogo de capas |
| `sigm-map` | Viewport y matemática de mapa |
| `sigm-app` | Binario `sigm-desktop` con la interfaz y la lógica de aplicación |

## Comandos

```powershell
cargo test --workspace --locked
cargo run -p sigm-app
cargo build --release --workspace --locked
```

Los datos locales se guardan en el directorio de datos del usuario (`co.sigm.desktop/v0.5`) salvo que se defina `SIGM_DATA_DIR`.