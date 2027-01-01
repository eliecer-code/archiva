# Design System — Archiva

**Direction:** Señalización Nórdica — Frosted Baltic Glass (Operate mode, `seed:2e99b07001b9a144`)  
**Surface:** Desktop Windows (Tauri v2 / WebView2) — `MainWindow` (960 × 660) + floating `PopupCard` (424 × 264)

## 1. Visual World & Palette

A calm, high-legibility Nordic wayfinding system that pairs a smoked Baltic Navy glass navigation rail with a cool birch atmospheric backdrop and frosted crystal workspace surfaces. Category colors remain quarantined inside compact micro-badges and dots—never tinting full rows or containers.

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

### Frosted Baltic Glass Tokens
Layered translucency tuned for Operate-mode clarity and WCAG AA contrast over subtle birch/glacier radial ambient lighting on `.workspace`:
- **Surfaces:** `--glass-surface` `rgba(255,255,255,0.74)` (panels, KPI strip) · `--glass-surface-strong` `rgba(255,255,255,0.86)` (floating overlays & secondary buttons) · `--glass-surface-hover` `rgba(255,255,255,0.92)` (fine-pointer row hover) · `--glass-head` `rgba(248,250,253,0.72)` (panel headers, modal footers, composers).
- **Edges & depth:** `--glass-border` `rgba(255,255,255,0.82)` · `--glass-ring` `rgba(186,200,218,0.56)` · `--glass-specular` `inset 0 1px 0 rgba(255,255,255,0.92)` · `--glass-shadow` soft Baltic-tinted drop shadow.
- **Blur:** `--glass-blur` `blur(14px) saturate(155%)` on topbar and main surfaces · `--glass-blur-heavy` `blur(20px) saturate(168%)` on `.popup-card`, `.qs-dialog`, `.pv-dialog`, `.modal-card` (individual list rows omit `backdrop-filter` for WebView2 performance; modal/palette backdrops use `blur(6px)`).
- **Smoked rail:** `--rail-glass` vertical dark navy gradient · `--rail-glass-pill` / `--rail-glass-pill-hover` / `--rail-glass-border` for translucent capsules (`status-pill`, `rail-silent-btn`, active `nav-item` with a 2 px GPU `scaleY` `#93c5fd` indicator, and `rail-btn-ghost`).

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

## 6. v0.2.0–v0.4.x Evolution

- **Downloads Accelerator View (`DownloadsView`):** URL bar, segment selector (`4x`–`16x`), custom destination pill, GPU-only `scaleX` progress bars (`.dl-progress-fill` keyed by `data-status`), and `tabular-nums` telemetry rows (`bytes`, `%`, `MB/s`, `ETA`, active connections).
- **Instant Quick Search (`QuickSearch`):** Zero entrance/exit animation on `Ctrl+K` / `Ctrl+Shift+A` (Emil Design Engineering keyboard rule), unified lookup across history, downloads, and rules.
- **Enhanced `PopupCard` (`440 × 332`):** Inline rename input pausing the countdown, `40×40` image thumbnail preview, origin-domain chip, amber `BLAKE3` duplicate alert banner, up to 3 recent custom-folder quick chips, and optional `Extraer ZIP` action.
- **Smart Rule Composer & Silent Mode:** Inline optional fields for domains, keywords, and `AAAA-MM` monthly subfolders with color-coded micro-chips; rail toggle for `Modo silencioso`.
- **Background-Free Geometric Brand Mark:** `.brand-mark` removes the boxed gradient tile and border so the crisp `#93c5fd` `.brand-svg` mark sits directly on the smoked rail with a subtle fine-pointer hover lift (`translateY(-1px) scale(1.06)`, `#bfdbfe`).
- **Icon-Free Primary Rail Actions:** `Organizar ahora` and `Probar aviso` omit redundant icons for calmer, typographic clarity inside the rail footer, paired with subtle top specular highlights and a `-0.5px` fine-pointer hover lift.
- **Semantic Icon Microanimations (`.mi-*`):** GPU-only `transform` (plus `color` on `.mi-eye`) transitions (`180ms var(--ease-out)`, gated to `@media (hover: hover) and (pointer: fine)` and disabled under `prefers-reduced-motion: reduce`):
  - `.mi-activity` `scale(1.09)` · `.mi-search` `scale(1.08) rotate(-8deg)` · `.mi-download` `translateY(1.5px)` · `.mi-folder` `scale(1.07) translateY(-0.5px)`
  - `.mi-gear` `rotate(45deg)` · `.mi-bell` `rotate(-10deg)` · `.mi-eye` `scale(1.13)` (`--primary`) · `.mi-external` `translate(1.5px, -1.5px)`
  - `.mi-undo` `rotate(-30deg)` · `.mi-refresh:not(.sv-spin)` `rotate(65deg)` · `.mi-copy` `scale(1.08) translateY(-0.5px)` · `.mi-pin` `rotate(-14deg) scale(1.06)`
  - `.mi-route-arrow` `translateX(2.5px)` on `.activity-row:hover` / `.route-track:hover`
