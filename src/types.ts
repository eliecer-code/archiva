export type AppTheme = "light" | "dark";

export interface CategoryRule {
  id: string;
  name: string;
  folder_name: string;
  extensions: string[];
  enabled: boolean;
  color_token: string;
  subfolder_by_month: boolean;
  domains: string[];
  keywords: string[];
}

export interface AppConfig {
  watch_dir: string;
  watch_enabled: boolean;
  countdown_seconds: number;
  auto_create_unknown_folder: boolean;
  minimize_to_tray: boolean;
  autostart_enabled: boolean;
  auto_check_updates: boolean;
  silent_mode: boolean;
  download_segments: number;
  max_concurrent_downloads: number;
  detect_duplicates: boolean;
  onboarding_completed: boolean;
  browser_intercept_enabled: boolean;
  recent_custom_dirs: string[];
  search_roots: string[];
  rules: CategoryRule[];
  theme?: AppTheme;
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
  origin_domain: string | null;
  duplicate_of: string | null;
  thumbnail_data_url: string | null;
  can_extract_zip: boolean;
  is_remote_download?: boolean;
  download_url?: string | null;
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

export type DownloadStatus =
  | "queued"
  | "probing"
  | "downloading"
  | "paused"
  | "assembling"
  | "completed"
  | "failed"
  | "cancelled";

export interface DownloadTaskSnapshot {
  id: string;
  url: string;
  file_name: string;
  dest_dir: string;
  folder_name: string;
  final_path: string | null;
  total_bytes: number | null;
  downloaded_bytes: number;
  speed_bps: number;
  eta_seconds: number | null;
  segments_total: number;
  segments_active: number;
  supports_ranges: boolean;
  status: DownloadStatus;
  error: string | null;
  created_at: string;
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
  downloads: DownloadTaskSnapshot[];
}

export interface OrganizeReport {
  moved_count: number;
  created_folders: number;
  entries: HistoryEntry[];
}

export interface FolderPreviewGroup {
  folder_name: string;
  dest_dir: string;
  color_token: string;
  will_create_folder: boolean;
  file_count: number;
  sample_files: string[];
}

export interface OrganizePreview {
  watch_dir: string;
  total_files: number;
  folders_to_create: number;
  groups: FolderPreviewGroup[];
}

export interface OrganizedFileHit {
  file_name: string;
  extension: string;
  full_path: string;
  relative_folder: string;
  size_bytes: number;
  modified_at: string;
  color_token: string;
}

export type SearchKindFilter =
  | "all"
  | "documents"
  | "images"
  | "videos"
  | "audio"
  | "archives"
  | "installers"
  | "folders";

export type SearchSortBy = "relevance" | "newest" | "largest" | "name";

export interface FastSearchHit {
  file_name: string;
  extension: string;
  full_path: string;
  relative_folder: string;
  root_label: string;
  root_path: string;
  size_bytes: number;
  modified_at: string;
  color_token: string;
  is_dir: boolean;
}

export interface SystemDriveInfo {
  path: string;
  letter: string;
  label: string;
  display_name: string;
  drive_type: string;
  total_bytes: number;
  free_bytes: number;
}

export interface SearchIndexProgress {
  root: string;
  root_label: string;
  dirs_scanned: number;
  entries_indexed: number;
  current_folder: string;
  done: boolean;
}

export interface FastSearchResponse {
  hits: FastSearchHit[];
  total_matches: number;
  total_indexed: number;
  folders_indexed?: number;
  max_entries_limit?: number;
  elapsed_ms: number;
  from_cache: boolean;
  truncated_index: boolean;
  refreshing_in_background?: boolean;
  searched_roots: string[];
}

export interface BrowserIntegrationStatus {
  registered: boolean;
  bridge_path: string;
  extension_dir: string;
  extension_id: string;
  manifest_path: string;
}

export type PreviewKind =
  | "image"
  | "pdf"
  | "video"
  | "audio"
  | "text"
  | "csv"
  | "docx"
  | "xlsx"
  | "pptx"
  | "archive"
  | "folder"
  | "unsupported";

export interface PreviewTarget {
  path: string;
  fileName?: string;
  isDir?: boolean;
}

export interface PreviewSlide {
  number: number;
  lines: string[];
}

export interface ArchiveEntryPreview {
  name: string;
  size_bytes: number;
  is_dir: boolean;
}

export interface FolderEntryPreview {
  name: string;
  full_path: string;
  is_dir: boolean;
  size_bytes: number;
  modified_at: string;
}

export interface FilePreviewData {
  kind: PreviewKind;
  file_name: string;
  extension: string;
  full_path: string;
  parent_dir: string;
  size_bytes: number;
  modified_at: string;
  created_at: string | null;
  color_token: string;
  origin_domain: string | null;
  mime_type: string;
  media_url: string | null;
  image_width: number | null;
  image_height: number | null;
  text_content: string | null;
  text_truncated: boolean;
  line_count: number | null;
  paragraphs: string[];
  table_headers: string[];
  table_rows: string[][];
  sheet_names: string[];
  slides: PreviewSlide[];
  archive_entries: ArchiveEntryPreview[];
  archive_total_entries: number;
  archive_total_uncompressed_bytes: number;
  folder_entries: FolderEntryPreview[];
  folder_total_items: number;
  note: string | null;
}

export interface MoveResult {
  entry: HistoryEntry | null;
  is_preview: boolean;
  folder_name: string;
  dest_path: string;
  extracted_dir: string | null;
  started_download?: boolean;
}

export type MainTab = "activity" | "search" | "downloads" | "rules" | "settings";
