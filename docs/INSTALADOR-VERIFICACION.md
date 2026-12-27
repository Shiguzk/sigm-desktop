# Verificación del instalador Windows x64 — SIGM Desktop 0.6.0

**Fecha:** 2026-12-26  
**Equipo:** `NALEE` — Windows 11 Pro, versión 10.0.26300, 64 bits  
**Toolchain:** `rustc 1.99.1 (58cf8f9c3 2026-10-13)`, `cargo 1.99.1 (5f94df478 2026-08-27)`  
**Inno Setup:** 6.7.3 (`C:\Users\gusta\AppData\Local\Programs\Inno Setup 6\ISCC.exe`)

## Artefactos

| Artefacto | Tamaño | SHA-256 |
|---|---:|---|
| `target\release\sigm-desktop.exe` | 23 915 008 bytes | `1d71c3ac355e84789b894d5cd04c7d22f095443c380fd6e236a40bca0cb2ef3f` |
| `dist\SIGM-Desktop-0.6.0-setup-x64.exe` | 9 222 985 bytes | `bb30e80704d50bd828b7e983ea65f828a815f7fea16d30bf9bbf515a37db20fa` |

`dist\SHA256SUMS.txt`:

```text
bb30e80704d50bd828b7e983ea65f828a815f7fea16d30bf9bbf515a37db20fa  SIGM-Desktop-0.6.0-setup-x64.exe
```

Estos valores corresponden al **build final**, compilado después de actualizar `README.md` y re-probado con `test_installer.ps1`. Un primer build previo a la actualización de `README.md` produjo el hash `ab38be1fec9625b2a0281750dc1fd3ce712cc0f32d0303bdc6bfd72365a4b0c2` (9 222 661 bytes), que quedó reemplazado.

`dist/` está en `.gitignore`; el instalador es un artefacto local y no se versiona. El archivo `LICENSE` (MIT, Copyright (c) 2026 Shiguzk) se añadió en la raíz del workspace de desarrollo porque `installer\sigm-desktop.iss` lo incluye y no existía en `E:\Dev\sigm-desktop`.

## Instalador y scripts

- `installer\sigm-desktop.iss`: Inno Setup 6, x64, instalación por usuario (`PrivilegesRequired=lowest`), español, salida `dist\SIGM-Desktop-0.6.0-setup-x64.exe`, incluye `sigm-desktop.exe`, `README.md` y `LICENSE`.
- `scripts\build_installer.ps1`: compila `cargo build --release -p sigm-app --locked`, localiza `ISCC.exe` (incluye `%LOCALAPPDATA%\Programs\Inno Setup 6\ISCC.exe`), compila el `.iss`, genera `dist\SHA256SUMS.txt` e imprime tamaño y hash.
- `scripts\test_installer.ps1`: instalación silenciosa en `E:\Temp\opencode\sigm-installer-test`, verificación de archivos y hash, smoke CLI `--self-check`, smoke GUI con captura PNG, desinstalación silenciosa y verificación de acceso directo residual; escribe `resultado.txt`.

## Comandos ejecutados

```powershell
powershell -ExecutionPolicy Bypass -File scripts\build_installer.ps1
powershell -ExecutionPolicy Bypass -File scripts\test_installer.ps1
```

### `build_installer.ps1` — exit code 0

```text
ISCC: C:\Users\gusta\AppData\Local\Programs\Inno Setup 6\ISCC.exe
Successful compile (7,516 sec). Resulting Setup program filename is:
E:\Dev\sigm-desktop\dist\SIGM-Desktop-0.6.0-setup-x64.exe
Instalador: E:\Dev\sigm-desktop\dist\SIGM-Desktop-0.6.0-setup-x64.exe
Tamano: 9222985 bytes
SHA-256: bb30e80704d50bd828b7e983ea65f828a815f7fea16d30bf9bbf515a37db20fa
```

### `test_installer.ps1` — exit code 0, PASS

