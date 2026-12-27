# Capturas de la aplicación - SIGM Desktop 0.6.0

**Fecha:** 2026-12-26  
**Entorno:** Windows 11 Pro 10.0.26300 x64, sesión de escritorio interactiva 1360×840.  
**Binario:** `target\release\sigm-desktop.exe` (release 0.6.0, SHA-256 `1d71c3ac355e84789b894d5cd04c7d22f095443c380fd6e236a40bca0cb2ef3f`).  
**Datos:** `examples/demo/demo_data.json` + `examples/proyecto-ejemplo.json`, 100 % sintéticos (sin datos mineros reales).

## Contenido

| Archivo | Dimensiones / tamaño | Qué muestra |
|---|---|---|
| `docs/assets/01-mapa-principal.png` | 1360×840, ~1,23 MB | App real con el proyecto de ejemplo cargado, capas locales con frescura ("Copia local · actualizada hace menos de 1 min"), catálogo SIGM en vivo y barra de aviso legal completa. |
| `docs/assets/02-medicion-area.png` | 1360×840, ~1,34 MB | Herramienta Medir área activa con polígono dibujado (503.332 km²), pestaña "Mis datos" y nota de tolerancia GRS80/authálica (≤ 0.01 % hasta 1°), aviso legal visible. |
| `docs/assets/03-ficha-area.png` | 1360×840, ~0,88 MB | Ficha de un registro sintético (`EJEMPLO-002`): Área reportada por ANM 2600.00 ha frente a área de la geometría descargada calculada localmente 3067.72 ha, con discrepancia (+17.99 %) y sin reemplazar el valor ANM; aviso legal visible. |
| `docs/assets/demo-sigm.gif` | 960×592, 12 frames, ~2,96 MB | Secuencia animada de la app real: alternar visibilidad de capa, zoom +/-, dibujo de medición de área, apertura de ficha. |

## Procedimiento reproducible

```powershell
cargo build --release -p sigm-app
Remove-Item -Recurse -Force 'E:\Temp\opencode\sigm-demo' -ErrorAction SilentlyContinue
$env:SIGM_DATA_DIR = 'E:\Temp\opencode\sigm-demo'
cargo test -p sigm-app seed_demo_fixture -- --ignored --nocapture
powershell -ExecutionPolicy Bypass -File scripts\capture_demo.ps1 -Gif
py -3 scripts\build_gif.py
py -3 scripts\verify_assets.py
```

`scripts\capture_demo.ps1` lanza el binario real con `SIGM_OPEN_PROJECT=examples\proyecto-ejemplo.json`, enfoca la ventana, hace clics reales y captura el área cliente con `System.Drawing`; `scripts\build_gif.py` ensambla los frames con Pillow y `scripts\verify_assets.py` comprueba dimensiones, contraste, frames y tamaño. No se generaron ni editaron imágenes fuera de la captura de la app real.

## Verificación

```text
01-mapa-principal.png: 1360x840 1234831 bytes stddev=271.3
02-medicion-area.png: 1360x840 1336866 bytes stddev=274.1
03-ficha-area.png: 1360x840 881614 bytes stddev=268.1
demo-sigm.gif: frames=12 2960960 bytes (960, 592)
assets OK
```

La barra de aviso legal es visible en las tres capturas y en los frames del GIF. El mapa base OSM requiere red para sus teselas; las capas locales, la medición, la ficha y el aviso legal funcionan con datos locales.
