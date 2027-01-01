import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";
import {
  Activity,
  Bell,
  BellOff,
  CheckCircle2,
  Download,
  ExternalLink,
  Eye,
  FolderCog,
  FolderOpen,
  Inbox,
  Moon,
  Plus,
  RefreshCw,
  RotateCcw,
  Search,
  Settings,
  ShieldCheck,
  Sun,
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
import {
  applyTheme,
  getStoredTheme,
  normalizeTheme,
  toggleThemeWithWave,
} from "../lib/theme";
import type {
  AppConfig,
  AppSnapshot,
  AppTheme,
  CategoryRule,
  DownloadTaskSnapshot,
  HistoryEntry,
  MainTab,
  OrganizeReport,
  OrganizedFileHit,
  PreviewTarget,
  BrowserIntegrationStatus,
} from "../types";
import { CategoryBadge } from "./CategoryBadge";
import { FilePreviewModal } from "./FilePreviewModal";
import { RoutePill } from "./RoutePill";
import { DownloadsView } from "./DownloadsView";
import { SearchView } from "./SearchView";
import { QuickSearch } from "./QuickSearch";
import { UpdateDialog } from "./UpdateDialog";
import { OnboardingFlow } from "./OnboardingFlow";
import { useUpdater } from "../hooks/useUpdater";

interface Notice {
  tone: "success" | "error" | "info";
  text: string;
}

const COUNTDOWN_PRESETS = [3, 6, 10, 15];
const SEGMENT_PRESETS = [4, 8, 12, 16];

function parseCommaList(input: string): string[] {
  return Array.from(
    new Set(
      input
        .split(/[\s,;]+/)
        .map((item) => item.trim().toLowerCase())
        .filter(Boolean)
    )
  );
}

function makeId(): string {
  return `rule-${Date.now()}-${Math.random().toString(36).slice(2, 7)}`;
}

export function MainWindow() {
  const [snapshot, setSnapshot] = useState<AppSnapshot | null>(null);
  const [theme, setTheme] = useState<AppTheme>(getStoredTheme);
  const [activeTab, setActiveTab] = useState<MainTab>("activity");
  const [search, setSearch] = useState("");
  const [filterMode, setFilterMode] = useState<"all" | "auto" | "custom">("all");
  const [busyOrganize, setBusyOrganize] = useState(false);
  const [notice, setNotice] = useState<Notice | null>(null);

  // Rule creation state
  const [showComposer, setShowComposer] = useState(false);
  const [newFolderName, setNewFolderName] = useState("");
  const [newExtensions, setNewExtensions] = useState("");
  const [newDomains, setNewDomains] = useState("");
  const [newKeywords, setNewKeywords] = useState("");
  const [newSubfolderMonth, setNewSubfolderMonth] = useState(false);
  const [newColorToken, setNewColorToken] = useState("text");

  // Quick search state (instant open/close)
  const [quickSearchOpen, setQuickSearchOpen] = useState(false);
  const [activityPreview, setActivityPreview] = useState<{
    items: PreviewTarget[];
    index: number;
  } | null>(null);

  // Update dialog & first-run onboarding state
  const [snoozedVersion, setSnoozedVersion] = useState<string | null>(null);
  const [forceUpdateDialog, setForceUpdateDialog] = useState(false);
  const [manualOnboardingOpen, setManualOnboardingOpen] = useState(false);

  // Organized-folder disk search state (Actividad bar)
  const [folderHits, setFolderHits] = useState<OrganizedFileHit[]>([]);
  const [searchingFolders, setSearchingFolders] = useState(false);
  const folderSearchReqRef = useRef(0);

  // Browser native messaging status (IDM-style interception)
  const [browserStatus, setBrowserStatus] = useState<BrowserIntegrationStatus | null>(null);
  const [registeringHost, setRegisteringHost] = useState(false);

  const loadSnapshot = useCallback(async () => {
    if (!isTauriRuntime()) return;
    try {
      const data = await invoke<AppSnapshot>("get_snapshot");
      if (data.config.theme) {
        const next = normalizeTheme(data.config.theme);
        applyTheme(next);
        setTheme(next);
      }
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

    let unlistenState: (() => void) | undefined;
    let unlistenDownloadsList: (() => void) | undefined;
    let unlistenDownloads: (() => void) | undefined;
    let unlistenRules: (() => void) | undefined;
    let unlistenTheme: (() => void) | undefined;
    listen<AppSnapshot>("archiva:state-updated", (event) => {
      if (event.payload.config.theme) {
        const next = normalizeTheme(event.payload.config.theme);
        applyTheme(next);
        setTheme(next);
      }
      setSnapshot(event.payload);
    }).then((fn) => {
      unlistenState = fn;
    });
    listen<DownloadTaskSnapshot[]>("archiva:downloads-updated", (event) => {
      setSnapshot((prev) => (prev ? { ...prev, downloads: event.payload } : prev));
    }).then((fn) => {
      unlistenDownloadsList = fn;
    });
    listen("archiva:focus-downloads", () => {
      setActiveTab("downloads");
    }).then((fn) => {
      unlistenDownloads = fn;
    });
    listen("archiva:focus-rules", () => {
      setActiveTab("rules");
    }).then((fn) => {
      unlistenRules = fn;
    });
    listen<AppTheme>("archiva:theme-changed", (event) => {
      const next = normalizeTheme(event.payload);
      applyTheme(next);
      setTheme(next);
    }).then((fn) => {
      unlistenTheme = fn;
    });

    invoke<BrowserIntegrationStatus>("get_browser_integration_status")
      .then((st) => setBrowserStatus(st))
      .catch(() => {});

    return () => {
      unlistenState?.();
      unlistenDownloadsList?.();
      unlistenDownloads?.();
      unlistenRules?.();
      unlistenTheme?.();
    };
  }, [loadSnapshot]);

  // Local Ctrl+K shortcut for instant quick search
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "k") {
        event.preventDefault();
        setQuickSearchOpen((prev) => !prev);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);

  // Auto-dismiss transient success/info notices
  useEffect(() => {
    if (!notice || notice.tone === "error") return;
    const t = window.setTimeout(() => setNotice(null), 4800);
    return () => window.clearTimeout(t);
  }, [notice]);

  // Search real organized folders when user types in Actividad search bar
  useEffect(() => {
    const q = search.trim();
    if (!q || !isTauriRuntime()) {
      setFolderHits([]);
      setSearchingFolders(false);
      return;
    }

    const reqId = ++folderSearchReqRef.current;
    setSearchingFolders(true);
    const timer = window.setTimeout(() => {
      invoke<OrganizedFileHit[]>("search_organized_files", { query: q, limit: 40 })
        .then((hits) => {
          if (folderSearchReqRef.current === reqId) {
            setFolderHits(hits);
            setSearchingFolders(false);
          }
        })
        .catch(() => {
          if (folderSearchReqRef.current === reqId) {
            setFolderHits([]);
            setSearchingFolders(false);
          }
        });
    }, 75);

    return () => window.clearTimeout(timer);
  }, [search]);

  const config = snapshot?.config ?? null;
  const updater = useUpdater(Boolean(config?.auto_check_updates));
  const history = snapshot?.history ?? [];
  const downloads = snapshot?.downloads ?? [];
  const activeDownloadsCount = downloads.filter(
    (d) =>
      d.status === "downloading" ||
      d.status === "probing" ||
      d.status === "queued" ||
      d.status === "assembling"
  ).length;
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

  const folderPreviewItems = useMemo<PreviewTarget[]>(
    () =>
      folderHits.map((h) => ({
        path: h.full_path,
        fileName: h.file_name,
        isDir: false,
      })),
    [folderHits]
  );

  const historyPreviewItems = useMemo<PreviewTarget[]>(
    () =>
      filteredHistory.map((e) => ({
        path: e.undone ? e.source_path : e.dest_path,
        fileName: e.file_name,
        isDir: false,
      })),
    [filteredHistory]
  );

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

  const handleToggleTheme = useCallback(
    async (triggerEl?: HTMLElement | null) => {
      const next: AppTheme = theme === "dark" ? "light" : "dark";
      toggleThemeWithWave(next, triggerEl ?? null, () => {
        setTheme(next);
        setSnapshot((prev) =>
          prev ? { ...prev, config: { ...prev.config, theme: next } } : prev
        );
      });
      if (isTauriRuntime()) {
        try {
          await invoke<string>("set_theme", { theme: next });
        } catch (err) {
          setNotice({
            tone: "error",
            text: typeof err === "string" ? err : "No se pudo guardar el tema.",
          });
        }
      }
    },
    [theme]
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

  const handleToggleSilent = async () => {
    if (!config) return;
    const nextSilent = !config.silent_mode;
    try {
      await invoke("toggle_silent_mode", { enabled: nextSilent });
      setSnapshot((prev) =>
        prev ? { ...prev, config: { ...prev.config, silent_mode: nextSilent } } : prev
      );
      setNotice({
        tone: "info",
        text: nextSilent
          ? "Modo silencioso activo: las descargas se archivarán sin mostrar el aviso."
          : "Modo silencioso desactivado: volverá a aparecer el aviso flotante.",
      });
    } catch (err) {
      setNotice({
        tone: "error",
        text: typeof err === "string" ? err : "No se pudo cambiar el modo silencioso.",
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

  const handleOpenDiskFile = async (path: string) => {
    try {
      await invoke("open_file_default", { path });
    } catch (err) {
      setNotice({
        tone: "error",
        text: typeof err === "string" ? err : "No se pudo abrir el archivo.",
      });
    }
  };

  const handleRevealDiskFile = async (path: string) => {
    try {
      await invoke("reveal_file", { path });
    } catch (err) {
      setNotice({
        tone: "error",
        text: typeof err === "string" ? err : "No se pudo abrir la carpeta.",
      });
    }
  };

  const handleRegisterHost = async () => {
    setRegisteringHost(true);
    try {
      const st = await invoke<BrowserIntegrationStatus>("register_browser_integration");
      setBrowserStatus(st);
      setNotice({
        tone: "success",
        text: "Puente nativo registrado para Chrome, Edge y Brave.",
      });
    } catch (err) {
      setNotice({
        tone: "error",
        text: typeof err === "string" ? err : "No se pudo registrar el puente nativo.",
      });
    } finally {
      setRegisteringHost(false);
    }
  };

  const handleOpenExtensionFolder = async () => {
    try {
      await invoke("open_extension_folder");
    } catch (err) {
      setNotice({
        tone: "error",
        text: typeof err === "string" ? err : "No se encontró la carpeta de la extensión.",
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
    const parsedDomains = parseCommaList(newDomains).map((d) => d.replace(/^www\./, ""));
    const parsedKeywords = parseCommaList(newKeywords);

    if (!folder || (parsedExts.length === 0 && parsedDomains.length === 0 && parsedKeywords.length === 0)) {
      setNotice({
        tone: "error",
        text: "Indica un nombre de carpeta y al menos una extensión, dominio o palabra clave.",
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
      subfolder_by_month: newSubfolderMonth,
      domains: parsedDomains,
      keywords: parsedKeywords,
    };

    await saveConfig(
      { ...config, rules: [newRule, ...config.rules] },
      `Regla “${folder}” añadida.`
    );
    setNewFolderName("");
    setNewExtensions("");
    setNewDomains("");
    setNewKeywords("");
    setNewSubfolderMonth(false);
    setNewColorToken("text");
    setShowComposer(false);
  };

  const handleToggleRuleMonth = async (ruleId: string) => {
    if (!config) return;
    const nextRules = config.rules.map((r) =>
      r.id === ruleId ? { ...r, subfolder_by_month: !r.subfolder_by_month } : r
    );
    await saveConfig({ ...config, rules: nextRules });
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

  const handleCompleteOnboarding = useCallback(async () => {
    setManualOnboardingOpen(false);
    try {
      await invoke("complete_onboarding");
      setSnapshot((prev) =>
        prev ? { ...prev, config: { ...prev.config, onboarding_completed: true } } : prev
      );
    } catch {
      // keep UI usable
    }
  }, []);

  const showUpdateDialog =
    Boolean(updater.availableVersion) &&
    (forceUpdateDialog ||
      ((updater.status === "available" ||
        updater.status === "downloading" ||
        updater.status === "installing") &&
        snoozedVersion !== updater.availableVersion));

  const showOnboarding =
    Boolean(config) && (manualOnboardingOpen || !config!.onboarding_completed);

  const pageMeta: Record<MainTab, { title: string; subtitle: string }> = {
    activity: {
      title: "Actividad",
      subtitle: config
        ? `Vigilando ${compactPath(config.watch_dir, 60)}`
        : "Cargando carpeta vigilada…",
    },
    search: {
      title: "Buscador rápido",
      subtitle:
        "Busca al instante en todo el PC, discos individuales (C:, D:) o carpetas con índice persistente en Rust.",
    },
    downloads: {
      title: "Descargas aceleradas",
      subtitle:
        "Descargas HTTP multi-conexión con pausa, reanudación real y guardado directo en su carpeta.",
    },
    rules: {
      title: "Reglas por tipo",
      subtitle:
        "Prioridad automática: sitio de origen (Zone.Identifier) → palabras clave → extensión → carpeta dinámica.",
    },
    settings: {
      title: "Preferencias",
      subtitle: "Controla la carpeta vigilada, el acelerador, las actualizaciones y el inicio en Windows.",
    },
  };

  const activeWatchOrigin = baseFolderName(config?.watch_dir ?? "");

  return (
    <div className="shell">
      <aside className="rail" aria-label="Navegación principal">
        <div className="rail-brand">
          <div className="brand-mark" aria-hidden="true">
            <svg
              className="brand-svg"
              width="24"
              height="24"
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              strokeWidth="1.85"
              strokeLinecap="round"
              strokeLinejoin="round"
            >
              <path d="M3 8.2V6.5a2 2 0 0 1 2-2h4.2l2 2.2H19a2 2 0 0 1 2 2V17.5a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z" />
              <path d="M12 10.2v5.3" />
              <path d="m9.6 13.3 2.4 2.4 2.4-2.4" />
            </svg>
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

        <button
          type="button"
          className="rail-silent-btn"
          data-active={Boolean(config?.silent_mode)}
          onClick={handleToggleSilent}
          aria-pressed={Boolean(config?.silent_mode)}
          title="Archivar automáticamente sin mostrar el aviso flotante"
        >
          {config?.silent_mode ? (
            <BellOff size={13} strokeWidth={1.9} className="mi-bell" aria-hidden="true" />
          ) : (
            <Bell size={13} strokeWidth={1.9} className="mi-bell" aria-hidden="true" />
          )}
          <span>{config?.silent_mode ? "Modo silencioso activo" : "Modo silencioso"}</span>
        </button>

        <nav className="rail-nav">
          <button
            type="button"
            className="nav-item"
            data-active={activeTab === "activity"}
            onClick={() => setActiveTab("activity")}
          >
            <span className="nav-item-left">
              <Activity size={16} strokeWidth={1.85} className="mi-activity" />
              <span>Actividad</span>
            </span>
            <span className="nav-count">{stats.total_organized}</span>
          </button>

          <button
            type="button"
            className="nav-item"
            data-active={activeTab === "search"}
            onClick={() => setActiveTab("search")}
          >
            <span className="nav-item-left">
              <Search size={16} strokeWidth={1.85} className="mi-search" />
              <span>Buscador</span>
            </span>
            {(config?.search_roots.length ?? 0) > 0 && (
              <span className="nav-count">{(config?.search_roots.length ?? 0) + 1}</span>
            )}
          </button>

          <button
            type="button"
            className="nav-item"
            data-active={activeTab === "downloads"}
            onClick={() => setActiveTab("downloads")}
          >
            <span className="nav-item-left">
              <Download size={16} strokeWidth={1.85} className="mi-download" />
              <span>Descargas</span>
            </span>
            {activeDownloadsCount > 0 && (
              <span className="nav-count nav-count-live">{activeDownloadsCount}</span>
            )}
          </button>

          <button
            type="button"
            className="nav-item"
            data-active={activeTab === "rules"}
            onClick={() => setActiveTab("rules")}
          >
            <span className="nav-item-left">
              <FolderCog size={16} strokeWidth={1.85} className="mi-folder" />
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
              <Settings size={16} strokeWidth={1.85} className="mi-gear" />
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
            <span>{busyOrganize ? "Organizando…" : "Organizar ahora"}</span>
          </button>

          <button
            type="button"
            className="rail-btn rail-btn-ghost"
            onClick={handleTestPopup}
          >
            <span>Probar aviso</span>
          </button>

          <div className="rail-version-row">
            <span className="rail-version-label">v{updater.currentVersion}</span>
            {updater.status === "available" && updater.availableVersion && (
              <button
                type="button"
                className="rail-update-pill"
                onClick={() => {
                  setSnoozedVersion(null);
                  setForceUpdateDialog(true);
                }}
                title={`Nueva versión v${updater.availableVersion} disponible — ver novedades`}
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
            <button
              type="button"
              className="icon-btn theme-toggle-btn"
              onClick={(e) => void handleToggleTheme(e.currentTarget)}
              aria-pressed={theme === "dark"}
              title={theme === "dark" ? "Cambiar a modo claro" : "Cambiar a modo oscuro"}
              aria-label={theme === "dark" ? "Cambiar a modo claro" : "Cambiar a modo oscuro"}
            >
              {theme === "dark" ? (
                <Sun size={15} strokeWidth={1.85} className="mi-theme" />
              ) : (
                <Moon size={15} strokeWidth={1.85} className="mi-theme" />
              )}
            </button>
            <button
              type="button"
              className="btn btn-quiet"
              onClick={() => setQuickSearchOpen(true)}
              title="Búsqueda rápida (Ctrl+K)"
            >
              <Search size={14} strokeWidth={1.85} className="mi-search" />
              <span>Buscar</span>
              <span className="kbd">Ctrl+K</span>
            </button>
            {activeTab === "activity" && (
              <button
                type="button"
                className="btn btn-secondary"
                onClick={handleOpenWatchDir}
                disabled={!config}
              >
                <FolderOpen size={14} strokeWidth={1.85} className="mi-folder" />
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
                      placeholder="Buscar en carpetas organizadas y actividad…"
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

                {search.trim().length > 0 && (
                  <section className="surface-panel" aria-label="Archivos en carpetas organizadas">
                    <div className="panel-head">
                      <span className="panel-head-title">En tus carpetas organizadas</span>
                      <span className="panel-head-meta">
                        {searchingFolders
                          ? "Buscando…"
                          : `${folderHits.length} ${folderHits.length === 1 ? "archivo" : "archivos"}`}
                      </span>
                    </div>

                    {!searchingFolders && folderHits.length === 0 ? (
                      <div className="empty-state">
                        <p className="empty-desc">
                          No se encontraron archivos con “{search.trim()}” dentro de tus carpetas
                          organizadas.
                        </p>
                      </div>
                    ) : (
                      <div>
                        {folderHits.map((hit, hitIdx) => (
                          <div key={hit.full_path} className="activity-row">
                            <div className="file-cell">
                              <CategoryBadge colorToken={hit.color_token} />
                              <div className="file-meta">
                                <span className="file-name" title={hit.full_path}>
                                  {hit.file_name}
                                </span>
                                <span className="file-sub">
                                  <span>{formatBytes(hit.size_bytes)}</span>
                                  <span aria-hidden="true">·</span>
                                  <span>{formatTime(hit.modified_at)}</span>
                                </span>
                              </div>
                            </div>

                            <div className="activity-route-col">
                              <RoutePill
                                origin={activeWatchOrigin}
                                destination={hit.relative_folder}
                              />
                            </div>

                            <div className="row-actions">
                              <button
                                type="button"
                                className="icon-btn"
                                onClick={() =>
                                  setActivityPreview({ items: folderPreviewItems, index: hitIdx })
                                }
                                title="Vista previa rápida"
                                aria-label="Vista previa rápida"
                              >
                                <Eye size={13} strokeWidth={1.85} className="mi-eye" />
                              </button>
                              <button
                                type="button"
                                className="btn btn-quiet btn-sm"
                                onClick={() => void handleRevealDiskFile(hit.full_path)}
                                title="Mostrar en el Explorador"
                              >
                                <FolderOpen size={13} strokeWidth={1.85} className="mi-folder" />
                                Carpeta
                              </button>
                              <button
                                type="button"
                                className="btn btn-secondary btn-sm"
                                onClick={() => void handleOpenDiskFile(hit.full_path)}
                                title="Abrir archivo"
                              >
                                <ExternalLink size={12} strokeWidth={1.9} className="mi-external" />
                                Abrir
                              </button>
                            </div>
                          </div>
                        ))}
                      </div>
                    )}
                  </section>
                )}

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
                      {filteredHistory.map((entry, entryIdx) => (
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
                              className="icon-btn"
                              onClick={() =>
                                setActivityPreview({ items: historyPreviewItems, index: entryIdx })
                              }
                              title="Vista previa rápida"
                              aria-label="Vista previa rápida"
                            >
                              <Eye size={13} strokeWidth={1.85} className="mi-eye" />
                            </button>
                            <button
                              type="button"
                              className="btn btn-quiet btn-sm"
                              onClick={() => handleReveal(entry)}
                              title="Mostrar en el Explorador"
                            >
                              <FolderOpen size={13} strokeWidth={1.85} className="mi-folder" />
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
                                <RotateCcw size={12} strokeWidth={1.9} className="mi-undo" />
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

            {activeTab === "search" && (
              <SearchView
                config={config}
                onSaveSearchRoots={async (roots) => {
                  if (!config) return;
                  await saveConfig({ ...config, search_roots: roots });
                }}
                onNotice={(tone, text) => setNotice({ tone, text })}
              />
            )}

            {activeTab === "downloads" && config && (
              <DownloadsView
                downloads={downloads}
                defaultSegments={config.download_segments}
                watchDir={config.watch_dir}
                onNotify={(tone, text) => setNotice({ tone, text })}
                onOpenBrowserSettings={() => setActiveTab("settings")}
              />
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
                  <form className="inline-composer-v2" onSubmit={handleAddRule}>
                    <div className="inline-composer-grid">
                      <div className="field-group">
                        <label htmlFor="rule-folder" className="field-label">
                          Nombre de carpeta
                        </label>
                        <input
                          id="rule-folder"
                          type="text"
                          className="input"
                          placeholder="Ej. Comprobantes"
                          value={newFolderName}
                          onChange={(e) => setNewFolderName(e.target.value)}
                          autoFocus
                        />
                      </div>
                      <div className="field-group">
                        <label htmlFor="rule-exts" className="field-label">
                          Extensiones (opcional)
                        </label>
                        <input
                          id="rule-exts"
                          type="text"
                          className="input"
                          placeholder="pdf, xlsx"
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
                    </div>

                    <div className="inline-composer-grid">
                      <div className="field-group">
                        <label htmlFor="rule-domains" className="field-label">
                          Dominios de origen (opcional)
                        </label>
                        <input
                          id="rule-domains"
                          type="text"
                          className="input"
                          placeholder="figma.com, whatsapp.com"
                          value={newDomains}
                          onChange={(e) => setNewDomains(e.target.value)}
                        />
                      </div>
                      <div className="field-group">
                        <label htmlFor="rule-keywords" className="field-label">
                          Palabras clave en nombre (opcional)
                        </label>
                        <input
                          id="rule-keywords"
                          type="text"
                          className="input"
                          placeholder="factura, contrato"
                          value={newKeywords}
                          onChange={(e) => setNewKeywords(e.target.value)}
                        />
                      </div>
                      <div className="row-actions inline-composer-actions">
                        <label className="check-label">
                          <input
                            type="checkbox"
                            checked={newSubfolderMonth}
                            onChange={(e) => setNewSubfolderMonth(e.target.checked)}
                          />
                          <span>Subcarpeta AAAA-MM</span>
                        </label>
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
                        {rule.extensions.length} ext.
                        {rule.domains.length > 0 ? ` · ${rule.domains.length} dom.` : ""}
                        {rule.keywords.length > 0 ? ` · ${rule.keywords.length} pal.` : ""}
                      </span>
                    </div>
                    <div className="ext-list rules-ext-col">
                      {rule.domains.map((dom) => (
                        <span key={`d-${dom}`} className="rule-smart-chip" data-kind="domain">
                          {dom}
                        </span>
                      ))}
                      {rule.keywords.map((kw) => (
                        <span key={`k-${kw}`} className="rule-smart-chip" data-kind="keyword">
                          “{kw}”
                        </span>
                      ))}
                      {rule.extensions.map((ext) => (
                        <span key={ext} className="ext-chip">
                          .{ext}
                        </span>
                      ))}
                      {rule.subfolder_by_month && (
                        <span className="rule-smart-chip" data-kind="month">
                          AAAA-MM
                        </span>
                      )}
                    </div>
                    <div className="row-actions">
                      <button
                        type="button"
                        className="btn btn-quiet btn-sm"
                        data-active={rule.subfolder_by_month}
                        onClick={() => handleToggleRuleMonth(rule.id)}
                        title="Agrupar en subcarpetas por año y mes (AAAA-MM)"
                      >
                        {rule.subfolder_by_month ? "Por mes" : "Plana"}
                      </button>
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
                      <span className="setting-title">Modo oscuro</span>
                      <span className="setting-desc">
                        Cambia la apariencia de todas las ventanas de Archiva con una transición
                        suave.
                      </span>
                    </div>
                    <button
                      type="button"
                      className="switch"
                      role="switch"
                      aria-checked={theme === "dark"}
                      aria-label="Activar modo oscuro"
                      data-checked={theme === "dark"}
                      onClick={(e) => void handleToggleTheme(e.currentTarget)}
                    >
                      <span className="switch-thumb" />
                    </button>
                  </div>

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
                      <span className="setting-title">Segmentos del acelerador</span>
                      <span className="setting-desc">
                        Número predeterminado de conexiones paralelas para descargas HTTP que
                        admiten rangos.
                      </span>
                    </div>
                    <div className="segmented" role="group" aria-label="Segmentos por descarga">
                      {SEGMENT_PRESETS.map((seg) => (
                        <button
                          key={seg}
                          type="button"
                          className="segmented-btn"
                          data-active={config.download_segments === seg}
                          onClick={() => saveConfig({ ...config, download_segments: seg })}
                        >
                          {seg}x
                        </button>
                      ))}
                    </div>
                  </div>

                  <div className="setting-row">
                    <div className="setting-copy">
                      <span className="setting-title">Detectar duplicados reales (BLAKE3)</span>
                      <span className="setting-desc">
                        Comprueba el contenido si existe un archivo del mismo tamaño en el destino y
                        avisa antes de crear una copia repetida.
                      </span>
                    </div>
                    <button
                      type="button"
                      className="switch"
                      role="switch"
                      aria-checked={config.detect_duplicates}
                      data-checked={config.detect_duplicates}
                      onClick={() =>
                        saveConfig({
                          ...config,
                          detect_duplicates: !config.detect_duplicates,
                        })
                      }
                    >
                      <span className="switch-thumb" />
                    </button>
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

                <section className="surface-panel" aria-label="Integración con navegadores">
                  <div className="panel-head">
                    <span className="panel-head-title">Integración con navegadores (modo IDM)</span>
                    <span className="panel-head-meta">
                      {browserStatus?.registered ? "Puente registrado" : "Pendiente de registro"}
                    </span>
                  </div>

                  <div className="setting-row">
                    <div className="setting-copy">
                      <span className="setting-title">
                        Interceptar descargas de Chrome, Edge y Brave
                      </span>
                      <span className="setting-desc">
                        Cuando haces clic en una descarga, el navegador la cancela y Archiva la
                        descarga directamente en paralelo (conservando cookies de sesión).
                      </span>
                    </div>
                    <button
                      type="button"
                      className="switch"
                      role="switch"
                      aria-checked={config.browser_intercept_enabled}
                      data-checked={config.browser_intercept_enabled}
                      onClick={() =>
                        saveConfig({
                          ...config,
                          browser_intercept_enabled: !config.browser_intercept_enabled,
                        })
                      }
                    >
                      <span className="switch-thumb" />
                    </button>
                  </div>

                  <div className="setting-row">
                    <div className="setting-copy">
                      <span className="setting-title">Extensión de navegador</span>
                      <span className="setting-desc">
                        1. Abre <code>chrome://extensions</code> o <code>edge://extensions</code> ·
                        2. Activa <strong>Modo desarrollador</strong> · 3. Pulsa{" "}
                        <strong>Cargar descomprimida</strong> y elige esta carpeta.
                      </span>
                      {browserStatus?.extension_dir && (
                        <span className="setting-path">{browserStatus.extension_dir}</span>
                      )}
                    </div>
                    <div className="row-actions">
                      <button
                        type="button"
                        className="btn btn-secondary btn-sm"
                        onClick={() => void handleRegisterHost()}
                        disabled={registeringHost}
                      >
                        {registeringHost ? "Registrando…" : "Re-registrar host"}
                      </button>
                      <button
                        type="button"
                        className="btn btn-primary btn-sm"
                        onClick={() => void handleOpenExtensionFolder()}
                      >
                        <FolderOpen size={13} strokeWidth={1.85} />
                        Abrir carpeta
                      </button>
                    </div>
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
                  <div className="setting-row">
                    <div className="setting-copy">
                      <span className="setting-title">Recorrido inicial y vista previa</span>
                      <span className="setting-desc">
                        Vuelve a abrir el asistente para ver qué archivos sueltos hay en Descargas
                        y cómo se organizarán.
                      </span>
                    </div>
                    <button
                      type="button"
                      className="btn btn-secondary"
                      onClick={() => setManualOnboardingOpen(true)}
                    >
                      Ver recorrido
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

      <QuickSearch
        open={quickSearchOpen}
        onClose={() => setQuickSearchOpen(false)}
        watchDir={config?.watch_dir ?? ""}
        searchRoots={config?.search_roots ?? []}
        history={history}
        downloads={downloads}
        rules={config?.rules ?? []}
        onSelectRule={() => setActiveTab("rules")}
      />

      {activityPreview && activityPreview.items[activityPreview.index] && (
        <FilePreviewModal
          items={activityPreview.items}
          currentIndex={activityPreview.index}
          onNavigate={(nextIdx) =>
            setActivityPreview((prev) => (prev ? { ...prev, index: nextIdx } : null))
          }
          onClose={() => setActivityPreview(null)}
          onOpenPath={(path, isDir) => {
            if (isDir) {
              void invoke("open_folder", { path }).catch(() => {});
            } else {
              void handleOpenDiskFile(path);
            }
          }}
          onRevealPath={(path) => {
            void handleRevealDiskFile(path);
          }}
        />
      )}

      <UpdateDialog
        open={showUpdateDialog}
        updater={updater}
        onSnooze={() => {
          setForceUpdateDialog(false);
          if (updater.availableVersion) {
            setSnoozedVersion(updater.availableVersion);
          }
        }}
      />

      {config && (
        <OnboardingFlow
          open={showOnboarding}
          config={config}
          onUpdateConfig={async (next) => {
            await saveConfig(next);
          }}
          onComplete={handleCompleteOnboarding}
          onTestPopup={handleTestPopup}
        />
      )}
    </div>
  );
}
