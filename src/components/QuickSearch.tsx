import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import {
  Check,
  Copy,
  CornerDownLeft,
  Download,
  ExternalLink,
  Eye,
  Folder,
  FolderCog,
  FolderOpen,
  FolderPlus,
  HardDrive,
  Monitor,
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
  CategoryRule,
  DownloadTaskSnapshot,
  FastSearchHit,
  FastSearchResponse,
  HistoryEntry,
  PreviewTarget,
  SearchIndexProgress,
  SystemDriveInfo,
} from "../types";
import { CategoryBadge } from "./CategoryBadge";
import { FilePreviewModal } from "./FilePreviewModal";

interface QuickSearchProps {
  open: boolean;
  onClose: () => void;
  watchDir: string;
  searchRoots: string[];
  history: HistoryEntry[];
  downloads: DownloadTaskSnapshot[];
  rules: CategoryRule[];
  onSelectRule?: () => void;
  standalone?: boolean;
  defaultScope?: "pc" | "watch";
  focusSignal?: number;
  onDialogOpenChange?: (open: boolean) => void;
}

type SearchItem =
  | {
      kind: "file";
      key: string;
      file: FastSearchHit;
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

type QuickScope = "pc" | "watch" | "custom" | "all";

const NUMBER_FMT = new Intl.NumberFormat("es");

export function QuickSearch({
  open,
  onClose,
  watchDir,
  searchRoots,
  history,
  downloads,
  rules,
  onSelectRule,
  standalone = false,
  defaultScope,
  focusSignal,
  onDialogOpenChange,
}: QuickSearchProps) {
  const [query, setQuery] = useState("");
  const [activeIndex, setActiveIndex] = useState(0);
  const [copiedKey, setCopiedKey] = useState<string | null>(null);
  const [previewIndex, setPreviewIndex] = useState<number | null>(null);
  const [scopeMode, setScopeMode] = useState<QuickScope>(defaultScope ?? "watch");
  const [customRoot, setCustomRoot] = useState<string | null>(null);
  const [drives, setDrives] = useState<SystemDriveInfo[]>([]);
  const [indexProgress, setIndexProgress] = useState<SearchIndexProgress | null>(null);

  const [diskResponse, setDiskResponse] = useState<FastSearchResponse | null>(null);
  const [searchingDisk, setSearchingDisk] = useState(false);

  const inputRef = useRef<HTMLInputElement | null>(null);
  const itemRefs = useRef<Array<HTMLDivElement | null>>([]);
  const copyTimerRef = useRef<number | null>(null);
  const reqIdRef = useRef(0);
  const targetRootKeysRef = useRef<Set<string>>(new Set());

  // Reset state, focus input, and refresh drive list whenever opened or triggered via Ctrl+Shift+A
  useEffect(() => {
    if (!open) return;
    setQuery("");
    setActiveIndex(0);
    setCopiedKey(null);
    setPreviewIndex(null);
    setIndexProgress(null);
    inputRef.current?.focus();

    if (isTauriRuntime()) {
      invoke<SystemDriveInfo[]>("list_system_drives")
        .then((list) => setDrives(list))
        .catch(() => setDrives([]));
    }
  }, [open, focusSignal]);

  // Subscribe to background/foreground index progress while open
  useEffect(() => {
    if (!open) return;

    let cancelled = false;
    let unlisten: (() => void) | undefined;
    if (isTauriRuntime()) {
      listen<SearchIndexProgress>("archiva:search-index-progress", (event) => {
        const payload = event.payload;
        if (targetRootKeysRef.current.has(normalizePathKey(payload.root))) {
          setIndexProgress(payload.done ? null : payload);
        }
      }).then((fn) => {
        if (cancelled) fn();
        else unlisten = fn;
      });
    }

    return () => {
      cancelled = true;
      unlisten?.();
      if (copyTimerRef.current !== null) {
        window.clearTimeout(copyTimerRef.current);
        copyTimerRef.current = null;
      }
    };
  }, [open]);

  const targetRoots = useMemo<string[]>(() => {
    if (scopeMode === "pc") {
      if (drives.length > 0) {
        return drives.map((d) => d.path);
      }
      return watchDir ? [watchDir] : [];
    }
    if (scopeMode === "custom" && customRoot) {
      return [customRoot];
    }
    if (scopeMode === "all") {
      const merged: string[] = [];
      const seen = new Set<string>();
      for (const item of [watchDir, ...searchRoots]) {
        const clean = item.trim();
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
  }, [scopeMode, customRoot, watchDir, searchRoots, drives]);

  const isMultiRoot = targetRoots.length > 1;

  useEffect(() => {
    targetRootKeysRef.current = new Set(targetRoots.map(normalizePathKey));
  }, [targetRoots]);

  const driveKeySet = useMemo(
    () => new Set(drives.map((d) => normalizePathKey(d.path))),
    [drives]
  );

  const visibleSearchRoots = useMemo(() => {
    const watchKey = watchDir ? normalizePathKey(watchDir) : "";
    return searchRoots.filter((r) => {
      const key = normalizePathKey(r);
      return key !== watchKey && !driveKeySet.has(key);
    });
  }, [searchRoots, watchDir, driveKeySet]);

  // Query RAM/persisted search engine shared with SearchView
  const runSearch = useCallback(
    (forceReindex: boolean) => {
      if (!open || !isTauriRuntime() || targetRoots.length === 0) {
        setDiskResponse(null);
        setSearchingDisk(false);
        setIndexProgress(null);
        return;
      }

      const currentReq = ++reqIdRef.current;
      setSearchingDisk(true);
      if (forceReindex) {
        setIndexProgress(null);
      }

      invoke<FastSearchResponse>("fast_search_files", {
        roots: targetRoots,
        query,
        kindFilter: "all",
        sortBy: "relevance",
        includeHidden: false,
        forceReindex,
        limit: query.trim().length === 0 ? 10 : 24,
      })
        .then((res) => {
          if (reqIdRef.current === currentReq) {
            setDiskResponse(res);
            setSearchingDisk(false);
            setIndexProgress(null);
          }
        })
        .catch(() => {
          if (reqIdRef.current === currentReq) {
            setDiskResponse(null);
            setSearchingDisk(false);
            setIndexProgress(null);
          }
        });
    },
    [open, targetRoots, query]
  );

  useEffect(() => {
    if (!open || !isTauriRuntime() || targetRoots.length === 0) {
      setDiskResponse(null);
      setSearchingDisk(false);
      setIndexProgress(null);
      return;
    }

    const delay = query.trim().length === 0 ? 0 : 45;
    const timer = window.setTimeout(() => runSearch(false), delay);
    return () => window.clearTimeout(timer);
  }, [open, query, targetRoots, runSearch]);

  const diskHits = diskResponse?.hits ?? [];

  const groups = useMemo(() => {
    const q = query.trim().toLowerCase();

    const matchedFiles: SearchItem[] = diskHits.map((file) => ({
      kind: "file",
      key: `file:${file.full_path.toLowerCase()}`,
      file,
    }));

    const seenDiskPaths = new Set(diskHits.map((h) => h.full_path.toLowerCase()));

    const matchedHistory = history
      .filter((entry) => {
        if (scopeMode === "custom") return false;
        const target = (entry.undone ? entry.source_path : entry.dest_path).toLowerCase();
        if (seenDiskPaths.has(target)) return false;
        if (!q) return true;
        return (
          entry.file_name.toLowerCase().includes(q) ||
          entry.folder_name.toLowerCase().includes(q) ||
          entry.extension.toLowerCase().includes(q)
        );
      })
      .slice(0, q ? 5 : 3)
      .map<SearchItem>((entry) => ({
        kind: "history",
        key: `history:${entry.id}`,
        entry,
        targetPath: entry.undone ? entry.source_path : entry.dest_path,
      }));

    const matchedDownloads = downloads
      .filter((task) => {
        if (scopeMode === "custom") return false;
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
        if (scopeMode === "custom") return false;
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
  }, [query, diskHits, history, downloads, rules, scopeMode]);

  const flatItems = useMemo<SearchItem[]>(
    () => [
      ...groups.matchedFiles,
      ...groups.matchedHistory,
      ...groups.matchedDownloads,
      ...groups.matchedRules,
    ],
    [groups]
  );

  const { previewItems, previewIndexByKey } = useMemo(() => {
    const items: PreviewTarget[] = [];
    const indexMap = new Map<string, number>();
    for (const item of flatItems) {
      if (item.kind === "file") {
        indexMap.set(item.key, items.length);
        items.push({
          path: item.file.full_path,
          fileName: item.file.file_name,
          isDir: item.file.is_dir,
        });
      } else if (item.kind === "history") {
        indexMap.set(item.key, items.length);
        items.push({
          path: item.targetPath,
          fileName: item.entry.file_name,
          isDir: false,
        });
      }
    }
    return { previewItems: items, previewIndexByKey: indexMap };
  }, [flatItems]);

  useEffect(() => {
    setActiveIndex(0);
    setPreviewIndex(null);
  }, [query, scopeMode, customRoot]);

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
          if (item.file.is_dir) {
            await invoke("open_folder", { path: item.file.full_path });
          } else {
            await invoke("open_file_default", { path: item.file.full_path });
          }
        } catch {
          // ignore open failures in quick palette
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

  const handleRevealFile = useCallback(
    async (path: string) => {
      try {
        await invoke("reveal_file", { path });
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

  const handlePickAdHocFolder = async () => {
    if (!isTauriRuntime()) return;
    onDialogOpenChange?.(true);
    try {
      const selected = await openDialog({
        directory: true,
        multiple: false,
        title: "Buscar en otra carpeta",
        defaultPath: customRoot || watchDir || undefined,
      });
      if (typeof selected === "string" && selected.trim()) {
        setCustomRoot(selected.trim());
        setScopeMode("custom");
      }
    } finally {
      onDialogOpenChange?.(false);
    }
    inputRef.current?.focus();
  };

  useEffect(() => {
    if (!open) return;

    const handleKeyDown = (e: KeyboardEvent) => {
      if (previewIndex !== null) return;
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        onClose();
        return;
      }
      if (e.key === " " && e.ctrlKey) {
        const target = flatItems[activeIndex];
        if (!target) return;
        const pIdx = previewIndexByKey.get(target.key);
        if (pIdx !== undefined) {
          e.preventDefault();
          e.stopPropagation();
          setPreviewIndex(pIdx);
        }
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
        if (e.shiftKey && target.kind === "file") {
          void handleRevealFile(target.file.full_path);
        } else {
          void executeItem(target);
        }
      }
    };

    window.addEventListener("keydown", handleKeyDown, true);
    return () => window.removeEventListener("keydown", handleKeyDown, true);
  }, [open, onClose, flatItems, activeIndex, previewIndex, previewIndexByKey, executeItem, handleRevealFile]);

  if (!open) return null;

  let runningIndex = 0;

  const isCustomAdHoc =
    Boolean(customRoot) &&
    !searchRoots.some((r) => normalizePathKey(r) === normalizePathKey(customRoot!)) &&
    !driveKeySet.has(normalizePathKey(customRoot!)) &&
    normalizePathKey(customRoot!) !== normalizePathKey(watchDir);

  const fileSectionLabel =
    scopeMode === "pc"
      ? "En todo el PC"
      : scopeMode === "custom" && customRoot
        ? `En ${baseFolderName(customRoot)}`
        : scopeMode === "all"
          ? "Todas las carpetas"
          : "Carpetas organizadas";

  const allPcTooltip =
    drives.length > 0
      ? `Buscar en todos los discos: ${drives.map((d) => d.path).join(", ")}`
      : "Buscar en todo el PC";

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
            const folderMeta = isMultiRoot
              ? `${item.file.root_label} · ${item.file.relative_folder}`
              : item.file.relative_folder;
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
                {item.file.is_dir ? (
                  <div className="qs-icon-tile" aria-hidden="true">
                    <Folder size={15} strokeWidth={1.85} />
                  </div>
                ) : (
                  <CategoryBadge colorToken={item.file.color_token} />
                )}
                <div className="qs-row-copy">
                  <span className="qs-row-title">{item.file.file_name}</span>
                  <span className="qs-row-meta">
                    {folderMeta} ·{" "}
                    {item.file.is_dir ? "Carpeta" : formatBytes(item.file.size_bytes)} ·{" "}
                    {formatTime(item.file.modified_at)}
                  </span>
                </div>
                <div className="qs-row-actions">
                  <button
                    type="button"
                    className="btn btn-quiet btn-sm qs-copy-btn"
                    onClick={(e) => {
                      e.stopPropagation();
                      const pIdx = previewIndexByKey.get(item.key);
                      if (pIdx !== undefined) setPreviewIndex(pIdx);
                    }}
                    title="Vista previa rápida (Ctrl+Espacio)"
                    aria-label="Vista previa rápida"
                  >
                    <Eye size={12} strokeWidth={1.85} className="mi-eye" />
                  </button>
                  <button
                    type="button"
                    className="btn btn-quiet btn-sm qs-copy-btn"
                    onClick={(e) => {
                      e.stopPropagation();
                      void executeItem(item);
                    }}
                    title={item.file.is_dir ? "Abrir carpeta" : "Abrir archivo"}
                  >
                    <ExternalLink size={12} strokeWidth={1.85} className="mi-external" />
                    <span>Abrir</span>
                  </button>
                  <button
                    type="button"
                    className="btn btn-quiet btn-sm qs-copy-btn"
                    onClick={(e) => {
                      e.stopPropagation();
                      void handleRevealFile(item.file.full_path);
                    }}
                    title="Mostrar en carpeta"
                  >
                    <FolderOpen size={12} strokeWidth={1.85} className="mi-folder" />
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
                      <Copy size={12} strokeWidth={1.75} className="mi-copy" />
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
                      const pIdx = previewIndexByKey.get(item.key);
                      if (pIdx !== undefined) setPreviewIndex(pIdx);
                    }}
                    title="Vista previa rápida (Ctrl+Espacio)"
                    aria-label="Vista previa rápida"
                  >
                    <Eye size={12} strokeWidth={1.85} className="mi-eye" />
                  </button>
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
                        <Copy size={12} strokeWidth={1.75} className="mi-copy" />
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

  const dialogContent = (
    <>
      <div
        className={standalone ? "qs-dialog qs-standalone-dialog" : "qs-dialog"}
        role="dialog"
        aria-modal={standalone ? undefined : true}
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
            placeholder="Buscar archivos, carpetas, descargas o reglas…"
            aria-label="Buscar archivos, carpetas, descargas o reglas"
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
          <button
            type="button"
            className="icon-btn qs-reindex-btn"
            onClick={() => {
              runSearch(true);
              inputRef.current?.focus();
            }}
            disabled={searchingDisk || targetRoots.length === 0}
            title="Reindexar ahora"
            aria-label="Reindexar ahora"
          >
            <RefreshCw
              size={13}
              strokeWidth={1.85}
              className={searchingDisk ? "sv-spin mi-refresh" : "mi-refresh"}
            />
          </button>
        </div>

        <div className="qs-scope-bar" role="group" aria-label="Carpeta de búsqueda">
          <button
            type="button"
            className="qs-scope-pill qs-pc-pill"
            data-active={scopeMode === "pc"}
            onClick={() => {
              setScopeMode("pc");
              setIndexProgress(null);
              inputRef.current?.focus();
            }}
            title={allPcTooltip}
          >
            <Monitor size={11} strokeWidth={1.85} aria-hidden="true" />
            <span>Todo el PC</span>
          </button>

          <button
            type="button"
            className="qs-scope-pill"
            data-active={scopeMode === "watch"}
            onClick={() => {
              setScopeMode("watch");
              inputRef.current?.focus();
            }}
            title={watchDir}
          >
            {baseFolderName(watchDir) || "Descargas"}
          </button>

          {drives.map((drive) => {
            const active =
              scopeMode === "custom" &&
              customRoot !== null &&
              normalizePathKey(customRoot) === normalizePathKey(drive.path);
            return (
              <button
                key={drive.path}
                type="button"
                className="qs-scope-pill qs-drive-pill"
                data-active={active}
                onClick={() => {
                  setCustomRoot(drive.path);
                  setScopeMode("custom");
                  setIndexProgress(null);
                  inputRef.current?.focus();
                }}
                title={drive.path}
              >
                <HardDrive size={11} strokeWidth={1.85} aria-hidden="true" />
                <span>{drive.display_name}</span>
              </button>
            );
          })}

          {visibleSearchRoots.map((root) => {
            const active =
              scopeMode === "custom" &&
              customRoot !== null &&
              normalizePathKey(customRoot) === normalizePathKey(root);
            return (
              <button
                key={root}
                type="button"
                className="qs-scope-pill"
                data-active={active}
                onClick={() => {
                  setCustomRoot(root);
                  setScopeMode("custom");
                  inputRef.current?.focus();
                }}
                title={root}
              >
                {baseFolderName(root)}
              </button>
            );
          })}

          {isCustomAdHoc && customRoot && (
            <button
              type="button"
              className="qs-scope-pill"
              data-active={scopeMode === "custom"}
              onClick={() => {
                setScopeMode("custom");
                inputRef.current?.focus();
              }}
              title={customRoot}
            >
              {baseFolderName(customRoot)}
            </button>
          )}

          {searchRoots.length > 0 && (
            <button
              type="button"
              className="qs-scope-pill"
              data-active={scopeMode === "all"}
              onClick={() => {
                setScopeMode("all");
                inputRef.current?.focus();
              }}
            >
              Todas
            </button>
          )}

          <button
            type="button"
            className="qs-scope-add"
            onClick={() => void handlePickAdHocFolder()}
            title="Elegir una carpeta específica para buscar"
          >
            <FolderPlus size={12} strokeWidth={1.85} className="mi-folder" aria-hidden="true" />
            <span>Carpeta…</span>
          </button>
        </div>

        <div className="qs-results" role="listbox" aria-label="Resultados de búsqueda">
          {flatItems.length === 0 ? (
            <div className="qs-empty">
              {searchingDisk
                ? indexProgress && !indexProgress.done
                  ? `Leyendo ${indexProgress.root_label} · ${NUMBER_FMT.format(indexProgress.entries_indexed)} elementos en ${NUMBER_FMT.format(indexProgress.dirs_scanned)} carpetas…`
                  : "Indexando carpeta…"
                : query.trim()
                  ? `Sin coincidencias para “${query.trim()}”.`
                  : "Todavía no hay archivos en esta carpeta."}
            </div>
          ) : (
            <>
              {renderSection(fileSectionLabel, groups.matchedFiles)}
              {renderSection("Movimientos recientes", groups.matchedHistory)}
              {renderSection("Descargas", groups.matchedDownloads)}
              {renderSection("Reglas", groups.matchedRules)}
            </>
          )}
        </div>

        <div className="qs-footer" data-tauri-drag-region={standalone ? true : undefined}>
          <div className="qs-footer-keys">
            <span className="qs-footer-hint">
              <kbd className="kbd">↑</kbd>
              <kbd className="kbd">↓</kbd>
              <span>Navegar</span>
            </span>
            <span className="qs-footer-hint">
              <kbd className="kbd">Ctrl+Espacio</kbd>
              <span>Vista previa</span>
            </span>
            <span className="qs-footer-hint">
              <kbd className="kbd">Enter</kbd>
              <span>Abrir</span>
            </span>
            <span className="qs-footer-hint">
              <kbd className="kbd">Esc</kbd>
              <span>Cerrar</span>
            </span>
          </div>
          {diskResponse && (
            <span className="qs-telemetry">
              {diskResponse.elapsed_ms} ms · {NUMBER_FMT.format(diskResponse.total_indexed)} elementos
              {diskResponse.refreshing_in_background ? " · Actualizando…" : ""}
            </span>
          )}
        </div>
      </div>

      {previewIndex !== null && previewItems[previewIndex] && (
        <FilePreviewModal
          items={previewItems}
          currentIndex={previewIndex}
          onNavigate={setPreviewIndex}
          onClose={() => {
            setPreviewIndex(null);
            inputRef.current?.focus();
          }}
        />
      )}
    </>
  );

  if (standalone) {
    return <div className="qs-standalone-shell">{dialogContent}</div>;
  }

  return (
    <div
      className="qs-backdrop"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) {
          onClose();
        }
      }}
    >
      {dialogContent}
    </div>
  );
}
