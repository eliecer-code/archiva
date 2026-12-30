import { useCallback, useEffect, useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";
import {
  Activity,
  Bell,
  CheckCircle2,
  Download,
  FolderCog,
  FolderOpen,
  FolderSync,
  Inbox,
  Play,
  Plus,
  RefreshCw,
  RotateCcw,
  Search,
  Settings,
  ShieldCheck,
  Sparkles,
  Trash2,
  X,
} from "lucide-react";
import {
  baseFolderName,
  CATEGORY_COLOR_OPTIONS,
  compactPath,
  formatBytes,
  formatTime,
  isTauriRuntime,
} from "../lib/format";
import type {
  AppConfig,
  AppSnapshot,
  CategoryRule,
  HistoryEntry,
  MainTab,
  OrganizeReport,
} from "../types";
import { CategoryBadge } from "./CategoryBadge";
import { RoutePill } from "./RoutePill";
import { useUpdater } from "../hooks/useUpdater";

interface Notice {
  tone: "success" | "error" | "info";
  text: string;
}

const COUNTDOWN_PRESETS = [3, 6, 10, 15];

function makeId(): string {
  return `rule-${Date.now()}-${Math.random().toString(36).slice(2, 7)}`;
}

export function MainWindow() {
  const [snapshot, setSnapshot] = useState<AppSnapshot | null>(null);
  const [activeTab, setActiveTab] = useState<MainTab>("activity");
  const [search, setSearch] = useState("");
  const [filterMode, setFilterMode] = useState<"all" | "auto" | "custom">("all");
  const [busyOrganize, setBusyOrganize] = useState(false);
  const [notice, setNotice] = useState<Notice | null>(null);

  // Rule creation state
  const [showComposer, setShowComposer] = useState(false);
  const [newFolderName, setNewFolderName] = useState("");
  const [newExtensions, setNewExtensions] = useState("");
  const [newColorToken, setNewColorToken] = useState("text");

  const loadSnapshot = useCallback(async () => {
    if (!isTauriRuntime()) return;
    try {
      const data = await invoke<AppSnapshot>("get_snapshot");
      setSnapshot(data);
    } catch (err) {
      setNotice({
        tone: "error",
        text: typeof err === "string" ? err : "No se pudo leer el estado de Archiva.",
      });
    }
  }, []);

  useEffect(() => {
    loadSnapshot();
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
  }, [loadSnapshot]);

  // Auto-dismiss transient success/info notices
  useEffect(() => {
    if (!notice || notice.tone === "error") return;
    const t = window.setTimeout(() => setNotice(null), 4800);
    return () => window.clearTimeout(t);
  }, [notice]);

  const config = snapshot?.config ?? null;
  const updater = useUpdater(Boolean(config?.auto_check_updates));
  const history = snapshot?.history ?? [];
  const pendingCount = snapshot?.pending_downloads.length ?? 0;
  const stats = snapshot?.stats ?? {
    total_organized: 0,
    organized_today: 0,
    folders_created: 0,
  };

  const filteredHistory = useMemo(() => {
    const q = search.trim().toLowerCase();
    return history.filter((entry) => {
      if (filterMode === "auto" && entry.was_custom_path) return false;
      if (filterMode === "custom" && !entry.was_custom_path) return false;
      if (!q) return true;
      return (
        entry.file_name.toLowerCase().includes(q) ||
        entry.folder_name.toLowerCase().includes(q) ||
        entry.extension.toLowerCase().includes(q)
      );
    });
  }, [history, search, filterMode]);

  const saveConfig = useCallback(
    async (next: AppConfig, successText?: string) => {
      try {
        const saved = await invoke<AppConfig>("update_config", { config: next });
        setSnapshot((prev) => (prev ? { ...prev, config: saved } : prev));
        if (successText) {
          setNotice({ tone: "success", text: successText });
        }
      } catch (err) {
        setNotice({
          tone: "error",
          text: typeof err === "string" ? err : "No se pudieron guardar los cambios.",
        });
      }
    },
    []
  );

  const handleToggleWatcher = async () => {
    if (!config) return;
    const nextEnabled = !config.watch_enabled;
    try {
      await invoke("toggle_watcher", { enabled: nextEnabled });
      setSnapshot((prev) =>
        prev ? { ...prev, config: { ...prev.config, watch_enabled: nextEnabled } } : prev
      );
    } catch (err) {
      setNotice({
        tone: "error",
        text: typeof err === "string" ? err : "No se pudo cambiar el estado de vigilancia.",
      });
    }
  };

  const handleOrganizeNow = async () => {
    if (busyOrganize) return;
    setBusyOrganize(true);
    try {
      const report = await invoke<OrganizeReport>("organize_all_now");
      if (report.moved_count === 0) {
        setNotice({
          tone: "info",
          text: "No hay archivos sueltos por organizar en la carpeta vigilada.",
        });
      } else {
        const extra =
          report.created_folders > 0
            ? ` (${report.created_folders} ${report.created_folders === 1 ? "carpeta creada" : "carpetas creadas"})`
            : "";
        setNotice({
          tone: "success",
          text: `Se organizaron ${report.moved_count} ${report.moved_count === 1 ? "archivo" : "archivos"}${extra}.`,
        });
      }
    } catch (err) {
      setNotice({
        tone: "error",
        text: typeof err === "string" ? err : "No se pudo organizar la carpeta.",
      });
    } finally {
      setBusyOrganize(false);
    }
  };

  const handleTestPopup = async () => {
    try {
      await invoke("trigger_test_popup");
    } catch (err) {
      setNotice({
        tone: "error",
        text: typeof err === "string" ? err : "No se pudo abrir la vista previa.",
      });
    }
  };

  const handleUndo = async (entry: HistoryEntry) => {
    try {
      await invoke("undo_history_entry", { historyId: entry.id });
      setNotice({
        tone: "success",
        text: `“${entry.file_name}” regresó a su ubicación original.`,
      });
    } catch (err) {
      setNotice({
        tone: "error",
        text: typeof err === "string" ? err : "No se pudo deshacer el movimiento.",
      });
    }
  };

  const handleReveal = async (entry: HistoryEntry) => {
    try {
      await invoke("reveal_file", { path: entry.undone ? entry.source_path : entry.dest_path });
    } catch (err) {
      setNotice({
        tone: "error",
        text: typeof err === "string" ? err : "No se pudo abrir la ubicación.",
      });
    }
  };

  const handleOpenWatchDir = async () => {
    if (!config) return;
    try {
      await invoke("open_folder", { path: config.watch_dir });
    } catch {
      // ignore
    }
  };

  const handlePickWatchDir = async () => {
    if (!config) return;
    try {
      const selected = await open({
        directory: true,
        multiple: false,
        title: "Elegir carpeta a vigilar",
        defaultPath: config.watch_dir,
      });
      if (typeof selected === "string" && selected.trim()) {
        await saveConfig(
          { ...config, watch_dir: selected },
          "Carpeta vigilada actualizada."
        );
      }
    } catch {
      setNotice({ tone: "error", text: "No se pudo abrir el selector de carpetas." });
    }
  };

  const handleAddRule = async (event: React.FormEvent) => {
    event.preventDefault();
    if (!config) return;

    const folder = newFolderName.trim();
    const parsedExts = newExtensions
      .split(/[\s,;]+/)
      .map((e) => e.trim().replace(/^\.+/, "").toLowerCase())
      .filter(Boolean);

    if (!folder || parsedExts.length === 0) {
      setNotice({
        tone: "error",
        text: "Indica un nombre de carpeta y al menos una extensión (por ejemplo: gcode, 3mf).",
      });
      return;
    }

    const newRule: CategoryRule = {
      id: makeId(),
      name: folder,
      folder_name: folder,
      extensions: Array.from(new Set(parsedExts)),
      enabled: true,
      color_token: newColorToken,
    };

    await saveConfig(
      { ...config, rules: [newRule, ...config.rules] },
      `Regla “${folder}” añadida.`
    );
    setNewFolderName("");
    setNewExtensions("");
    setNewColorToken("text");
    setShowComposer(false);
  };

  const handleToggleRule = async (ruleId: string) => {
    if (!config) return;
    const nextRules = config.rules.map((r) =>
      r.id === ruleId ? { ...r, enabled: !r.enabled } : r
    );
    await saveConfig({ ...config, rules: nextRules });
  };

  const handleDeleteRule = async (ruleId: string) => {
    if (!config) return;
    const target = config.rules.find((r) => r.id === ruleId);
    const nextRules = config.rules.filter((r) => r.id !== ruleId);
    await saveConfig(
      { ...config, rules: nextRules },
      target ? `Regla “${target.folder_name}” eliminada.` : undefined
    );
  };

  const pageMeta: Record<MainTab, { title: string; subtitle: string }> = {
    activity: {
      title: "Actividad",
      subtitle: config
        ? `Vigilando ${compactPath(config.watch_dir, 60)}`
        : "Cargando carpeta vigilada…",
    },
    rules: {
      title: "Reglas por tipo",
      subtitle:
        "Cada descarga se clasifica por extensión; las extensiones nuevas crean su propia carpeta automáticamente.",
    },
    settings: {
      title: "Preferencias",
      subtitle: "Controla la carpeta vigilada, el temporizador del aviso y el inicio en Windows.",
    },
  };

  const activeWatchOrigin = baseFolderName(config?.watch_dir ?? "");

  return (
    <div className="shell">
      <aside className="rail" aria-label="Navegación principal">
        <div className="rail-brand">
          <div className="brand-mark" aria-hidden="true">
            <FolderSync size={17} strokeWidth={1.9} />
          </div>
          <div className="brand-text">
            <span className="brand-name">Archiva</span>
            <span className="brand-sub">Organizador de descargas</span>
          </div>
        </div>

        <button
          type="button"
          className="status-pill"
          data-live={Boolean(config?.watch_enabled)}
          onClick={handleToggleWatcher}
          aria-pressed={Boolean(config?.watch_enabled)}
          title={config?.watch_enabled ? "Pausar vigilancia" : "Reanudar vigilancia"}
        >
          <span className="status-pill-label">
            <span>{config?.watch_enabled ? "Vigilando" : "En pausa"}</span>
          </span>
          <span className="status-track" aria-hidden="true">
            <span className="status-chip" />
          </span>
        </button>

        <nav className="rail-nav">
          <button
            type="button"
            className="nav-item"
            data-active={activeTab === "activity"}
            onClick={() => setActiveTab("activity")}
          >
            <span className="nav-item-left">
              <Activity size={16} strokeWidth={1.85} />
              <span>Actividad</span>
            </span>
            <span className="nav-count">{stats.total_organized}</span>
          </button>

          <button
            type="button"
            className="nav-item"
            data-active={activeTab === "rules"}
            onClick={() => setActiveTab("rules")}
          >
            <span className="nav-item-left">
              <FolderCog size={16} strokeWidth={1.85} />
              <span>Reglas por tipo</span>
            </span>
            <span className="nav-count">{config?.rules.length ?? 0}</span>
          </button>

          <button
            type="button"
            className="nav-item"
            data-active={activeTab === "settings"}
            onClick={() => setActiveTab("settings")}
          >
            <span className="nav-item-left">
              <Settings size={16} strokeWidth={1.85} />
              <span>Preferencias</span>
            </span>
          </button>
        </nav>

        <div className="rail-footer">
          <button
            type="button"
            className="rail-btn rail-btn-primary"
            onClick={handleOrganizeNow}
            disabled={busyOrganize || !config}
          >
            <Sparkles size={14} strokeWidth={1.85} />
            <span>{busyOrganize ? "Organizando…" : "Organizar ahora"}</span>
          </button>

          <button
            type="button"
            className="rail-btn rail-btn-ghost"
            onClick={handleTestPopup}
          >
            <Bell size={14} strokeWidth={1.85} />
            <span>Probar aviso</span>
          </button>

          <div className="rail-version-row">
            <span className="rail-version-label">v{updater.currentVersion}</span>
            {updater.status === "available" && updater.availableVersion && (
              <button
                type="button"
                className="rail-update-pill"
                onClick={() => setActiveTab("settings")}
                title={`Nueva versión v${updater.availableVersion} disponible`}
              >
                <Download size={11} strokeWidth={2.1} aria-hidden="true" />
                <span>v{updater.availableVersion}</span>
              </button>
            )}
          </div>
        </div>
      </aside>

      <main className="workspace">
        <header className="topbar">
          <div className="topbar-title-group">
            <h1 className="page-title">{pageMeta[activeTab].title}</h1>
            <p className="page-subtitle" title={activeTab === "activity" ? config?.watch_dir : undefined}>
              {pageMeta[activeTab].subtitle}
            </p>
          </div>
          <div className="topbar-actions">
            {activeTab === "activity" && (
              <button
                type="button"
                className="btn btn-secondary"
                onClick={handleOpenWatchDir}
                disabled={!config}
              >
                <FolderOpen size={14} strokeWidth={1.85} />
                Abrir Descargas
              </button>
            )}
            {activeTab === "rules" && (
              <button
                type="button"
                className="btn btn-primary"
                onClick={() => setShowComposer((v) => !v)}
              >
                <Plus size={14} strokeWidth={2} />
                Nueva regla
              </button>
            )}
          </div>
        </header>

        <div className="workspace-scroll">
          <div className="pane-stack">
            {notice && (
              <div className="notice-banner" data-tone={notice.tone} role="status">
                <span className="notice-banner-left">
                  <CheckCircle2 size={15} strokeWidth={2} />
                  <span>{notice.text}</span>
                </span>
                <button
                  type="button"
                  className="icon-btn"
                  onClick={() => setNotice(null)}
                  aria-label="Ocultar aviso"
                >
                  <X size={14} strokeWidth={2} />
                </button>
              </div>
            )}

            {activeTab === "activity" && (
              <>
                {pendingCount > 0 && (
                  <div className="pending-strip">
                    <span className="pending-strip-left">
                      <Bell size={15} strokeWidth={2} />
                      <span>
                        {pendingCount === 1
                          ? "1 descarga esperando en el aviso flotante."
                          : `${pendingCount} descargas esperando en el aviso flotante.`}
                      </span>
                    </span>
                  </div>
                )}

                <section className="kpi-strip" aria-label="Resumen de organización">
                  <div className="kpi-cell">
                    <span className="kpi-label">Archivos archivados</span>
                    <span className="kpi-value">{stats.total_organized}</span>
                    <span className="kpi-hint">Sin borrar ni sobrescribir</span>
                  </div>
                  <div className="kpi-cell">
                    <span className="kpi-label">Organizados hoy</span>
                    <span className="kpi-value">{stats.organized_today}</span>
                    <span className="kpi-hint">
                      Temporizador actual: {config?.countdown_seconds ?? 6} s
                    </span>
                  </div>
                  <div className="kpi-cell">
                    <span className="kpi-label">Carpetas creadas</span>
                    <span className="kpi-value">{stats.folders_created}</span>
                    <span className="kpi-hint">
                      {config?.auto_create_unknown_folder
                        ? "Creación dinámica activa"
                        : "Solo reglas existentes"}
                    </span>
                  </div>
                </section>

                <div className="toolbar">
                  <div className="search-box">
                    <Search size={14} strokeWidth={1.9} className="search-icon" aria-hidden="true" />
                    <input
                      type="search"
                      className="input"
                      placeholder="Buscar por archivo, extensión o carpeta…"
                      value={search}
                      onChange={(e) => setSearch(e.target.value)}
                    />
                  </div>
                  <div className="filter-pills" role="group" aria-label="Filtrar movimientos">
                    <button
                      type="button"
                      className="filter-pill"
                      data-active={filterMode === "all"}
                      onClick={() => setFilterMode("all")}
                    >
                      Todos
                    </button>
                    <button
                      type="button"
                      className="filter-pill"
                      data-active={filterMode === "auto"}
                      onClick={() => setFilterMode("auto")}
                    >
                      Automáticos
                    </button>
                    <button
                      type="button"
                      className="filter-pill"
                      data-active={filterMode === "custom"}
                      onClick={() => setFilterMode("custom")}
                    >
                      Personalizados
                    </button>
                  </div>
                </div>

                <section className="surface-panel" aria-label="Historial de archivos">
                  <div className="panel-head">
                    <span className="panel-head-title">Movimientos recientes</span>
                    <span className="panel-head-meta">{filteredHistory.length} registros</span>
                  </div>

                  {filteredHistory.length === 0 ? (
                    <div className="empty-state">
                      <div className="empty-icon" aria-hidden="true">
                        <Inbox size={20} strokeWidth={1.8} />
                      </div>
                      <h2 className="empty-title">
                        {history.length === 0
                          ? "Todo listo para detectar descargas"
                          : "Sin coincidencias con el filtro"}
                      </h2>
                      <p className="empty-desc">
                        {history.length === 0
                          ? "Cuando termine una descarga en Chrome, Edge, Brave o Firefox aparecerá el aviso flotante con la carpeta asignada y 6 segundos para cambiar la ruta."
                          : "Prueba otro término de búsqueda o vuelve a la vista Todos."}
                      </p>
                      {history.length === 0 && (
                        <div className="empty-actions">
                          <button
                            type="button"
                            className="btn btn-primary"
                            onClick={handleTestPopup}
                          >
                            <Play size={13} strokeWidth={2} />
                            Probar aviso
                          </button>
                          <button
                            type="button"
                            className="btn btn-secondary"
                            onClick={handleOrganizeNow}
                            disabled={busyOrganize}
                          >
                            Organizar Descargas existentes
                          </button>
                        </div>
                      )}
                    </div>
                  ) : (
                    <div>
                      {filteredHistory.map((entry) => (
                        <div
                          key={entry.id}
                          className="activity-row"
                          data-undone={entry.undone}
                        >
                          <div className="file-cell">
                            <CategoryBadge colorToken={entry.color_token} />
                            <div className="file-meta">
                              <span className="file-name" title={entry.file_name}>
                                {entry.file_name}
                              </span>
                              <span className="file-sub">
                                <span>{formatBytes(entry.size_bytes)}</span>
                                <span aria-hidden="true">·</span>
                                <span>{formatTime(entry.moved_at)}</span>
                              </span>
                            </div>
                          </div>

                          <div className="activity-route-col">
                            <RoutePill
                              origin={activeWatchOrigin}
                              destination={entry.folder_name}
                              isNewFolder={entry.created_folder}
                              isCustom={entry.was_custom_path}
                            />
                          </div>

                          <div className="row-actions">
                            <button
                              type="button"
                              className="btn btn-quiet btn-sm"
                              onClick={() => handleReveal(entry)}
                              title="Mostrar en el Explorador"
                            >
                              <FolderOpen size={13} strokeWidth={1.85} />
                              Abrir
                            </button>
                            {entry.undone ? (
                              <span className="undone-tag">Deshecho</span>
                            ) : (
                              <button
                                type="button"
                                className="btn btn-secondary btn-sm"
                                onClick={() => handleUndo(entry)}
                                title="Devolver archivo a su origen"
                              >
                                <RotateCcw size={12} strokeWidth={1.9} />
                                Deshacer
                              </button>
                            )}
                          </div>
                        </div>
                      ))}
                    </div>
                  )}
                </section>
              </>
            )}

            {activeTab === "rules" && config && (
              <section className="surface-panel" aria-label="Reglas de clasificación">
                <div className="panel-head">
                  <span className="panel-head-title">Carpetas por extensión</span>
                  <span className="panel-head-meta">
                    {config.rules.filter((r) => r.enabled).length} activas de {config.rules.length}
                  </span>
                </div>

                {showComposer && (
                  <form className="inline-composer" onSubmit={handleAddRule}>
                    <div className="field-group">
                      <label htmlFor="rule-folder" className="field-label">
                        Nombre de carpeta
                      </label>
                      <input
                        id="rule-folder"
                        type="text"
                        className="input"
                        placeholder="Ej. Impresión 3D"
                        value={newFolderName}
                        onChange={(e) => setNewFolderName(e.target.value)}
                        autoFocus
                      />
                    </div>
                    <div className="field-group">
                      <label htmlFor="rule-exts" className="field-label">
                        Extensiones (separadas por coma)
                      </label>
                      <input
                        id="rule-exts"
                        type="text"
                        className="input"
                        placeholder="stl, 3mf, gcode"
                        value={newExtensions}
                        onChange={(e) => setNewExtensions(e.target.value)}
                      />
                    </div>
                    <div className="field-group">
                      <label htmlFor="rule-color" className="field-label">
                        Identificador
                      </label>
                      <select
                        id="rule-color"
                        className="select-input"
                        value={newColorToken}
                        onChange={(e) => setNewColorToken(e.target.value)}
                      >
                        {CATEGORY_COLOR_OPTIONS.map((opt) => (
                          <option key={opt.token} value={opt.token}>
                            {opt.label}
                          </option>
                        ))}
                      </select>
                    </div>
                    <div className="row-actions">
                      <button type="submit" className="btn btn-primary">
                        Añadir
                      </button>
                      <button
                        type="button"
                        className="btn btn-quiet"
                        onClick={() => setShowComposer(false)}
                      >
                        Cancelar
                      </button>
                    </div>
                  </form>
                )}

                {config.rules.map((rule) => (
                  <div
                    key={rule.id}
                    className="rules-row"
                    data-enabled={rule.enabled}
                    data-cat={rule.color_token}
                  >
                    <span className="color-dot" aria-hidden="true" />
                    <div className="rule-info">
                      <span className="rule-folder">{rule.folder_name}</span>
                      <span className="rule-sub">
                        {rule.extensions.length}{" "}
                        {rule.extensions.length === 1 ? "extensión" : "extensiones"}
                      </span>
                    </div>
                    <div className="ext-list rules-ext-col">
                      {rule.extensions.map((ext) => (
                        <span key={ext} className="ext-chip">
                          .{ext}
                        </span>
                      ))}
                    </div>
                    <div className="row-actions">
                      <button
                        type="button"
                        className="switch"
                        role="switch"
                        aria-checked={rule.enabled}
                        aria-label={`Activar regla ${rule.folder_name}`}
                        data-checked={rule.enabled}
                        onClick={() => handleToggleRule(rule.id)}
                      >
                        <span className="switch-thumb" />
                      </button>
                      <button
                        type="button"
                        className="btn btn-danger-quiet btn-sm"
                        onClick={() => handleDeleteRule(rule.id)}
                        title={`Quitar regla ${rule.folder_name}`}
                        aria-label={`Quitar regla ${rule.folder_name}`}
                      >
                        <Trash2 size={14} strokeWidth={1.8} />
                      </button>
                    </div>
                  </div>
                ))}

                <div className="setting-row">
                  <div className="setting-copy">
                    <span className="setting-title">Crear carpeta para tipos nuevos</span>
                    <span className="setting-desc">
                      Si descargas una extensión sin regla (por ejemplo, .gcode), Archiva creará
                      automáticamente la carpeta “Archivos GCODE”.
                    </span>
                  </div>
                  <button
                    type="button"
                    className="switch"
                    role="switch"
                    aria-checked={config.auto_create_unknown_folder}
                    data-checked={config.auto_create_unknown_folder}
                    onClick={() =>
                      saveConfig({
                        ...config,
                        auto_create_unknown_folder: !config.auto_create_unknown_folder,
                      })
                    }
                  >
                    <span className="switch-thumb" />
                  </button>
                </div>
              </section>
            )}

            {activeTab === "settings" && config && (
              <>
                <section className="surface-panel" aria-label="Configuración general">
                  <div className="setting-row">
                    <div className="setting-copy">
                      <span className="setting-title">Carpeta vigilada</span>
                      <span className="setting-desc">
                        Directorio donde Archiva detecta las descargas completadas de cualquier
                        navegador.
                      </span>
                      <span className="setting-path">{config.watch_dir}</span>
                    </div>
                    <button type="button" className="btn btn-secondary" onClick={handlePickWatchDir}>
                      Cambiar…
                    </button>
                  </div>

                  <div className="setting-row">
                    <div className="setting-copy">
                      <span className="setting-title">Cuenta regresiva del aviso</span>
                      <span className="setting-desc">
                        Segundos antes de archivar automáticamente. Al pasar el cursor encima se
                        pausa al instante.
                      </span>
                    </div>
                    <div className="segmented" role="group" aria-label="Segundos de cuenta regresiva">
                      {COUNTDOWN_PRESETS.map((secs) => (
                        <button
                          key={secs}
                          type="button"
                          className="segmented-btn"
                          data-active={config.countdown_seconds === secs}
                          onClick={() => saveConfig({ ...config, countdown_seconds: secs })}
                        >
                          {secs} s
                        </button>
                      ))}
                    </div>
                  </div>

                  <div className="setting-row">
                    <div className="setting-copy">
                      <span className="setting-title">Iniciar con Windows</span>
                      <span className="setting-desc">
                        Arranca Archiva silenciosamente en la bandeja del sistema al encender el
                        equipo.
                      </span>
                    </div>
                    <button
                      type="button"
                      className="switch"
                      role="switch"
                      aria-checked={config.autostart_enabled}
                      data-checked={config.autostart_enabled}
                      onClick={() =>
                        saveConfig({
                          ...config,
                          autostart_enabled: !config.autostart_enabled,
                        })
                      }
                    >
                      <span className="switch-thumb" />
                    </button>
                  </div>

                  <div className="setting-row">
                    <div className="setting-copy">
                      <span className="setting-title">Mantener en la bandeja al cerrar</span>
                      <span className="setting-desc">
                        Al cerrar esta ventana, Archiva seguirá vigilando tus descargas desde el
                        icono junto al reloj.
                      </span>
                    </div>
                    <button
                      type="button"
                      className="switch"
                      role="switch"
                      aria-checked={config.minimize_to_tray}
                      data-checked={config.minimize_to_tray}
                      onClick={() =>
                        saveConfig({
                          ...config,
                          minimize_to_tray: !config.minimize_to_tray,
                        })
                      }
                    >
                      <span className="switch-thumb" />
                    </button>
                  </div>
                </section>

                <section className="surface-panel" aria-label="Actualizaciones de Archiva">
                  <div className="panel-head">
                    <span className="panel-head-title">Actualizaciones</span>
                    <span className="panel-head-meta">Archiva v{updater.currentVersion}</span>
                  </div>

                  <div className="setting-row">
                    <div className="setting-copy">
                      <span className="setting-title">
                        {updater.status === "available" && updater.availableVersion
                          ? `Nueva versión v${updater.availableVersion} disponible`
                          : updater.status === "downloading"
                            ? "Descargando actualización…"
                            : updater.status === "installing"
                              ? "Instalando y reiniciando…"
                              : updater.status === "up-to-date"
                                ? "Tienes la última versión"
                                : updater.status === "error"
                                  ? "No se pudo verificar"
                                  : "Actualizaciones automáticas"}
                      </span>
                      <span className="setting-desc">
                        {updater.status === "error" && updater.errorMessage
                          ? updater.errorMessage
                          : updater.status === "available" && updater.releaseNotes
                            ? updater.releaseNotes
                            : updater.status === "downloading"
                              ? `${Math.round(updater.progress * 100)} % completado. Archiva se reiniciará al finalizar.`
                              : updater.status === "up-to-date"
                                ? `Archiva v${updater.currentVersion} está al día con GitHub Releases.`
                                : "Se descarga firmada desde GitHub Releases y se instala sin permisos de administrador."}
                      </span>
                      {updater.status === "downloading" && (
                        <div className="update-progress-track" aria-hidden="true">
                          <div
                            className="update-progress-fill"
                            style={{ transform: `scaleX(${updater.progress.toFixed(4)})` }}
                          />
                        </div>
                      )}
                    </div>

                    {updater.status === "available" ? (
                      <button
                        type="button"
                        className="btn btn-primary"
                        onClick={() => void updater.installUpdate()}
                      >
                        <Download size={14} strokeWidth={1.85} />
                        Actualizar y reiniciar
                      </button>
                    ) : (
                      <button
                        type="button"
                        className="btn btn-secondary"
                        onClick={() => void updater.checkForUpdates(false)}
                        disabled={
                          updater.status === "checking" ||
                          updater.status === "downloading" ||
                          updater.status === "installing"
                        }
                      >
                        <RefreshCw size={14} strokeWidth={1.85} />
                        {updater.status === "checking" ? "Buscando…" : "Buscar ahora"}
                      </button>
                    )}
                  </div>

                  <div className="setting-row">
                    <div className="setting-copy">
                      <span className="setting-title">Buscar actualizaciones al iniciar</span>
                      <span className="setting-desc">
                        Revisa silenciosamente si hay una nueva versión publicada unos segundos
                        después de abrir Archiva.
                      </span>
                    </div>
                    <button
                      type="button"
                      className="switch"
                      role="switch"
                      aria-checked={config.auto_check_updates}
                      data-checked={config.auto_check_updates}
                      onClick={() =>
                        saveConfig({
                          ...config,
                          auto_check_updates: !config.auto_check_updates,
                        })
                      }
                    >
                      <span className="switch-thumb" />
                    </button>
                  </div>
                </section>

                <div className="safety-note">
                  <ShieldCheck size={19} strokeWidth={1.9} />
                  <div>
                    <p className="safety-title">Garantía de cero borrado y cero sobrescritura</p>
                    <p className="safety-desc">
                      Archiva ignora descargas incompletas (.crdownload, .part, .tmp) y espera a
                      que el navegador libere el archivo. Si ya existe un archivo con el mismo
                      nombre en el destino, lo renombra como “nombre (1).ext”.
                    </p>
                  </div>
                </div>
              </>
            )}
          </div>
        </div>
      </main>
    </div>
  );
}
