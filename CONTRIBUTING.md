# Contribuir

SIGM Desktop es un proyecto personal de portafolio, pero los reportes de problemas y las propuestas de mejora son bienvenidos.

## Antes de abrir un issue

- Revisa [`README.md`](README.md) y [`STATUS.md`](STATUS.md), incluidos los límites conocidos.
- Indica sistema operativo, versión de Rust (`rustc --version`) y pasos para reproducir.
- No publiques rutas personales, credenciales ni datos sensibles.

## Pull requests

1. Mantén el cambio enfocado y describe qué problema resuelve.
2. Ejecuta las verificaciones:
   - `cargo test --workspace --locked`
   - `cargo build --release --workspace --locked`
3. Sigue las convenciones del código existente; la interfaz y la documentación están en español.
4. No subas binarios, bases de datos, archivos `.env`, rutas locales ni datos descargados de la ANM.
5. Al contribuir aceptas que tu aporte se publique bajo la licencia MIT del repositorio.

## Datos de la ANM

No incluyas datos extraídos de servicios de la ANM en el repositorio; la aplicación debe consumirlos en tiempo de ejecución y respetar los términos de la entidad.