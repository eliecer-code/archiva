import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import {
  Check,
  Copy,
  CornerDownLeft,
  Download,
  ExternalLink,
  FolderCog,
  FolderOpen,
  Search,
  X,
} from "lucide-react";
import { formatBytes, formatTime, isTauriRuntime } from "../lib/format";
import type {
  CategoryRule,
  DownloadTaskSnapshot,
  HistoryEntry,
  OrganizedFileHit,
} from "../types";
import { CategoryBadge } from "./CategoryBadge";

interface QuickSearchProps {
  open: boolean;
  onClose: () => void;
  history: HistoryEntry[];
  downloads: DownloadTaskSnapshot[];
  rules: CategoryRule[];
  onSelectRule?: () => void;
}

type SearchItem =
  | {
      kind: "file";
      key: string;
      file: OrganizedFileHit;
    }
  | {
      kind: "history";
      key: string;
      entry: HistoryEntry;
      targetPath: string;
    }
  | {
      kind: "download";
      key: string;
      task: DownloadTaskSnapshot;
      copyValue: string;
    }
  | {
      kind: "rule";
      key: string;
      rule: CategoryRule;
    };

export function QuickSearch({
  open,
  onClose,
  history,
  downloads,
  rules,
  onSelectRule,
}: QuickSearchProps) {
  const [query, setQuery] = useState("");
  const [activeIndex, setActiveIndex] = useState(0);
  const [copiedKey, setCopiedKey] = useState<string | null>(null);
  const [organizedHits, setOrganizedHits] = useState<OrganizedFileHit[]>([]);
  const [searchingDisk, setSearchingDisk] = useState(false);

  const inputRef = useRef<HTMLInputElement | null>(null);
  const itemRefs = useRef<Array<HTMLDivElement | null>>([]);
  const copyTimerRef = useRef<number | null>(null);
  const reqIdRef = useRef(0);

  useEffect(() => {
    if (!open) return;
    setQuery("");
    setActiveIndex(0);
    setCopiedKey(null);
    inputRef.current?.focus();

    return () => {
      if (copyTimerRef.current !== null) {
        window.clearTimeout(copyTimerRef.current);
        copyTimerRef.current = null;
      }
    };
  }, [open]);

  // Query real files inside all organized folders on disk
  useEffect(() => {
    if (!open || !isTauriRuntime()) {
      setOrganizedHits([]);
      setSearchingDisk(false);
      return;
    }

    const currentReq = ++reqIdRef.current;
    const delay = query.trim().length === 0 ? 0 : 70;
    setSearchingDisk(true);

    const timer = window.setTimeout(() => {
      invoke<OrganizedFileHit[]>("search_organized_files", {
        query,
        limit: query.trim().length === 0 ? 10 : 20,
      })
        .then((hits) => {
          if (reqIdRef.current === currentReq) {
            setOrganizedHits(hits);
            setSearchingDisk(false);
          }
        })
        .catch(() => {
          if (reqIdRef.current === currentReq) {
            setOrganizedHits([]);
            setSearchingDisk(false);
          }
        });
    }, delay);

    return () => window.clearTimeout(timer);
  }, [open, query]);

  const groups = useMemo(() => {
    const q = query.trim().toLowerCase();

    const matchedFiles: SearchItem[] = organizedHits.map((file) => ({
      kind: "file",
      key: `file:${file.full_path.toLowerCase()}`,
      file,
    }));

    const seenDiskPaths = new Set(organizedHits.map((h) => h.full_path.toLowerCase()));

    const matchedHistory = history
      .filter((entry) => {
        const target = (entry.undone ? entry.source_path : entry.dest_path).toLowerCase();
        if (seenDiskPaths.has(target)) return false;
        if (!q) return true;
        return (
          entry.file_name.toLowerCase().includes(q) ||
          entry.folder_name.toLowerCase().includes(q) ||
          entry.extension.toLowerCase().includes(q)
        );
      })
      .slice(0, q ? 6 : 3)
      .map<SearchItem>((entry) => ({
        kind: "history",
        key: `history:${entry.id}`,
        entry,
        targetPath: entry.undone ? entry.source_path : entry.dest_path,
      }));

    const matchedDownloads = downloads
      .filter((task) => {
        if (task.final_path && seenDiskPaths.has(task.final_path.toLowerCase())) {
          return false;
        }
        if (!q) return true;
        return (
          task.file_name.toLowerCase().includes(q) ||
          task.url.toLowerCase().includes(q) ||
          task.folder_name.toLowerCase().includes(q)
        );
      })
      .slice(0, q ? 5 : 2)
      .map<SearchItem>((task) => ({
        kind: "download",
        key: `download:${task.id}`,
        task,
        copyValue: task.final_path || task.url,
      }));

    const matchedRules = rules
      .filter((rule) => {
        if (!q) return true;
        return (
          rule.folder_name.toLowerCase().includes(q) ||
          rule.name.toLowerCase().includes(q) ||
          rule.extensions.some((ext) => ext.toLowerCase().includes(q)) ||
          rule.domains.some((dom) => dom.toLowerCase().includes(q)) ||
          rule.keywords.some((kw) => kw.toLowerCase().includes(q))
        );
      })
      .slice(0, q ? 5 : 3)
      .map<SearchItem>((rule) => ({
        kind: "rule",
        key: `rule:${rule.id}`,
        rule,
      }));

    return { matchedFiles, matchedHistory, matchedDownloads, matchedRules };
  }, [query, organizedHits, history, downloads, rules]);

  const flatItems = useMemo<SearchItem[]>(
    () => [
      ...groups.matchedFiles,
      ...groups.matchedHistory,
      ...groups.matchedDownloads,
      ...groups.matchedRules,
    ],
    [groups]
  );

  useEffect(() => {
    setActiveIndex(0);
  }, [query]);

  useEffect(() => {
    if (!open || flatItems.length === 0) return;
    const clamped = Math.min(activeIndex, flatItems.length - 1);
    if (clamped !== activeIndex) {
      setActiveIndex(clamped);
      return;
    }
    itemRefs.current[clamped]?.scrollIntoView({ block: "nearest" });
  }, [activeIndex, flatItems.length, open]);

  const executeItem = useCallback(
    async (item: SearchItem) => {
      if (item.kind === "file") {
        try {
          await invoke("reveal_file", { path: item.file.full_path });
        } catch {
          // ignore reveal failures in quick palette
        }
        onClose();
        return;
      }

      if (item.kind === "history") {
        try {
          await invoke("reveal_file", { path: item.targetPath });
        } catch {
          // ignore reveal failures in quick palette
        }
        onClose();
        return;
      }

      if (item.kind === "download") {
        if (item.task.status === "completed" && item.task.final_path) {
          try {
            await invoke("reveal_file", { path: item.task.final_path });
          } catch {
            // ignore reveal failures in quick palette
          }
        }
        onClose();
        return;
      }

      onSelectRule?.();
      onClose();
    },
    [onClose, onSelectRule]
  );

  const handleOpenFileDirect = useCallback(
    async (path: string) => {
      try {
        await invoke("open_file_default", { path });
      } catch {
        // ignore
      }
      onClose();
    },
    [onClose]
  );

  const handleCopy = useCallback(async (key: string, text: string) => {
    try {
      await navigator.clipboard.writeText(text);
      setCopiedKey(key);
      if (copyTimerRef.current !== null) {
        window.clearTimeout(copyTimerRef.current);
      }
      copyTimerRef.current = window.setTimeout(() => {
        setCopiedKey((current) => (current === key ? null : current));
        copyTimerRef.current = null;
      }, 1500);
    } catch {
      // ignore clipboard failures
    }
  }, []);

  useEffect(() => {
    if (!open) return;

    const handleKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        onClose();
        return;
      }
      if (e.key === "ArrowDown") {
        if (flatItems.length === 0) return;
        e.preventDefault();
        setActiveIndex((prev) => (prev + 1) % flatItems.length);
        return;
      }
      if (e.key === "ArrowUp") {
        if (flatItems.length === 0) return;
        e.preventDefault();
        setActiveIndex((prev) => (prev - 1 + flatItems.length) % flatItems.length);
        return;
      }
      if (e.key === "Enter") {
        const target = flatItems[activeIndex];
        if (!target) return;
        e.preventDefault();
        void executeItem(target);
      }
    };

    window.addEventListener("keydown", handleKeyDown, true);
    return () => window.removeEventListener("keydown", handleKeyDown, true);
  }, [open, onClose, flatItems, activeIndex, executeItem]);

  if (!open) return null;

  let runningIndex = 0;

  const renderSection = (label: string, items: SearchItem[]) => {
    if (items.length === 0) return null;

    return (
      <div className="qs-group" role="group" aria-label={label}>
        <div className="qs-group-label">{label}</div>
        {items.map((item) => {
          const idx = runningIndex++;
          const isActive = idx === activeIndex;
          const isCopied = copiedKey === item.key;

          if (item.kind === "file") {
            return (
              <div
                key={item.key}
                ref={(el) => {
                  itemRefs.current[idx] = el;
                }}
                role="option"
                aria-selected={isActive}
                className="qs-row"
                data-active={isActive}
                onMouseEnter={() => setActiveIndex(idx)}
                onClick={() => void executeItem(item)}
              >
                <CategoryBadge colorToken={item.file.color_token} />
                <div className="qs-row-copy">
                  <span className="qs-row-title">{item.file.file_name}</span>
                  <span className="qs-row-meta">
                    {item.file.relative_folder} · {formatBytes(item.file.size_bytes)} ·{" "}
                    {formatTime(item.file.modified_at)}
                  </span>
                </div>
                <div className="qs-row-actions">
                  <button
                    type="button"
                    className="btn btn-quiet btn-sm qs-copy-btn"
                    onClick={(e) => {
                      e.stopPropagation();
                      void handleOpenFileDirect(item.file.full_path);
                    }}
                    title="Abrir archivo"
                  >
                    <ExternalLink size={12} strokeWidth={1.85} />
                    <span>Abrir</span>
                  </button>
                  <button
                    type="button"
                    className="btn btn-quiet btn-sm qs-copy-btn"
                    onClick={(e) => {
                      e.stopPropagation();
                      void executeItem(item);
                    }}
                    title="Mostrar en carpeta"
                  >
                    <FolderOpen size={12} strokeWidth={1.85} />
                  </button>
                  <button
                    type="button"
                    className="btn btn-quiet btn-sm qs-copy-btn"
                    onClick={(e) => {
                      e.stopPropagation();
                      void handleCopy(item.key, item.file.full_path);
                    }}
                    title="Copiar ruta"
                  >
                    {isCopied ? (
                      <Check size={12} strokeWidth={2} />
                    ) : (
                      <Copy size={12} strokeWidth={1.75} />
                    )}
                  </button>
                </div>
              </div>
            );
          }

          if (item.kind === "history") {
            return (
              <div
                key={item.key}
                ref={(el) => {
                  itemRefs.current[idx] = el;
                }}
                role="option"
                aria-selected={isActive}
                className="qs-row"
                data-active={isActive}
                onMouseEnter={() => setActiveIndex(idx)}
                onClick={() => void executeItem(item)}
              >
                <CategoryBadge colorToken={item.entry.color_token} />
                <div className="qs-row-copy">
                  <span className="qs-row-title">{item.entry.file_name}</span>
                  <span className="qs-row-meta">
                    {item.entry.folder_name} · {formatBytes(item.entry.size_bytes)}
                    {item.entry.undone ? " · Deshecho" : ""}
                  </span>
                </div>
                <div className="qs-row-actions">
                  <button
                    type="button"
                    className="btn btn-quiet btn-sm qs-copy-btn"
                    onClick={(e) => {
                      e.stopPropagation();
                      void handleCopy(item.key, item.targetPath);
                    }}
                    title="Copiar ruta"
                  >
                    {isCopied ? (
                      <>
                        <Check size={12} strokeWidth={2} />
                        <span>Copiado</span>
                      </>
                    ) : (
                      <>
                        <Copy size={12} strokeWidth={1.75} />
                        <span>Copiar</span>
                      </>
                    )}
                  </button>
                </div>
              </div>
            );
          }

          if (item.kind === "download") {
            const isCompleted = item.task.status === "completed" && Boolean(item.task.final_path);
            return (
              <div
                key={item.key}
                ref={(el) => {
                  itemRefs.current[idx] = el;
                }}
                role="option"
                aria-selected={isActive}
                className="qs-row"
                data-active={isActive}
                onMouseEnter={() => setActiveIndex(idx)}
                onClick={() => void executeItem(item)}
              >
                <div className="qs-icon-tile" aria-hidden="true">
                  <Download size={15} strokeWidth={1.75} />
                </div>
                <div className="qs-row-copy">
                  <span className="qs-row-title">{item.task.file_name}</span>
                  <span className="qs-row-meta">
                    {item.task.folder_name} · {isCompleted ? "Completada" : "Descarga"}
                  </span>
                </div>
                <div className="qs-row-actions">
                  <button
                    type="button"
                    className="btn btn-quiet btn-sm qs-copy-btn"
                    onClick={(e) => {
                      e.stopPropagation();
                      void handleCopy(item.key, item.copyValue);
                    }}
                    title={isCompleted ? "Copiar ruta" : "Copiar URL"}
                  >
                    {isCopied ? (
                      <>
                        <Check size={12} strokeWidth={2} />
                        <span>Copiado</span>
                      </>
                    ) : (
                      <>
                        <Copy size={12} strokeWidth={1.75} />
                        <span>Copiar</span>
                      </>
                    )}
                  </button>
                </div>
              </div>
            );
          }

          return (
            <div
              key={item.key}
              ref={(el) => {
                itemRefs.current[idx] = el;
              }}
              role="option"
              aria-selected={isActive}
              className="qs-row"
              data-active={isActive}
              onMouseEnter={() => setActiveIndex(idx)}
              onClick={() => void executeItem(item)}
            >
              <div className="qs-icon-tile" aria-hidden="true">
                <FolderCog size={15} strokeWidth={1.75} />
              </div>
              <div className="qs-row-copy">
                <span className="qs-row-title">{item.rule.folder_name}</span>
                <span className="qs-row-meta">
                  {item.rule.extensions.length > 0
                    ? item.rule.extensions.slice(0, 5).map((ext) => `.${ext}`).join(" ")
                    : item.rule.name}
                  {!item.rule.enabled ? " · Pausada" : ""}
                </span>
              </div>
              <div className="qs-row-actions">
                <span className="qs-row-hint">
                  <CornerDownLeft size={12} strokeWidth={1.75} aria-hidden="true" />
                  <span>Ir a Reglas</span>
                </span>
              </div>
            </div>
          );
        })}
      </div>
    );
  };

  return (
    <div
      className="qs-backdrop"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) {
          onClose();
        }
      }}
    >
      <div
        className="qs-dialog"
        role="dialog"
        aria-modal="true"
        aria-label="Búsqueda rápida"
      >
        <div className="qs-search-bar">
          <Search size={16} strokeWidth={1.75} className="qs-search-icon" aria-hidden="true" />
          <input
            ref={inputRef}
            type="text"
            className="qs-input"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Buscar archivos en carpetas organizadas, descargas o reglas…"
            aria-label="Buscar archivos en carpetas organizadas, descargas o reglas"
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
              <X size={14} strokeWidth={1.75} />
            </button>
          )}
        </div>

        <div className="qs-results" role="listbox" aria-label="Resultados de búsqueda">
          {flatItems.length === 0 ? (
            <div className="qs-empty">
              {searchingDisk
                ? "Buscando en tus carpetas organizadas…"
                : query.trim()
                  ? `Sin coincidencias para “${query.trim()}”.`
                  : "Todavía no hay archivos en tus carpetas organizadas."}
            </div>
          ) : (
            <>
              {renderSection("Carpetas organizadas", groups.matchedFiles)}
              {renderSection("Movimientos recientes", groups.matchedHistory)}
              {renderSection("Descargas", groups.matchedDownloads)}
              {renderSection("Reglas", groups.matchedRules)}
            </>
          )}
        </div>

        <div className="qs-footer">
          <span className="qs-footer-hint">
            <kbd className="kbd">↑</kbd>
            <kbd className="kbd">↓</kbd>
            <span>Navegar</span>
          </span>
          <span className="qs-footer-hint">
            <kbd className="kbd">Enter</kbd>
            <span>Mostrar carpeta</span>
          </span>
          <span className="qs-footer-hint">
            <kbd className="kbd">Esc</kbd>
            <span>Cerrar</span>
          </span>
        </div>
      </div>
    </div>
  );
}