Primera ejecución: **FAIL** en la aserción de `smoke.png` (136 bytes, imagen 16x16). Causa: `Process.MainWindowHandle` devolvió una ventana auxiliar sin título de 16x16 en lugar de la ventana principal de egui. Se corrigió `scripts\test_installer.ps1` para enumerar con `EnumWindows` las ventanas visibles con título del proceso y elegir la de mayor área (`>= 400x300`). No se modificó el instalador ni el binario.

Segunda ejecución:

```text
Instalador: E:\Dev\sigm-desktop\dist\SIGM-Desktop-0.6.0-setup-x64.exe
SHA-256 instalador: bb30e80704d50bd828b7e983ea65f828a815f7fea16d30bf9bbf515a37db20fa
SHA-256 exe instalado: 1d71c3ac355e84789b894d5cd04c7d22f095443c380fd6e236a40bca0cb2ef3f
Smoke PNG: E:\Temp\opencode\sigm-installer-test\smoke.png (1839294 bytes)
Resultado: E:\Temp\opencode\sigm-installer-test\resultado.txt
PASS
```

### `resultado.txt`

```text
fecha=2026-12-26 23:22:23 -05:00
equipo=NALEE
resultado=PASS
entorno=perfil limpio local (no VM / no Windows Sandbox)
installer=E:\Dev\sigm-desktop\dist\SIGM-Desktop-0.6.0-setup-x64.exe
clean_root=E:\Temp\opencode\sigm-installer-test
install_dir=E:\Temp\opencode\sigm-installer-test\install
installer_sha256=bb30e80704d50bd828b7e983ea65f828a815f7fea16d30bf9bbf515a37db20fa
expected_exe_sha256=1d71c3ac355e84789b894d5cd04c7d22f095443c380fd6e236a40bca0cb2ef3f
installed_exe_sha256=1d71c3ac355e84789b894d5cd04c7d22f095443c380fd6e236a40bca0cb2ef3f
self_check=status=ok
version=0.6.0
data_dir=E:\Temp\opencode\sigm-installer-test\data
db=E:\Temp\opencode\sigm-installer-test\data\sigm.sqlite
legal_notice=ok
schema=2
recovery=ok staging=0 orphans=0 migrated=0
anm_client=ok
arcgis_client=ok
smoke_png=E:\Temp\opencode\sigm-installer-test\smoke.png bytes=1839294 size=1376x879
uninstall=ok
shortcut_removed=C:\Users\gusta\AppData\Roaming\Microsoft\Windows\Start Menu\Programs\SIGM Desktop.lnk
```

## Contenido de `self-check.txt` (exe instalado)

```text
status=ok
version=0.6.0
data_dir=E:\Temp\opencode\sigm-installer-test\data
db=E:\Temp\opencode\sigm-installer-test\data\sigm.sqlite
legal_notice=ok
schema=2
recovery=ok staging=0 orphans=0 migrated=0
anm_client=ok
arcgis_client=ok
```

## Alcance de la prueba

- **Probado:** perfil limpio local. El instalador se instaló en `E:\Temp\opencode\sigm-installer-test\install` con `SIGM_DATA_DIR=E:\Temp\opencode\sigm-installer-test\data`, verificando instalación silenciosa, archivos instalados, hash del exe, `--self-check`, apertura de la ventana GUI (captura 1376x879, 1 839 294 bytes, píxel central RGB 64,85,140), cierre limpio, desinstalación silenciosa y ausencia del acceso directo.
- **No probado:** máquina/VM Windows x64 limpia ni Windows Sandbox. `C:\Windows\System32\WindowsSandbox.exe` no existe en este equipo. Por tanto **G6 no se declara cumplido** y el tag/release 0.6.0 queda bloqueado.

## Limitación y siguiente paso

Antes de publicar el release, ejecutar en una VM/Windows Sandbox Windows x64 limpia (idealmente sin red):

```powershell
powershell -ExecutionPolicy Bypass -File scripts\test_installer.ps1
```

y adjuntar el nuevo `resultado.txt` y `smoke.png` a este informe. El instalador y el exe no están firmados; SmartScreen puede advertir.
