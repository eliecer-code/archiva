import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import {
  Check,
  Copy,
  ExternalLink,
  Folder,
  FolderOpen,
  Pin,
  RefreshCw,
  Search,
  X,
} from "lucide-react";
import { baseFolderName, formatBytes, formatTime, isTauriRuntime } from "../lib/format";
import type {
  AppConfig,
  FastSearchHit,
  FastSearchResponse,
  SearchKindFilter,
  SearchSortBy,
} from "../types";
import { CategoryBadge } from "./CategoryBadge";

interface SearchViewProps {
  config: AppConfig | null;
  onSaveSearchRoots: (roots: string[]) => Promise<void>;
  onNotice: (tone: "success" | "error" | "info", text: string) => void;
}

type ScopeMode = "watch" | "custom" | "all";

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

function normalizePathKey(p: string): string {
  return p.trim().replace(/[\\/]+$/, "").toLowerCase();
}

function escapeRegex(s: string): string {
  return s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

function renderHighlightedName(name: string, query: string) {
  const tokens = Array.from(
    new Set(
      query
        .trim()
        .split(/\s+/)
        .map((t) => t.trim())
        .filter((t) => t.length >= 2)
    )
  );
  if (tokens.length === 0) return name;

  const pattern = new RegExp(`(${tokens.map(escapeRegex).join("|")})`, "ig");
  const parts = name.split(pattern);
  if (parts.length <= 1) return name;

  const tokenSet = new Set(tokens.map((t) => t.toLowerCase()));
  return parts.map((part, idx) =>
    tokenSet.has(part.toLowerCase()) ? (
      <mark key={idx} className="sv-mark">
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

  const [response, setResponse] = useState<FastSearchResponse | null>(null);
  const [loading, setLoading] = useState(false);
  const [activeIndex, setActiveIndex] = useState(0);
  const [copiedPath, setCopiedPath] = useState<string | null>(null);

  const inputRef = useRef<HTMLInputElement | null>(null);
  const rowRefs = useRef<Array<HTMLDivElement | null>>([]);
  const reqIdRef = useRef(0);
  const copyTimerRef = useRef<number | null>(null);

  const watchDir = config?.watch_dir ?? "";
  const searchRoots = config?.search_roots ?? [];

  const targetRoots = useMemo<string[]>(() => {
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
  }, [scopeMode, activeCustomRoot, watchDir, searchRoots]);

  const isMultiRoot = targetRoots.length > 1;

  const isCustomRootSaved = useMemo(() => {
    if (!activeCustomRoot) return true;
    const key = normalizePathKey(activeCustomRoot);
    if (watchDir && normalizePathKey(watchDir) === key) return true;
    return searchRoots.some((r) => normalizePathKey(r) === key);
  }, [activeCustomRoot, watchDir, searchRoots]);

  const runSearch = useCallback(
    (forceReindex: boolean) => {
      if (!isTauriRuntime() || targetRoots.length === 0) {
        setResponse(null);
        setLoading(false);
        return;
      }

      const reqId = ++reqIdRef.current;
      setLoading(true);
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
          }
        })
        .catch((err) => {
          if (reqIdRef.current === reqId) {
            setLoading(false);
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

  // Trigger search with minimal debounce for instant feel
  useEffect(() => {
    const delay = query.trim().length === 0 ? 0 : 45;
    const timer = window.setTimeout(() => runSearch(false), delay);
    return () => window.clearTimeout(timer);
  }, [query, runSearch]);

  const hits = response?.hits ?? [];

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
      title: "Elegir carpeta para buscar",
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

  const handlePinCustomRoot = async () => {
    if (!activeCustomRoot || isCustomRootSaved) return;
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
    if (e.key === "ArrowDown") {
      if (hits.length === 0) return;
      e.preventDefault();
      setActiveIndex((prev) => (prev + 1) % hits.length);
    } else if (e.key === "ArrowUp") {
      if (hits.length === 0) return;
      e.preventDefault();
      setActiveIndex((prev) => (prev - 1 + hits.length) % hits.length);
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

  const telemetryText = response
    ? `${NUMBER_FMT.format(response.hits.length)} de ${NUMBER_FMT.format(response.total_indexed)} · ${response.elapsed_ms} ms · ${response.from_cache ? "en memoria" : "recién indexado"}`
    : loading
      ? "Indexando carpeta…"
      : "Listo para buscar";

  return (
    <div className="sv-container" onKeyDown={handleKeyDown}>
      <section className="surface-panel sv-controls-panel" aria-label="Búsqueda rápida en carpetas">
        <div className="sv-search-row">
          <div className="sv-input-wrap">
            <Search size={16} strokeWidth={1.85} className="sv-search-icon" aria-hidden="true" />
            <input
              ref={inputRef}
              type="text"
              className="sv-input"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder="Escribe el nombre, carpeta o extensión (ej. contrato .pdf)…"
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
            <FolderOpen size={14} strokeWidth={1.85} />
            Elegir carpeta…
          </button>

          <button
            type="button"
            className="icon-btn sv-reindex-btn"
            onClick={() => runSearch(true)}
            disabled={loading || targetRoots.length === 0}
            title="Reindexar carpeta ahora"
            aria-label="Reindexar carpeta ahora"
          >
            <RefreshCw size={15} strokeWidth={1.85} className={loading ? "sv-spin" : undefined} />
          </button>
        </div>

        <div className="sv-scope-bar" role="group" aria-label="Carpetas incluidas en la búsqueda">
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

          {searchRoots.map((root) => {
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

          {activeCustomRoot && !isCustomRootSaved && (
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
                <Pin size={11} strokeWidth={2} />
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

      {response?.truncated_index && (
        <div className="sv-truncated-note" role="status">
          Índice limitado a 200.000 elementos por carpeta para mantener el uso de memoria bajo.
          Elige una subcarpeta más específica si no ves un archivo antiguo.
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
                ? "Indexando archivos en paralelo…"
                : query.trim()
                  ? `Sin coincidencias para “${query.trim()}”`
                  : "No hay elementos visibles con este filtro"}
            </p>
            <p className="empty-desc">
              {loading
                ? "La primera lectura recorre la carpeta en varios hilos. Las siguientes búsquedas responden desde memoria."
                : "Prueba con menos palabras, activa “Ocultos”, cambia el filtro de tipo o elige otra carpeta."}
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
                      {renderHighlightedName(hit.file_name, query)}
                    </span>
                    <span className="sv-row-meta">
                      <span className="sv-row-folder" title={hit.full_path}>
                        {folderText}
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
                      className="btn btn-quiet btn-sm"
                      onClick={() => void handleOpenHit(hit)}
                      title={hit.is_dir ? "Abrir carpeta (Enter)" : "Abrir archivo (Enter)"}
                    >
                      <ExternalLink size={12} strokeWidth={1.85} />
                      <span>Abrir</span>
                    </button>
                    <button
                      type="button"
                      className="icon-btn"
                      onClick={() => void handleRevealHit(hit)}
                      title="Mostrar en el Explorador (Shift+Enter)"
                      aria-label="Mostrar en el Explorador"
                    >
                      <FolderOpen size={14} strokeWidth={1.8} />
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
                        <Copy size={14} strokeWidth={1.8} />
                      )}
                    </button>
                  </div>
                </div>
              );
            })}
          </div>
        )}
      </section>
    </div>
  );
}
