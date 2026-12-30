# Archiva

Organizador automático de descargas para Windows construido con **Rust**, **Tauri v2** y **React / TypeScript**.

Detecta cuando finaliza cualquier descarga desde Chrome, Edge, Brave o Firefox, muestra un aviso flotante con cuenta regresiva pausable (6 s por defecto) y mueve el archivo a la carpeta correspondiente según su extensión. Si la carpeta no existe, la crea automáticamente. **Nunca borra ni sobrescribe archivos.**

## Características principales

- **Vigilancia en tiempo real (`notify` + Rust):** ignora descargas temporales (`.crdownload`, `.part`, `.tmp`, `.opdownload`, `.download`, `.filepart`, `~$*`, `desktop.ini`) y espera a que el tamaño se estabilice y el navegador libere el bloqueo de escritura.
- **15 reglas integradas en español + carpetas dinámicas:** clasifica documentos PDF, imágenes, Word, hojas de cálculo, presentaciones, texto, video, audio, instaladores, comprimidos, ISO, sistema, fuentes, diseño/CAD y libros electrónicos. Las extensiones nuevas crean `Archivos <EXT>` automáticamente.
- **Seguridad ante todo:** renombrado automático en colisiones (`nombre (1).ext`), copia verificada por tamaño entre discos y botón **Deshacer** en 1 clic.
- **Aviso flotante interactivo:** barra proporcional en GPU, pausa al pasar el cursor, **Guardar aquí** (`Enter`), **Cambiar carpeta…** (selector nativo) y **Dejar en Descargas** (`Esc`).
- **Bandeja del sistema e inicio con Windows:** permanece ligero en segundo plano con acceso rápido desde el icono junto al reloj.
- **Intercepción tipo IDM (Chrome, Edge y Brave):** extensión Manifest V3 incluida en `browser-extension/` conectada mediante puente nativo (`archiva-bridge.exe` + `HKCU` sin administrador) para cancelar la descarga del navegador y acelerarla directamente dentro de Archiva con sus cookies de sesión.
- **Actualizaciones automáticas firmadas:** integradas con `tauri-plugin-updater` y **GitHub Releases** (`latest.json` + firma criptográfica `minisign`).

## Activar intercepción tipo IDM en tu navegador

1. Abre **Archiva → Preferencias → Integración con navegadores (modo IDM)** y pulsa **Abrir carpeta** (el puente nativo ya queda registrado automáticamente en Chrome, Edge y Brave).
2. En tu navegador ve a `chrome://extensions` o `edge://extensions` (o `brave://extensions`) y activa **Modo desarrollador**.
3. Pulsa **Cargar descomprimida** y selecciona la carpeta `browser-extension` que se abrió.

## Estructura del repositorio

```text
archiva/
├── .github/workflows/
│   ├── ci.yml          # Build frontend + cargo test en main y develop
│   └── release.yml     # Build firmado NSIS + publicación en GitHub Releases (tag v*)
├── src/                # Interfaz React + TypeScript (Señalización Nórdica + Emil Craft)
├── src-tauri/          # Backend Rust, watcher, clasificador, bandeja y updater
├── PRODUCT.md          # Definición durable de producto
├── DESIGN.md           # Sistema visual y tokens de diseño
└── CHANGELOG.md        # Registro de versiones
```

## Flujo de ramas

- **`main`:** rama estable; cada tag `v*` sobre `main` dispara una publicación automática en GitHub Releases.
- **`develop`:** rama de desarrollo continuo donde se integran cambios y mejoras antes de pasarlos a `main`.

## Desarrollo local

Requisitos: Node.js 22+, `pnpm`, Rust estable y Visual Studio C++ Build Tools + Windows SDK.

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
pnpm tauri build
```

## Cómo publicar una actualización automática

1. Sube el número de versión en `package.json`, `src-tauri/Cargo.toml` y `src-tauri/tauri.conf.json` (por ejemplo, de `0.1.0` a `0.2.0`) y documenta los cambios en `CHANGELOG.md`.
2. Fusiona `develop` en `main`:
   ```bash
   git checkout main
   git merge develop
   git push origin main
   ```
3. Crea y sube el tag de versión:
   ```bash
   git tag -a v0.2.0 -m "Archiva v0.2.0"
   git push origin v0.2.0
   ```

GitHub Actions compilará el instalador NSIS en Windows, lo firmará con el secreto `TAURI_SIGNING_PRIVATE_KEY` y publicará la nueva versión junto con `latest.json`. Los usuarios recibirán el aviso **«Actualizar y reiniciar»** directamente dentro de Archiva.

> **Importante:** la clave privada local (`~/.tauri/archiva.key`) nunca debe subirse al repositorio. Guarda una copia de seguridad en un lugar seguro.
