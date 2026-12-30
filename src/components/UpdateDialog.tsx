import { useEffect, useMemo } from "react";
import { AlertCircle, CheckCircle2, Download, Sparkles, X } from "lucide-react";
import type { UpdaterState } from "../hooks/useUpdater";
import { RoutePill } from "./RoutePill";

interface UpdateDialogProps {
  open: boolean;
  updater: UpdaterState;
  onSnooze: () => void;
}

interface ParsedNotes {
  bullets: string[];
  paragraphs: string[];
}

function parseReleaseNotes(raw: string | null): ParsedNotes {
  if (!raw || !raw.trim()) {
    return { bullets: [], paragraphs: [] };
  }

  const bullets: string[] = [];
  const paragraphs: string[] = [];

  for (const line of raw.split(/\r?\n/)) {
    const trimmed = line.trim();
    if (!trimmed) continue;
    if (trimmed.startsWith("### ")) continue;
    if (trimmed.startsWith("## ")) continue;

    if (/^[-*]\s+/.test(trimmed)) {
      bullets.push(trimmed.replace(/^[-*]\s+/, "").replace(/\*\*/g, "").replace(/`/g, ""));
    } else {
      paragraphs.push(trimmed.replace(/\*\*/g, "").replace(/`/g, ""));
    }
  }

  return { bullets, paragraphs };
}

export function UpdateDialog({ open, updater, onSnooze }: UpdateDialogProps) {
  const isBusy = updater.status === "downloading" || updater.status === "installing";
  const parsed = useMemo(() => parseReleaseNotes(updater.releaseNotes), [updater.releaseNotes]);

  useEffect(() => {
    if (!open || isBusy) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        onSnooze();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [open, isBusy, onSnooze]);

  if (!open || !updater.availableVersion) {
    return null;
  }

  const pct = Math.round(updater.progress * 100);

  return (
    <div
      className="modal-backdrop"
      role="presentation"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget && !isBusy) onSnooze();
      }}
    >
      <section
        className="modal-card update-dialog"
        role="dialog"
        aria-modal="true"
        aria-labelledby="update-dialog-title"
      >
        <div className="update-dialog-accent" aria-hidden="true">
          <div
            className="update-dialog-accent-fill"
            data-status={updater.status}
            style={{
              transform:
                updater.status === "downloading" || updater.status === "installing"
                  ? `scaleX(${Math.max(0.04, updater.progress).toFixed(4)})`
                  : "scaleX(1)",
            }}
          />
        </div>

        <header className="modal-header">
          <div className="modal-header-main">
            <div className="update-dialog-icon" aria-hidden="true">
              <Sparkles size={18} strokeWidth={1.9} />
            </div>
            <div className="modal-title-group">
              <h2 id="update-dialog-title" className="modal-title">
                {updater.status === "downloading"
                  ? "Descargando actualización…"
                  : updater.status === "installing"
                    ? "Instalando y reiniciando…"
                    : "Nueva versión disponible"}
              </h2>
              <div className="modal-route-wrap">
                <RoutePill
                  origin={`v${updater.currentVersion}`}
                  destination={`v${updater.availableVersion}`}
                />
              </div>
            </div>
          </div>

          {!isBusy && (
            <button
              type="button"
              className="icon-btn"
              onClick={onSnooze}
              aria-label="Cerrar aviso de actualización"
              title="Más tarde (Esc)"
            >
              <X size={16} strokeWidth={2} />
            </button>
          )}
        </header>

        <div className="modal-body">
          <div className="update-notes-box">
            <span className="update-notes-heading">Novedades de esta versión</span>
            {parsed.bullets.length > 0 ? (
              <ul className="update-notes-list">
                {parsed.bullets.map((item, idx) => (
                  <li key={idx} className="update-notes-item">
                    <CheckCircle2 size={13} strokeWidth={2} className="update-note-bullet-icon" />
                    <span>{item}</span>
                  </li>
                ))}
              </ul>
            ) : parsed.paragraphs.length > 0 ? (
              <div className="update-notes-paragraphs">
                {parsed.paragraphs.map((p, idx) => (
                  <p key={idx}>{p}</p>
                ))}
              </div>
            ) : (
              <p className="update-notes-empty">
                Mejoras de estabilidad, rendimiento y organización automática de descargas.
              </p>
            )}
          </div>

          {(updater.status === "downloading" || updater.status === "installing") && (
            <div className="update-live-progress" role="status">
              <div className="update-live-row">
                <span>
                  {updater.status === "installing"
                    ? "Aplicando actualización firmada…"
                    : "Descargando instalador firmado…"}
                </span>
                <span className="update-live-pct">{pct} %</span>
              </div>
              <div className="dl-progress-track" aria-hidden="true">
                <div
                  className="dl-progress-fill"
                  data-status={updater.status === "installing" ? "completed" : "downloading"}
                  style={{ transform: `scaleX(${Math.max(0.02, updater.progress).toFixed(4)})` }}
                />
              </div>
              <span className="update-live-hint">
                Archiva se reiniciará automáticamente al terminar. No necesitas permisos de administrador.
              </span>
            </div>
          )}

          {updater.status === "error" && updater.errorMessage && (
            <div className="update-error-box" role="alert">
              <AlertCircle size={15} strokeWidth={2} />
              <span>{updater.errorMessage}</span>
            </div>
          )}
        </div>

        <footer className="modal-footer">
          <button
            type="button"
            className="btn btn-quiet"
            onClick={onSnooze}
            disabled={isBusy}
          >
            Más tarde
          </button>
          <button
            type="button"
            className="btn btn-primary"
            onClick={() => void updater.installUpdate()}
            disabled={isBusy}
          >
            <Download size={14} strokeWidth={1.9} />
            {updater.status === "downloading"
              ? `Descargando (${pct} %)`
              : updater.status === "installing"
                ? "Reiniciando…"
                : updater.status === "error"
                  ? "Reintentar actualización"
                  : "Actualizar y reiniciar"}
          </button>
        </footer>
      </section>
    </div>
  );
}
