import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";
import { Check, FolderOpen, RotateCcw, X } from "lucide-react";
import { baseFolderName, compactPath, formatBytes, isTauriRuntime } from "../lib/format";
import type { AppSnapshot, MoveResult, PendingDownload } from "../types";
import { CategoryBadge } from "./CategoryBadge";
import { RoutePill } from "./RoutePill";

interface DoneState {
  fileName: string;
  folderName: string;
  destPath: string;
  historyId: string | null;
  isPreview: boolean;
}

export function PopupCard() {
  const [snapshot, setSnapshot] = useState<AppSnapshot | null>(null);
  const [done, setDone] = useState<DoneState | null>(null);
  const [busy, setBusy] = useState(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [hovered, setHovered] = useState(false);
  const [focused, setFocused] = useState(false);
  const [dialogOpen, setDialogOpen] = useState(false);
  const [visible, setVisible] = useState(false);
  const [exiting, setExiting] = useState(false);
  const [secondsLeft, setSecondsLeft] = useState(6);

  const progressBarRef = useRef<HTMLDivElement | null>(null);
  const activeItemRef = useRef<PendingDownload | null>(null);
  const remainingMsRef = useRef<number>(6000);
  const totalMsRef = useRef<number>(6000);
  const lastFrameRef = useRef<number | null>(null);
  const doneTimeoutRef = useRef<number | null>(null);

  const currentItem: PendingDownload | null = snapshot?.pending_downloads[0] ?? null;
  const queueLength = snapshot?.pending_downloads.length ?? 0;
  const watchOrigin = baseFolderName(snapshot?.config.watch_dir ?? "");
  const countdownDurationMs = (snapshot?.config.countdown_seconds ?? 6) * 1000;
  const isPaused = hovered || focused || dialogOpen || busy;

  const hideWindow = useCallback(async () => {
    setExiting(true);
    window.setTimeout(async () => {
      setVisible(false);
      setExiting(false);
      setDone(null);
      setErrorMsg(null);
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

  // Reset countdown when active download changes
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
    totalMsRef.current = countdownDurationMs;
    remainingMsRef.current = countdownDurationMs;
    lastFrameRef.current = null;
    setSecondsLeft(Math.ceil(countdownDurationMs / 1000));
    if (progressBarRef.current) {
      progressBarRef.current.style.transform = "scaleX(1)";
    }
  }, [currentItem, countdownDurationMs]);

  const handleConfirm = useCallback(
    async (customDestDir?: string) => {
      const item = activeItemRef.current;
      if (!item || busy) return;
      setBusy(true);
      setErrorMsg(null);
      try {
        const result = await invoke<MoveResult>("confirm_pending_move", {
          id: item.id,
          customDestDir: customDestDir ?? null,
        });
        setDone({
          fileName: item.file_name,
          folderName: result.folder_name,
          destPath: result.dest_path,
          historyId: result.entry?.id ?? null,
          isPreview: result.is_preview,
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

  const handleOpenDoneFolder = useCallback(async () => {
    if (!done || done.isPreview) {
      await hideWindow();
      return;
    }
    try {
      await invoke("reveal_file", { path: done.destPath });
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

  // Auto-hide confirmation toast after 3.8s unless hovered or more downloads queued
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
      if (dialogOpen) return;
      if (event.key === "Escape") {
        event.preventDefault();
        if (done) {
          hideWindow();
        } else {
          handleDismiss();
        }
      } else if (event.key === "Enter" && currentItem && !done) {
        event.preventDefault();
        handleConfirm();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [currentItem, done, dialogOpen, handleConfirm, handleDismiss, hideWindow]);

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
                  : "Archivo guardado"
                : currentItem?.is_preview
                  ? "Vista previa de descarga"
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
                        : `Guardado en ${done.folderName}`}
                    </span>
                  </div>
                </div>
              </div>

              <div className="popup-actions">
                {!done.isPreview && (
                  <button
                    type="button"
                    className="btn btn-primary"
                    onClick={handleOpenDoneFolder}
                  >
                    <FolderOpen size={14} strokeWidth={1.85} />
                    Abrir carpeta
                  </button>
                )}
                {!done.isPreview && done.historyId && (
                  <button type="button" className="btn btn-secondary" onClick={handleUndoDone}>
                    <RotateCcw size={14} strokeWidth={1.85} />
                    Deshacer
                  </button>
                )}
                {done.isPreview && (
                  <button type="button" className="btn btn-primary" onClick={hideWindow}>
                    Entendido
                  </button>
                )}
              </div>
            </div>
          </>
        ) : currentItem ? (
          <>
            <div className="popup-body">
              <div className="popup-file-row">
                <CategoryBadge colorToken={currentItem.color_token} size="lg" />
                <div className="popup-file-info">
                  <h2 className="popup-file-name" title={currentItem.file_name}>
                    {currentItem.file_name}
                  </h2>
                  <div className="popup-file-meta">
                    <span>{currentItem.extension ? `.${currentItem.extension.toUpperCase()}` : "SIN EXT"}</span>
                    <span aria-hidden="true">·</span>
                    <span>{formatBytes(currentItem.size_bytes)}</span>
                  </div>
                </div>
              </div>

              <div className="popup-route-box">
                <RoutePill
                  origin={watchOrigin}
                  destination={currentItem.suggested_folder_name}
                  isNewFolder={currentItem.will_create_folder}
                />
                <span className="popup-route-caption" title={currentItem.suggested_dest_dir}>
                  {compactPath(currentItem.suggested_dest_dir, 52)}
                </span>
              </div>

              {errorMsg && <div className="popup-error">{errorMsg}</div>}

              <div className="popup-actions">
                <button
                  type="button"
                  className="btn btn-primary"
                  onClick={() => handleConfirm()}
                  disabled={busy}
                >
                  Guardar aquí
                </button>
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
                <span className="kbd">Enter</span> guardar · <span className="kbd">Esc</span> dejar
              </span>
              <button type="button" className="popup-foot-link" onClick={handleDismiss}>
                Dejar en Descargas
              </button>
            </footer>
          </>
        ) : null}
      </section>
    </div>
  );
}
