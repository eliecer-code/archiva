import { useEffect, useMemo, useState, type ClipboardEvent, type FormEvent } from "react";
import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import {
  AlertCircle,
  ArrowDownToLine,
  Folder,
  FolderCheck,
  FolderOpen,
  Link2,
  Pause,
  Play,
  RotateCcw,
  Trash2,
  X,
  Zap,
} from "lucide-react";
import { baseFolderName, formatBytes } from "../lib/format";
import type { DownloadStatus, DownloadTaskSnapshot } from "../types";
import { CategoryBadge } from "./CategoryBadge";

interface DownloadsViewProps {
  downloads: DownloadTaskSnapshot[];
  defaultSegments: number;
  watchDir: string;
  onNotify: (tone: "success" | "error" | "info", text: string) => void;
  onOpenBrowserSettings?: () => void;
}

const SEGMENT_PRESETS = [4, 8, 12, 16] as const;

const STATUS_LABELS: Record<DownloadStatus, string> = {
  queued: "En cola",
  probing: "Analizando",
  downloading: "Descargando",
  paused: "Pausada",
  assembling: "Ensamblando",
  completed: "Completada",
  failed: "Error",
  cancelled: "Cancelada",
};

function snapSegments(value: number): number {
  if ((SEGMENT_PRESETS as readonly number[]).includes(value)) {
    return value;
  }
  return SEGMENT_PRESETS.reduce((closest, preset) =>
    Math.abs(preset - value) < Math.abs(closest - value) ? preset : closest
  );
}

function formatSpeed(bps: number): string {
  if (!Number.isFinite(bps) || bps <= 0) return "0 KB/s";
  if (bps < 1024) return `${Math.max(1, Math.round(bps))} B/s`;
  return `${formatBytes(bps)}/s`;
}

function formatEta(seconds: number | null): string {
  if (seconds === null || !Number.isFinite(seconds) || seconds < 0) return "—";
  const rounded = Math.round(seconds);
  if (rounded < 60) return `${Math.max(1, rounded)} s`;
  if (rounded < 3600) {
    const mins = Math.floor(rounded / 60);
    const secs = rounded % 60;
    return `${mins}m ${String(secs).padStart(2, "0")}s`;
  }
  const hours = Math.floor(rounded / 3600);
  const mins = Math.floor((rounded % 3600) / 60);
  return `${hours}h ${mins}m`;
}

function getProgressRatio(task: DownloadTaskSnapshot): number {
  if (task.status === "completed") return 1;
  if (!task.total_bytes || task.total_bytes <= 0) return 0;
  return Math.max(0, Math.min(1, task.downloaded_bytes / task.total_bytes));
}

function isActiveStatus(status: DownloadStatus): boolean {
  return (
    status === "queued" ||
    status === "probing" ||
    status === "downloading" ||
    status === "assembling"
  );
}

