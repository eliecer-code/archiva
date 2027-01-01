# Changelog

Todos los cambios relevantes de **Archiva** se documentan en este archivo.  
Este proyecto sigue [Versionado Semántico](https://semver.org/lang/es/) (pre-1.0 mientras se estabilizan funciones).

## [0.5.0] - 2027-01-01

### Añadido
- **Modo oscuro (*Midnight Baltic Glass*) con onda circular:** nuevo tema oscuro completo con contraste WCAG AA+ en todas las vistas, modales y previsualizador (`Quick Look`, `QuickSearch`, aviso flotante y ventana `spotlight`). Al pulsar el botón de tema en la barra superior o en **Preferencias**, la transición se expande en **onda circular** (`startViewTransition` + `clip-path: circle(...)`) desde el origen del clic (respetando `prefers-reduced-motion`).
- **Sincronización y persistencia del tema:** el modo claro/oscuro se guarda en `config.json` y `localStorage` (evitando destellos al abrir) y se sincroniza en tiempo real entre las 3 ventanas (`main`, `popup` y `spotlight`) mediante el comando `set_theme` y el evento `archiva:theme-changed`.

### Corregido
- **Buscador global `Ctrl+Shift+A` en ventana principal:** se separó el evento exclusivo `archiva:open-spotlight` (emitido solo en la ventana flotante `spotlight`) y se eliminó el listener residual en `MainWindow`, evitando que el buscador interno permaneciera abierto al cerrar la ventana flotante y volver al aplicativo. Además, al enfocar la ventana principal se oculta `spotlight` si seguía visible.

## [0.4.2] - 2026-12-31

### Mejorado
- **Rediseño Frosted Baltic Glass:** paneles, barra superior, KPIs, buscador y overlays (`Quick Look`, `QuickSearch`, aviso flotante y modales) actualizados con vidrio esmerilado, brillo especular superior, fondo glaciar sutil y `backdrop-filter` acotado para mantener fluidez y contraste WCAG AA en WebView2.
- **Marca y botones más limpios:** emblema SVG geométrico propio sin fondo en la barra lateral y eliminación de los iconos redundantes en **Organizar ahora** y **Probar aviso**.
- **Microinteracciones y microanimaciones de iconos:** respuesta táctil al presionar (`scale(0.97)`), realce sutil de filas e insignias de categoría y 13 microanimaciones semánticas GPU-only (`.mi-*`) activadas al pasar el mouse (respetando `prefers-reduced-motion` y apertura instantánea `0 ms` en `Ctrl+K` / `Ctrl+Shift+A`).

## [0.4.1] - 2026-12-31

### Añadido
- **Buscador global flotante independiente (`Ctrl+Shift+A`):** al presionar el atajo global en Windows (o desde la bandeja del sistema), ahora se abre únicamente la ventana flotante tipo Spotlight (`740 × 560`, siempre encima, centrada arriba) sin mostrar la ventana principal de Archiva. Se oculta automáticamente con `Esc`, al volver a pulsar `Ctrl+Shift+A` o al perder el foco (protegida mientras se usa el selector nativo de carpetas).
- **Opción «Todo el PC»:** tanto la ventana flotante como **Buscador** incluyen el alcance **Todo el PC** para buscar simultáneamente en todos los discos detectados (`C:\`, `D:\`, etc.), manteniendo también el acceso individual a cada disco, `Descargas` y carpetas fijadas.

### Mejorado
- **Caché binaria persistente y recarga *Stale-While-Revalidate* (SWR):** el índice de discos se guarda de forma atómica en `search_index_v1.bin` y se precarga al iniciar Archiva (calentamiento silencioso de discos fijos en segundo plano). Tras 30 minutos, los resultados se siguen entregando al instante desde memoria mientras se revalida el índice silenciosamente en segundo plano.
- **Indexación multi-disco paralela y optimización de `C:\`:** al indexar varios discos en frío se procesan en paralelo ajustando los hilos por unidad, y se omiten carpetas internas del sistema operativo en la raíz del disco (`Windows`, `Windows.old`, `ProgramData`, `PerfLogs`, `Recovery`, etc.) cuando *Ocultos* está desactivado.
- **Actualizaciones incrementales sin reindexar todo el disco:** al descargar, mover, deshacer u organizar archivos, Archiva actualiza únicamente las rutas afectadas (`upsert_path` / `on_file_moved`) manteniendo caliente la caché completa de `C:\` y `D:\`.

## [0.4.0] - 2026-12-31

### Añadido
- **Previsualizador rápido flotante (estilo Quick Look / Peek):** inspecciona archivos y carpetas al instante desde **Buscador**, la paleta rápida **`Ctrl+K` / `Ctrl+Shift+A`** y **Actividad** usando el botón de vista previa o los atajos **`Espacio`** / **`Ctrl+Espacio`**, con navegación **`←` / `→`** entre resultados, **`Enter`** para abrir y **`Shift+Enter`** para mostrar en el Explorador.
- **Soporte multiformato en Rust puro (sin dependencias externas):**
  - **Imágenes** (`png`, `jpg`, `jpeg`, `webp`, `gif`, `bmp`, `ico`, `svg`, `avif`) con dimensiones reales.
  - **PDF** con el visor nativo integrado de WebView2 (zoom, páginas y búsqueda).
  - **Video y audio** (`mp4`, `webm`, `m4v`, `mov`, `mp3`, `wav`, `ogg`, `m4a`, `aac`, `flac`, `opus`) mediante servidor local de streaming seguro con token de sesión y soporte de rangos HTTP (`206 Partial Content`).
  - **Texto, código, JSON y Markdown** (lectura acotada a `128 KiB` y formateo legible de JSON) y tablas **CSV / TSV** con autodetección de delimitador (`,`, `;`, tabulador).
  - **Documentos Office** (`.docx`, `.xlsx`, `.pptx`) extraídos directamente del XML interno sin necesidad de tener Microsoft Office instalado.
  - **Comprimidos `.zip`** (listado interno y tamaño descomprimido sin extraer), **carpetas** (con navegación interna y botón **Volver**) y ficha completa de metadatos para otros formatos.

## [0.3.1] - 2026-12-31

### Añadido
- **Selector directo de discos de Windows:** `Buscador` y la paleta rápida (`Ctrl+K` / `Ctrl+Shift+A`) detectan automáticamente tus discos (`Disco C:`, `Disco D: (HDD)`, unidades USB y de red) para buscar en todas sus carpetas con un solo clic.
- **Progreso de indexación en vivo:** al leer un disco completo por primera vez, Archiva muestra en tiempo real cuántos elementos y carpetas se han escaneado y la carpeta actual en curso.

### Mejorado
- **Búsqueda de disco completo en Rust a máxima velocidad:** límite ampliado de `200.000` a `1.500.000` elementos por raíz, profundidad de `16` a `32` niveles, caché en memoria de `10` minutos con expulsión LRU y escaneo paralelo de consultas grandes (`> 25.000` entradas) con selección parcial $O(N)$.
- **Menor consumo de RAM y cero escaneos duplicados:** tabla compacta de directorios (`dir_id: u32`) con reconstrucción de ruta solo para los resultados visibles, eliminación de llamadas `stat` redundantes por archivo y deduplicación *single-flight* entre consultas concurrentes.
- **Ranking y resaltado más precisos:** prioriza coincidencias exactas y de nombre+carpeta, admite separadores `/` y `\` (ej. `sena/contrato`) y resalta los términos encontrados tanto en el nombre como en la carpeta.

### Corregido
- **Carpetas visibles de Windows y OneDrive:** ya no se omiten carpetas marcadas con atributo `SYSTEM` ni carpetas en la nube; se filtran únicamente archivos/carpetas ocultos y enlaces simbólicos/junctions para evitar bucles infinitos.
- **Raíces de disco Windows (`D:\`) y opción *Ocultos*:** preserva correctamente la barra final `\` de las unidades en toda la aplicación, invalida la caché del disco padre al mover/descargar archivos dentro de una subcarpeta y permite encontrar archivos `.env` / carpetas `.ocultas` cuando *Ocultos* está activo.

## [0.3.0] - 2026-12-30

### Añadido
- **Buscador rápido para cualquier carpeta de Windows (`Buscador` + `Ctrl+K`):** motor paralelo en Rust con índice en memoria RAM y lectura directa `WIN32_FIND_DATA` para buscar en milisegundos dentro de cualquier carpeta elegida o fijada, superando la velocidad del Explorador de Windows.
- **Carpetas fijadas y búsqueda multi-raíz:** fija tus carpetas frecuentes en el Buscador o en la paleta rápida (`Ctrl+K` / `Ctrl+Shift+A`), filtra por tipo (`Documentos`, `Imágenes`, `Videos`, `Audio`, `Comprimidos`, `Carpetas`), ordena por relevancia/fecha/tamaño y abre archivos o carpetas al instante con teclado.

### Mejorado
- **Aviso flotante en descargas interceptadas por la extensión:** al descargar desde Chrome, Edge o Brave, ahora aparece el aviso flotante **«Nueva descarga»** para elegir carpeta destino, usar carpetas recientes o renombrar el archivo antes de iniciar la descarga acelerada, sin abrir la ventana principal ni robar el foco.

## [0.2.0] - 2026-12-30

### Añadido
- **Acelerador y gestor de descargas multi-conexión (`downloader.rs` + vista `Descargas`):** descargas HTTP segmentadas en paralelo (`4`/`8`/`12`/`16` conexiones con `Accept-Ranges: bytes` / `206`), pausa y reanudación real desde `%APPDATA%/Archiva/parts/`, reintentos automáticos, fallback single-stream, métricas en vivo (`MB/s`, ETA, segmentos activos) y guardado directo en la carpeta clasificada.
- **Reglas inteligentes:** prioridad `dominio de origen (Zone.Identifier NTFS)` → `palabras clave en el nombre` → `extensión` → `carpeta dinámica`, además de opción de subcarpeta automática mensual (`AAAA-MM`) por regla.
- **Aviso flotante mejorado:** miniatura de imagen (96×96), chip de sitio de origen, renombrado rápido inline (pausa el contador mientras escribes), alerta de duplicados reales por hash `BLAKE3` (`Abrir existente` / `Guardar copia`), chips de carpetas recientes y botón **Extraer ZIP** seguro (con protección zip-slip y sin borrar el `.zip`).
- **Modo silencioso / No molestar:** archiva automáticamente sin mostrar aviso flotante, accesible desde la barra lateral y la bandeja del sistema.
- **Búsqueda rápida instantánea (`Ctrl+K` / atajo global `Ctrl+Shift+A`):** paleta sin animaciones para buscar y abrir archivos archivados, descargas o reglas en segundos.
- **Aviso automático de actualizaciones con novedades (`UpdateDialog`):** cuando hay una nueva versión publicada, se abre un diálogo con las notas reales extraídas de `CHANGELOG.md`, barra de progreso y botón **Actualizar y reiniciar**.
- **Recorrido inicial con vista previa real (`OnboardingFlow`):** al instalar Archiva por primera vez, muestra exactamente cuántos archivos sueltos hay en `Descargas`, qué carpetas se crearán y permite organizarlos en 1 clic u omitirlo (también repetible desde **Preferencias → Ver recorrido**).
- **Búsqueda real en carpetas organizadas (`search.rs`):** tanto la búsqueda rápida (`Ctrl+K` / `Ctrl+Shift+A`) como la barra de búsqueda de **Actividad** ahora recorren en disco todas tus carpetas y subcarpetas organizadas (incluyendo subcarpetas mensuales `AAAA-MM` y carpetas personalizadas recientes), ignorando acentos y archivos temporales, con botones directos para **Abrir** archivo, **Mostrar carpeta** o **Copiar ruta**.
- **Intercepción tipo IDM desde Chrome, Edge y Brave (`bridge.rs` + `native_host.rs` + `archiva-bridge.exe` + `browser-extension/`):** al instalar la extensión incluida, cada clic de descarga en el navegador cancela la descarga lenta del navegador y la envía con sus cookies de sesión y `Referer` directamente al motor acelerador multi-conexión de Archiva.
- **Optimización de alto rendimiento del motor de descargas:** archivo único preasignado (`payload.part`) con escrituras posicionales `seek_write` en búfer de `512 KiB` (0 ms de ensamblado, sin recopiar), clientes HTTP/2 dedicados por trabajador con ventanas `4 MiB`/`16 MiB` y `tcp_nodelay`, *work-stealing* dinámico estilo IDM, degradación elegante ante límites `429`/`503`, evento IPC ligero `archiva:downloads-updated` y captura del nombre real del archivo mediante `onDeterminingFilename` + inferencia MIME (`video/mp4` → `.mp4`).

## [0.1.0] - 2026-12-30

### Añadido
- Motor en Rust con vigilancia en tiempo real de `Descargas` (`notify`) y verificación de estabilidad/liberación de escritura.
- 15 reglas de clasificación en español y creación dinámica de carpetas (`Archivos <EXT>` / `Otros Archivos`).
- Garantía de cero borrado y cero sobrescritura (renombrado automático `nombre (1).ext`, copia verificada entre discos y **Deshacer** en 1 clic).
- Aviso flotante en esquina inferior derecha con barra proporcional de 6 s pausable al pasar el cursor, selector nativo de carpeta y atajos `Enter` / `Esc`.
- Centro de control en estética *Señalización Nórdica* con historial buscable, gestión de reglas, **Organizar ahora**, **Probar aviso** y **Preferencias**.
- Residente en la bandeja del sistema con opción de inicio automático en Windows.
- Actualizaciones automáticas firmadas mediante `tauri-plugin-updater` + `tauri-plugin-process` + **GitHub Releases**.
- Workflows de GitHub Actions (`ci.yml` y `release.yml`) para integración continua y publicación firmada por tags `v*`.
