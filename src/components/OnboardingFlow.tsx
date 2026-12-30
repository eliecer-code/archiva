import { useCallback, useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { open as openFolderDialog } from "@tauri-apps/plugin-dialog";
import {
  ArrowLeft,
  ArrowRight,
  Bell,
  CheckCircle2,
  FolderCheck,
  FolderOpen,
  FolderSync,
  Play,
  ShieldCheck,
  Sparkles,
} from "lucide-react";
import { baseFolderName, isTauriRuntime } from "../lib/format";
import type { AppConfig, OrganizePreview, OrganizeReport } from "../types";
import { CategoryBadge } from "./CategoryBadge";
import { RoutePill } from "./RoutePill";

interface OnboardingFlowProps {
  open: boolean;
  config: AppConfig;
  onUpdateConfig: (next: AppConfig) => Promise<void>;
  onComplete: () => Promise<void>;
  onTestPopup: () => void;
}

type Step = 1 | 2 | 3;

export function OnboardingFlow({
  open,
  config,
  onUpdateConfig,
  onComplete,
  onTestPopup,
}: OnboardingFlowProps) {
  const [step, setStep] = useState<Step>(1);
  const [preview, setPreview] = useState<OrganizePreview | null>(null);
  const [loadingPreview, setLoadingPreview] = useState(false);
  const [previewError, setPreviewError] = useState<string | null>(null);
  const [organizing, setOrganizing] = useState(false);
  const [report, setReport] = useState<OrganizeReport | null>(null);
  const [skippedInitialMove, setSkippedInitialMove] = useState(false);

  const loadPreview = useCallback(async () => {
    if (!isTauriRuntime()) return;
    setLoadingPreview(true);
    setPreviewError(null);
    try {
      const data = await invoke<OrganizePreview>("preview_initial_organization");
      setPreview(data);
    } catch (err) {
      setPreviewError(
        typeof err === "string"
          ? err
          : "No se pudo analizar la carpeta de descargas."
      );
    } finally {
      setLoadingPreview(false);
    }
  }, []);

  useEffect(() => {
    if (!open) return;
    setStep(1);
    setReport(null);
    setSkippedInitialMove(false);
    setPreviewError(null);
  }, [open]);

  useEffect(() => {
    if (open && step === 2) {
      void loadPreview();
    }
  }, [open, step, config.watch_dir, loadPreview]);

  if (!open) {
    return null;
  }

  const originName = baseFolderName(config.watch_dir);

  const handlePickDir = async () => {
    try {
      const selected = await openFolderDialog({
        directory: true,
        multiple: false,
        title: "Elegir carpeta a organizar y vigilar",
        defaultPath: config.watch_dir,
      });
      if (typeof selected === "string" && selected.trim()) {
        await onUpdateConfig({ ...config, watch_dir: selected });
      }
    } catch {
      // user cancelled or dialog failed
    }
  };

  const handleSkipAll = async () => {
    await onComplete();
  };

  const handleOrganizeNow = async () => {
    setOrganizing(true);
    setPreviewError(null);
    try {
      const result = await invoke<OrganizeReport>("organize_all_now");
      setReport(result);
      setSkippedInitialMove(false);
      await onComplete();
      setStep(3);
    } catch (err) {
      setPreviewError(
        typeof err === "string"
          ? err
          : "No se pudieron mover los archivos. Verifica que no estén abiertos."
      );
    } finally {
      setOrganizing(false);
    }
  };

  const handleSkipInitialMove = async () => {
    setSkippedInitialMove(true);
    setReport(null);
    await onComplete();
    setStep(3);
  };

  return (
    <div className="modal-backdrop" role="presentation">
      <section
        className="modal-card onboard-dialog"
        role="dialog"
        aria-modal="true"
        aria-labelledby="onboard-title"
      >
        <div className="onboard-step-bar" aria-hidden="true">
          <span className="onboard-step-seg" data-done={step >= 1} />
          <span className="onboard-step-seg" data-done={step >= 2} />
          <span className="onboard-step-seg" data-done={step >= 3} />
        </div>

        {step === 1 && (
          <>
            <header className="modal-header">
              <div className="modal-header-main">
                <div className="onboard-brand-icon" aria-hidden="true">
                  <FolderSync size={20} strokeWidth={1.9} />
                </div>
                <div className="modal-title-group">
                  <h2 id="onboard-title" className="modal-title">
                    Bienvenido a Archiva
                  </h2>
                  <p className="modal-subtitle">
                    Paso 1 de 3 — Así organizaremos tus descargas
                  </p>
                </div>
              </div>
            </header>

            <div className="modal-body">
              <div className="onboard-highlights">
                <div className="onboard-highlight-row">
                  <span className="onboard-highlight-icon" aria-hidden="true">
                    <Sparkles size={15} strokeWidth={1.9} />
                  </span>
                  <div className="onboard-highlight-copy">
                    <strong>Clasificación automática por tipo y origen</strong>
                    <span>
                      Agrupa PDF, imágenes, Office, audio, video, comprimidos e instaladores; si llega una extensión nueva, crea su carpeta sola.
                    </span>
                  </div>
                </div>

                <div className="onboard-highlight-row">
                  <span className="onboard-highlight-icon" aria-hidden="true">
                    <Bell size={15} strokeWidth={1.9} />
                  </span>
                  <div className="onboard-highlight-copy">
                    <strong>Aviso flotante de {config.countdown_seconds} s en cada descarga</strong>
                    <span>
                      Puedes pausarlo pasando el cursor, renombrar el archivo, elegir otra carpeta o dejarlo en Descargas.
                    </span>
                  </div>
                </div>

                <div className="onboard-highlight-row">
                  <span className="onboard-highlight-icon" data-tone="safe" aria-hidden="true">
                    <ShieldCheck size={15} strokeWidth={1.9} />
                  </span>
                  <div className="onboard-highlight-copy">
                    <strong>Nunca borra ni sobrescribe</strong>
                    <span>
                      Ignora descargas incompletas, renombra colisiones y te deja deshacer cualquier movimiento en 1 clic.
                    </span>
                  </div>
                </div>
              </div>

              <div className="onboard-config-box">
                <div className="onboard-config-row">
                  <div className="setting-copy">
                    <span className="setting-title">Carpeta a organizar y vigilar</span>
                    <span className="setting-path">{config.watch_dir}</span>
                  </div>
                  <button type="button" className="btn btn-secondary btn-sm" onClick={handlePickDir}>
                    <FolderOpen size={13} strokeWidth={1.85} />
                    Cambiar…
                  </button>
                </div>

                <div className="onboard-config-row">
                  <div className="setting-copy">
                    <span className="setting-title">Iniciar con Windows</span>
                    <span className="setting-desc">
                      Mantiene Archiva listo en la bandeja del sistema al encender tu equipo.
                    </span>
                  </div>
                  <button
                    type="button"
                    className="switch"
                    role="switch"
                    aria-checked={config.autostart_enabled}
                    data-checked={config.autostart_enabled}
                    onClick={() =>
                      void onUpdateConfig({
                        ...config,
                        autostart_enabled: !config.autostart_enabled,
                      })
                    }
                  >
                    <span className="switch-thumb" />
                  </button>
                </div>
              </div>
            </div>

            <footer className="modal-footer">
              <button type="button" className="btn btn-quiet" onClick={() => void handleSkipAll()}>
                Omitir recorrido
              </button>
              <button type="button" className="btn btn-primary" onClick={() => setStep(2)}>
                Revisar {originName}
                <ArrowRight size={14} strokeWidth={2} />
              </button>
            </footer>
          </>
        )}

        {step === 2 && (
          <>
            <header className="modal-header">
              <div className="modal-header-main">
                <div className="onboard-brand-icon" aria-hidden="true">
                  <FolderOpen size={20} strokeWidth={1.9} />
                </div>
                <div className="modal-title-group">
                  <h2 id="onboard-title" className="modal-title">
                    Vista previa de {originName}
                  </h2>
                  <p className="modal-subtitle">
                    Paso 2 de 3 — Esto es exactamente lo que se hará (aún no se ha movido nada)
                  </p>
                </div>
              </div>
            </header>

            <div className="modal-body">
              {loadingPreview && (
                <div className="onboard-status-box">
                  <span>Analizando archivos sueltos en {originName}…</span>
                </div>
              )}

              {previewError && (
                <div className="update-error-box" role="alert">
                  <span>{previewError}</span>
                </div>
              )}

              {!loadingPreview && preview && preview.total_files === 0 && (
                <div className="onboard-clean-box">
                  <span className="done-icon-circle" aria-hidden="true">
                    <FolderCheck size={20} strokeWidth={2} />
                  </span>
                  <strong>Tu carpeta {originName} ya está ordenada</strong>
                  <p>
                    No hay archivos sueltos pendientes. Archiva vigilará tus próximas descargas
                    automáticamente desde segundo plano.
                  </p>
                </div>
              )}

              {!loadingPreview && preview && preview.total_files > 0 && (
                <>
                  <div className="onboard-summary-strip">
                    <div className="onboard-summary-cell">
                      <span className="onboard-summary-val">{preview.total_files}</span>
                      <span className="onboard-summary-lbl">
                        {preview.total_files === 1 ? "archivo suelto" : "archivos sueltos"}
                      </span>
                    </div>
                    <div className="onboard-summary-cell">
                      <span className="onboard-summary-val">{preview.groups.length}</span>
                      <span className="onboard-summary-lbl">
                        {preview.groups.length === 1 ? "carpeta destino" : "carpetas destino"}
                      </span>
                    </div>
                    <div className="onboard-summary-cell">
                      <span className="onboard-summary-val">{preview.folders_to_create}</span>
                      <span className="onboard-summary-lbl">
                        {preview.folders_to_create === 1 ? "carpeta nueva" : "carpetas nuevas"}
                      </span>
                    </div>
                  </div>

                  <div className="onboard-preview-list" aria-label="Carpetas previstas">
                    {preview.groups.map((group) => (
                      <div key={group.dest_dir} className="onboard-preview-row">
                        <CategoryBadge colorToken={group.color_token} />
                        <div className="onboard-preview-copy">
                          <RoutePill
                            origin={originName}
                            destination={group.folder_name}
                            isNewFolder={group.will_create_folder}
                          />
                          <span
                            className="onboard-preview-samples"
                            title={group.sample_files.join(", ")}
                          >
                            {group.sample_files.join(", ")}
                            {group.file_count > group.sample_files.length
                              ? ` y ${group.file_count - group.sample_files.length} más`
                              : ""}
                          </span>
                        </div>
                        <span className="onboard-preview-count">
                          {group.file_count} {group.file_count === 1 ? "archivo" : "archivos"}
                        </span>
                      </div>
                    ))}
                  </div>
                </>
              )}
            </div>

            <footer className="modal-footer modal-footer-split">
              <button
                type="button"
                className="btn btn-quiet"
                onClick={() => setStep(1)}
                disabled={organizing}
              >
                <ArrowLeft size={14} strokeWidth={1.9} />
                Atrás
              </button>

              <div className="row-actions">
                {preview && preview.total_files > 0 ? (
                  <>
                    <button
                      type="button"
                      className="btn btn-secondary"
                      onClick={() => void handleSkipInitialMove()}
                      disabled={organizing}
                    >
                      Dejar como está
                    </button>
                    <button
                      type="button"
                      className="btn btn-primary"
                      onClick={() => void handleOrganizeNow()}
                      disabled={organizing || loadingPreview}
                    >
                      <Sparkles size={14} strokeWidth={1.9} />
                      {organizing
                        ? "Organizando…"
                        : `Organizar ${preview.total_files} ${preview.total_files === 1 ? "archivo" : "archivos"}`}
                    </button>
                  </>
                ) : (
                  <button
                    type="button"
                    className="btn btn-primary"
                    onClick={() => void handleSkipInitialMove()}
                    disabled={loadingPreview}
                  >
                    Continuar
                    <ArrowRight size={14} strokeWidth={2} />
                  </button>
                )}
              </div>
            </footer>
          </>
        )}

        {step === 3 && (
          <>
            <header className="modal-header">
              <div className="modal-header-main">
                <span className="done-icon-circle" aria-hidden="true">
                  <CheckCircle2 size={20} strokeWidth={2.1} />
                </span>
                <div className="modal-title-group">
                  <h2 id="onboard-title" className="modal-title">
                    {report && report.moved_count > 0
                      ? `${originName} organizado`
                      : "Archiva está listo"}
                  </h2>
                  <p className="modal-subtitle">
                    Paso 3 de 3 — Vigilancia activa en segundo plano
                  </p>
                </div>
              </div>
            </header>

            <div className="modal-body">
              <div className="onboard-done-summary">
                {report && report.moved_count > 0 ? (
                  <p>
                    Se movieron <strong>{report.moved_count}</strong>{" "}
                    {report.moved_count === 1 ? "archivo" : "archivos"}
                    {report.created_folders > 0
                      ? ` y se crearon ${report.created_folders} ${report.created_folders === 1 ? "carpeta nueva" : "carpetas nuevas"}`
                      : ""}
                    . Ningún archivo fue borrado y puedes revertir cualquier movimiento desde{" "}
                    <strong>Actividad</strong>.
                  </p>
                ) : skippedInitialMove ? (
                  <p>
                    Conservamos los archivos actuales de <strong>{originName}</strong> sin
                    moverlos. A partir de ahora, cada nueva descarga aparecerá en el aviso
                    flotante.
                  </p>
                ) : (
                  <p>
                    Tu carpeta <strong>{originName}</strong> ya está lista. Cada vez que termine una
                    descarga desde tu navegador aparecerá el aviso flotante para archivarlo o elegir
                    otra ruta.
                  </p>
                )}
              </div>
            </div>

            <footer className="modal-footer">
              <button
                type="button"
                className="btn btn-secondary"
                onClick={() => {
                  void onComplete().then(() => onTestPopup());
                }}
              >
                <Play size={13} strokeWidth={2} />
                Probar aviso flotante
              </button>
              <button
                type="button"
                className="btn btn-primary"
                onClick={() => void onComplete()}
              >
                Empezar a usar Archiva
              </button>
            </footer>
          </>
        )}
      </section>
    </div>
  );
}
