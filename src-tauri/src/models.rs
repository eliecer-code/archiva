use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CategoryRule {
    pub id: String,
    pub name: String,
    pub folder_name: String,
    pub extensions: Vec<String>,
    pub enabled: bool,
    pub color_token: String,
}

fn default_auto_check_updates() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub watch_dir: String,
    pub watch_enabled: bool,
    pub countdown_seconds: u32,
    pub auto_create_unknown_folder: bool,
    pub minimize_to_tray: bool,
    pub autostart_enabled: bool,
    #[serde(default = "default_auto_check_updates")]
    pub auto_check_updates: bool,
    pub recent_custom_dirs: Vec<String>,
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
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrganizeReport {
    pub moved_count: usize,
    pub created_folders: usize,
    pub entries: Vec<HistoryEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MoveResult {
    pub entry: Option<HistoryEntry>,
    pub is_preview: bool,
    pub folder_name: String,
    pub dest_path: String,
}
