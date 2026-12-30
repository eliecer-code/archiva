# Changelog

Todos los cambios relevantes de **Archiva** se documentan en este archivo.  
Este proyecto sigue [Versionado Semántico](https://semver.org/lang/es/) (pre-1.0 mientras se estabilizan funciones).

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
