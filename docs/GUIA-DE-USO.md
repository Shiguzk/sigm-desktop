# Guía de uso de SIGM Desktop 0.6.0

Guía práctica para instalar, configurar y usar SIGM Desktop 0.6.0 en Windows x64. Describe la interfaz, los datos locales, las capas de contexto, las mediciones, la exportación, los proyectos de ejemplo y la solución de problemas.

## Contenido

1. [Qué es y qué no es](#1-qué-es-y-qué-no-es)
2. [Requisitos e instalación](#2-requisitos-e-instalación)
3. [Primeros pasos](#3-primeros-pasos)
4. [Capas de contexto SIGM (ArcGIS)](#4-capas-de-contexto-sigm-arcgis)
5. [Coordenadas](#5-coordenadas)
6. [Mediciones y dibujo](#6-mediciones-y-dibujo)
7. [Área ANM vs área de la geometría descargada](#7-área-anm-vs-área-de-la-geometría-descargada)
8. [Aviso legal](#8-aviso-legal)
9. [Exportar e imprimir](#9-exportar-e-imprimir)
10. [Proyectos y ejemplo](#10-proyectos-y-ejemplo)
11. [Datos locales y caché](#11-datos-locales-y-caché)
12. [Solución de problemas](#12-solución-de-problemas)
13. [Desarrollo y pruebas](#13-desarrollo-y-pruebas)
14. [Licencia y datos](#14-licencia-y-datos)

## 1. Qué es y qué no es

SIGM Desktop es una aplicación nativa de escritorio escrita en Rust para consultar y analizar información geográfica y minera pública de Colombia. Integra capas locales de la Agencia Nacional de Minería (ANM) en SQLite y capas de contexto en línea mediante servicios ArcGIS REST.

- **Proyecto independiente:** no tiene afiliación, patrocinio, respaldo ni representación de la ANM ni de otras entidades públicas o privadas.
- **No es certificación oficial:** su visualización y sus cálculos no constituyen certificación de títulos, derechos mineros, linderos, áreas ni situación jurídica de los predios o concesiones. Para efectos oficiales, consulte las fuentes y autoridades competentes.
- **Datos de terceros:** la información proviene de fuentes públicas y servicios externos consultados en tiempo de ejecución. Puede contener errores, diferencias de actualización o simplificaciones geométricas.
- **Licencia limitada:** la licencia MIT cubre únicamente el código fuente. No otorga derechos sobre datos, servicios, marcas, teselas ni imágenes de terceros.

## 2. Requisitos e instalación

### Requisitos

- Windows x64 (plataforma verificada).
- Rust 1.95 o superior con toolchain MSVC (`rustup`) para compilar desde el código fuente. El workspace usa Rust edition 2024.
- Conexión a Internet para consultar los servicios de la ANM/ArcGIS y descargar teselas de los mapas base. La app puede funcionar con datos locales y catálogos en caché cuando no hay red (ver sección 11).
- Opcional para desarrollo y artefactos: Python 3 con Pillow (`py -3 -m pip install pillow`), e Inno Setup 6 para generar el instalador.

### Ejecutar con Cargo

Desde la raíz del repositorio:

```powershell
cargo run -p sigm-app
```

El paquete es `sigm-app` y el binario generado se llama `sigm-desktop.exe`. Para compilar y ejecutar la versión release:

```powershell
cargo build --release -p sigm-app --locked
.\target\release\sigm-desktop.exe
```

### Instalar con el instalador (etapa 0.6.6)

El instalador de Windows x64 se genera en `dist\SIGM-Desktop-0.6.0-setup-x64.exe`. Para construirlo:

```powershell
powershell -ExecutionPolicy Bypass -File scripts\build_installer.ps1
```

El script compila `sigm-app` en release, invoca Inno Setup 6 (`installer\sigm-desktop.iss`) y escribe el hash en `dist\SHA256SUMS.txt`. Después, ejecute el instalador con doble clic o de forma silenciosa:

```powershell
.\dist\SIGM-Desktop-0.6.0-setup-x64.exe
# Instalación silenciosa:
.\dist\SIGM-Desktop-0.6.0-setup-x64.exe /VERYSILENT /SUPPRESSMSGBOXES /NORESTART
```

El instalador crea el acceso directo `SIGM Desktop`, instala `sigm-desktop.exe`, `README.md` y `LICENSE`, y agrega la entrada de desinstalación. El binario no está firmado digitalmente; Windows SmartScreen puede mostrar una advertencia.

Para probar instalación, `--self-check`, inicio de la GUI y desinstalación en un perfil limpio:

```powershell
powershell -ExecutionPolicy Bypass -File scripts\test_installer.ps1
```

Los resultados de verificación del instalador se documentan en `docs/INSTALADOR-VERIFICACION.md`.

## 3. Primeros pasos

1. Inicie la app con `cargo run -p sigm-app` o con el ejecutable instalado.
2. El mapa se abre con un mapa base seleccionable desde la barra superior, por defecto `Satélite + límites` (Esri Imagery + referencias). Hay 11 mapas base públicos sin clave de API: `Satélite detallado`, `Satélite + límites`, `Calles (Esri)`, `OpenStreetMap`, `Claro` (CARTO Positron), `Voyager` (CARTO), `Topográfico` (Esri World Topo), `OpenTopoMap`, `Relieve` (Esri World Terrain), `NatGeo` y `Oscuro` (CARTO Dark Matter). Los proyectos o preferencias guardados con `google-satellite`, `google-hybrid` o `google-streets` se abren como `esri-imagery`, `esri-hybrid` o `esri-street`.
3. La barra de **aviso legal** aparece siempre en la parte inferior de la ventana, encima de la barra de estado. No se oculta al cerrar el panel lateral.
4. En el panel lateral, abra la pestaña **Capas**. Si aún no hay datos, verá la tarjeta **Sin datos locales ANM** con el botón **Descargar Título vigente**.
5. En **Capas ANM (Local)** use:
   - **Sincronizar**: sincroniza las capas marcadas o, si no hay ninguna marcada, `Título vigente`.
   - **Todo**: descarga todas las capas ANM locales.
6. Mientras se descarga, la barra de progreso muestra `<capa> — <descargados>/<total>`. Los botones de sincronización quedan deshabilitados hasta terminar. Al finalizar, cada capa publicada queda disponible para visualizar y buscar sin conexión.

### Estados de una capa ANM local

Cada capa muestra su estado de frescura. El texto «actualizada» siempre describe una **copia local**, no un flujo en vivo:

- `Sin datos locales`: la capa nunca se descargó.
- `Copia local · actualizada hace ...`: última sincronización exitosa. Es una copia local guardada en disco, no un flujo en vivo. La antigüedad se muestra como `hace menos de 1 min`, `hace 2 min`, `hace 2 h`, `hace 2 días` o `sin fecha`.
- `Mostrando última versión válida (caché local, hace ...); el último intento falló`: el intento más reciente falló, pero se conserva y muestra la última versión válida anterior.
- `No disponible · el último intento falló`: el intento falló y no existe una versión válida previa que se pueda mostrar.

Al pasar el cursor sobre el estado de una capa (hover) se muestra: fuente, último intento, última sincronización exitosa, versión de datos, estado y último error completo. El conteo a la derecha solo aparece cuando la capa tiene datos locales; si no, muestra `-`.

Cada fila de capa incluye una casilla para mostrar u ocultar la capa y una muestra de color. En **Estilos y opacidad** puede cambiar color, relleno y grosor por capa, o pulsar **Restablecer estilos**. En **Orden de dibujo** puede reordenar las capas visibles.

### Búsqueda y datos propios

- **Buscar**: búsqueda de texto completo en SQLite (FTS5) sobre los registros locales. Escriba al menos 2 caracteres. Al hacer clic en un resultado se abre la ficha del registro. Debajo de los resultados está **Ir a coordenada**.
- **Mis datos**: lista las mediciones, dibujos, notas y coordenadas capturadas. Permite mostrar u ocultar elementos, eliminarlos, centrar el mapa con **Ir**, añadir coordenadas manualmente y limpiar todo.
- Barra superior de herramientas: **Mover**, **Distancia**, **Área**, **Punto**, **Línea**, **Polígono**, **Nota**, **Coords**, además de **Ajustes**, **Proyectos**, **Imprimir** y **Exportar**. La paleta de comandos se abre con `Ctrl+K` y el botón `?K`.

## 4. Capas de contexto SIGM (ArcGIS)

En la misma pestaña **Capas**, debajo de las capas ANM locales, está la sección **Capas SIGM (Contexto)**. Son capas de contexto consultadas en línea a los servicios ArcGIS REST de la ANM (`General_Base`, `Exclusive_Restriction`, `Cuadrícula` y `Celda`), con estilos, opacidad, visibilidad y búsqueda por texto (`Filtrar capas de contexto`).

Diferencia clave:

- **Capas ANM (Local):** se descargan y publican en SQLite y en archivos GeoJSON versionados. Están disponibles sin conexión, se pueden buscar con FTS5 y muestran frescura por capa.
- **Capas SIGM (Contexto):** se solicitan en línea al vuelo como imágenes/exportaciones dinámicas del servicio ArcGIS. No se almacenan como registros locales en SQLite y requieren conexión para dibujarse. Su catálogo de metadatos sí se guarda en caché local.

### Estados del catálogo ArcGIS

- **Catálogo en vivo completo:** se muestra `Catálogo en vivo — última consulta <fecha>` cuando los cuatro servicios respondieron correctamente.
- **Catálogo parcial:** si algunos servicios respondieron y otros no, se muestra `Catálogo parcial: N servicios sin respuesta.` (y, si hubo datos recuperados de la caché para otros servicios, `Se muestran datos en caché de M servicios.`). Se listan las capas disponibles, pero el catálogo no está completo.
- **Catálogo en caché completo:** si no se pudo contactar ArcGIS y `arcgis-catalog.json` cubre todos los servicios, se muestra `Catálogo en caché (última actualización completa <saved_at>). No se pudo contactar ArcGIS; los datos mostrados pueden estar desactualizados.` El valor `saved_at` es la fecha de la última actualización completa. La caché es de metadatos: las capas se siguen solicitando en línea al seleccionarlas.
- **Catálogo en caché parcial:** si la caché solo cubre algunos servicios, se muestra `Catálogo en caché parcial (guardado <saved_at>). No se pudo contactar ArcGIS; faltan N servicios y los datos pueden estar desactualizados.` Una consulta parcial no sobrescribe la última entrada ni la fecha de los servicios que fallaron.
- Si ningún servicio responde y no hay caché, se muestra el error `No se pudo consultar el catálogo ArcGIS (N servicios sin respuesta y sin caché).`

El botón **Recargar** fuerza una nueva consulta al catálogo. El catálogo en memoria tiene un TTL de 6 horas. La app nunca presenta una caché como catálogo en vivo.

## 5. Coordenadas

SIGM Desktop muestra y acepta coordenadas en tres formatos, seleccionables en **Ajustes** o en el selector de la barra de estado:

- **Decimal:** `lat, lng`, por ejemplo `4.60971, -74.08175`. En la barra de estado se muestra con 6 decimales.
- **DMS:** grados, minutos y segundos con hemisferio, por ejemplo `4° 36' 34.96" N 74° 04' 54.30" W`.
- **CTM12 (EPSG:9377):** proyección Transversa de Mercator de Colombia con origen en `lat 4°, lng -73°`, `k0 = 0.9992`, falso este `5.000.000` m y falso norte `2.000.000` m sobre el elipsoide GRS80. En pantalla se muestra como `E: 4.880.056 - N: 2.067.459`.

Al hacer clic sobre la coordenada de la barra de estado se copia al portapapeles. Si el cursor está fuera del dominio CTM12 y el formato activo es CTM12, la barra de estado muestra `Fuera de dominio CTM12` en lugar de valores inválidos.

### Dominio oficial CTM12

El dominio de validez es la extensión oficial de EPSG:9377:

| Límite | Valor |
|---|---|
| Latitud | `[-4.23, 15.51]` grados |
| Longitud | `[-84.77, -66.87]` grados |

Las entradas fuera de dominio o no finitas se rechazan con un error tipado y un mensaje claro; no se proyectan valores basura.

### Entrada de coordenadas

Formatos aceptados: `lat, lng` o `E, N` separados por coma (los espacios se ignoran). Reglas de interpretación:

- Si ambos valores están en rangos geográficos (`|lat| <= 90` y `|lng| <= 180`), se interpretan como `lat, lng` decimales.
- Si ambos valores tienen magnitud `>= 1000`, se interpretan como `E, N` CTM12, se aplica la proyección inversa y se valida el dominio.
- Cualquier otro caso se rechaza con `formato inválido; usa lat, lng o E, N CTM12`.
- Valores no finitos (`NaN`, `Infinity`) se rechazan con `la coordenada no es un número finito`.
- Fuera de dominio: `fuera del dominio CTM12 (lat -4.23..15.51, lng -84.77..-66.87)`.

Se usa en **Buscar > Ir a coordenada** (campo con sugerencia `lat, lng  o  E, N CTM12` y botón **Ir**), en **Mis datos > Añadir coordenada manual** (botón **Añadir**) y con la herramienta **Coords** al hacer clic en el mapa.

Ejemplos:

```text
4.60971, -74.08175             -> Bogotá (decimal lat, lng)
5000000, 2000000                -> 4.0, -73.0 (origen CTM12)
4880056.0161, 2067459.1319      -> 4.60971, -74.08175 aprox. (E, N CTM12)
7000000, 2000000                -> rechazado: fuera del dominio CTM12
abc, 1                          -> rechazado: formato inválido
NaN, 4                          -> rechazado: la coordenada no es un número finito
```

El origen CTM12 `5000000, 2000000` corresponde a `4.0, -73.0`. También se aceptan como referencias dentro del dominio `(4.0, -84.77)`, `(4.0, -66.87)`, `(-4.23, -73.0)` y `(15.51, -73.0)`; los puntos inmediatamente exteriores como `(-4.24, -73.0)`, `(4.0, -84.78)`, `(15.52, -73.0)` y `(4.0, -66.86)` se rechazan.

## 6. Mediciones y dibujo

### Herramientas

- **Mover:** desplaza el mapa y permite consultar registros haciendo clic sobre ellos.
- **Distancia:** clics para agregar vértices; calcula distancia geodésica por segmento sobre el elipsoide GRS80 (Vincenty inverso). `Ctrl+Z` deshace el último vértice; clic derecho o `Escape` finalizan el borrador; `Escape` sin borrador devuelve la herramienta a **Mover**.
- **Área:** clics para agregar vértices del polígono; calcula perímetro y área. El perímetro es la suma de distancias geodésicas de las aristas. El área se calcula por exceso esférico exacto sobre la esfera authálica GRS80 (triangulación en abanico). La garantía de precisión aplica solo si la extensión es ≤ 1° en latitud y ≤ 1° en longitud sin cruzar el antimeridiano; fuera de ese dominio el valor se marca `(fuera de dominio, sin garantía)` y es una estimación. Si la geometría es inválida se muestra `Área inválida: <motivo>`.
- **Punto**, **Línea**, **Polígono** y **Nota:** herramientas de dibujo. Para **Nota**, escriba el texto en **Mis datos > Texto de la nota** y haga clic en el mapa.
- **Coords:** captura coordenadas haciendo clic en el mapa; cada punto se etiqueta con el formato activo.
- **Ajuste (Snap):** botón en el mapa o atajo `S`. Configura modo (vértice, borde o ambos), tolerancia y capas de ajuste: capas ANM locales, capas SIGM en línea (zoom = 10 para `Cuadrícula`, `Celda` y capas en línea), mediciones, dibujos y coordenadas.
- **Ajustes:** formato de coordenadas, unidades de medición (`Auto (m/km)` o `Siempre km`), ruta de datos locales y diagnóstico avanzado.
- **Mis datos:** las mediciones y dibujos pueden ocultarse, eliminarse, centrarse con **Ir** o limpiarse con **Limpiar todo**. Las mediciones se muestran con su valor en el formato de unidad activo.

### Precisión y tolerancias

Las mediciones son aproximadas y **no sirven para efectos oficiales**. Las tolerancias documentadas son:

| Magnitud | Método | Tolerancia documentada | Referencia de prueba |
|---|---|---|---|
| CTM12 directo | Krüger/Karney 6.º orden, GRS80 | `<= 0.002` m | vectores `EPSG:4326 -> EPSG:9377` de PROJ 9.8.1 / pyproj 3.8.0 |
| CTM12 inverso | Krüger inverso + Newton | `<= 1e-8` grados en ida y vuelta | mismos vectores |
| Distancia geodésica | Vincenty inverso GRS80 | `<= 0.02` m por segmento | `Geod(ellps='GRS80').inv` |
| Perímetro | suma de distancias geodésicas | `<= 0.05` m | `Geod.inv` por arista |
| Área local | exceso esférico sobre esfera authálica GRS80 | error relativo `<= 1e-4` (0.01 %) solo dentro del dominio: extensión ≤ 1° en latitud y longitud, sin cruzar el antimeridiano; fuera del dominio es estimación sin garantía | `Geod.polygon_area_perimeter` (elipsoidal) |
| Dominio CTM12 | extensión oficial EPSG:9377 | lat `[-4.23, 15.51]`, lng `[-84.77, -66.87]` | puntos fuera rechazados con error tipado |

Valores de referencia verificados con PROJ 9.8.1:

- CTM12: `(4.0, -73.0) -> 5000000.0000, 2000000.0000`; `(4.60971, -74.08175) -> 4880056.0161, 2067459.1319`; `(6.2442, -75.5812) -> 4714489.0672, 2248672.2843`; `(3.4516, -76.5320) -> 4607593.5279, 1940135.8874`; `(10.9685, -74.7813) -> 4805431.9170, 2770636.4165`.
- Distancias GRS80: Bogotá–Medellín `245524.5431` m; Bogotá–Barranquilla `707470.9976` m; Bogotá–Cali `300717.2827` m.
- Perímetros: rectángulo `0.01° x 0.01°` (`4.0..4.01, -74.0..-73.99`) `4432.583` m; triángulo `(4.0,-74.0), (4.0,-73.99), (4.01,-74.0)` `3783.456` m; cuadrado de 1° `443111.098` m.
- Áreas GRS80 (m², geodésica elipsoidal / authálica): rectángulo `0.01° x 0.01°` `1227981.484 / 1227981.481` (error relativo `-2.52e-9`); triángulo `613994.469 / 613990.741` (`-6.07e-6`); cuadrado de 1° `12272294888.735 / 12271987060.349` (`-2.51e-5`).

La nota visible en **Mis datos** indica: «Mediciones sobre elipsoide GRS80. Áreas: esfera authálica (error ≤ 0,01 % solo con extensión ≤ 1° en latitud y longitud, sin cruzar el antimeridiano); fuera de ese dominio son estimaciones sin garantía. Distancias: Vincenty inverso (Haversine en puntos casi antípodas).» Las filas de área fuera de dominio o inválidas se resaltan en color de advertencia.

## 7. Área ANM vs área de la geometría descargada

Al abrir la ficha de un registro (por ejemplo, desde **Buscar** o haciendo clic en el mapa con **Mover**) se muestran dos valores distintos:

- **Área reportada por ANM:** `Área reportada por ANM: <valor> ha`. Proviene del atributo `_sigm.area_ha`, normalizado desde `AREA_HA` de la fuente.
- **Área calculada localmente:** `Área de geometría descargada (calculada localmente): <valor> ha`. Se calcula con el área authálica GRS80 sobre la geometría GeoJSON descargada (resta huecos y suma multipolígonos).

### Umbral de alerta

Se muestra discrepancia cuando la diferencia absoluta supera **1 ha** o la diferencia relativa supera **1 %** (`AREA_DIFF_REL_THRESHOLD = 0.01`, `AREA_DIFF_ABS_THRESHOLD_HA = 1.0`):

- Dentro de tolerancia: `Coincide dentro de la tolerancia (1 % o 1 ha).`
- Fuera de tolerancia: `Discrepancia: <+/-diff> ha (<+/-porcentaje> %). La geometría simplificada no conserva necesariamente el área original; se conserva el valor ANM sin reemplazarlo.`

La ficha agrega la nota `El área ANM es un atributo de la fuente y no se sobrescribe.` y la ayuda emergente indica que el área se calcula sobre la geometría descargada, que puede venir simplificada por el servicio (`maxAllowableOffset`).

### Por qué puede haber discrepancia

El servicio de la ANM puede simplificar las geometrías antes de entregarlas (la app envía parámetros de simplificación; por ejemplo, `SIMPLIFY = "0.0004"` en `titulo-vigente`). Una geometría simplificada no conserva necesariamente el área original del polígono registral, por lo que el área calculada localmente puede diferir del área declarada por la ANM. Esto no es un error del valor ANM y **el valor ANM nunca se reemplaza**: ambos valores se muestran para que el usuario pueda contrastarlos. Si el registro no tiene `AREA_HA` o la geometría no es un polígono válido, no se muestra comparación y, si corresponde, aparece `No se pudo calcular el área de la geometría descargada.`

## 8. Aviso legal

SIGM Desktop presenta información geográfica y minera obtenida de fuentes públicas y servicios externos. La información puede contener errores, diferencias de actualización o simplificaciones geométricas. Su visualización no constituye certificación de títulos, derechos mineros, linderos, áreas ni situación jurídica de los predios o concesiones. Para efectos oficiales, consulte las fuentes y autoridades competentes.

El texto anterior es el contenido literal de `sigm_core::legal::LEGAL_NOTICE`; no se parafrasea ni se divide en constantes distintas. Aparece en:

- **Interfaz principal:** barra persistente `legal_notice_bar` en la parte inferior, encima de la barra de estado, siempre visible.
- **PDF:** pie de página generado por `print::build_sheet`, envuelto en varias líneas para que quepa completo.
- **Exportaciones PNG y JPEG:** banda de pie dibujada por `export_footer::draw_footer`, siempre presente aunque no se marquen los metadatos opcionales.
- **README del repositorio:** sección `Aviso legal` con la misma línea literal.

El aviso legal no sustituye la consulta a las fuentes oficiales ni a las autoridades competentes.

## 9. Exportar e imprimir

### Exportar imagen (PNG/JPEG)

1. Pulse **Exportar** en la barra superior o `Ctrl+E` para abrir **Exportar imagen**.
2. Elija **Formato**: `PNG (sin pérdida)` o `JPEG (liviano)`.
3. Elija **Resolución**: `1× — pantalla`, `2× — alta resolución` o `3× — impresión`.
4. Escriba el **Título** del mapa (por defecto `Mapa minero`).
5. Marque o desmarque `Añadir título, fuente y fecha en la banda de pie (el aviso legal siempre se incluye)`. Si se marca, la banda muestra título, atribución/fuente y fecha de generación; si se desmarca, la banda igualmente incluye el aviso legal completo.
6. Pulse **Exportar imagen** y elija la ruta del archivo.

La exportación captura la vista actual del mapa y agrega la banda de pie con el aviso legal envuelto en líneas.

### Imprimir hoja PDF

1. Pulse **Imprimir** en la barra superior para abrir **Imprimir hoja PDF**.
2. Seleccione **Tamaño** de página (por ejemplo `11 × 17 in`, `Carta (8.5 × 11 in)`, `A4 (210 × 297 mm)` o las opciones disponibles en el diálogo), **Orientación** (`Vertical` o `Horizontal`) y **Escala** (`Actual` o una escala fija de la lista, desde 1:500 en adelante).
3. Escriba el **Título del mapa**.
4. En **Incluir en la leyenda** seleccione `Capas ANM visibles`, `Mediciones`, `Dibujos` y/o `Coordenadas capturadas`.
5. Pulse **Generar PDF** y elija la ruta de guardado.

El PDF incluye la página con el mapa, la escala, la leyenda configurada, la barra de escala, la atribución y el aviso legal completo envuelto en el pie, junto con las coordenadas y la fecha de generación.

## 10. Proyectos y ejemplo

Un proyecto guarda la escena actual: mapa base, capas visibles, estilos, centro `[lat, lng]`, `zoom` y formato de coordenadas.

### Guardar y abrir proyectos

En **Proyectos y escenas**:

- Escriba un nombre en `Nombre del proyecto` y pulse **Guardar** para guardar la escena en SQLite.
- En la lista de proyectos guardados use **Abrir** o **Eliminar**.
- Pulse **Importar proyecto (.json)** para cargar un archivo JSON de proyecto; el diálogo usa el filtro `Proyecto JSON` (`*.json`).

Al importar, la app valida el archivo: debe ser un objeto JSON; `center` debe ser exactamente `[lat, lng]` con números finitos en rangos WGS84 (`lat` en `[-90, 90]`, `lng` en `[-180, 180]`); `zoom` debe ser numérico entre 0 y 24; `visible` debe ser una lista de nombres de capa; `styles` debe contener estilos válidos por capa (`color`, `opacity`, `width`); `basemap` debe ser texto. Si falta `name`, se usa `Proyecto importado`. La escena se aplica, el proyecto se guarda en SQLite y se muestra el aviso `Proyecto importado`. Si el archivo es inválido se muestra un error descriptivo y no se cambia la escena actual.

### Archivo de ejemplo

El repositorio incluye [`examples/proyecto-ejemplo.json`](../examples/proyecto-ejemplo.json). Es un proyecto **sintético** para probar la app:

- Nombre `Ejemplo sintetico - Bogota`.
- Mapa base `osm` (OpenStreetMap).
- Centro `[4.60971, -74.08175]` (Bogotá), zoom `10.2`, formato de coordenadas `ctm12`.
- Capas visibles: `titulo-vigente`, `departamento` y `municipio`, con estilos de ejemplo.

El archivo no contiene información minera real. Los datos de las capas locales son los de [`examples/demo/demo_data.json`](../examples/demo/demo_data.json), también 100 % sintéticos: nombres como `Departamento Ejemplo`, `Municipio Ejemplo`, `Titular Ejemplo Uno` y `Titular Ejemplo Dos`, expedientes `EJEMPLO-001` y `EJEMPLO-002`, y áreas declaradas `3950.0` ha y `2600.0` ha para contrastar el cálculo local de área. No hay expedientes, titulares ni geometrías reales.

Para sembrar los datos demo en un directorio temporal y abrir el proyecto de ejemplo:

```powershell
cargo build --release -p sigm-app
Remove-Item -Recurse -Force 'E:\Temp\opencode\sigm-demo' -ErrorAction SilentlyContinue
$env:SIGM_DATA_DIR = 'E:\Temp\opencode\sigm-demo'
cargo test -p sigm-app seed_demo_fixture -- --ignored --nocapture
$env:SIGM_OPEN_PROJECT = (Resolve-Path 'examples\proyecto-ejemplo.json').Path
cargo run -p sigm-app
```

El test `seed_demo_fixture` imprime `demo lista en ... con 3 capas` (o más) y publica `departamento`, `municipio` y `titulo-vigente` en el directorio indicado. Los polígonos sintéticos de `titulo-vigente` incluyen `AREA_HA` `"3950.0"` en `EJEMPLO-001`, por lo que al abrir su ficha se ve el contraste de área con aviso de discrepancia sin sustituir el valor ANM.

### Abrir un proyecto al iniciar

La variable de entorno `SIGM_OPEN_PROJECT` contiene la ruta a un JSON de proyecto para abrir al iniciar. La app aplica la escena, muestra `Proyecto abierto: <nombre>` en la barra de estado y continúa con el arranque normal si el archivo es inválido (muestra un error). Las variables de entorno no se cargan desde `.env` automáticamente; expórtelas en la shell antes de ejecutar.

```powershell
$env:SIGM_OPEN_PROJECT = 'examples\proyecto-ejemplo.json'
cargo run -p sigm-app
```

## 11. Datos locales y caché

### Directorio de datos

`SIGM_DATA_DIR` sobrescribe el directorio de datos local. Si no se define, se usa el directorio de datos del usuario (`co.sigm.desktop/v0.5`; en Windows, normalmente `%APPDATA%\co.sigm.desktop\v0.5`). En **Ajustes > Datos locales** se muestran la carpeta y la ruta de SQLite realmente en uso, además de la cantidad de registros, el tamaño y la versión de esquema.

Estructura típica bajo `SIGM_DATA_DIR`:

```text
<SIGM_DATA_DIR>\
  sigm.sqlite
  arcgis-catalog.json
  self-check.txt                  (se crea al ejecutar --self-check)
  data\anm\
    layers\
      <capa>.<version>.geojson
    staging\
      <temporal>.tmp              (solo mientras se escribe)
```

- `sigm.sqlite`: base SQLite con esquema v2 (versión persistida con `PRAGMA user_version` y verificada con `PRAGMA integrity_check`): registros de capas (`features`), índice FTS5, índice espacial, proyectos, preferencias y tabla `layer_sync` con el estado por capa (disponibilidad, versión, archivo, conteos, último intento, última sincronización exitosa, último error y marca de resincronización `resync_reason`).
- `data\anm\layers\<capa>.<version>.geojson`: copia GeoJSON versionada de cada capa ANM. `version` es el hash SHA-256 del contenido en hexadecimal (64 caracteres) para versiones nuevas; el archivo es inmutable y solo se publica cuando la descarga y validación terminan. Los archivos de 0.6.0 versionados con FNV-1a de 64 bits (16 caracteres hexadecimales) siguen siendo válidos al verificar y recuperar, sin migración destructiva.
- `data\anm\staging\`: archivos temporales `.tmp` usados durante la descarga. Se escriben con `sync_all` y se renombran de forma atómica a `layers` antes de confirmar SQLite. Si el archivo de destino ya existe, se comparan los bytes completos (no solo el tamaño): si coinciden se reutiliza y si difieren se reemplaza por el contenido nuevo.
- `arcgis-catalog.json`: caché de metadatos del catálogo ArcGIS con la fecha `saved_at`; se escribe primero como `arcgis-catalog.json.tmp` y luego se renombra de forma atómica. Si el archivo está corrupto se ignora.

### Recuperación al iniciar

Al arrancar, la app ejecuta la recuperación del almacén ANM:

- Elimina los temporales huérfanos de `data\anm\staging`.
- Verifica cada capa referenciada en `layer_sync`: nombre esperado `{capa}.{version_id}.geojson`, existencia, lectura, parseo GeoJSON, validación de geometrías y correspondencia de hash (SHA-256 o FNV-1a legado de 0.6.0).
- Si detecta archivo faltante, corrupto, hash incorrecto o versión inconsistente, marca la capa para resincronización (`No disponible`), conserva filas, versión y archivo referenciado, y lo informa en `--self-check`. La marca se limpia cuando el archivo vuelve a ser válido.
- Elimina archivos `.geojson` huérfanos en `data\anm\layers` que no estén referenciados por ningún estado de `layer_sync` (por ejemplo, tras un corte entre preparar un archivo y confirmar la base).
- Conserva siempre la última versión válida referenciada.

La sincronización es transaccional: si falla la descarga, la validación o la publicación en SQLite, se conserva la versión anterior (datos, archivo y estado) y el error queda registrado en `layer_sync.last_error`. Una sincronización fallida nunca destruye la última versión válida.

### Migración automática de datos 0.5.0

Si existen datos de la versión 0.5.0 (`data\anm\status.json` y `data\anm\<capa>.geojson`), la recuperación los migra automáticamente al formato versionado:

- Para cada capa sin estado en `layer_sync` cuyo `<capa>.geojson` exista con más de 64 bytes y tenga registros en SQLite, calcula la versión SHA-256, publica `data\anm\layers\<capa>.<version>.geojson` y crea su estado con la fecha de `synced_at` de `status.json`.
- Borra el GeoJSON legado migrado y, cuando todas las capas migraron, borra `status.json`.
- La migración es idempotente: no se repite si el estado ya existe. La versión 0.6.0 ya no escribe `status.json`.

## 12. Solución de problemas

- **Sin red o la ANM no responde:** las capas locales ya publicadas siguen disponibles con su último estado. Si una capa nunca se descargó verá `Sin datos locales`; si tenía una versión válida verá `Mostrando última versión válida (caché local, hace ...); el último intento falló`. Al volver la conexión, pulse **Sincronizar** o **Todo**. Los mensajes de error quedan en un toast, en la barra de estado y en el hover de la capa. Las teselas del mapa base y las capas de contexto en línea requieren red.
- **Error de dominio CTM12:** si aparece `fuera del dominio CTM12 (lat -4.23..15.51, lng -84.77..-66.87)`, la coordenada está fuera de la extensión oficial de EPSG:9377. Use `lat, lng` decimal o E, N dentro del dominio. Si los valores no son números o no tienen magnitud suficiente, el mensaje será `formato inválido; usa lat, lng o E, N CTM12`. Pruebe con `4.60971, -74.08175` o `5000000, 2000000`.
- **Área discrepante en la ficha:** verifique las dos líneas: `Área reportada por ANM` y `Área de geometría descargada (calculada localmente)`. La diferencia puede deberse a la simplificación del servicio (`maxAllowableOffset`); la app muestra el aviso y conserva el valor ANM sin reemplazarlo. No use el área calculada como valor oficial.
- **Catálogo en caché o parcial:** si aparece `Catálogo en caché (última actualización completa ...)` o `Catálogo en caché parcial (guardado ...)`, ArcGIS no respondió y se muestran las capas guardadas en `arcgis-catalog.json`; no es un catálogo en vivo. Si dice `Catálogo parcial: N servicios sin respuesta.`, algunas capas pueden faltar; si además indica que se muestran datos en caché de otros servicios, esas capas provienen de la última caché válida. Pulse **Recargar** cuando haya conexión.
- **Capa no disponible:** `No disponible · el último intento falló` indica que no hay versión previa válida. Revise el error en el hover, compruebe la conexión y reintente la sincronización. Si había una versión válida, el estado será el de última versión válida en caché local.
- **Importar proyecto inválido:** los errores del importador indican el campo inválido (`JSON inválido: ...`, `falta center [lat, lng]`, `centro fuera de rango WGS84`, `falta zoom numérico`, `zoom fuera de rango (0..24)`, `styles inválido: ...`, entre otros). Corrija el JSON y vuelva a importar.
- **Dónde está el reporte:** el reporte de diagnóstico automático es `<data_dir>\self-check.txt`, generado por `--self-check` (no requiere red ni GUI). Contiene `status=ok` o `status=error`, `version`, `data_dir`, `db`, `legal_notice`, `schema`, `integrity=ok|error`, `recovery=ok staging=... orphans=... migrated=...` (con `affected=N` cuando aplica), `anm_client` y `arcgis_client`; si hay capas afectadas añade líneas `layer_recovery=<id> kind=... resync=... detail=...`. La app devuelve código de salida 0 si todo está bien (incluida la versión e integridad de SQLite) o 1 si falla algo. Para ejecutarlo desde el código fuente o con el binario release:

```powershell
cargo run -p sigm-app -- --self-check
# o
& .\target\release\sigm-desktop.exe --self-check
Get-Content "$env:SIGM_DATA_DIR\self-check.txt"
```

El informe consolidado de verificación técnica de la base 0.6.0 está en `docs/VERIFICACION-0.6.0.md`; el de la estabilización 0.6.x en `docs/VERIFICACION-ESTABILIZACION-0.6.x.md` (cambios en `docs/NOTAS-ESTABILIZACION-0.6.x.md`); el de instalador en `docs/INSTALADOR-VERIFICACION.md`; el de capturas en `docs/CAPTURAS.md`. En la app, **Ajustes > Datos locales** muestra carpeta, SQLite, número de registros, tamaño y esquema, y **Diagnóstico avanzado** muestra frame, FPS y tiempos de carga.

## 13. Desarrollo y pruebas

### Pruebas Rust

```powershell
cargo test --workspace
cargo test --workspace --locked
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo check --workspace
```

Las pruebas marcadas con `#[ignore]` son las pruebas live que requieren Internet o datos reales sembrados; se conservan ignoradas en la ejecución normal. Para ejecutarlas explícitamente use `-- --ignored`, por ejemplo:

```powershell
cargo test -p sigm-app seed_demo_fixture -- --ignored --nocapture
```

Las pruebas de integración HTTP locales son **offline**: usan un servidor simulado en `127.0.0.1` basado en `std::net::TcpListener`, sin acceder a Internet. Cubren respuesta correcta, HTTP 500, timeout, JSON malformado, paginación incompleta, esquema ArcGIS inesperado, una capa disponible y otra caída, recuperación desde caché, fallo durante la persistencia y clave de que una sincronización fallida nunca destruye la última versión válida:

```powershell
cargo test -p sigm-sources --test http_integration -- --nocapture
cargo test -p sigm-app http_sync -- --nocapture
cargo test -p sigm-app http_recovery -- --nocapture
cargo test -p sigm-app --test self_check
```

Pruebas específicas útiles:

```powershell
cargo test -p sigm-core
cargo test -p sigm-data
cargo test -p sigm-app project_file
cargo test -p sigm-app area_check
cargo test -p sigm-app print
cargo test -p sigm-app bitmap_font
cargo test -p sigm-app export_footer
```

### Regenerar la fuente bitmap

La fuente bitmap 6x10 de las exportaciones se genera con `scripts/gen_font.py` a partir de una fuente TrueType monoespaciada de Windows (Consolas, Lucida Console o Arial) usando Pillow:

```powershell
py -3 -m pip install pillow
py -3 scripts\gen_font.py
```

El script reescribe `crates/sigm-app/src/bitmap_font.rs`; confirme que compila y que las pruebas de la fuente pasan:

```powershell
cargo test -p sigm-app bitmap_font
```

### Regenerar las capturas

Las capturas se generan sobre la app real con datos demo sintéticos. Procedimiento completo:

```powershell
cargo build --release -p sigm-app
Remove-Item -Recurse -Force 'E:\Temp\opencode\sigm-demo' -ErrorAction SilentlyContinue
$env:SIGM_DATA_DIR = 'E:\Temp\opencode\sigm-demo'
cargo test -p sigm-app seed_demo_fixture -- --ignored --nocapture
powershell -ExecutionPolicy Bypass -File scripts\capture_demo.ps1 -Gif
py -3 scripts\build_gif.py
py -3 scripts\verify_assets.py
```

`scripts\capture_demo.ps1` usa por defecto `target\release\sigm-desktop.exe`, `E:\Temp\opencode\sigm-demo`, `docs\assets` y `examples\proyecto-ejemplo.json`; acepta `-Exe`, `-DataDir`, `-OutDir`, `-Project` y `-Gif`. Genera `docs/assets/01-mapa-principal.png`, `02-medicion-area.png` y `03-ficha-area.png`, además de los frames para el GIF. `scripts\build_gif.py` ensambla `docs/assets/demo-sigm.gif` y `scripts\verify_assets.py` verifica que las imágenes no estén vacías y que el GIF sea válido y liviano. El detalle está en `docs/CAPTURAS.md`.

## 14. Licencia y datos

- **Código:** los archivos fuente de este repositorio están bajo licencia MIT (ver `LICENSE`), Copyright © 2026 Shiguzk.
- **Datos y servicios de terceros:** la licencia MIT cubre únicamente el código fuente. No otorga derechos sobre datos, capas, servicios, marcas, teselas, imágenes ni mapas base de la Agencia Nacional de Minería (ANM), IGAC, Esri, National Geographic, OpenStreetMap, OpenTopoMap, CARTO ni otros terceros. Cada proveedor tiene sus propios términos de uso y licencias.
- **Sin afiliación:** SIGM Desktop es un proyecto independiente sin afiliación con la ANM. Los datos de la ANM se consultan en tiempo de ejecución desde sus servicios públicos; la app no redistribuye datos de la ANM. Los datos de `examples/` son sintéticos y no contienen información minera real.
- **Uso oficial:** para cualquier efecto oficial, consulte directamente las fuentes originales y las autoridades competentes. El uso de los servicios de terceros consultados por la aplicación es responsabilidad del usuario.
