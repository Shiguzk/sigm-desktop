# SIGM Desktop 0.6.0

Aplicación nativa de escritorio escrita en Rust para consultar y analizar información minera pública de la Agencia Nacional de Minería (ANM) de Colombia.

## Sobre este proyecto

Soy desarrollador independiente y este repositorio hace parte de mi portafolio personal. SIGM Desktop es una práctica real de programación asistida por IA: uso agentes de código para explorar, proponer, implementar y revisar, mientras yo defino el alcance, tomo las decisiones y verifico los resultados.

El objetivo es doble: practicar Rust y arquitectura de software construyendo una herramienta útil, y aprender a trabajar con IA de forma disciplinada, documentando el estado real del proyecto y sus límites.

> **Aviso:** proyecto independiente, sin afiliación con la ANM. La aplicación consulta servicios públicos de la ANM en tiempo de ejecución; no redistribuye sus datos.

## Estado

**Versión 0.6.0 — experimental y en desarrollo activo. Estabilización 0.6.x integrada en `main` (sin release nuevo).**

- Workspace Rust con 5 crates, edition 2024.
- Verificado en Windows 11 x64: `cargo test --workspace --locked` (183 pruebas OK, 0 fallos, 5 ignoradas), `cargo clippy --workspace --all-targets --all-features -- -D warnings` sin warnings y `cargo fmt --all -- --check` sin diferencias.
- Estabilización 0.6.x (fases 1–7): geometrías con agujeros y selección correcta, caché ArcGIS completa/parcial recuperable, límites geodésicos explícitos (área con garantía solo dentro del dominio ≤ 1° en lat/lng sin cruzar el antimeridiano), validación estricta de GeoJSON, SQLite con versión real e integridad verificable, recuperación de archivos y hash SHA-256 con compatibilidad FNV-1a legada, gates de CI/instalador y pie legal de exportaciones. Detalle en [`docs/NOTAS-ESTABILIZACION-0.6.x.md`](docs/NOTAS-ESTABILIZACION-0.6.x.md) y evidencia en [`docs/VERIFICACION-ESTABILIZACION-0.6.x.md`](docs/VERIFICACION-ESTABILIZACION-0.6.x.md).
- Instalador Windows x64 de la base 0.6.0: `dist\SIGM-Desktop-0.6.0-setup-x64.exe`, generado con [`scripts/build_installer.ps1`](scripts/build_installer.ps1) (requiere Inno Setup 6). Instalación silenciosa, `--self-check`, arranque de la GUI y desinstalación verificados en perfil limpio local y en un runner Windows x64 limpio de GitHub Actions (`windows-latest`, workflow `CI`, job `Instalador Windows x64`) con [`scripts/test_installer.ps1`](scripts/test_installer.ps1).
- El binario de release abre y responde en Windows.

Detalle de funcionalidades, verificación y límites en [`STATUS.md`](STATUS.md). Evidencia de la base 0.6.0 en [`docs/VERIFICACION-0.6.0.md`](docs/VERIFICACION-0.6.0.md), de la estabilización 0.6.x en [`docs/VERIFICACION-ESTABILIZACION-0.6.x.md`](docs/VERIFICACION-ESTABILIZACION-0.6.x.md) e informe del instalador en [`docs/INSTALADOR-VERIFICACION.md`](docs/INSTALADOR-VERIFICACION.md).

## Guía de uso

La guía completa de instalación, capas, coordenadas, mediciones, exportación, proyectos y solución de problemas está en [`docs/GUIA-DE-USO.md`](docs/GUIA-DE-USO.md).

## Proyecto de ejemplo

En [`examples/proyecto-ejemplo.json`](examples/proyecto-ejemplo.json) hay un proyecto sintético de ejemplo centrado en Bogotá (mapa base OSM, capas `titulo-vigente`, `departamento` y `municipio`, formato de coordenadas CTM12). Para abrirlo, use **Proyectos > Importar proyecto (.json)** en la app o inicie con la variable `SIGM_OPEN_PROJECT` apuntando al archivo.

Los datos de ejemplo de [`examples/demo/demo_data.json`](examples/demo/demo_data.json) son 100 % sintéticos: no contienen expedientes, titulares ni geometrías reales. Nombres como `Departamento Ejemplo`, `Titular Ejemplo Uno` o expedientes como `EJEMPLO-001` existen solo para probar la app y el contraste de áreas.

## Funcionalidades

- **Mapa nativo** con `egui`/`eframe` y `walkers`, con 11 mapas base públicos sin clave de API: Esri World Imagery, Esri Imagery + referencias, Esri World Street Map, OpenStreetMap, CARTO Claro (Positron), CARTO Voyager, Esri World Topo, OpenTopoMap, Esri World Terrain, Esri NatGeo y CARTO oscuro (Dark Matter). Los slugs antiguos `google-satellite`, `google-hybrid` y `google-streets` se remapean a sus equivalentes Esri.
- **Datos locales de la ANM en SQLite** (`rusqlite` embebido): sincronización asíncrona de capas públicas con progreso y caché GeoJSON, búsqueda de texto completo con FTS5 y consultas por extensión geográfica.
- **Capas SIGM en línea** mediante servicios ArcGIS REST de la ANM (`General_Base`, `Exclusive_Restriction`, `Cuadricula`, `Celda`) con estilos, opacidad y orden de dibujo.
- **Herramientas de mapa**: medición de distancia y área geodésica, dibujo de puntos, líneas y polígonos, captura de coordenadas en formato decimal, DMS o CTM12 (EPSG:9377), y *snap* configurable a vértices y bordes.
- **Proyectos y persistencia**: proyectos/escenas, preferencias, estilos y visibilidad de capas en SQLite; historial de releases de Esri Wayback.
- **Exportación e impresión**: exportar mapa a PNG/JPEG con título y banda de pie; generar hoja PDF con tamaño de página, orientación, escala y leyenda.
- **Productividad**: paleta de comandos, atajos de teclado, búsqueda de registros y navegación "ir a coordenada".

