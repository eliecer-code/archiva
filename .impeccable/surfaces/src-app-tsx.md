---
version: 1
slug: "src-app-tsx"
primary_target: "src/App.tsx"
related_targets: ["src/components/PopupCard.tsx","src/components/MainWindow.tsx"]
---

# Archiva Desktop App

- Scope: Main control center (`MainWindow`) and floating download routing card (`PopupCard`)
- Mode: Operate
- Audience: Windows power users and creators organizing daily browser downloads
- Job: Review, override, or auto-file completed browser downloads into type folders with zero deletion risk

## Direction contract

THESIS: A calm, precision Nordic-wayfinding download organizer that treats every browser download as a clear transit route (`Descargas ●───▶ Documentos PDF`) with a 6-second pausable countdown and zero-deletion guarantee, refusing bloated dark-purple Electron dashboards and sterile grey Windows dialogs.

OWN-WORLD: Cool Birch ground (`#F4F6F8`), crisp white cards (`#FFFFFF`), committed Deep Baltic Navy left navigation rail (`#142438`), Nordic Transit Blue primary actions (`#1B4D7A`), Signal Amber (`#D97706`) strictly for live countdown & new-folder indicators, Emerald (`#15803D`) for filed confirmation, Segoe UI Variable + Cascadia Mono (`tabular-nums`), 1px structural hairlines (`#DCE3EC`).

STORY: The user sees immediately where every download will go, trusts that nothing is ever deleted or overwritten, overrides the path in one click when needed, or lets the 6-second timer file it automatically with one-click undo.

FIRST VIEWPORT: Main window (`960x660`) with a `224px` Deep Baltic Navy side rail (brand mark, state-crossing live watcher pill, 3 nav views `Actividad` / `Reglas por tipo` / `Preferencias`, footer actions `Organizar ahora` + `Probar aviso`) and a Cool Birch main pane (header orientation bar, 3-cell tabular KPI strip, searchable activity stream with inline transit route pills and 1-click Undo). Floating popup (`424x264`) anchored bottom-right with a top-edge 3px proportional GPU countdown rail, file header, transit route pill, primary `Guardar aquí`, secondary `Cambiar carpeta…`, and quiet `Dejar en Descargas`.

FORM: Nordic Wayfinding (Candidate 5 of 7, raised with quarantined category chips, proportional countdown duration rail, focus-lifted rows, state-crossing live pill, and tabular numeric columns); `seed:2e99b07001b9a144`.

FINISH: unreviewed and undocumented is unfinished; this build ends with the finish review, the verdict, DESIGN.md, and every shipping raster carrying its provenance.
