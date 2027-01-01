<div align="center">

# Archiva

**Organizador automático de descargas, acelerador HTTP multi-conexión, buscador paralelo de disco completo y previsualizador rápido (Quick Look) para Windows.**

[![Versión](https://img.shields.io/badge/versión-v0.5.0-1b4d7a?style=flat-square)](https://github.com/eliecer-code/archiva/releases/latest)
[![Plataforma](https://img.shields.io/badge/plataforma-Windows%2010%20%2F%2011-0f172a?style=flat-square)](https://github.com/eliecer-code/archiva/releases)
[![Rust](https://img.shields.io/badge/Rust-2021-b45309?style=flat-square&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![Tauri](https://img.shields.io/badge/Tauri-v2-0e7490?style=flat-square&logo=tauri&logoColor=white)](https://v2.tauri.app/)
[![React](https://img.shields.io/badge/React-19-1d4ed8?style=flat-square&logo=react&logoColor=white)](https://react.dev/)
[![TypeScript](https://img.shields.io/badge/TypeScript-5.8-3178c6?style=flat-square&logo=typescript&logoColor=white)](https://www.typescriptlang.org/)

![Panel de Actividad de Archiva](docs/screenshots/01-actividad.png)

</div>

---

## Capturas del programa

| Buscador de disco completo (`Disco D:`) | Previsualizador rápido (Quick Look) |
| --- | --- |
| ![Buscador rápido en Disco D](docs/screenshots/02-buscador-disco.png) | ![Previsualizador rápido de hoja Excel](docs/screenshots/03-previsualizador.png) |
| *Recorre todas las carpetas y subcarpetas en paralelo con Rust, resalta coincidencias en nombre y ruta y responde en milisegundos desde memoria.* | *Inspecciona `.xlsx`, `.docx`, `.pptx`, PDF, imágenes, audio/video, código y `.zip` sin salir de Archiva ni abrir programas externos.* |

| Descargas aceleradas multi-conexión | Aviso flotante «Nueva descarga» |
| --- | --- |
| ![Vista de descargas aceleradas](docs/screenshots/04-descargas.png) | ![Aviso flotante interactivo](docs/screenshots/05-aviso-flotante.png) |
| *Descargas HTTP/2 segmentadas (`4`/`8`/`12`/`16` conexiones) con pausa/reanudación real, velocidad en vivo y guardado directo en su carpeta.* | *Al detectar o interceptar una descarga muestra origen (`Zone.Identifier` / navegador), ruta sugerida, carpetas recientes y cuenta regresiva pausable.* |

---

## Características principales

### Organización automática y segura
- **Vigilancia en tiempo real (`notify` + Rust):** detecta archivos nuevos en `Descargas`, ignora temporales (`.crdownload`, `.part`, `.tmp`, `.opdownload`, `.download`, `.filepart`, `~$*`, `desktop.ini`) y espera a que el tamaño se estabilice y el navegador libere el archivo.
- **15 reglas integradas en español + carpetas dinámicas:** prioriza **dominio de origen** (`Zone.Identifier` NTFS) → **palabras clave** → **extensión** → **carpeta dinámica** (`Archivos <EXT>` / `Otros Archivos`), con opción de subcarpeta automática mensual (`AAAA-MM`).
- **Cero borrado y cero sobrescritura:** renombrado automático ante colisiones (`nombre (1).ext`), detección de duplicados reales por hash **`BLAKE3`**, copia verificada entre discos, extracción `.zip` segura (anti *zip-slip*) y botón **Deshacer** en 1 clic.
- **Modo silencioso (No molestar):** archiva en segundo plano sin mostrar el aviso flotante, activable desde la barra lateral o la bandeja del sistema.

### Buscador rápido de disco completo (Rust)
- **Pensado para discos enteros (`C:\`, `D:\`, USB y red):** detección nativa de unidades de Windows vía Win32 API (`kernel32`), límite de hasta **1.500.000 elementos por raíz** y **32 niveles de profundidad**.
- **Índice paralelo y compacto en memoria RAM:** tabla deduplicada de directorios (`dir_id: u32`) con `Box<str>`, lectura directa `WIN32_FIND_DATA` sin `stat` redundantes, caché LRU (`10 min`), deduplicación *single-flight* entre consultas concurrentes y progreso de escaneo en vivo.
- **Búsqueda y filtrado al instante:** tolerante a tildes/ñ, soporta separadores `/` y `\` (ej. `sena/contrato .pdf`), filtra por tipo (`Documentos`, `Imágenes`, `Videos`, `Audio`, `Comprimidos`, `Carpetas`), opción **Ocultos**, orden por relevancia/fecha/tamaño/nombre y resaltado tanto en el nombre como en la carpeta.

### Previsualizador rápido flotante (Quick Look / Peek)
- **Disponible en toda la app:** integrado en **Buscador**, la paleta rápida (**`Ctrl+K`** / **`Ctrl+Shift+A`**) y **Actividad**.
- **Soporte multiformato en Rust puro (sin dependencias externas):**
  - **Imágenes** (`png`, `jpg`, `jpeg`, `webp`, `gif`, `bmp`, `ico`, `svg`, `avif`) con dimensiones reales.
  - **PDF** con el visor nativo integrado de WebView2 (zoom, páginas y búsqueda).
  - **Video y audio** (`mp4`, `webm`, `m4v`, `mov`, `mp3`, `wav`, `ogg`, `m4a`, `aac`, `flac`, `opus`) mediante servidor local de streaming seguro (`127.0.0.1` + token aleatorio + `206 Partial Content`).
  - **Texto, código, JSON y Markdown** (lectura acotada a `128 KiB` con formateo legible para JSON) y tablas **CSV / TSV** con autodetección de delimitador (`,`, `;`, tabulador).
  - **Documentos Office** (`.docx`, `.xlsx`, `.pptx`) extraídos del XML interno sin necesidad de tener Microsoft Office instalado.
  - **Comprimidos `.zip`** (listado interno sin extraer), **carpetas** (navegación interna con botón **Volver**) y ficha de metadatos para otros formatos.

### Acelerador y captura desde el navegador (modo IDM)
- **Motor HTTP/2 multi-conexión:** archivo único preasignado (`payload.part`) con escrituras posicionales `seek_write` (`512 KiB`), *work-stealing* dinámico, degradación automática ante límites `429`/`503` y reanudación real desde disco.
- **Intercepción en Chrome, Edge y Brave:** extensión Manifest V3 incluida en `browser-extension/` conectada mediante puente nativo (`archiva-bridge.exe` en `HKCU` sin permisos de administrador) que envía cookies y `Referer` directamente al acelerador y abre el aviso flotante **«Nueva descarga»**.

### Actualizaciones automáticas y experiencia nativa
- **Recorrido inicial real:** al abrir por primera vez muestra una vista previa exacta de los archivos sueltos en `Descargas` para organizarlos en 1 clic.
- **Bandeja del sistema e inicio automático en Windows** con instancia única.
- **Actualizaciones firmadas (`minisign`):** detección automática contra **GitHub Releases**, diálogo con novedades extraídas de `CHANGELOG.md` y botón **Actualizar y reiniciar**.

---

## Tecnologías usadas

| Capa | Tecnología | Uso en Archiva |
| --- | --- | --- |
| **Core nativo** | **Rust** (Edition 2021) | Motor de vigilancia, organizador, indexador paralelo, acelerador y servidor de vista previa |
| **Framework de escritorio** | **Tauri v2** | Empaquetado nativo Windows (WebView2), IPC tipado, bandeja del sistema, atajos globales, diálogos y *updater* |
| **Concurrencia y red** | **Tokio**, **Reqwest** (`rustls-tls`, HTTP/2), **futures-util** | Descargas segmentadas asíncronas, servidor puente local y streaming HTTP `Range` (`206`) |
| **Sistema de archivos y Win32** | **Notify 7**, **winreg**, Win32 FFI (`kernel32`), **dirs** | Detección de descargas en vivo, registro de *Native Messaging* (`HKCU`), lectura de discos y rutas de sistema |
| **Integridad, archivos e imagen** | **BLAKE3**, **zip**, **image**, **base64** | Detección de duplicados, extracción segura, lectura XML de Office (`.docx`/`.xlsx`/`.pptx`) y miniaturas/dimensiones |
| **Serialización y utilidades** | **serde**, **serde_json**, **chrono**, **uuid**, **anyhow** | Configuración persistente, historial, tokens de sesión y manejo de errores |
| **Frontend** | **React 19**, **TypeScript 5.8**, **Vite 6** | Interfaz reactiva rápida para la ventana principal, el aviso flotante y el visor Quick Look |
| **Iconografía y diseño** | **Lucide React**, CSS nativo (*Señalización Nórdica*) | Sistema visual propio basado en tokens (`tokens.css`, `app.css`) sin frameworks pesados |
| **Extensión de navegador** | **Manifest V3** (JavaScript) + `archiva-bridge.exe` | Intercepción de descargas y envío de sesión desde Chrome, Edge y Brave |
| **Empaquetado y CI/CD** | **NSIS**, `minisign`, **GitHub Actions**, **pnpm** | Integración continua (`ci.yml`), compilación de instaladores Windows firmados y publicación en Releases (`release.yml`) |

---

## Atajos de teclado

| Atajo | Acción |
| --- | --- |
| `Ctrl + K` | Abrir / cerrar la paleta de búsqueda rápida dentro de Archiva |
| `Ctrl + Shift + A` | Atajo global en Windows para invocar la búsqueda rápida desde cualquier app |
| `Espacio` / `Ctrl + Espacio` | Abrir la vista previa rápida (Quick Look) sobre el archivo seleccionado |
| `←` / `→` | Cambiar al archivo anterior o siguiente sin cerrar la vista previa |
| `Enter` | Abrir el archivo o carpeta con su aplicación predeterminada en Windows |
| `Shift + Enter` | Mostrar el elemento en el Explorador de archivos |
| `Esc` | Cerrar la vista previa, la búsqueda rápida o dejar la descarga en `Descargas` |

---

## Activar intercepción tipo IDM en tu navegador

1. Abre **Archiva → Preferencias → Integración con navegadores (modo IDM)** y pulsa **Abrir carpeta** (el puente nativo ya queda registrado automáticamente en Chrome, Edge y Brave).
2. En tu navegador ve a `chrome://extensions`, `edge://extensions` o `brave://extensions` y activa **Modo desarrollador**.
3. Pulsa **Cargar descomprimida** y selecciona la carpeta `browser-extension` que se abrió.

---

## Estructura del repositorio

```text
archiva/
├── .github/workflows/
│   ├── ci.yml                # Build frontend + sidecar + cargo test en main y develop
│   └── release.yml           # Build firmado NSIS + publicación en GitHub Releases (tag v*)
├── browser-extension/        # Extensión Manifest V3 (Chrome, Edge, Brave)
├── docs/screenshots/         # Capturas reales de la interfaz (v0.4.0)
├── scripts/
│   └── prepare-bridge.mjs    # Compila y empaqueta el sidecar archiva-bridge.exe
├── src/
│   ├── components/           # MainWindow, SearchView, FilePreviewModal, DownloadsView, QuickSearch, PopupCard, etc.
│   ├── hooks/                # useUpdater
│   ├── lib/                  # Formateo y utilidades de rutas Windows
│   ├── styles/               # tokens.css y app.css (Señalización Nórdica)
│   └── types.ts              # Contratos TypeScript compartidos con Rust
├── src-tauri/
│   ├── src/
│   │   ├── bin/archiva_bridge.rs # Host de Native Messaging
│   │   ├── bridge.rs         # Servidor HTTP local autenticado para la extensión
│   │   ├── classifier.rs     # Reglas por dominio, palabra clave, extensión y carpeta dinámica
│   │   ├── config.rs         # Persistencia de configuración e historial
│   │   ├── downloader.rs     # Acelerador HTTP/2 multi-conexión con work-stealing
│   │   ├── lib.rs            # Comandos Tauri, bandeja del sistema y ciclo de vida
│   │   ├── models.rs         # Modelos serializables Rust
│   │   ├── native_host.rs    # Registro HKCU del puente nativo
│   │   ├── organizer.rs      # Movimiento seguro, renombrado y deshacer
│   │   ├── preview.rs        # Previsualizador Quick Look + servidor Range streaming
│   │   ├── search.rs         # Motor paralelo de búsqueda en RAM para carpetas y discos
│   │   ├── smart.rs          # Zone.Identifier, BLAKE3, miniaturas y extracción ZIP
│   │   └── watcher.rs        # Vigilancia en tiempo real con notify
│   ├── Cargo.toml
│   └── tauri.conf.json
├── CHANGELOG.md              # Registro de versiones y notas de lanzamiento
├── DESIGN.md                 # Sistema visual y tokens de diseño
└── PRODUCT.md                # Definición durable de producto
```

---

## Flujo de ramas

- **`main`:** rama estable; cada tag `v*` sobre `main` dispara una publicación automática firmada en GitHub Releases.
- **`develop`:** rama de desarrollo continuo donde se integran nuevas funciones y mejoras antes de fusionarlas en `main`.

## Desarrollo local

**Requisitos:** Node.js 22+, `pnpm`, Rust estable y Visual Studio C++ Build Tools + Windows SDK.

```bash
pnpm install
pnpm tauri dev
```

Pruebas del motor en Rust:

```bash
cargo test --manifest-path src-tauri/Cargo.toml
```

Build de producción:

```bash
pnpm build
node scripts/prepare-bridge.mjs
pnpm tauri build
```

## Cómo publicar una actualización automática

1. Sube el número de versión en `package.json`, `src-tauri/Cargo.toml`, `src-tauri/tauri.conf.json`, `browser-extension/manifest.json` y `src-tauri/src/downloader.rs`, y documenta los cambios en `CHANGELOG.md`.
2. Fusiona `develop` en `main`:
   ```bash
   git checkout main
   git merge --no-ff develop
   git push origin main
   ```
3. Crea y sube el tag de versión:
   ```bash
   git tag -a v0.4.0 -m "Archiva v0.4.0"
   git push origin v0.4.0
   ```

GitHub Actions compilará el instalador NSIS en Windows, lo firmará con el secreto `TAURI_SIGNING_PRIVATE_KEY` y publicará la nueva versión junto con `latest.json`. Los usuarios recibirán el aviso **«Actualizar y reiniciar»** directamente dentro de Archiva.

> **Importante:** la clave privada local (`~/.tauri/archiva.key`) nunca debe subirse al repositorio. Guarda una copia de seguridad en un lugar seguro.