export function DownloadsView({
  downloads,
  defaultSegments,
  watchDir,
  onNotify,
  onOpenBrowserSettings,
}: DownloadsViewProps) {
  const [url, setUrl] = useState("");
  const [segments, setSegments] = useState<number>(() => snapSegments(defaultSegments));
  const [segmentsTouched, setSegmentsTouched] = useState(false);
  const [customDir, setCustomDir] = useState<string | null>(null);
  const [starting, setStarting] = useState(false);
  const [busyIds, setBusyIds] = useState<Record<string, boolean>>({});

  useEffect(() => {
    if (!segmentsTouched) {
      setSegments(snapSegments(defaultSegments));
    }
  }, [defaultSegments, segmentsTouched]);

  const summary = useMemo(() => {
    let activeCount = 0;
    let totalSpeed = 0;
    for (const task of downloads) {
      if (isActiveStatus(task.status)) {
        activeCount += 1;
      }
      if (task.status === "downloading" && Number.isFinite(task.speed_bps) && task.speed_bps > 0) {
        totalSpeed += task.speed_bps;
      }
    }
    return { activeCount, totalSpeed };
  }, [downloads]);

  const setTaskBusy = (id: string, value: boolean) => {
    setBusyIds((prev) => {
      if (value) return { ...prev, [id]: true };
      const next = { ...prev };
      delete next[id];
      return next;
    });
  };

  const handleUrlPaste = (e: ClipboardEvent<HTMLInputElement>) => {
    const pasted = e.clipboardData.getData("text");
    const trimmed = pasted.trim();
    if (trimmed !== pasted) {
      e.preventDefault();
      const input = e.currentTarget;
      const start = input.selectionStart ?? input.value.length;
      const end = input.selectionEnd ?? input.value.length;
      const next = (input.value.slice(0, start) + trimmed + input.value.slice(end)).trim();
      setUrl(next);
    }
  };

  const handlePickCustomDir = async () => {
    try {
      const selected = await open({
        directory: true,
        multiple: false,
        title: "Elegir carpeta destino",
        defaultPath: customDir || watchDir,
      });
      if (typeof selected === "string" && selected.trim()) {
        setCustomDir(selected.trim());
      }
    } catch {
      onNotify("error", "No se pudo abrir el selector de carpetas.");
    }
  };

  const handleStart = async (e: FormEvent<HTMLFormElement>) => {
    e.preventDefault();
    const trimmed = url.trim();
    if (!trimmed) {
      onNotify("error", "Introduce una URL HTTP o HTTPS para descargar.");
      return;
    }
    if (!/^https?:\/\/\S+/i.test(trimmed)) {
      onNotify("error", "La dirección debe comenzar con http:// o https://.");
      return;
    }
    if (starting) return;

    setStarting(true);
    try {
      await invoke("start_download", {
        url: trimmed,
        segments,
        customDestDir: customDir || null,
      });
      setUrl("");
      onNotify("success", "Descarga añadida a la cola.");
    } catch (err) {
      onNotify(
        "error",
        typeof err === "string" ? err : "No se pudo iniciar la descarga."
      );
    } finally {
      setStarting(false);
    }
  };

  const runTaskAction = async (
    task: DownloadTaskSnapshot,
    command: string,
    args: Record<string, unknown>,
    fallbackError: string
  ) => {
    if (busyIds[task.id]) return;
    setTaskBusy(task.id, true);
    try {
      await invoke(command, args);
    } catch (err) {
      onNotify("error", typeof err === "string" ? err : fallbackError);
    } finally {
      setTaskBusy(task.id, false);
    }
  };

  return (
    <div className="pane-stack">
      <section className="surface-panel" aria-label="Nueva descarga">
        <div className="panel-head">
          <span className="panel-head-title">Nueva descarga</span>
          <span className="panel-head-meta">
            {customDir ? `Destino: ${baseFolderName(customDir)}` : "Clasificación automática"}
          </span>
        </div>

        <form className="dl-composer" onSubmit={handleStart}>
          <div className="dl-composer-url">
            <Link2 size={15} strokeWidth={1.75} className="dl-url-icon" aria-hidden="true" />
            <input
              type="url"
              className="input dl-url-input"
              value={url}
              onChange={(e) => setUrl(e.target.value)}
              onPaste={handleUrlPaste}
              placeholder="https://ejemplo.com/archivo.iso"
              aria-label="URL del archivo a descargar"
              autoComplete="off"
              spellCheck={false}
            />
          </div>

          <div className="dl-composer-controls">
            <div className="dl-control-cluster">
              <div className="segmented" role="group" aria-label="Conexiones paralelas">
                {SEGMENT_PRESETS.map((preset) => (
                  <button
                    key={preset}
                    type="button"
                    className="segmented-btn"
                    data-active={segments === preset}
                    onClick={() => {
                      setSegments(preset);
                      setSegmentsTouched(true);
                    }}
                    title={`Usar ${preset} conexiones paralelas`}
                  >
                    {preset}
                  </button>
                ))}
              </div>

              <div className="dl-dest-group">
                {customDir ? (
                  <span className="dl-dest-badge" title={customDir}>
                    <Folder size={13} strokeWidth={1.75} className="mi-folder" aria-hidden="true" />
                    <span className="dl-dest-badge-name">{baseFolderName(customDir)}</span>
                    <button
                      type="button"
                      className="dl-dest-clear"
                      onClick={() => setCustomDir(null)}
                      aria-label="Usar carpeta clasificada por defecto"
                      title="Volver a la carpeta clasificada por regla"
                    >
                      <X size={12} strokeWidth={2} />
                    </button>
                  </span>
                ) : (
                  <button
                    type="button"
                    className="btn btn-secondary"
                    onClick={handlePickCustomDir}
                  >
                    <FolderOpen size={14} strokeWidth={1.75} className="mi-folder" />
                    <span>Carpeta</span>
                  </button>
                )}
              </div>
            </div>

            <button
              type="submit"
              className="btn btn-primary"
              disabled={starting || !url.trim()}
            >
              <ArrowDownToLine size={14} strokeWidth={1.85} className="mi-download" />
              <span>{starting ? "Iniciando…" : "Descargar"}</span>
            </button>
          </div>
        </form>
      </section>

      <section className="surface-panel" aria-label="Descargas en curso e historial">
        <div className="panel-head">
          <span className="panel-head-title">Descargas</span>
          <div className="dl-head-stats">
            {summary.totalSpeed > 0 && (
              <span className="dl-speed-pill">{formatSpeed(summary.totalSpeed)}</span>
            )}
            <span className="panel-head-meta">
              {summary.activeCount > 0
                ? `${summary.activeCount} ${summary.activeCount === 1 ? "activa" : "activas"}`
                : `${downloads.length} ${downloads.length === 1 ? "registro" : "registros"}`}
            </span>
          </div>
        </div>

        {downloads.length === 0 ? (
          <div className="empty-state">
            <div className="empty-icon">
              <ArrowDownToLine size={20} strokeWidth={1.75} />
            </div>
            <h3 className="empty-title">Sin descargas activas</h3>
            <p className="empty-desc">
              Pega un enlace HTTP o HTTPS aquí o activa la extensión de Chrome, Edge o Brave para
              que Archiva intercepte cada descarga del navegador automáticamente (modo IDM).
            </p>
            {onOpenBrowserSettings && (
              <div className="empty-actions">
                <button
                  type="button"
                  className="btn btn-secondary"
                  onClick={onOpenBrowserSettings}
                >
                  Configurar navegador
                </button>
              </div>
            )}
            <div className="dl-empty-points">
              <span className="dl-empty-point">
                <Zap size={13} strokeWidth={1.75} aria-hidden="true" />
                <span>Hasta 16 conexiones</span>
              </span>
              <span className="dl-empty-point">
                <Pause size={13} strokeWidth={1.75} aria-hidden="true" />
                <span>Pausa y reanudación</span>
              </span>
              <span className="dl-empty-point">
                <FolderCheck size={13} strokeWidth={1.75} aria-hidden="true" />
                <span>Ruta por regla</span>
              </span>
            </div>
          </div>
        ) : (
          <div className="dl-list">
            {downloads.map((task) => {
              const ratio = getProgressRatio(task);
              const hasTotal = task.total_bytes !== null && task.total_bytes > 0;
              const percent = hasTotal || task.status === "completed" ? Math.round(ratio * 100) : null;
              const isIndeterminate =
                !hasTotal &&
                (task.status === "probing" ||
                  task.status === "downloading" ||
                  task.status === "assembling");
              const busy = Boolean(busyIds[task.id]);
              const connText = task.supports_ranges
                ? `${task.segments_active}/${task.segments_total} conex.`
                : "1 conex.";

              return (
                <article key={task.id} className="dl-row" data-status={task.status}>
                  <div className="dl-row-top">
                    <div className="dl-row-main">
                      <CategoryBadge colorToken={task.color_token} />
                      <div className="dl-row-copy">
                        <div className="dl-row-title-line">
                          <span className="dl-file-name" title={task.file_name}>
                            {task.file_name}
                          </span>
                          <span className="dl-status" data-status={task.status}>
                            {STATUS_LABELS[task.status]}
                          </span>
                        </div>
                        <span className="dl-dest-hint" title={task.dest_dir}>
                          {task.folder_name || baseFolderName(task.dest_dir)}
                        </span>
                      </div>
                    </div>

                    <div className="dl-actions">
                      {(task.status === "downloading" ||
                        task.status === "probing" ||
                        task.status === "queued") && (
                        <>
                          <button
                            type="button"
                            className="btn btn-secondary btn-sm"
                            disabled={busy}
                            onClick={() =>
                              runTaskAction(
                                task,
                                "pause_download",
                                { id: task.id },
                                "No se pudo pausar la descarga."
                              )
                            }
                          >
                            <Pause size={13} strokeWidth={1.75} />
                            <span>Pausar</span>
                          </button>
                          <button
                            type="button"
                            className="btn btn-danger-quiet btn-sm"
                            disabled={busy}
                            onClick={() =>
                              runTaskAction(
                                task,
                                "cancel_download",
                                { id: task.id },
                                "No se pudo cancelar la descarga."
                              )
                            }
                          >
                            <X size={13} strokeWidth={1.75} />
                            <span>Cancelar</span>
                          </button>
                        </>
                      )}

                      {task.status === "paused" && (
                        <>
                          <button
                            type="button"
                            className="btn btn-primary btn-sm"
                            disabled={busy}
                            onClick={() =>
                              runTaskAction(
                                task,
                                "resume_download",
                                { id: task.id },
                                "No se pudo reanudar la descarga."
                              )
                            }
                          >
                            <Play size={13} strokeWidth={1.75} />
                            <span>Reanudar</span>
                          </button>
                          <button
                            type="button"
                            className="btn btn-danger-quiet btn-sm"
                            disabled={busy}
                            onClick={() =>
                              runTaskAction(
                                task,
                                "cancel_download",
                                { id: task.id },
                                "No se pudo cancelar la descarga."
                              )
                            }
                          >
                            <X size={13} strokeWidth={1.75} />
                            <span>Cancelar</span>
                          </button>
                        </>
                      )}

                      {(task.status === "failed" || task.status === "cancelled") && (
                        <>
                          <button
                            type="button"
                            className="btn btn-secondary btn-sm"
                            disabled={busy}
                            onClick={() =>
                              runTaskAction(
                                task,
                                "retry_download",
                                { id: task.id },
                                "No se pudo reintentar la descarga."
                              )
                            }
                          >
                            <RotateCcw size={13} strokeWidth={1.75} className="mi-undo" />
                            <span>Reintentar</span>
                          </button>
                          <button
                            type="button"
                            className="icon-btn"
                            disabled={busy}
                            onClick={() =>
                              runTaskAction(
                                task,
                                "remove_download_record",
                                { id: task.id },
                                "No se pudo quitar el registro."
                              )
                            }
                            aria-label="Quitar de la lista"
                            title="Quitar de la lista"
                          >
                            <Trash2 size={14} strokeWidth={1.75} />
                          </button>
                        </>
                      )}

                      {task.status === "completed" && (
                        <>
                          <button
                            type="button"
                            className="btn btn-secondary btn-sm"
                            disabled={busy || !task.final_path}
                            onClick={() => {
                              if (!task.final_path) return;
                              runTaskAction(
                                task,
                                "reveal_file",
                                { path: task.final_path },
                                "No se pudo abrir la ubicación del archivo."
                              );
                            }}
                          >
                            <FolderOpen size={13} strokeWidth={1.75} className="mi-folder" />
                            <span>Abrir</span>
                          </button>
                          <button
                            type="button"
                            className="icon-btn"
                            disabled={busy}
                            onClick={() =>
                              runTaskAction(
                                task,
                                "remove_download_record",
                                { id: task.id },
                                "No se pudo quitar el registro."
                              )
                            }
                            aria-label="Quitar de la lista"
                            title="Quitar de la lista (conserva el archivo)"
                          >
                            <Trash2 size={14} strokeWidth={1.75} />
                          </button>
                        </>
                      )}
                    </div>
                  </div>

                  <div className="dl-progress-track" aria-hidden="true">
                    <div
                      className="dl-progress-fill"
                      data-status={task.status}
                      data-indeterminate={isIndeterminate ? "true" : undefined}
                      style={{ transform: `scaleX(${isIndeterminate ? 1 : ratio})` }}
                    />
                  </div>

                  <div className="dl-metrics">
                    <span>
                      {formatBytes(task.downloaded_bytes)}
                      {hasTotal ? ` / ${formatBytes(task.total_bytes!)}` : ""}
                    </span>
                    {percent !== null && <span>{percent}%</span>}
                    {task.status === "downloading" && (
                      <>
                        <span className="dl-metric-accent">{formatSpeed(task.speed_bps)}</span>
                        <span>ETA {formatEta(task.eta_seconds)}</span>
                      </>
                    )}
                    {(task.status === "downloading" ||
                      task.status === "paused" ||
                      task.status === "probing") && <span>{connText}</span>}
                  </div>

                  {task.status === "failed" && task.error && (
                    <div className="dl-error" role="alert">
                      <AlertCircle size={13} strokeWidth={1.85} aria-hidden="true" />
                      <span>{task.error}</span>
                    </div>
                  )}
                </article>
              );
            })}
          </div>
        )}
      </section>
    </div>
  );
}
