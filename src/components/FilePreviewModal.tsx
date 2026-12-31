import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import {
  Archive,
  ArrowLeft,
  Check,
  ChevronLeft,
  ChevronRight,
  Copy,
  ExternalLink,
  File as FileIcon,
  FileWarning,
  Folder,
  FolderOpen,
  Headphones,
  Loader2,
  X,
} from "lucide-react";
import { compactPath, formatBytes, formatTime, isTauriRuntime } from "../lib/format";
import type { FilePreviewData, PreviewTarget } from "../types";
import { CategoryBadge } from "./CategoryBadge";

interface FilePreviewModalProps {
  items: PreviewTarget[];
  currentIndex: number;
  onNavigate: (nextIndex: number) => void;
  onClose: () => void;
  onOpenPath?: (path: string, isDir: boolean) => void;
  onRevealPath?: (path: string) => void;
}

const NUMBER_FMT = new Intl.NumberFormat("es");

export function FilePreviewModal({
  items,
  currentIndex,
  onNavigate,
  onClose,
  onOpenPath,
  onRevealPath,
}: FilePreviewModalProps) {
  const [nestedStack, setNestedStack] = useState<PreviewTarget[]>([]);
  const [preview, setPreview] = useState<FilePreviewData | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [copiedPath, setCopiedPath] = useState(false);
  const [copiedText, setCopiedText] = useState(false);
  const [mediaError, setMediaError] = useState(false);

  const reqIdRef = useRef(0);
  const copyPathTimerRef = useRef<number | null>(null);
  const copyTextTimerRef = useRef<number | null>(null);

  const baseTarget = items[currentIndex] ?? null;
  const activeTarget = nestedStack.length > 0 ? nestedStack[nestedStack.length - 1] : baseTarget;
  const canNavigateSiblings = nestedStack.length === 0 && items.length > 1;

  // Reset nested drill-in when sibling index changes
  useEffect(() => {
    setNestedStack([]);
  }, [currentIndex]);

  useEffect(() => {
    return () => {
      if (copyPathTimerRef.current !== null) window.clearTimeout(copyPathTimerRef.current);
      if (copyTextTimerRef.current !== null) window.clearTimeout(copyTextTimerRef.current);
    };
  }, []);

  useEffect(() => {
    if (!activeTarget || !isTauriRuntime()) {
      setPreview(null);
      setLoading(false);
      setError(activeTarget ? "Vista previa disponible en la app de escritorio." : null);
      return;
    }

    const reqId = ++reqIdRef.current;
    setLoading(true);
    setError(null);
    setMediaError(false);
    setCopiedPath(false);
    setCopiedText(false);

    invoke<FilePreviewData>("get_file_preview", { path: activeTarget.path })
      .then((data) => {
        if (reqIdRef.current === reqId) {
          setPreview(data);
          setLoading(false);
        }
      })
      .catch((err) => {
        if (reqIdRef.current === reqId) {
          setPreview(null);
          setLoading(false);
          setError(typeof err === "string" ? err : "No se pudo cargar la vista previa.");
        }
      });
  }, [activeTarget?.path]);

  const handleOpenCurrent = useCallback(async () => {
    if (!activeTarget) return;
    const isDir = preview ? preview.kind === "folder" : Boolean(activeTarget.isDir);
    if (onOpenPath) {
      onOpenPath(activeTarget.path, isDir);
      return;
    }
    try {
      if (isDir) {
        await invoke("open_folder", { path: activeTarget.path });
      } else {
        await invoke("open_file_default", { path: activeTarget.path });
      }
    } catch {
      // ignore
    }
  }, [activeTarget, preview, onOpenPath]);

  const handleRevealCurrent = useCallback(async () => {
    if (!activeTarget) return;
    if (onRevealPath) {
      onRevealPath(activeTarget.path);
      return;
    }
    try {
      await invoke("reveal_file", { path: activeTarget.path });
    } catch {
      // ignore
    }
  }, [activeTarget, onRevealPath]);

  const handleCopyPath = useCallback(async () => {
    if (!activeTarget) return;
    try {
      await navigator.clipboard.writeText(activeTarget.path);
      setCopiedPath(true);
      if (copyPathTimerRef.current !== null) window.clearTimeout(copyPathTimerRef.current);
      copyPathTimerRef.current = window.setTimeout(() => {
        setCopiedPath(false);
        copyPathTimerRef.current = null;
      }, 1500);
    } catch {
      // ignore
    }
  }, [activeTarget]);

  const handleCopyText = useCallback(async () => {
    const content = preview?.text_content;
    if (!content) return;
    try {
      await navigator.clipboard.writeText(content);
      setCopiedText(true);
      if (copyTextTimerRef.current !== null) window.clearTimeout(copyTextTimerRef.current);
      copyTextTimerRef.current = window.setTimeout(() => {
        setCopiedText(false);
        copyTextTimerRef.current = null;
      }, 1500);
    } catch {
      // ignore
    }
  }, [preview]);

  // Capture-phase keyboard shortcuts so preview stays cleanly isolated from QuickSearch / SearchView
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      const tag = (document.activeElement?.tagName ?? "").toUpperCase();
      const inMedia = tag === "VIDEO" || tag === "AUDIO";

      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        if (nestedStack.length > 0) {
          setNestedStack((prev) => prev.slice(0, -1));
        } else {
          onClose();
        }
        return;
      }

      if (e.key === " " && !e.ctrlKey && !e.metaKey && !e.altKey) {
        if (inMedia || tag === "BUTTON") return;
        e.preventDefault();
        e.stopPropagation();
        onClose();
        return;
      }

      if (e.key === "ArrowLeft" && canNavigateSiblings && !inMedia) {
        e.preventDefault();
        e.stopPropagation();
        onNavigate((currentIndex - 1 + items.length) % items.length);
        return;
      }

      if (e.key === "ArrowRight" && canNavigateSiblings && !inMedia) {
        e.preventDefault();
        e.stopPropagation();
        onNavigate((currentIndex + 1) % items.length);
        return;
      }

      if (e.key === "Enter" && tag !== "BUTTON") {
        e.preventDefault();
        e.stopPropagation();
        if (e.shiftKey) {
          void handleRevealCurrent();
        } else {
          void handleOpenCurrent();
        }
      }
    };

    window.addEventListener("keydown", onKeyDown, true);
    return () => window.removeEventListener("keydown", onKeyDown, true);
  }, [
    canNavigateSiblings,
    currentIndex,
    items.length,
    nestedStack.length,
    onClose,
    onNavigate,
    handleOpenCurrent,
    handleRevealCurrent,
  ]);

  if (!activeTarget) return null;

  const displayName = preview?.file_name || activeTarget.fileName || activeTarget.path;
  const isDir = preview ? preview.kind === "folder" : Boolean(activeTarget.isDir);

  const footerMetaParts: string[] = [];
  if (preview) {
    if (preview.kind === "folder") {
      footerMetaParts.push(`${NUMBER_FMT.format(preview.folder_total_items)} elementos`);
    } else {
      footerMetaParts.push(formatBytes(preview.size_bytes));
    }
    footerMetaParts.push(formatTime(preview.modified_at));
    if (preview.kind === "image" && preview.image_width && preview.image_height) {
      footerMetaParts.push(`${preview.image_width} × ${preview.image_height} px`);
    } else if (preview.kind === "text" && preview.line_count !== null) {
      footerMetaParts.push(`${NUMBER_FMT.format(preview.line_count)} líneas`);
    } else if (preview.kind === "xlsx" && preview.sheet_names.length > 0) {
      footerMetaParts.push(
        `${preview.sheet_names.length} ${preview.sheet_names.length === 1 ? "hoja" : "hojas"}`
      );
    } else if (preview.kind === "pptx" && preview.slides.length > 0) {
      footerMetaParts.push(`${preview.slides.length} diapositivas`);
    } else if (preview.kind === "archive") {
      footerMetaParts.push(`${NUMBER_FMT.format(preview.archive_total_entries)} entradas`);
    }
  }

  return (
    <div
      className="pv-backdrop"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) {
          onClose();
        }
      }}
    >
      <div
        className="pv-dialog"
        role="dialog"
        aria-modal="true"
        aria-label={`Vista previa de ${displayName}`}
      >
        <header className="pv-header">
          <div className="pv-header-left">
            {nestedStack.length > 0 && (
              <button
                type="button"
                className="icon-btn"
                onClick={() => setNestedStack((prev) => prev.slice(0, -1))}
                title="Volver a la carpeta anterior (Esc)"
                aria-label="Volver"
              >
                <ArrowLeft size={16} strokeWidth={1.9} />
              </button>
            )}
            {isDir ? (
              <div className="sv-folder-tile" aria-hidden="true">
                <Folder size={16} strokeWidth={1.85} />
              </div>
            ) : (
              <CategoryBadge colorToken={preview?.color_token ?? "other"} />
            )}
            <div className="pv-title-group">
              <h2 className="pv-title" title={displayName}>
                {displayName}
              </h2>
              <span className="pv-subtitle" title={activeTarget.path}>
                {compactPath(activeTarget.path, 76)}
              </span>
            </div>
          </div>

          <div className="pv-header-actions">
            {canNavigateSiblings && (
              <div className="pv-nav-group" role="group" aria-label="Navegar entre resultados">
                <button
                  type="button"
                  className="icon-btn"
                  onClick={() => onNavigate((currentIndex - 1 + items.length) % items.length)}
                  title="Anterior (←)"
                  aria-label="Anterior"
                >
                  <ChevronLeft size={16} strokeWidth={1.9} />
                </button>
                <span className="pv-counter">
                  {currentIndex + 1} / {items.length}
                </span>
                <button
                  type="button"
                  className="icon-btn"
                  onClick={() => onNavigate((currentIndex + 1) % items.length)}
                  title="Siguiente (→)"
                  aria-label="Siguiente"
                >
                  <ChevronRight size={16} strokeWidth={1.9} />
                </button>
              </div>
            )}

            <button
              type="button"
              className="btn btn-primary btn-sm"
              onClick={() => void handleOpenCurrent()}
              title={isDir ? "Abrir carpeta (Enter)" : "Abrir archivo (Enter)"}
            >
              <ExternalLink size={12} strokeWidth={1.9} className="mi-external" />
              <span>Abrir</span>
            </button>
            <button
              type="button"
              className="icon-btn"
              onClick={() => void handleRevealCurrent()}
              title="Mostrar en el Explorador (Shift+Enter)"
              aria-label="Mostrar en el Explorador"
            >
              <FolderOpen size={15} strokeWidth={1.85} className="mi-folder" />
            </button>
            <button
              type="button"
              className="icon-btn"
              onClick={() => void handleCopyPath()}
              title={copiedPath ? "Ruta copiada" : "Copiar ruta completa"}
              aria-label={copiedPath ? "Ruta copiada" : "Copiar ruta completa"}
            >
              {copiedPath ? (
                <Check size={15} strokeWidth={2} />
              ) : (
                <Copy size={15} strokeWidth={1.85} className="mi-copy" />
              )}
            </button>
            <button
              type="button"
              className="icon-btn"
              onClick={onClose}
              title="Cerrar vista previa (Esc / Espacio)"
              aria-label="Cerrar vista previa"
            >
              <X size={16} strokeWidth={1.9} />
            </button>
          </div>
        </header>

        <div className="pv-body">
          {loading ? (
            <div className="pv-center-state">
              <Loader2 size={22} strokeWidth={1.9} className="sv-spin" />
              <p>Cargando vista previa…</p>
            </div>
          ) : error ? (
            <div className="pv-center-state">
              <FileWarning size={24} strokeWidth={1.75} />
              <p className="pv-error-text">{error}</p>
            </div>
          ) : !preview ? null : preview.kind === "image" ? (
            <div className="pv-image-stage">
              {preview.media_url && !mediaError ? (
                <img
                  src={preview.media_url}
                  alt={preview.file_name}
                  className="pv-image"
                  onError={() => setMediaError(true)}
                />
              ) : (
                <div className="pv-center-state">
                  <FileWarning size={24} strokeWidth={1.75} />
                  <p>No se pudo mostrar esta imagen.</p>
                </div>
              )}
            </div>
          ) : preview.kind === "pdf" ? (
            preview.media_url ? (
              <iframe
                src={`${preview.media_url}#toolbar=1&navpanes=0`}
                className="pv-pdf-frame"
                title={preview.file_name}
              />
            ) : (
              <div className="pv-center-state">
                <FileWarning size={24} strokeWidth={1.75} />
                <p>{preview.note || "No se pudo mostrar el PDF."}</p>
              </div>
            )
          ) : preview.kind === "video" ? (
            <div className="pv-media-stage">
              {preview.media_url && !mediaError ? (
                <video
                  key={preview.media_url}
                  src={preview.media_url}
                  controls
                  preload="metadata"
                  className="pv-video"
                  onError={() => setMediaError(true)}
                />
              ) : (
                <div className="pv-center-state">
                  <FileWarning size={24} strokeWidth={1.75} />
                  <p>
                    Este códec de video no es compatible con la vista integrada. Ábrelo con tu
                    reproductor predeterminado.
                  </p>
                  <button
                    type="button"
                    className="btn btn-secondary btn-sm"
                    onClick={() => void handleOpenCurrent()}
                  >
                    <ExternalLink size={12} strokeWidth={1.85} className="mi-external" />
                    Abrir en Windows
                  </button>
                </div>
              )}
            </div>
          ) : preview.kind === "audio" ? (
            <div className="pv-media-stage">
              <div className="pv-audio-card">
                <div className="pv-audio-icon" aria-hidden="true">
                  <Headphones size={28} strokeWidth={1.75} />
                </div>
                <strong className="pv-audio-title">{preview.file_name}</strong>
                <span className="pv-audio-meta">
                  {formatBytes(preview.size_bytes)} · {preview.extension.toUpperCase()}
                </span>
                {preview.media_url && !mediaError ? (
                  <audio
                    key={preview.media_url}
                    src={preview.media_url}
                    controls
                    preload="metadata"
                    className="pv-audio"
                    onError={() => setMediaError(true)}
                  />
                ) : (
                  <p className="pv-error-text">
                    No se pudo reproducir este formato de audio dentro de Archiva.
                  </p>
                )}
              </div>
            </div>
          ) : preview.kind === "text" ? (
            <div className="pv-text-pane">
              <div className="pv-subtoolbar">
                <span>
                  {preview.extension ? `.${preview.extension}` : "Texto"} ·{" "}
                  {NUMBER_FMT.format(preview.line_count ?? 0)} líneas
                  {preview.text_truncated ? " · Mostrando primeros 128 KB" : ""}
                </span>
                <button
                  type="button"
                  className="btn btn-quiet btn-sm"
                  onClick={() => void handleCopyText()}
                >
                  {copiedText ? (
                    <Check size={12} strokeWidth={2} />
                  ) : (
                    <Copy size={12} strokeWidth={1.8} className="mi-copy" />
                  )}
                  <span>{copiedText ? "Copiado" : "Copiar texto"}</span>
                </button>
              </div>
              <pre className="pv-code">{preview.text_content ?? ""}</pre>
            </div>
          ) : preview.kind === "csv" || preview.kind === "xlsx" ? (
            <div className="pv-table-pane">
              <div className="pv-subtoolbar">
                <div className="pv-sheet-chips">
                  {preview.sheet_names.length > 0 ? (
                    preview.sheet_names.map((name, i) => (
                      <span key={name} className="pv-sheet-chip" data-active={i === 0}>
                        {name}
                      </span>
                    ))
                  ) : (
                    <span>Vista de tabla ({preview.extension.toUpperCase()})</span>
                  )}
                </div>
                <span>
                  {NUMBER_FMT.format(preview.table_rows.length)} filas visibles
                  {preview.text_truncated ? " (vista parcial)" : ""}
                </span>
              </div>
              {preview.table_headers.length === 0 ? (
                <div className="pv-center-state">
                  <p>La hoja o tabla no contiene filas visibles.</p>
                </div>
              ) : (
                <div className="pv-table-wrap">
                  <table className="pv-table">
                    <thead>
                      <tr>
                        {preview.table_headers.map((header, idx) => (
                          <th key={idx}>{header || `Col ${idx + 1}`}</th>
                        ))}
                      </tr>
                    </thead>
                    <tbody>
                      {preview.table_rows.map((row, rIdx) => (
                        <tr key={rIdx}>
                          {preview.table_headers.map((_, cIdx) => (
                            <td key={cIdx}>{row[cIdx] ?? ""}</td>
                          ))}
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              )}
            </div>
          ) : preview.kind === "docx" ? (
            <div className="pv-text-pane">
              <div className="pv-subtoolbar">
                <span>
                  Documento Word · {preview.paragraphs.length} párrafos
                  {preview.text_truncated ? " (vista parcial)" : ""}
                </span>
                <button
                  type="button"
                  className="btn btn-quiet btn-sm"
                  onClick={() => void handleCopyText()}
                >
                  {copiedText ? (
                    <Check size={12} strokeWidth={2} />
                  ) : (
                    <Copy size={12} strokeWidth={1.8} className="mi-copy" />
                  )}
                  <span>{copiedText ? "Copiado" : "Copiar texto"}</span>
                </button>
              </div>
              <div className="pv-doc-scroll">
                <article className="pv-doc-paper">
                  {preview.paragraphs.length === 0 ? (
                    <p className="pv-doc-empty">Este documento no contiene texto legible.</p>
                  ) : (
                    preview.paragraphs.map((p, idx) => <p key={idx}>{p}</p>)
                  )}
                </article>
              </div>
            </div>
          ) : preview.kind === "pptx" ? (
            <div className="pv-text-pane">
              <div className="pv-subtoolbar">
                <span>
                  Presentación PowerPoint · {preview.slides.length} diapositivas
                  {preview.text_truncated ? " (mostrando primeras 30)" : ""}
                </span>
              </div>
              <div className="pv-doc-scroll">
                <div className="pv-slide-list">
                  {preview.slides.map((slide) => (
                    <section key={slide.number} className="pv-slide-card">
                      <span className="pv-slide-badge">Diapositiva {slide.number}</span>
                      {slide.lines.length === 0 ? (
                        <p className="pv-doc-empty">(Sin texto en esta diapositiva)</p>
                      ) : (
                        slide.lines.map((line, idx) => (
                          <p key={idx} className={idx === 0 ? "pv-slide-title" : undefined}>
                            {line}
                          </p>
                        ))
                      )}
                    </section>
                  ))}
                </div>
              </div>
            </div>
          ) : preview.kind === "archive" ? (
            <div className="pv-text-pane">
              <div className="pv-subtoolbar">
                <span>
                  Archivo ZIP · {NUMBER_FMT.format(preview.archive_total_entries)} entradas ·{" "}
                  {formatBytes(preview.archive_total_uncompressed_bytes)} sin comprimir
                </span>
                {preview.archive_total_entries > preview.archive_entries.length && (
                  <span>Mostrando primeras {preview.archive_entries.length}</span>
                )}
              </div>
              <div className="pv-list-rows">
                {preview.archive_entries.map((entry, idx) => (
                  <div key={`${entry.name}-${idx}`} className="pv-list-row">
                    {entry.is_dir ? (
                      <Folder size={14} strokeWidth={1.85} className="pv-row-icon" />
                    ) : (
                      <Archive size={14} strokeWidth={1.8} className="pv-row-icon" />
                    )}
                    <span className="pv-list-name" title={entry.name}>
                      {entry.name}
                    </span>
                    <span className="sv-row-num">
                      {entry.is_dir ? "Carpeta" : formatBytes(entry.size_bytes)}
                    </span>
                  </div>
                ))}
              </div>
            </div>
          ) : preview.kind === "folder" ? (
            <div className="pv-text-pane">
              <div className="pv-subtoolbar">
                <span>
                  Carpeta · {NUMBER_FMT.format(preview.folder_total_items)} elementos inmediatos
                </span>
                {preview.folder_total_items > preview.folder_entries.length && (
                  <span>Mostrando primeros {preview.folder_entries.length}</span>
                )}
              </div>
              {preview.folder_entries.length === 0 ? (
                <div className="pv-center-state">
                  <p>Esta carpeta está vacía.</p>
                </div>
              ) : (
                <div className="pv-list-rows">
                  {preview.folder_entries.map((entry) => (
                    <button
                      key={entry.full_path}
                      type="button"
                      className="pv-list-row pv-list-row-btn"
                      onClick={() =>
                        setNestedStack((prev) => [
                          ...prev,
                          { path: entry.full_path, fileName: entry.name, isDir: entry.is_dir },
                        ])
                      }
                      title={`Previsualizar ${entry.name}`}
                    >
                      {entry.is_dir ? (
                        <Folder size={14} strokeWidth={1.85} className="pv-row-icon" />
                      ) : (
                        <FileIcon size={14} strokeWidth={1.8} className="pv-row-icon" />
                      )}
                      <span className="pv-list-name">{entry.name}</span>
                      <span className="sv-row-num">
                        {entry.is_dir ? "Carpeta" : formatBytes(entry.size_bytes)}
                      </span>
                      <span className="sv-row-num pv-row-date">
                        {formatTime(entry.modified_at)}
                      </span>
                    </button>
                  ))}
                </div>
              )}
            </div>
          ) : (
            <div className="pv-media-stage">
              <div className="pv-meta-card">
                <CategoryBadge colorToken={preview.color_token} />
                <strong className="pv-meta-title">{preview.file_name}</strong>
                {preview.note && <p className="pv-meta-note">{preview.note}</p>}
                <dl className="pv-meta-grid">
                  <div>
                    <dt>Tipo</dt>
                    <dd>{preview.extension ? `.${preview.extension.toUpperCase()}` : "Sin extensión"}</dd>
                  </div>
                  <div>
                    <dt>Tamaño</dt>
                    <dd>{formatBytes(preview.size_bytes)}</dd>
                  </div>
                  <div>
                    <dt>Modificado</dt>
                    <dd>{formatTime(preview.modified_at)}</dd>
                  </div>
                  {preview.created_at && (
                    <div>
                      <dt>Creado</dt>
                      <dd>{formatTime(preview.created_at)}</dd>
                    </div>
                  )}
                  {preview.origin_domain && (
                    <div>
                      <dt>Origen</dt>
                      <dd>{preview.origin_domain}</dd>
                    </div>
                  )}
                  <div className="pv-meta-full">
                    <dt>Ruta</dt>
                    <dd className="pv-meta-path">{preview.full_path}</dd>
                  </div>
                </dl>
                <button
                  type="button"
                  className="btn btn-primary"
                  onClick={() => void handleOpenCurrent()}
                >
                  <ExternalLink size={14} strokeWidth={1.9} className="mi-external" />
                  Abrir con aplicación predeterminada
                </button>
              </div>
            </div>
          )}
        </div>

        <footer className="pv-footer">
          <span className="pv-footer-meta">{footerMetaParts.join(" · ")}</span>
          <span className="pv-footer-hints">
            {canNavigateSiblings && (
              <>
                <kbd className="kbd">←</kbd>
                <kbd className="kbd">→</kbd>
                <span>Cambiar</span>
              </>
            )}
            <kbd className="kbd">Enter</kbd>
            <span>Abrir</span>
            <kbd className="kbd">Esc</kbd>
            <span>/</span>
            <kbd className="kbd">Espacio</kbd>
            <span>Cerrar</span>
          </span>
        </footer>
      </div>
    </div>
  );
}
