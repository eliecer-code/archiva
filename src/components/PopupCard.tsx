import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";
import { Archive, Check, Copy, FolderOpen, Pencil, RotateCcw, X } from "lucide-react";
import { baseFolderName, compactPath, formatBytes, isTauriRuntime } from "../lib/format";
import type { AppSnapshot, MoveResult, PendingDownload } from "../types";
import { CategoryBadge } from "./CategoryBadge";
import { RoutePill } from "./RoutePill";

interface DoneState {
  fileName: string;
  folderName: string;
  destPath: string;
  extractedDir: string | null;
  historyId: string | null;
  isPreview: boolean;
  startedDownload: boolean;
}

export function PopupCard() {
  const [snapshot, setSnapshot] = useState<AppSnapshot | null>(null);
  const [done, setDone] = useState<DoneState | null>(null);
  const [busy, setBusy] = useState(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [hovered, setHovered] = useState(false);
  const [focused, setFocused] = useState(false);
  const [dialogOpen, setDialogOpen] = useState(false);
  const [isEditingName, setIsEditingName] = useState(false);
  const [draftName, setDraftName] = useState("");
  const [committedName, setCommittedName] = useState<string | null>(null);
  const [visible, setVisible] = useState(false);
  const [exiting, setExiting] = useState(false);
  const [secondsLeft, setSecondsLeft] = useState(6);

  const progressBarRef = useRef<HTMLDivElement | null>(null);
  const renameInputRef = useRef<HTMLInputElement | null>(null);
  const activeItemRef = useRef<PendingDownload | null>(null);
  const isEditingNameRef = useRef(false);
  const draftNameRef = useRef("");
  const committedNameRef = useRef<string | null>(null);
  const cancelRenameRef = useRef(false);
  const remainingMsRef = useRef<number>(6000);
  const totalMsRef = useRef<number>(6000);
  const lastFrameRef = useRef<number | null>(null);
  const doneTimeoutRef = useRef<number | null>(null);

  const currentItem: PendingDownload | null = snapshot?.pending_downloads[0] ?? null;
  const isRemote = Boolean(currentItem?.is_remote_download);
  const queueLength = snapshot?.pending_downloads.length ?? 0;
  const watchOrigin = baseFolderName(snapshot?.config.watch_dir ?? "");
  const countdownDurationMs = (snapshot?.config.countdown_seconds ?? 6) * 1000;
  const recentCustomDirs = (snapshot?.config.recent_custom_dirs ?? []).slice(0, 3);
  const isDuplicate = Boolean(currentItem?.duplicate_of);
  const isPaused = hovered || focused || dialogOpen || busy || isEditingName;
  const displayedFileName = currentItem ? (committedName ?? currentItem.file_name) : "";

  useEffect(() => {
    isEditingNameRef.current = isEditingName;
  }, [isEditingName]);

  useEffect(() => {
    draftNameRef.current = draftName;
  }, [draftName]);

  useEffect(() => {
    committedNameRef.current = committedName;
  }, [committedName]);

  // Auto-focus rename input and select basename (before extension) for fast editing
  useEffect(() => {
    if (!isEditingName) return;
    const input = renameInputRef.current;
    if (!input) return;
    input.focus();
    const dotIdx = input.value.lastIndexOf(".");
    if (dotIdx > 0) {
      input.setSelectionRange(0, dotIdx);
    } else {
      input.select();
    }
  }, [isEditingName]);

  const hideWindow = useCallback(async () => {
    setExiting(true);
    window.setTimeout(async () => {
      setVisible(false);
      setExiting(false);
      setDone(null);
      setErrorMsg(null);
      setIsEditingName(false);
      setCommittedName(null);
      setDraftName("");
      if (isTauriRuntime()) {
        try {
          await invoke("hide_popup");
        } catch {
          // ignore
        }
      }
    }, 160);
  }, []);

  const refreshSnapshot = useCallback(async () => {
    if (!isTauriRuntime()) return;
    try {
      const data = await invoke<AppSnapshot>("get_snapshot");
      setSnapshot(data);
    } catch {
      // ignore
    }
  }, []);

  useEffect(() => {
    refreshSnapshot();
    if (!isTauriRuntime()) return;

    let unlisten: (() => void) | undefined;
    listen<AppSnapshot>("archiva:state-updated", (event) => {
      setSnapshot(event.payload);
    }).then((fn) => {
      unlisten = fn;
    });

    return () => {
      unlisten?.();
    };
  }, [refreshSnapshot]);

  // Trigger entrance when a new item or done state appears
  useEffect(() => {
    if (currentItem || done) {
      setExiting(false);
      const raf = window.requestAnimationFrame(() => setVisible(true));
      return () => window.cancelAnimationFrame(raf);
    }
  }, [currentItem, done]);

  // Reset countdown and rename state when active download changes
  useEffect(() => {
    if (!currentItem) {
      activeItemRef.current = null;
      return;
    }
    if (activeItemRef.current?.id === currentItem.id) {
      return;
    }
    activeItemRef.current = currentItem;
    setDone(null);
    setErrorMsg(null);
    setIsEditingName(false);
    setCommittedName(null);
    setDraftName(currentItem.file_name);
    totalMsRef.current = countdownDurationMs;
    remainingMsRef.current = countdownDurationMs;
    lastFrameRef.current = null;
    setSecondsLeft(Math.ceil(countdownDurationMs / 1000));
    if (progressBarRef.current) {
      progressBarRef.current.style.transform = "scaleX(1)";
    }
  }, [currentItem, countdownDurationMs]);

  const startRename = useCallback(() => {
    const item = activeItemRef.current;
    if (!item || busy) return;
    cancelRenameRef.current = false;
    setDraftName(committedNameRef.current ?? item.file_name);
    setIsEditingName(true);
  }, [busy]);

  const commitRenameDraft = useCallback(() => {
    const item = activeItemRef.current;
    if (!item) {
      setIsEditingName(false);
      return;
    }
    const trimmed = draftNameRef.current.trim();
    if (!trimmed) {
      const fallback = committedNameRef.current ?? item.file_name;
      setDraftName(fallback);
    } else if (trimmed === item.file_name) {
      setCommittedName(null);
      setDraftName(item.file_name);
    } else {
      setCommittedName(trimmed);
      setDraftName(trimmed);
    }
    setIsEditingName(false);
  }, []);

  const cancelRenameDraft = useCallback(() => {
    const item = activeItemRef.current;
    cancelRenameRef.current = true;
    setDraftName(item ? (committedNameRef.current ?? item.file_name) : "");
    setIsEditingName(false);
  }, []);

  const handleConfirm = useCallback(
    async (customDestDir?: string, extractZip = false) => {
      const item = activeItemRef.current;
      if (!item || busy) return;
      const rawCandidate = isEditingNameRef.current
        ? draftNameRef.current
        : (committedNameRef.current ?? item.file_name);
      const trimmed = rawCandidate.trim();
      const effectiveCustomName = trimmed && trimmed !== item.file_name ? trimmed : null;
      if (isEditingNameRef.current) {
        setCommittedName(effectiveCustomName);
        setDraftName(effectiveCustomName ?? item.file_name);
        setIsEditingName(false);
      }
      setBusy(true);
      setErrorMsg(null);
      try {
        const result = await invoke<MoveResult>("confirm_pending_move", {
          id: item.id,
          customDestDir: customDestDir ?? null,
          customFileName: effectiveCustomName,
          extractZip: Boolean(extractZip),
        });
        setDone({
          fileName: result.entry?.file_name ?? effectiveCustomName ?? item.file_name,
          folderName: result.folder_name,
          destPath: result.dest_path,
          extractedDir: result.extracted_dir ?? null,
          historyId: result.entry?.id ?? null,
          isPreview: result.is_preview,
          startedDownload: Boolean(result.started_download),
        });
      } catch (err) {
        setErrorMsg(typeof err === "string" ? err : "No se pudo mover el archivo.");
      } finally {
        setBusy(false);
      }
    },
    [busy]
  );

  const handleDismiss = useCallback(async () => {
    const item = activeItemRef.current;
    if (!item || busy) return;
    setErrorMsg(null);
    setIsEditingName(false);
    try {
      await invoke("dismiss_pending", { id: item.id });
      const fresh = await invoke<AppSnapshot>("get_snapshot");
      setSnapshot(fresh);
      if (fresh.pending_downloads.length === 0) {
        await hideWindow();
      }
    } catch {
      await hideWindow();
    }
  }, [busy, hideWindow]);

  const handleRevealDuplicate = useCallback(async () => {
    const dupPath = activeItemRef.current?.duplicate_of;
    if (!dupPath || busy) return;
    try {
      await invoke("reveal_file", { path: dupPath });
    } catch {
      // ignore
    }
    await handleDismiss();
  }, [busy, handleDismiss]);

  const handlePickCustomFolder = useCallback(async () => {
    const item = activeItemRef.current;
    if (!item || busy) return;
    setDialogOpen(true);
    try {
      const selected = await open({
        directory: true,
        multiple: false,
        title: "Elegir carpeta destino",
        defaultPath: snapshot?.config.watch_dir || undefined,
      });
      if (typeof selected === "string" && selected.trim()) {
        await handleConfirm(selected);
      }
    } catch {
      setErrorMsg("No se pudo abrir el selector de carpetas.");
    } finally {
      setDialogOpen(false);
    }
  }, [busy, handleConfirm, snapshot?.config.watch_dir]);

  const handleUndoDone = useCallback(async () => {
    if (!done?.historyId) return;
    try {
      await invoke("undo_history_entry", { historyId: done.historyId });
      setDone(null);
      await hideWindow();
    } catch (err) {
      setErrorMsg(typeof err === "string" ? err : "No se pudo deshacer el movimiento.");
    }
  }, [done, hideWindow]);

  const handleOpenDownloadsView = useCallback(async () => {
    try {
      await invoke("open_downloads_view");
    } catch {
      // ignore
    }
    await hideWindow();
  }, [hideWindow]);

  const handleOpenDoneFolder = useCallback(async () => {
    if (!done || done.isPreview) {
      await hideWindow();
      return;
    }
    try {
      await invoke("reveal_file", { path: done.extractedDir ?? done.destPath });
    } catch {
      // ignore
    }
    await hideWindow();
  }, [done, hideWindow]);

  // Smooth GPU-driven countdown loop (updates transform directly, zero layout thrash)
  useEffect(() => {
    if (!currentItem || done || isPaused) {
      lastFrameRef.current = null;
      return;
    }

    let rafId = 0;
    let lastWholeSec = Math.ceil(remainingMsRef.current / 1000);

    const tick = (now: number) => {
      if (lastFrameRef.current === null) {
        lastFrameRef.current = now;
      }
      const delta = Math.min(now - lastFrameRef.current, 100);
      lastFrameRef.current = now;
      remainingMsRef.current = Math.max(0, remainingMsRef.current - delta);

      const ratio = totalMsRef.current > 0 ? remainingMsRef.current / totalMsRef.current : 0;
      if (progressBarRef.current) {
        progressBarRef.current.style.transform = `scaleX(${ratio.toFixed(4)})`;
      }

      const whole = Math.ceil(remainingMsRef.current / 1000);
      if (whole !== lastWholeSec) {
        lastWholeSec = whole;
        setSecondsLeft(whole);
      }

      if (remainingMsRef.current <= 0) {
        handleConfirm();
        return;
      }
      rafId = window.requestAnimationFrame(tick);
    };

    rafId = window.requestAnimationFrame(tick);
    return () => window.cancelAnimationFrame(rafId);
  }, [currentItem, done, isPaused, handleConfirm]);

  // Auto-hide confirmation toast after 3.6s unless hovered or more downloads queued
  useEffect(() => {
    if (!done) return;
    if (doneTimeoutRef.current) {
      window.clearTimeout(doneTimeoutRef.current);
    }
    if (hovered) return;

    doneTimeoutRef.current = window.setTimeout(() => {
      if (queueLength > 0) {
        setDone(null);
      } else {
        hideWindow();
      }
    }, 3600);

    return () => {
      if (doneTimeoutRef.current) {
        window.clearTimeout(doneTimeoutRef.current);
      }
    };
  }, [done, hovered, queueLength, hideWindow]);

  // Keyboard shortcuts (instant, no animation delay)
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (dialogOpen || isEditingName) return;
      if (event.key === "Escape") {
        event.preventDefault();
        if (done) {
          hideWindow();
        } else {
          handleDismiss();
        }
        return;
      }
      const target = event.target as HTMLElement | null;
      const isInteractiveTarget =
        target?.tagName === "BUTTON" ||
        target?.tagName === "INPUT" ||
        target?.tagName === "TEXTAREA" ||
        target?.tagName === "SELECT" ||
        target?.tagName === "A";
      if (event.key === "Enter" && currentItem && !done && !isInteractiveTarget) {
        event.preventDefault();
        handleConfirm();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [currentItem, done, dialogOpen, isEditingName, handleConfirm, handleDismiss, hideWindow]);

  if (!currentItem && !done) {
    return <div className="popup-stage" />;
  }

  return (
    <div className="popup-stage">
      <section
        className="popup-card"
        data-visible={visible}
        data-exiting={exiting}
        aria-live="polite"
        onMouseEnter={() => setHovered(true)}
        onMouseLeave={() => setHovered(false)}
        onFocusCapture={() => setFocused(true)}
        onBlurCapture={(e) => {
          if (!e.currentTarget.contains(e.relatedTarget as Node | null)) {
            setFocused(false);
          }
        }}
      >
        <div className="countdown-rail" aria-hidden="true">
          <div
            ref={progressBarRef}
            className="countdown-fill"
            data-paused={isPaused && !done}
            data-done={Boolean(done)}
            style={{ transform: done ? "scaleX(1)" : undefined }}
          />
        </div>

        <header className="popup-header">
          <div className="popup-brand-row">
            <span
              className="popup-brand-dot"
              data-state={done ? "done" : isPaused ? "paused" : "live"}
              aria-hidden="true"
            />
            <span className="popup-brand-label">
              {done
                ? done.isPreview
                  ? "Vista previa completada"
                  : done.startedDownload
                    ? "Descarga iniciada"
                    : "Archivo guardado"
                : currentItem?.is_preview
                  ? "Vista previa de descarga"
                  : isRemote
                    ? "Nueva descarga"
                    : "Descarga completada"}
            </span>
            {!done && queueLength > 1 && <span className="queue-pill">1 de {queueLength}</span>}
          </div>

          <div className="popup-header-right">
            {!done && (
              <span className="timer-readout" data-paused={isPaused}>
                {isPaused ? "Pausa" : `${secondsLeft} s`}
              </span>
            )}
            <button
              type="button"
              className="icon-btn"
              onClick={done ? hideWindow : handleDismiss}
              aria-label="Cerrar aviso"
              title="Cerrar (Esc)"
            >
              <X size={15} strokeWidth={2} />
            </button>
          </div>
        </header>

        {done ? (
          <>
            <div className="popup-body">
              <div className="popup-done-row">
                <div className="done-icon-circle" aria-hidden="true">
                  <Check size={18} strokeWidth={2.25} />
                </div>
                <div className="popup-file-info">
                  <h2 className="popup-file-name" title={done.fileName}>
                    {done.fileName}
                  </h2>
                  <div className="popup-file-meta">
                    <span>
                      {done.isPreview
                        ? `Simulado en ${done.folderName}`
                        : done.startedDownload
                          ? `Descargando en ${done.folderName}`
                          : done.extractedDir
                            ? `Guardado y extraído en ${baseFolderName(done.extractedDir)}`
                            : `Guardado en ${done.folderName}`}
                    </span>
                  </div>
                </div>
              </div>

              <div className="popup-actions">
                {done.startedDownload ? (
                  <>
                    <button
                      type="button"
                      className="btn btn-primary"
                      onClick={handleOpenDownloadsView}
                    >
                      Ver progreso
                    </button>
                    <button type="button" className="btn btn-secondary" onClick={hideWindow}>
                      Cerrar
                    </button>
                  </>
                ) : (
                  <>
                    {!done.isPreview && (
                      <button
                        type="button"
                        className="btn btn-primary"
                        onClick={handleOpenDoneFolder}
                      >
                        <FolderOpen size={14} strokeWidth={1.85} className="mi-folder" />
                        Abrir carpeta
                      </button>
                    )}
                    {!done.isPreview && done.historyId && (
                      <button type="button" className="btn btn-secondary" onClick={handleUndoDone}>
                        <RotateCcw size={14} strokeWidth={1.85} className="mi-undo" />
                        Deshacer
                      </button>
                    )}
                    {done.isPreview && (
                      <button type="button" className="btn btn-primary" onClick={hideWindow}>
                        Entendido
                      </button>
                    )}
                  </>
                )}
              </div>
            </div>
          </>
        ) : currentItem ? (
          <>
            <div className="popup-body">
              <div className="popup-file-row">
                {currentItem.thumbnail_data_url ? (
                  <img
                    className="popup-thumb"
                    src={currentItem.thumbnail_data_url}
                    alt=""
                  />
                ) : (
                  <CategoryBadge colorToken={currentItem.color_token} size="lg" />
                )}
                <div className="popup-file-info">
                  {isEditingName ? (
                    <input
                      ref={renameInputRef}
                      type="text"
                      className="input popup-rename-input"
                      value={draftName}
                      aria-label="Nuevo nombre de archivo"
                      onChange={(e) => setDraftName(e.target.value)}
                      onBlur={() => {
                        if (cancelRenameRef.current) {
                          cancelRenameRef.current = false;
                          return;
                        }
                        commitRenameDraft();
                      }}
                      onKeyDown={(e) => {
                        if (e.key === "Enter") {
                          e.preventDefault();
                          e.stopPropagation();
                          commitRenameDraft();
                        } else if (e.key === "Escape") {
                          e.preventDefault();
                          e.stopPropagation();
                          cancelRenameDraft();
                        }
                      }}
                    />
                  ) : (
                    <div className="popup-file-name-row">
                      <h2 className="popup-file-name" title={displayedFileName}>
                        {displayedFileName}
                      </h2>
                      <button
                        type="button"
                        className="icon-btn popup-rename-btn"
                        onClick={startRename}
                        title="Renombrar antes de guardar"
                        aria-label="Renombrar archivo"
                        disabled={busy}
                      >
                        <Pencil size={13} strokeWidth={1.9} />
                      </button>
                    </div>
                  )}
                  <div className="popup-file-meta">
                    <span>
                      {currentItem.extension
                        ? `.${currentItem.extension.toUpperCase()}`
                        : isRemote
                          ? "DESCARGA"
                          : "SIN EXT"}
                    </span>
                    <span aria-hidden="true">·</span>
                    <span>
                      {currentItem.size_bytes > 0
                        ? formatBytes(currentItem.size_bytes)
                        : isRemote
                          ? "Acelerador"
                          : formatBytes(0)}
                    </span>
                    {currentItem.origin_domain && (
                      <span
                        className="popup-origin-chip"
                        title={`Descargado desde ${currentItem.origin_domain}`}
                      >
                        desde {currentItem.origin_domain}
                      </span>
                    )}
                  </div>
                </div>
              </div>

              <div className="popup-route-box">
                <RoutePill
                  origin={isRemote ? "Navegador" : watchOrigin}
                  destination={currentItem.suggested_folder_name}
                  isNewFolder={currentItem.will_create_folder}
                />
                <span className="popup-route-caption" title={currentItem.suggested_dest_dir}>
                  {compactPath(currentItem.suggested_dest_dir, 52)}
                </span>
              </div>

              {currentItem.duplicate_of && (
                <div className="popup-dup-banner" role="status">
                  <span className="popup-dup-text">
                    <Copy size={13} strokeWidth={2} className="mi-copy" aria-hidden="true" />
                    Ya existe una copia idéntica en el destino
                  </span>
                  <button
                    type="button"
                    className="btn btn-secondary btn-sm popup-dup-btn"
                    onClick={handleRevealDuplicate}
                    disabled={busy}
                  >
                    Abrir existente
                  </button>
                </div>
              )}

              {recentCustomDirs.length > 0 && (
                <div className="popup-quick-row">
                  <span className="popup-quick-label">Recientes:</span>
                  <div className="popup-quick-chips">
                    {recentCustomDirs.map((dir) => (
                      <button
                        key={dir}
                        type="button"
                        className="popup-quick-chip"
                        title={dir}
                        disabled={busy}
                        onClick={() => handleConfirm(dir)}
                      >
                        {baseFolderName(dir)}
                      </button>
                    ))}
                  </div>
                </div>
              )}

              {errorMsg && <div className="popup-error">{errorMsg}</div>}

              <div className="popup-actions">
                <button
                  type="button"
                  className="btn btn-primary"
                  onClick={() => handleConfirm()}
                  disabled={busy}
                >
                  {isRemote
                    ? "Descargar aquí"
                    : isDuplicate
                      ? "Guardar copia"
                      : "Guardar aquí"}
                </button>
                {currentItem.can_extract_zip && (
                  <button
                    type="button"
                    className="btn btn-secondary btn-sm"
                    onClick={() => handleConfirm(undefined, true)}
                    disabled={busy}
                  >
                    <Archive size={13} strokeWidth={1.85} />
                    Extraer ZIP
                  </button>
                )}
                <button
                  type="button"
                  className="btn btn-secondary"
                  onClick={handlePickCustomFolder}
                  disabled={busy}
                >
                  Cambiar carpeta…
                </button>
              </div>
            </div>

            <footer className="popup-foot">
              <span>
                <span className="kbd">Enter</span> {isRemote ? "descargar" : "guardar"} ·{" "}
                <span className="kbd">Esc</span> {isRemote ? "cancelar" : "dejar"}
              </span>
              <button type="button" className="popup-foot-link" onClick={handleDismiss}>
                {isRemote ? "Cancelar descarga" : "Dejar en Descargas"}
              </button>
            </footer>
          </>
        ) : null}
      </section>
    </div>
  );
}
