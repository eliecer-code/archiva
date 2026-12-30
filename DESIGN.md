# Design System — Archiva

**Direction:** Señalización Nórdica (Operate mode, `seed:2e99b07001b9a144`)  
**Surface:** Desktop Windows (Tauri v2 / WebView2) — `MainWindow` (960 × 660) + floating `PopupCard` (424 × 264)

## 1. Visual World & Palette

A calm, high-legibility Nordic wayfinding system that pairs a committed Deep Baltic Navy navigation rail with a cool birch workspace and restrained semantic accents. Category colors are quarantined inside compact micro-badges and dots—never tinting full rows or containers.

| Role | Token | Value | Usage |
| :--- | :--- | :--- | :--- |
| Ground | `--ground` | `#F4F6F8` | Main workspace backdrop, route-box inset |
| Surface | `--surface` | `#FFFFFF` | Top bar, KPI strip, data panels, floating popup card |
| Subtle surface | `--surface-subtle` | `#EDF1F5` | Route pills, icon tiles, segmented tracks, ext chips |
| Hover surface | `--surface-hover` | `#F8FAFC` | Row hover state (gated to fine pointers) |
| Navigation rail | `--rail` | `#142438` | Committed left sidebar rail |
| Rail surface | `--rail-surface` | `#1C314B` | Status pill surface inside rail |
| Rail text | `--rail-ink` / `--rail-muted` | `#EEF2F6` / `#9EB0C4` | Primary and secondary rail labels |
| Primary ink | `--ink` | `#131F2E` | Headings, filenames, primary labels |
| Secondary ink | `--ink-secondary` | `#425468` | Supporting labels, chips, quiet buttons |
| Muted ink | `--ink-muted` | `#627488` | Timestamps, metadata, placeholders |
| Hairline border | `--border` / `--border-strong` | `#DCE3EC` / `#C4CFDD` | 1 px structural dividers (no heavy nested boxes) |
| Primary accent | `--primary` | `#1B4D7A` | Primary actions, active switch, route origin node |
| Primary hover | `--primary-hover` | `#163F65` | Hover state for primary buttons |
| Signal amber | `--amber` / `--amber-soft` / `--amber-ink` | `#D97706` / `#FEF3E2` / `#8A4B04` | Active countdown rail & `Carpeta nueva` indicator only |
| Emerald | `--emerald` / `--emerald-soft` / `--emerald-ink` | `#15803D` / `#E7F6EC` / `#116230` | Filed confirmation, safety guarantee, live indicator |
| Danger | `--danger` / `--danger-soft` | `#B42318` / `#FDECEB` | Errors and hover on rule-delete button |

### Quarantined Category Tokens
`--cat-pdf` `#C43C2C` · `--cat-image` `#0E7490` · `--cat-word` `#1D4ED8` · `--cat-sheet` `#15803D` · `--cat-slides` `#C2410C` · `--cat-text` `#475569` · `--cat-video` `#4338CA` · `--cat-audio` `#0F766E` · `--cat-installer` `#334155` · `--cat-archive` `#B45309` · `--cat-system` `#3F3F46` · `--cat-other` `#64748B`.

## 2. Typography

- **Sans UI:** `"Segoe UI Variable Text", "Segoe UI", system-ui, -apple-system, sans-serif` (`14px` base, fixed rem scale).
- **Mono Data:** `"Cascadia Mono", "Cascadia Code", ui-monospace, SFMono-Regular, Consolas, monospace` with `font-variant-numeric: tabular-nums` on every countdown readout, KPI figure, file size, timestamp, queue pill, and extension chip.
- **No eyebrows/kickers:** Headings (`h1.page-title`, `h2.popup-file-name`) stand on their own weight and hierarchy.

## 3. Signature Moves

1. **Transit Route Pill (`RoutePill`)**: Displays every file's movement as a clean wayfinding route (`Descargas ●───▶ Documentos PDF`) with optional `Carpeta nueva` (amber) or `Personalizada` (blue) micro-tags.
2. **Proportional GPU Countdown Rail**: Top-edge `3px` bar on `PopupCard` driven by direct `transform: scaleX(ratio)` (`transform-origin: left center`) via `requestAnimationFrame`—zero width/layout thrash, amber while live, slate when paused on hover/focus/dialog, emerald when filed.
3. **State-Crossing Live Watcher Pill**: Single capsule toggle inside the Baltic Navy rail whose chip slides from leading (paused, slate) to trailing (live, green).

## 4. Motion & Interaction Craft (Emil Design Engineering)

- **Easing curves:** `--ease-out: cubic-bezier(0.23, 1, 0.32, 1)` for entrances/exits/interactions; `--ease-in-out: cubic-bezier(0.77, 0, 0.175, 1)` reserved for on-screen movement. No `ease-in` on UI controls.
- **Explicit properties only:** Zero `transition: all` declarations across the stylesheet.
- **Tactile press:** All buttons, pills, nav items, and switches apply `transform: scale(0.97)` on `:active` (`140ms var(--ease-out)`).
- **Asymmetric enter/exit:** `PopupCard` enters from `translateY(10px) scale(0.97); opacity: 0` in `220ms` and exits in `160ms`. Never animates from `scale(0)`.
- **Zero-delay keyboard actions:** `Enter` (save immediately) and `Escape` (leave in Downloads / close) act immediately without choreographed delays.
- **Fine-pointer hover gating:** Hover styles are wrapped in `@media (hover: hover) and (pointer: fine)`.
- **Reduced motion:** `@media (prefers-reduced-motion: reduce)` collapses animation durations and disables popup transform displacement while preserving state clarity.

## 5. Browser Surfaces & Accessibility

- Custom themed `::selection` (`#CFE1F3`), `caret-color: var(--primary)`, slim custom scrollbars (`7px`), and high-contrast `:focus-visible` rings (`2px solid var(--primary)` on light surfaces, `#7AB8F5` on the Baltic Navy rail).
- Semantic roles (`role="switch"`, `role="group"`, `role="status"`, `aria-live="polite"`, `aria-checked`, `aria-pressed`) across all interactive controls.
- Icons drawn consistently from `lucide-react` (`strokeWidth` 1.75–2.0); zero emoji or Unicode icon substitutes.
- Depth uses soft offset shadows only on the floating `PopupCard` (`0 18px 40px -12px rgba(15, 29, 46, 0.28)`); main workspace relies on 1 px hairlines rather than nested boxes.

## 6. v0.2.0 Additions

- **Downloads Accelerator View (`DownloadsView`):** URL bar, segment selector (`4x`–`16x`), custom destination pill, GPU-only `scaleX` progress bars (`.dl-progress-fill` keyed by `data-status`), and `tabular-nums` telemetry rows (`bytes`, `%`, `MB/s`, `ETA`, active connections).
- **Instant Quick Search (`QuickSearch`):** Zero entrance/exit animation on `Ctrl+K` / `Ctrl+Shift+A` (Emil Design Engineering keyboard rule), unified lookup across history, downloads, and rules.
- **Enhanced `PopupCard` (`440 × 332`):** Inline rename input pausing the countdown, `40×40` image thumbnail preview, origin-domain chip, amber `BLAKE3` duplicate alert banner, up to 3 recent custom-folder quick chips, and optional `Extraer ZIP` action.
- **Smart Rule Composer & Silent Mode:** Inline optional fields for domains, keywords, and `AAAA-MM` monthly subfolders with color-coded micro-chips; rail toggle for `Modo silencioso`.
