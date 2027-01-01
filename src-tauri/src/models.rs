use serde::{Deserialize, Serialize};

fn default_true() -> bool {
    true
}

fn default_download_segments() -> u32 {
    8
}

fn default_max_concurrent_downloads() -> u32 {
    3
}

fn default_theme() -> String {
    "light".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CategoryRule {
    pub id: String,
    pub name: String,
    pub folder_name: String,
    pub extensions: Vec<String>,
    pub enabled: bool,
    pub color_token: String,
    #[serde(default)]
    pub subfolder_by_month: bool,
    #[serde(default)]
    pub domains: Vec<String>,
    #[serde(default)]
    pub keywords: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub watch_dir: String,
    pub watch_enabled: bool,
    pub countdown_seconds: u32,
    pub auto_create_unknown_folder: bool,
    pub minimize_to_tray: bool,
    pub autostart_enabled: bool,
    #[serde(default = "default_true")]
    pub auto_check_updates: bool,
    #[serde(default)]
    pub silent_mode: bool,
    #[serde(default = "default_download_segments")]
    pub download_segments: u32,
    #[serde(default = "default_max_concurrent_downloads")]
    pub max_concurrent_downloads: u32,
    #[serde(default = "default_true")]
    pub detect_duplicates: bool,
    #[serde(default)]
    pub onboarding_completed: bool,
    #[serde(default = "default_theme")]
    pub theme: String,
    #[serde(default = "default_true")]
    pub browser_intercept_enabled: bool,
    pub recent_custom_dirs: Vec<String>,
    #[serde(default)]
    pub search_roots: Vec<String>,
    pub rules: Vec<CategoryRule>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingDownload {
    pub id: String,
    pub file_name: String,
    pub source_path: String,
    pub extension: String,
    pub size_bytes: u64,
    pub suggested_folder_name: String,
    pub suggested_dest_dir: String,
    pub will_create_folder: bool,
    pub detected_at: String,
    pub is_preview: bool,
    pub color_token: String,
    #[serde(default)]
    pub origin_domain: Option<String>,
    #[serde(default)]
    pub duplicate_of: Option<String>,
    #[serde(default)]
    pub thumbnail_data_url: Option<String>,
    #[serde(default)]
    pub can_extract_zip: bool,
    #[serde(default)]
    pub is_remote_download: bool,
    #[serde(default)]
    pub download_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub id: String,
    pub file_name: String,
    pub extension: String,
    pub size_bytes: u64,
    pub source_path: String,
    pub dest_path: String,
    pub folder_name: String,
    pub moved_at: String,
    pub was_custom_path: bool,
    pub created_folder: bool,
    pub undone: bool,
    pub color_token: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DownloadStatus {
    Queued,
    Probing,
    Downloading,
    Paused,
    Assembling,
    Completed,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadTaskSnapshot {
    pub id: String,
    pub url: String,
    pub file_name: String,
    pub dest_dir: String,
    pub folder_name: String,
    pub final_path: Option<String>,
    pub total_bytes: Option<u64>,
    pub downloaded_bytes: u64,
    pub speed_bps: u64,
    pub eta_seconds: Option<u64>,
    pub segments_total: u32,
    pub segments_active: u32,
    pub supports_ranges: bool,
    pub status: DownloadStatus,
    pub error: Option<String>,
    pub created_at: String,
    pub color_token: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DashboardStats {
    pub total_organized: usize,
    pub organized_today: usize,
    pub folders_created: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSnapshot {
    pub config: AppConfig,
    pub pending_downloads: Vec<PendingDownload>,
    pub history: Vec<HistoryEntry>,
    pub stats: DashboardStats,
    #[serde(default)]
    pub downloads: Vec<DownloadTaskSnapshot>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrganizeReport {
    pub moved_count: usize,
    pub created_folders: usize,
    pub entries: Vec<HistoryEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FolderPreviewGroup {
    pub folder_name: String,
    pub dest_dir: String,
    pub color_token: String,
    pub will_create_folder: bool,
    pub file_count: usize,
    pub sample_files: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrganizePreview {
    pub watch_dir: String,
    pub total_files: usize,
    pub folders_to_create: usize,
    pub groups: Vec<FolderPreviewGroup>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrganizedFileHit {
    pub file_name: String,
    pub extension: String,
    pub full_path: String,
    pub relative_folder: String,
    pub size_bytes: u64,
    pub modified_at: String,
    pub color_token: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FastSearchHit {
    pub file_name: String,
    pub extension: String,
    pub full_path: String,
    pub relative_folder: String,
    pub root_label: String,
    pub root_path: String,
    pub size_bytes: u64,
    pub modified_at: String,
    pub color_token: String,
    pub is_dir: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemDriveInfo {
    pub path: String,
    pub letter: String,
    pub label: String,
    pub display_name: String,
    pub drive_type: String,
    pub total_bytes: u64,
    pub free_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchIndexProgress {
    pub root: String,
    pub root_label: String,
    pub dirs_scanned: usize,
    pub entries_indexed: usize,
    pub current_folder: String,
    pub done: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FastSearchResponse {
    pub hits: Vec<FastSearchHit>,
    pub total_matches: usize,
    pub total_indexed: usize,
    #[serde(default)]
    pub folders_indexed: usize,
    #[serde(default)]
    pub max_entries_limit: usize,
    pub elapsed_ms: u64,
    pub from_cache: bool,
    #[serde(default)]
    pub refreshing_in_background: bool,
    pub truncated_index: bool,
    pub searched_roots: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BrowserIntegrationStatus {
    pub registered: bool,
    pub bridge_path: String,
    pub extension_dir: String,
    pub extension_id: String,
    pub manifest_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PreviewSlide {
    pub number: usize,
    pub lines: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArchiveEntryPreview {
    pub name: String,
    pub size_bytes: u64,
    pub is_dir: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FolderEntryPreview {
    pub name: String,
    pub full_path: String,
    pub is_dir: bool,
    pub size_bytes: u64,
    pub modified_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FilePreviewData {
    /// "image" | "pdf" | "video" | "audio" | "text" | "csv" | "docx" | "xlsx" | "pptx" | "archive" | "folder" | "unsupported"
    pub kind: String,
    pub file_name: String,
    pub extension: String,
    pub full_path: String,
    pub parent_dir: String,
    pub size_bytes: u64,
    pub modified_at: String,
    pub created_at: Option<String>,
    pub color_token: String,
    pub origin_domain: Option<String>,
    pub mime_type: String,
    pub media_url: Option<String>,
    pub image_width: Option<u32>,
    pub image_height: Option<u32>,
    pub text_content: Option<String>,
    pub text_truncated: bool,
    pub line_count: Option<usize>,
    pub paragraphs: Vec<String>,
    pub table_headers: Vec<String>,
    pub table_rows: Vec<Vec<String>>,
    pub sheet_names: Vec<String>,
    pub slides: Vec<PreviewSlide>,
    pub archive_entries: Vec<ArchiveEntryPreview>,
    pub archive_total_entries: usize,
    pub archive_total_uncompressed_bytes: u64,
    pub folder_entries: Vec<FolderEntryPreview>,
    pub folder_total_items: usize,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MoveResult {
    pub entry: Option<HistoryEntry>,
    pub is_preview: bool,
    pub folder_name: String,
    pub dest_path: String,
    #[serde(default)]
    pub extracted_dir: Option<String>,
    #[serde(default)]
    pub started_download: bool,
}
