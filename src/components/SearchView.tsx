import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";
import {
  Check,
  Copy,
  ExternalLink,
  Eye,
  Folder,
  FolderOpen,
  HardDrive,
  Monitor,
  Pin,
  RefreshCw,
  Search,
  X,
} from "lucide-react";
import {
  baseFolderName,
  formatBytes,
  formatTime,
  isTauriRuntime,
  normalizePathKey,
} from "../lib/format";
import type {
  AppConfig,
  FastSearchHit,
  FastSearchResponse,
  PreviewTarget,
  SearchIndexProgress,
  SearchKindFilter,
  SearchSortBy,
  SystemDriveInfo,
} from "../types";
import { CategoryBadge } from "./CategoryBadge";
import { FilePreviewModal } from "./FilePreviewModal";

interface SearchViewProps {
  config: AppConfig | null;
  onSaveSearchRoots: (roots: string[]) => Promise<void>;
  onNotice: (tone: "success" | "error" | "info", text: string) => void;
}

type ScopeMode = "pc" | "watch" | "custom" | "all";

const KIND_OPTIONS: Array<{ value: SearchKindFilter; label: string }> = [
  { value: "all", label: "Todos" },
  { value: "documents", label: "Documentos" },
  { value: "images", label: "Imágenes" },
  { value: "videos", label: "Videos" },
  { value: "audio", label: "Audio" },
  { value: "archives", label: "Comprimidos" },
  { value: "folders", label: "Carpetas" },
];

const NUMBER_FMT = new Intl.NumberFormat("es");