## Capturas

![Mapa principal](docs/assets/01-mapa-principal.png)
![Medición de área](docs/assets/02-medicion-area.png)
![Ficha con contraste de área](docs/assets/03-ficha-area.png)
![Demostración animada](docs/assets/demo-sigm.gif)

Capturas de la aplicación real con datos sintéticos de ejemplo; detalles y procedimiento en [`docs/CAPTURAS.md`](docs/CAPTURAS.md).

## Stack

| Componente | Tecnología |
|---|---|
| Lenguaje | Rust 1.95+ (edition 2024) |
| Interfaz | `egui` / `eframe` 0.37 |
| Mapa | `walkers` 0.65, `earcutr` |
| Datos | `rusqlite` 0.41 (SQLite embebido, FTS5) |
| Red | `reqwest` 0.13 |
| Serialización | `serde`, `serde_json` |
| Escritorio | `rfd` (diálogos de archivo), `image` |

## Arquitectura

```text
crates/
  sigm-core/      Geodesía (Web Mercator, CTM12, distancias y áreas), tipos, tiempo y hash SHA-256
  sigm-data/      Persistencia SQLite: features, búsqueda FTS5, proyectos y preferencias
  sigm-sources/   Clientes de servicios ANM/ArcGIS y catálogo de capas
  sigm-map/       Viewport y matemática de mapa
  sigm-app/       Binario `sigm-desktop`: interfaz egui, sincronización, capas, snap,
                  herramientas, exportación, impresión PDF y mapas base
```

## Requisitos

- Windows x64 (plataforma verificada).
- Rust 1.95 o superior con toolchain MSVC (`rustup`).
- Conexión a internet para consultar servicios públicos de la ANM/ArcGIS y mapas base.

## Compilar y ejecutar

```powershell
cargo test --workspace --locked
cargo run -p sigm-app
cargo build --release --workspace --locked
```

El binario de release se genera en `target\release\sigm-desktop.exe`.

Para inicializar dependencias sin compilar:

```bash
./setup.sh
```

## Variables de entorno

Ninguna variable es obligatoria. Ver [`.env.example`](.env.example):

| Variable | Uso |
|---|---|
| `SIGM_DATA_DIR` | Sobrescribe el directorio de datos local (por defecto se usa el directorio de datos del usuario, `co.sigm.desktop/v0.5`) |
| `SIGM_SPIKE_BENCH` | Activa el benchmark sintético interno al iniciar |
| `SIGM_OPEN_PROJECT` | Ruta a un JSON de proyecto para abrir al iniciar (por ejemplo `examples\proyecto-ejemplo.json`) |

## Documentación

- [`STATUS.md`](STATUS.md): estado funcional, verificación reciente y límites conocidos.
- [`docs/GUIA-DE-USO.md`](docs/GUIA-DE-USO.md): guía de uso de la aplicación.
- [`docs/VERIFICACION-0.6.0.md`](docs/VERIFICACION-0.6.0.md): verificación técnica consolidada de la versión 0.6.0.
- [`docs/NOTAS-ESTABILIZACION-0.6.x.md`](docs/NOTAS-ESTABILIZACION-0.6.x.md): cambios implementados y verificados de la estabilización 0.6.x por fase.
- [`docs/VERIFICACION-ESTABILIZACION-0.6.x.md`](docs/VERIFICACION-ESTABILIZACION-0.6.x.md): comandos, resultados y conteo final de pruebas de la estabilización 0.6.x.
- [`docs/INSTALADOR-VERIFICACION.md`](docs/INSTALADOR-VERIFICACION.md): verificación del instalador Windows x64.
- [`docs/CAPTURAS.md`](docs/CAPTURAS.md): capturas PNG y GIF de la aplicación real.
- [`CONTRIBUTING.md`](CONTRIBUTING.md): cómo reportar problemas o proponer cambios.
- [`CLAUDE.md`](CLAUDE.md): guía técnica para agentes de código que colaboren en el repositorio.

## Datos, servicios y marcas

- Los datos, capas, servicios y marcas de la **Agencia Nacional de Minería (ANM)** y de los proveedores de mapas base (Esri, National Geographic, OpenStreetMap, OpenTopoMap, CARTO, entre otros) pertenecen a sus respectivos titulares y se rigen por sus propios términos de uso.
- La licencia MIT de este repositorio cubre únicamente el código fuente aquí publicado. No otorga derechos sobre datos, teselas, imágenes ni servicios de terceros.
- El uso que hagas de los servicios de terceros consultados por la aplicación es tu responsabilidad.

## Aviso legal

SIGM Desktop presenta información geográfica y minera obtenida de fuentes públicas y servicios externos. La información puede contener errores, diferencias de actualización o simplificaciones geométricas. Su visualización no constituye certificación de títulos, derechos mineros, linderos, áreas ni situación jurídica de los predios o concesiones. Para efectos oficiales, consulte las fuentes y autoridades competentes.

## Licencia

Código bajo licencia [MIT](LICENSE). Copyright © 2026 Shiguzk.