export interface CategoryRule {
  id: string;
  name: string;
  folder_name: string;
  extensions: string[];
  enabled: boolean;
  color_token: string;
}

export interface AppConfig {
  watch_dir: string;
  watch_enabled: boolean;
  countdown_seconds: number;
  auto_create_unknown_folder: boolean;
  minimize_to_tray: boolean;
  autostart_enabled: boolean;
  auto_check_updates: boolean;
  recent_custom_dirs: string[];
  rules: CategoryRule[];
}

export interface PendingDownload {
  id: string;
  file_name: string;
  source_path: string;
  extension: string;
  size_bytes: number;
  suggested_folder_name: string;
  suggested_dest_dir: string;
  will_create_folder: boolean;
  detected_at: string;
  is_preview: boolean;
  color_token: string;
}

export interface HistoryEntry {
  id: string;
  file_name: string;
  extension: string;
  size_bytes: number;
  source_path: string;
  dest_path: string;
  folder_name: string;
  moved_at: string;
  was_custom_path: boolean;
  created_folder: boolean;
  undone: boolean;
  color_token: string;
}

export interface DashboardStats {
  total_organized: number;
  organized_today: number;
  folders_created: number;
}

export interface AppSnapshot {
  config: AppConfig;
  pending_downloads: PendingDownload[];
  history: HistoryEntry[];
  stats: DashboardStats;
}

export interface OrganizeReport {
  moved_count: number;
  created_folders: number;
  entries: HistoryEntry[];
}

export interface MoveResult {
  entry: HistoryEntry | null;
  is_preview: boolean;
  folder_name: string;
  dest_path: string;
}

export type MainTab = "activity" | "rules" | "settings";