- **Row Microinteractions:** `.activity-row:hover` and `.sv-row:hover` apply a subtle `1px` inset leading bar (`rgba(27, 77, 122, 0.45)`), lift to `--glass-surface-hover`, and gently scale `.cat-badge` (`1.06`) / `.cat-badge-icon` (`1.04`). The `.activity-row` route column widens to `minmax(220px, 1.5fr)` so destination pills breathe cleanly.

## 7. Midnight Baltic Glass (`[data-theme="dark"]` — v0.5.0)

Archiva pairs its light Frosted Baltic Glass mode with a high-contrast nocturnal theme activated via `:root[data-theme="dark"]` (`color-scheme: dark`).

| Role | Token | Dark Value | Notes |
| :--- | :--- | :--- | :--- |
| Ground | `--ground` | `#0b1320` | Deep nocturnal workspace base |
| Surface | `--surface` | `#111c2d` | Cards, panels, modals, preview papers |
| Subtle / Hover | `--surface-subtle` / `--surface-hover` | `#18263b` / `#1e2f49` | Chips, secondary buttons, row/table hover |
| Navigation rail | `--rail` / `--rail-surface` | `#080f1a` / `#111e31` | Smoked midnight vertical rail (`--rail-glass`) |
| Primary ink | `--ink` / `--ink-secondary` / `--ink-muted` | `#eef3f9` / `#b7c6d8` / `#8298b2` | Calibrated for WCAG AA+ readability |
| Accent | `--primary` / `--primary-soft` | `#5ba6ee` / `rgba(91,166,238,0.16)` | Text accents, links, focus rings; solid primary buttons use `#2563a6` (`#2f73bd` hover) with `#ffffff` ink (> 6:1) |
| Semantic tones | `--amber` / `--emerald` / `--danger` | `#f59e0b` / `#22c55e` / `#f87171` | Translucent tinted soft backgrounds with bright inks (`#fcd34d`, `#86efac`) |
| Glass layers | `--glass-surface` / `--glass-surface-strong` / `--glass-head` | `rgba(17,28,45,0.76)` / `rgba(15,25,41,0.90)` / `rgba(12,21,35,0.78)` | Soft top specular inset (`rgba(255,255,255,0.08)`) and cool slate hairlines (`rgba(148,163,184,0.16–0.28)`) |

- **Quarantined dark category tokens:** Brightened for dark-surface contrast (`--cat-pdf` `#f87171`, `--cat-image` `#22d3ee`, `--cat-word` `#60a5fa`, `--cat-sheet` `#4ade80`, `--cat-slides` `#fb923c`, `--cat-text` `#94a3b8`, `--cat-video` `#818cf8`, `--cat-audio` `#2dd4bf`, `--cat-installer` `#cbd5e1`, `--cat-archive` `#fbbf24`, `--cat-system` `#a1a1aa`, `--cat-other` `#94a3b8`).
- **Circular Wave Theme Transition:** Clicking `.theme-toggle-btn` (32×32 frosted topbar button with `.mi-theme` microanimation `rotate(-18deg) scale(1.08)`) triggers `document.startViewTransition(...)` and animates `::view-transition-new(root)` with an expanding `clip-path: circle(...)` centered on the button (`z-index: 9999`, `mix-blend-mode: normal`, `animation: none` base rules in `tokens.css`). Reduced-motion preferences skip the ripple and reset `.mi-theme` transforms.