function escapeRegex(s: string): string {
  return s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

function renderHighlightedText(text: string, query: string, markClass = "sv-mark") {
  const tokens = Array.from(
    new Set(
      query
        .trim()
        .split(/[\s/\\]+/)
        .map((t) => t.trim())
        .filter((t) => t.length >= 2)
    )
  );
  if (tokens.length === 0) return text;

  const pattern = new RegExp(`(${tokens.map(escapeRegex).join("|")})`, "ig");
  const parts = text.split(pattern);
  if (parts.length <= 1) return text;

  const tokenSet = new Set(tokens.map((t) => t.toLowerCase()));
  return parts.map((part, idx) =>
    tokenSet.has(part.toLowerCase()) ? (
      <mark key={idx} className={markClass}>
        {part}
      </mark>
    ) : (
      part
    )
  );
}

export function SearchView({ config, onSaveSearchRoots, onNotice }: SearchViewProps) {
  const [query, setQuery] = useState("");
  const [kindFilter, setKindFilter] = useState<SearchKindFilter>("all");
  const [sortBy, setSortBy] = useState<SearchSortBy>("relevance");
  const [includeHidden, setIncludeHidden] = useState(false);
  const [scopeMode, setScopeMode] = useState<ScopeMode>("watch");
  const [activeCustomRoot, setActiveCustomRoot] = useState<string | null>(null);

  const [drives, setDrives] = useState<SystemDriveInfo[]>([]);
  const [indexProgress, setIndexProgress] = useState<SearchIndexProgress | null>(null);

  const [response, setResponse] = useState<FastSearchResponse | null>(null);
  const [loading, setLoading] = useState(false);
  const [activeIndex, setActiveIndex] = useState(0);
  const [copiedPath, setCopiedPath] = useState<string | null>(null);
  const [previewIndex, setPreviewIndex] = useState<number | null>(null);

  const inputRef = useRef<HTMLInputElement | null>(null);
  const rowRefs = useRef<Array<HTMLDivElement | null>>([]);
  const reqIdRef = useRef(0);
  const copyTimerRef = useRef<number | null>(null);
  const targetRootKeysRef = useRef<Set<string>>(new Set());

  const watchDir = config?.watch_dir ?? "";
  const searchRoots = config?.search_roots ?? [];

  const targetRoots = useMemo<string[]>(() => {
    if (scopeMode === "pc") {
      if (drives.length > 0) {
        return drives.map((d) => d.path);
      }
      return watchDir ? [watchDir] : [];
    }
    if (scopeMode === "custom" && activeCustomRoot) {
      return [activeCustomRoot];
    }
    if (scopeMode === "all") {
      const merged: string[] = [];
      const seen = new Set<string>();
      for (const candidate of [watchDir, ...searchRoots]) {
        const clean = candidate.trim();
        if (!clean) continue;
        const key = normalizePathKey(clean);
        if (!seen.has(key)) {
          seen.add(key);
          merged.push(clean);
        }
      }
      return merged;
    }
    return watchDir ? [watchDir] : [];
  }, [scopeMode, activeCustomRoot, watchDir, searchRoots, drives]);

  useEffect(() => {
    targetRootKeysRef.current = new Set(targetRoots.map(normalizePathKey));
  }, [targetRoots]);

  const driveKeySet = useMemo(
    () => new Set(drives.map((d) => normalizePathKey(d.path))),
    [drives]
  );

  const visiblePinnedRoots = useMemo(() => {
    const watchKey = watchDir ? normalizePathKey(watchDir) : "";
    return searchRoots.filter((r) => {
      const key = normalizePathKey(r);
      return key !== watchKey && !driveKeySet.has(key);
    });
  }, [searchRoots, watchDir, driveKeySet]);

  const isMultiRoot = targetRoots.length > 1;

  const isCustomRootKnown = useMemo(() => {
    if (!activeCustomRoot) return true;
    const key = normalizePathKey(activeCustomRoot);
    if (watchDir && normalizePathKey(watchDir) === key) return true;
    if (driveKeySet.has(key)) return true;
    return searchRoots.some((r) => normalizePathKey(r) === key);
  }, [activeCustomRoot, watchDir, driveKeySet, searchRoots]);

  // Fetch Windows drives and subscribe to live indexing progress
  useEffect(() => {
    if (!isTauriRuntime()) return;

    invoke<SystemDriveInfo[]>("list_system_drives")
      .then((list) => setDrives(list))
      .catch(() => setDrives([]));

    let unlisten: (() => void) | undefined;
    listen<SearchIndexProgress>("archiva:search-index-progress", (event) => {
      const payload = event.payload;
      const key = normalizePathKey(payload.root);
      if (targetRootKeysRef.current.has(key)) {
        setIndexProgress(payload.done ? null : payload);
      }
    }).then((fn) => {
      unlisten = fn;
    });

    return () => {
      unlisten?.();
    };
  }, []);

  const runSearch = useCallback(
    (forceReindex: boolean) => {
      if (!isTauriRuntime() || targetRoots.length === 0) {
        setResponse(null);
        setLoading(false);
        setIndexProgress(null);
        return;
      }

      const reqId = ++reqIdRef.current;
      setLoading(true);
      if (forceReindex) {
        setIndexProgress(null);
      }
      invoke<FastSearchResponse>("fast_search_files", {
        roots: targetRoots,
        query,
        kindFilter,
        sortBy,
        includeHidden,
        forceReindex,
        limit: 120,
      })
        .then((res) => {
          if (reqIdRef.current === reqId) {
            setResponse(res);
            setActiveIndex(0);
            setLoading(false);
            setIndexProgress(null);
          }
        })
        .catch((err) => {
          if (reqIdRef.current === reqId) {
            setLoading(false);
            setIndexProgress(null);
            onNotice(
              "error",
              typeof err === "string" ? err : "No se pudo completar la búsqueda en la carpeta."
            );
          }
        });
    },
    [targetRoots, query, kindFilter, sortBy, includeHidden, onNotice]
  );

  // Auto-focus search input on view open
  useEffect(() => {
    inputRef.current?.focus();
    return () => {
      if (copyTimerRef.current !== null) {
        window.clearTimeout(copyTimerRef.current);
      }
    };
  }, []);

  // Reset progress message when switching scope
  useEffect(() => {
    setIndexProgress(null);
  }, [scopeMode, activeCustomRoot]);

  // Trigger search with minimal debounce for instant feel
  useEffect(() => {
    const delay = query.trim().length === 0 ? 0 : 45;
    const timer = window.setTimeout(() => runSearch(false), delay);
    return () => window.clearTimeout(timer);
  }, [query, runSearch]);

  const hits = response?.hits ?? [];

  const previewItems = useMemo<PreviewTarget[]>(
    () =>
      hits.map((h) => ({
        path: h.full_path,
        fileName: h.file_name,
        isDir: h.is_dir,
      })),
    [hits]
  );

  useEffect(() => {
    setPreviewIndex(null);
  }, [query, scopeMode, activeCustomRoot]);

  useEffect(() => {
    if (previewIndex !== null && previewIndex >= hits.length) {
      setPreviewIndex(null);
    }
  }, [previewIndex, hits.length]);

  useEffect(() => {
    if (hits.length === 0) return;
    const clamped = Math.min(activeIndex, hits.length - 1);
    if (clamped !== activeIndex) {
      setActiveIndex(clamped);
      return;
    }
    rowRefs.current[clamped]?.scrollIntoView({ block: "nearest" });
  }, [activeIndex, hits.length]);

  const handlePickFolder = async () => {
    if (!isTauriRuntime()) return;
    const selected = await open({
      directory: true,
      multiple: false,
      title: "Elegir carpeta o disco para buscar",
      defaultPath: activeCustomRoot || watchDir || undefined,
    });
    if (typeof selected !== "string" || !selected.trim()) return;

    const clean = selected.trim();
    if (watchDir && normalizePathKey(clean) === normalizePathKey(watchDir)) {
      setScopeMode("watch");
      setActiveCustomRoot(null);
    } else {
      setActiveCustomRoot(clean);
      setScopeMode("custom");
    }
    inputRef.current?.focus();
  };

  const handleSelectDrive = (drivePath: string) => {
    setActiveCustomRoot(drivePath);
    setScopeMode("custom");
    inputRef.current?.focus();
  };

  const handlePinCustomRoot = async () => {
    if (!activeCustomRoot || isCustomRootKnown) return;
    const next = [activeCustomRoot, ...searchRoots];
    await onSaveSearchRoots(next);
    onNotice(
      "success",
      `Carpeta “${baseFolderName(activeCustomRoot)}” fijada para futuras búsquedas.`
    );
  };

  const handleRemoveSavedRoot = async (rootToRemove: string) => {
    const key = normalizePathKey(rootToRemove);
    const next = searchRoots.filter((r) => normalizePathKey(r) !== key);
    await onSaveSearchRoots(next);

    if (scopeMode === "all" && next.length === 0) {
      setScopeMode("watch");
    } else if (
      scopeMode === "custom" &&
      activeCustomRoot &&
      normalizePathKey(activeCustomRoot) === key
    ) {
      setScopeMode("watch");
      setActiveCustomRoot(null);
    }
  };

  const handleOpenHit = useCallback(
    async (hit: FastSearchHit) => {
      try {
        if (hit.is_dir) {
          await invoke("open_folder", { path: hit.full_path });
        } else {
          await invoke("open_file_default", { path: hit.full_path });
        }
      } catch (err) {
        onNotice("error", typeof err === "string" ? err : "No se pudo abrir el elemento.");
      }
    },
    [onNotice]
  );

  const handleRevealHit = useCallback(
    async (hit: FastSearchHit) => {
      try {
        await invoke("reveal_file", { path: hit.full_path });
      } catch (err) {
        onNotice("error", typeof err === "string" ? err : "No se pudo mostrar en el Explorador.");
      }
    },
    [onNotice]
  );

  const handleCopyPath = useCallback(async (fullPath: string) => {
    try {
      await navigator.clipboard.writeText(fullPath);
      setCopiedPath(fullPath);
      if (copyTimerRef.current !== null) {
        window.clearTimeout(copyTimerRef.current);
      }
      copyTimerRef.current = window.setTimeout(() => {
        setCopiedPath((cur) => (cur === fullPath ? null : cur));
        copyTimerRef.current = null;
      }, 1600);
    } catch {
      // ignore clipboard errors
    }
  }, []);

  const handleKeyDown = (e: React.KeyboardEvent<HTMLDivElement>) => {
    if (previewIndex !== null) return;
    if (e.key === "ArrowDown") {
      if (hits.length === 0) return;
      e.preventDefault();
      setActiveIndex((prev) => (prev + 1) % hits.length);
    } else if (e.key === "ArrowUp") {
      if (hits.length === 0) return;
      e.preventDefault();
      setActiveIndex((prev) => (prev - 1 + hits.length) % hits.length);
    } else if (e.key === " ") {
      const target = hits[activeIndex];
      if (!target) return;
      const tag = (document.activeElement?.tagName ?? "").toUpperCase();
      const inEditable = tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT" || tag === "BUTTON";
      if (e.ctrlKey || (!e.metaKey && !e.altKey && !inEditable)) {
        e.preventDefault();
        setPreviewIndex(activeIndex);
      }
    } else if (e.key === "Enter") {
      const target = hits[activeIndex];
      if (!target) return;
      if (document.activeElement?.tagName === "BUTTON") return;
      e.preventDefault();
      if (e.shiftKey) {
        void handleRevealHit(target);
      } else {
        void handleOpenHit(target);
      }
    }
  };

  const telemetryText = (() => {
    if (loading && indexProgress && !indexProgress.done) {
      return `Leyendo ${indexProgress.root_label} · ${NUMBER_FMT.format(indexProgress.entries_indexed)} elementos en ${NUMBER_FMT.format(indexProgress.dirs_scanned)} carpetas…`;
    }
    if (response) {
      const matchPart =
        response.total_matches > response.hits.length
          ? `${NUMBER_FMT.format(response.hits.length)}/${NUMBER_FMT.format(response.total_matches)}`
          : NUMBER_FMT.format(response.hits.length);
      const foldersPart =
        response.folders_indexed && response.folders_indexed > 0
          ? ` · ${NUMBER_FMT.format(response.folders_indexed)} carpetas`
          : "";
      const refreshPart = response.refreshing_in_background
        ? " · actualizando en segundo plano"
        : "";
      return `${matchPart} de ${NUMBER_FMT.format(response.total_indexed)}${foldersPart} · ${response.elapsed_ms} ms · ${response.from_cache ? "en memoria" : "recién indexado"}${refreshPart}`;
    }
    return loading ? "Indexando…" : "Listo para buscar";
  })();

  const maxEntriesLabel = NUMBER_FMT.format(response?.max_entries_limit ?? 1_500_000);

  const allPcTooltip =
    drives.length > 0
      ? `Buscar en todos los discos: ${drives.map((d) => d.path).join(", ")}`
      : "Buscar en todo el PC";

  return (
    <div className="sv-container" onKeyDown={handleKeyDown}>
      <section className="surface-panel sv-controls-panel" aria-label="Búsqueda rápida en carpetas y discos">
        <div className="sv-search-row">
          <div className="sv-input-wrap">
            <Search size={16} strokeWidth={1.85} className="sv-search-icon" aria-hidden="true" />
            <input
              ref={inputRef}
              type="text"
              className="sv-input"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder="Escribe el nombre, carpeta o extensión (ej. sena contrato .pdf)…"
              aria-label="Buscar archivos y carpetas"
              autoComplete="off"
              spellCheck={false}
            />
            {query && (
              <button
                type="button"
                className="icon-btn"
                onClick={() => {
                  setQuery("");
                  inputRef.current?.focus();
                }}
                aria-label="Limpiar búsqueda"
              >
                <X size={14} strokeWidth={1.9} />
              </button>
            )}
          </div>

          <button type="button" className="btn btn-secondary" onClick={handlePickFolder}>
            <FolderOpen size={14} strokeWidth={1.85} className="mi-folder" />
            Carpeta o disco…
          </button>

          <button
            type="button"
            className="icon-btn sv-reindex-btn"
            onClick={() => runSearch(true)}
            disabled={loading || targetRoots.length === 0}
            title="Reindexar ahora"
            aria-label="Reindexar ahora"
          >
            <RefreshCw
              size={15}
              strokeWidth={1.85}
              className={loading ? "sv-spin mi-refresh" : "mi-refresh"}
            />
          </button>
        </div>

        <div className="sv-scope-bar" role="group" aria-label="Discos y carpetas incluidas en la búsqueda">
          <button
            type="button"
            className="sv-scope-chip sv-pc-chip"
            data-active={scopeMode === "pc"}
            onClick={() => {
              setScopeMode("pc");
              setIndexProgress(null);
              inputRef.current?.focus();
            }}
            title={allPcTooltip}
          >
            <Monitor size={12} strokeWidth={1.85} aria-hidden="true" />
            <span>Todo el PC</span>
          </button>

          <button
            type="button"
            className="sv-scope-chip"
            data-active={scopeMode === "watch"}
            onClick={() => setScopeMode("watch")}
            title={watchDir}
          >
            <Folder size={12} strokeWidth={1.85} aria-hidden="true" />
            <span>{baseFolderName(watchDir) || "Descargas"}</span>
          </button>

          {drives.length > 0 && <span className="sv-scope-divider" aria-hidden="true" />}

          {drives.map((drive) => {
            const isActive =
              scopeMode === "custom" &&
              activeCustomRoot !== null &&
              normalizePathKey(activeCustomRoot) === normalizePathKey(drive.path);
            const usedBytes = Math.max(0, drive.total_bytes - drive.free_bytes);
            const driveTitle =
              drive.total_bytes > 0
                ? `${drive.path} · ${formatBytes(usedBytes)} usados de ${formatBytes(drive.total_bytes)}`
                : drive.path;
            return (
              <button
                key={drive.path}
                type="button"
                className="sv-scope-chip sv-drive-chip"
                data-active={isActive}
                onClick={() => handleSelectDrive(drive.path)}
                title={driveTitle}
              >
                <HardDrive size={12} strokeWidth={1.85} aria-hidden="true" />
                <span>{drive.display_name}</span>
              </button>
            );
          })}

          {visiblePinnedRoots.map((root) => {
            const isActive =
              scopeMode === "custom" &&
              activeCustomRoot !== null &&
              normalizePathKey(activeCustomRoot) === normalizePathKey(root);
            return (
              <div key={root} className="sv-scope-chip-group" data-active={isActive}>
                <button
                  type="button"
                  className="sv-scope-chip-main"
                  onClick={() => {
                    setActiveCustomRoot(root);
                    setScopeMode("custom");
                    inputRef.current?.focus();
                  }}
                  title={root}
                >
                  <Pin size={11} strokeWidth={1.9} aria-hidden="true" />
                  <span>{baseFolderName(root)}</span>
                </button>
                <button
                  type="button"
                  className="sv-scope-chip-remove"
                  onClick={() => void handleRemoveSavedRoot(root)}
                  aria-label={`Quitar ${baseFolderName(root)}`}
                  title="Quitar carpeta fijada"
                >
                  <X size={11} strokeWidth={2} />
                </button>
              </div>
            );
          })}

          {activeCustomRoot && !isCustomRootKnown && (
            <div className="sv-scope-chip-group sv-scope-chip-temp" data-active={scopeMode === "custom"}>
              <button
                type="button"
                className="sv-scope-chip-main"
                onClick={() => setScopeMode("custom")}
                title={activeCustomRoot}
              >
                <FolderOpen size={11} strokeWidth={1.85} aria-hidden="true" />
                <span>{baseFolderName(activeCustomRoot)}</span>
              </button>
              <button
                type="button"
                className="sv-pin-inline"
                onClick={() => void handlePinCustomRoot()}
                title="Fijar esta carpeta para futuras búsquedas"
              >
                <Pin size={11} strokeWidth={2} className="mi-pin" />
                <span>Fijar</span>
              </button>
            </div>
          )}

          {searchRoots.length > 0 && (
            <button
              type="button"
              className="sv-scope-chip"
              data-active={scopeMode === "all"}
              onClick={() => setScopeMode("all")}
              title="Buscar en Descargas y todas las carpetas fijadas"
            >
              <span>Todas ({searchRoots.length + 1})</span>
            </button>
          )}
        </div>

        <div className="sv-filter-bar">
          <div className="sv-kind-pills" role="group" aria-label="Filtrar por tipo de archivo">
            {KIND_OPTIONS.map((opt) => (
              <button
                key={opt.value}
                type="button"
                className="sv-kind-pill"
                data-active={kindFilter === opt.value}
                onClick={() => setKindFilter(opt.value)}
              >
                {opt.label}
              </button>
            ))}
          </div>

          <div className="sv-filter-right">
            <button
              type="button"
              className="sv-hidden-toggle"
              data-active={includeHidden}
              aria-pressed={includeHidden}
              onClick={() => setIncludeHidden((prev) => !prev)}
            >
              Ocultos
            </button>

            <select
              className="sv-sort-select"
              value={sortBy}
              onChange={(e) => setSortBy(e.target.value as SearchSortBy)}
              aria-label="Ordenar resultados"
            >
              <option value="relevance">Relevancia</option>
              <option value="newest">Más recientes</option>
              <option value="largest">Más grandes</option>
              <option value="name">Nombre</option>
            </select>

            <span className="sv-telemetry" role="status" aria-live="polite">
              {telemetryText}
            </span>
          </div>
        </div>
      </section>

      {loading && indexProgress && !indexProgress.done && (
        <div className="sv-progress-banner" role="status" aria-live="polite">
          <div className="sv-progress-top">
            <span>
              Escaneando <strong>{indexProgress.root_label}</strong> en paralelo…
            </span>
            <span className="sv-row-num">
              {NUMBER_FMT.format(indexProgress.entries_indexed)} elementos ·{" "}
              {NUMBER_FMT.format(indexProgress.dirs_scanned)} carpetas
            </span>
          </div>
          <span className="sv-progress-folder" title={indexProgress.current_folder}>
            {indexProgress.current_folder}
          </span>
        </div>
      )}

      {response?.truncated_index && (
        <div className="sv-truncated-note" role="status">
          Índice limitado a {maxEntriesLabel} elementos por raíz para mantener el uso de memoria
          bajo. Elige una subcarpeta más específica si no ves un archivo antiguo.
        </div>
      )}

      <section className="surface-panel sv-results-panel" aria-label="Resultados">
        {hits.length === 0 ? (
          <div className="empty-state">
            <div className="empty-icon" aria-hidden="true">
              <Search size={19} strokeWidth={1.75} />
            </div>
            <p className="empty-title">
              {loading
                ? indexProgress && !indexProgress.done
                  ? `Leyendo ${indexProgress.root_label} (${NUMBER_FMT.format(indexProgress.entries_indexed)} elementos)…`
                  : "Indexando archivos en paralelo…"
                : query.trim()
                  ? `Sin coincidencias para “${query.trim()}”`
                  : "No hay elementos visibles con este filtro"}
            </p>
            <p className="empty-desc">
              {loading
                ? "La primera lectura recorre todas las carpetas en varios hilos de Rust. Las siguientes búsquedas responden en milisegundos desde memoria."
                : "Prueba con menos palabras, combina carpeta y nombre (ej. sena contrato), activa “Ocultos” o elige otro disco."}
            </p>
          </div>
        ) : (
          <div className="sv-list" role="listbox" aria-label="Archivos y carpetas encontrados">
            {hits.map((hit, idx) => {
              const isSelected = idx === activeIndex;
              const isCopied = copiedPath === hit.full_path;
              const folderText = isMultiRoot
                ? `${hit.root_label} · ${hit.relative_folder}`
                : hit.relative_folder;

              return (
                <div
                  key={hit.full_path}
                  ref={(el) => {
                    rowRefs.current[idx] = el;
                  }}
                  role="option"
                  aria-selected={isSelected}
                  className="sv-row"
                  data-selected={isSelected}
                  onMouseEnter={() => setActiveIndex(idx)}
                  onDoubleClick={() => void handleOpenHit(hit)}
                >
                  {hit.is_dir ? (
                    <div className="sv-folder-tile" aria-hidden="true">
                      <Folder size={16} strokeWidth={1.85} />
                    </div>
                  ) : (
                    <CategoryBadge colorToken={hit.color_token} />
                  )}

                  <div className="sv-row-copy">
                    <span className="sv-row-name" title={hit.full_path}>
                      {renderHighlightedText(hit.file_name, query, "sv-mark")}
                    </span>
                    <span className="sv-row-meta">
                      <span className="sv-row-folder" title={hit.full_path}>
                        {renderHighlightedText(folderText, query, "sv-mark-folder")}
                      </span>
                      <span aria-hidden="true">·</span>
                      <span className="sv-row-num">
                        {hit.is_dir ? "Carpeta" : formatBytes(hit.size_bytes)}
                      </span>
                      <span aria-hidden="true">·</span>
                      <span className="sv-row-num">{formatTime(hit.modified_at)}</span>
                    </span>
                  </div>

                  <div className="sv-row-actions">
                    <button
                      type="button"
                      className="icon-btn"
                      onClick={() => setPreviewIndex(idx)}
                      title="Vista previa rápida (Ctrl+Espacio)"
                      aria-label="Vista previa rápida"
                    >
                      <Eye size={14} strokeWidth={1.85} className="mi-eye" />
                    </button>
                    <button
                      type="button"
                      className="btn btn-quiet btn-sm"
                      onClick={() => void handleOpenHit(hit)}
                      title={hit.is_dir ? "Abrir carpeta (Enter)" : "Abrir archivo (Enter)"}
                    >
                      <ExternalLink size={12} strokeWidth={1.85} className="mi-external" />
                      <span>Abrir</span>
                    </button>
                    <button
                      type="button"
                      className="icon-btn"
                      onClick={() => void handleRevealHit(hit)}
                      title="Mostrar en el Explorador (Shift+Enter)"
                      aria-label="Mostrar en el Explorador"
                    >
                      <FolderOpen size={14} strokeWidth={1.8} className="mi-folder" />
                    </button>
                    <button
                      type="button"
                      className="icon-btn"
                      onClick={() => void handleCopyPath(hit.full_path)}
                      title={isCopied ? "Ruta copiada" : "Copiar ruta completa"}
                      aria-label={isCopied ? "Ruta copiada" : "Copiar ruta completa"}
                    >
                      {isCopied ? (
                        <Check size={14} strokeWidth={2} />
                      ) : (
                        <Copy size={14} strokeWidth={1.8} className="mi-copy" />
                      )}
                    </button>
                  </div>
                </div>
              );
            })}
          </div>
        )}
      </section>

      {previewIndex !== null && previewItems[previewIndex] && (
        <FilePreviewModal
          items={previewItems}
          currentIndex={previewIndex}
          onNavigate={setPreviewIndex}
          onClose={() => {
            setPreviewIndex(null);
            inputRef.current?.focus();
          }}
          onOpenPath={(path, isDir) => {
            void (async () => {
              try {
                if (isDir) {
                  await invoke("open_folder", { path });
                } else {
                  await invoke("open_file_default", { path });
                }
              } catch (err) {
                onNotice(
                  "error",
                  typeof err === "string" ? err : "No se pudo abrir el elemento."
                );
              }
            })();
          }}
          onRevealPath={(path) => {
            void (async () => {
              try {
                await invoke("reveal_file", { path });
              } catch (err) {
                onNotice(
                  "error",
                  typeof err === "string" ? err : "No se pudo mostrar en el Explorador."
                );
              }
            })();
          }}
        />
      )}
    </div>
  );
}
