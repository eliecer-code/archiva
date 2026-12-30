# Product

<!-- impeccable:product-schema 1 -->

## Platform

web

## Stack

Tauri v2 (Rust backend + React 19 / TypeScript / Vite frontend rendered in Windows WebView2, packaged as Windows NSIS `.exe` installer)

## Users

Windows power users, creators, and knowledge workers who download PDFs, images, spreadsheets, installers, audio, video, and archives from Chrome, Edge, Brave, or Firefox daily and want their `Downloads` folder organized automatically without interrupting their flow or risking data loss.

## Product Purpose

Detect completed browser downloads in real time, surface a crisp floating 6-second pausable routing card showing the destination folder by file type, automatically create the folder if missing and move the file when the timer completes, or let the user pick a custom destination, skip, or undo with one click — never deleting any file.

## Positioning

Native Rust speed and file-safety (write-lock release detection, size stability verification, zero deletions, cross-drive safe moves, loop-free undo) paired with an unobtrusive, precision floating routing card and system-tray control center.

## Operating Context

Windows 10/11 desktop, resident in the system tray with optional Windows autostart; watches `Downloads` (configurable) across all browsers; Spanish UI (`es`).

## Capabilities and Constraints

- Real-time download watcher ignoring temporary browser extensions (`.crdownload`, `.part`, `.tmp`, `.opdownload`, `.download`, `.filepart`, `.!qb`, `.partial`), office/system files (`~$*`, `desktop.ini`, `thumbs.db`), and Windows Hidden/System attributes; waits for write-lock release and size stability across consecutive checks before surfacing a download.
- 15 built-in Spanish file-type rules matching existing user folders: `Documentos PDF`, `Imágenes`, `Documentos Word`, `Hojas de Cálculo y Datos`, `Presentaciones`, `Documentos de Texto`, `Videos`, `Archivos de Audio`, `Instaladores y Ejecutables`, `Archivos Comprimidos`, `Imágenes de Disco ISO`, `Archivos de Sistema y Librerías`, `Fuentes Tipográficas`, `Diseño y CAD`, and `Libros Electrónicos`.
- Automatic dynamic folder creation (`Archivos <EXT>`, or `Otros Archivos` when there is no extension) for any unknown file type.
- Floating routing card with a 6-second countdown (pausable on hover/focus), instant "Guardar aquí", native folder picker "Cambiar carpeta…", "Dejar en Descargas", queue indicator for simultaneous downloads, and post-move "Deshacer" + "Abrir carpeta".
- Main control center for recent activity and undo, editable file-type rules, one-click "Organizar Descargas ahora", safe "Probar aviso" preview, and preferences (watched folder, countdown duration, Windows autostart, minimize to tray).
- Strict safety: never delete or overwrite files; auto-rename on collision (`nombre (1).ext`).
- Delivered as a Windows NSIS `.exe` installer (`currentUser` install mode, Spanish/English language options).

## Brand Commitments

Product name **Archiva**, Spanish UI copy, fast, calm, and trustworthy utility tone.

## Product Principles

- Never lose or overwrite a single byte.
- Zero interruption by default (6-second auto-route) with instant override when needed.
- Transparent destination preview before and as files move.
- Instant one-click undo for every move.
