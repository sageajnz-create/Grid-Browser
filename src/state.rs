use crate::credential_store::{PlatformBackend, ProtectedSecret, SecretBackend};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Bookmark {
    pub id: String,
    pub title: String,
    pub url: String,
    #[serde(default)]
    pub folder: Option<String>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub id: String,
    pub title: String,
    pub url: String,
    pub visited_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadEntry {
    pub id: String,
    pub filename: String,
    pub url: String,
    pub path: String,
    pub status: String,
    pub started_at: DateTime<Utc>,
    #[serde(default)]
    pub bytes_received: u64,
    #[serde(default)]
    pub total_bytes: u64,
}

/// Default split-view ratio: the left pane's share of the split
/// width when the user has never dragged the divider. Lives here,
/// not in `split_view`, because the setup binary includes this file
/// without the `split_view` module; `split_view` re-exports it as
/// its `DEFAULT_RATIO` so there is a single source of truth.
pub const DEFAULT_SPLIT_RATIO: f64 = 0.5;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub adblock_enabled: bool,
    pub show_bookmarks_bar: bool,
    pub search_engine: String,
    pub homepage: String,
    pub theme_accent: String,
    pub theme_mode: String,
    pub crt_enabled: bool,
    pub work_mode: bool,
    pub block_popups: bool,
    pub cosmetic_filtering: bool,
    pub leaderboard_endpoint: String,
    pub whitelisted_domains: HashSet<String>,
    pub custom_block_rules: Vec<String>,
    /// WireGuard VPN (bring-your-own-config, see `crate::vpn`).
    pub vpn_enabled: bool,
    pub vpn_wireguard_config: String,
    /// Extension IDs the user pinned to the toolbar (Chrome-style), in
    /// display order. Lives in the profile so pins survive restarts.
    #[serde(default)]
    pub pinned_extension_ids: Vec<String>,
    /// Pairing diagnostics (see `crate::diagnostics`): on startup,
    /// expose every WebView2 target in the profile — pages and
    /// extension service workers — to DevTools on
    /// http://localhost:9229/. Windows only, restart-required,
    /// default off.
    #[serde(default)]
    pub diagnostics_remote_debugging: bool,
    /// Pairing diagnostics A/B: on startup, present a plain Chrome
    /// user agent to the whole WebView2 environment instead of the
    /// WebView2/Edge one. Windows only, restart-required, default off.
    #[serde(default)]
    pub diagnostics_chrome_user_agent: bool,
    /// Split-view divider position: the left pane's share of the
    /// split width (see `crate::split_view`). Updated on every
    /// divider drag, and new splits open at this ratio, so the
    /// user's preferred split survives restarts. Always stored
    /// clamped to the draggable range. No field-level serde
    /// default: the container default supplies 0.5 from the
    /// `Default` impl (a field-level one would give 0.0).
    pub split_ratio: f64,
    /// True once the user has dismissed or accepted the first-launch
    /// "Make Grid your default browser?" prompt.
    #[serde(default)]
    pub default_browser_prompt_dismissed: bool,
    /// True once a pre-v0.8.0 profile's default `"google"` search engine
    /// has been migrated one time to `"grid"`.
    #[serde(default)]
    pub search_engine_migrated_to_grid: bool,
    /// Optional `#rrggbb` custom theme overrides (empty = preset color).
    #[serde(default)]
    pub custom_accent: String,
    #[serde(default)]
    pub custom_accent_2: String,
    #[serde(default)]
    pub custom_bg: String,
    /// Custom mouse cursor style (`theme` | `cassette` | `reticle` | `pixel` | `neon` | `dot` | `system`).
    #[serde(default = "default_cursor_style")]
    pub cursor_style: String,
    /// Custom mouse cursor size (`small` | `medium` | `large`).
    #[serde(default = "default_cursor_size")]
    pub cursor_size: String,
    /// Apply custom cursor on external websites (default true).
    #[serde(default = "default_cursor_on_web")]
    pub cursor_on_web: bool,
    /// Canvas cursor trail style (`theme` | `ribbon` | `sparks` | `glyphs` | `constellation` | `pixel` | `rings` | `stardust` | `off`).
    #[serde(default = "default_trail_style")]
    pub trail_style: String,
    /// Trail trigger mode (`always` | `drag` | `click`).
    #[serde(default = "default_trail_trigger")]
    pub trail_trigger: String,
    /// Trail intensity (`subtle` | `medium` | `bold`).
    #[serde(default = "default_trail_intensity")]
    pub trail_intensity: String,
    /// Trail color mode (`theme` | `accent` | `accent2` | `rainbow`).
    #[serde(default = "default_trail_color")]
    pub trail_color: String,
}

fn default_cursor_style() -> String {
    "theme".to_string()
}
fn default_cursor_size() -> String {
    "medium".to_string()
}
fn default_cursor_on_web() -> bool {
    true
}
fn default_trail_style() -> String {
    "theme".to_string()
}
fn default_trail_trigger() -> String {
    "always".to_string()
}
fn default_trail_intensity() -> String {
    "medium".to_string()
}
fn default_trail_color() -> String {
    "theme".to_string()
}

pub fn sanitize_hex_color(raw: &str) -> String {
    let s = raw.trim();
    if s.len() == 7 && s.starts_with('#') && s[1..].bytes().all(|b| b.is_ascii_hexdigit()) {
        s.to_ascii_lowercase()
    } else {
        String::new()
    }
}

pub fn normalize_cursor_style(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "cassette" | "reticle" | "pixel" | "neon" | "dot" | "system" => {
            raw.trim().to_ascii_lowercase()
        }
        _ => "theme".to_string(),
    }
}

pub fn normalize_cursor_size(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "small" | "large" => raw.trim().to_ascii_lowercase(),
        _ => "medium".to_string(),
    }
}

pub fn normalize_trail_style(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "ribbon" | "sparks" | "glyphs" | "constellation" | "pixel" | "rings" | "stardust"
        | "off" => raw.trim().to_ascii_lowercase(),
        _ => "theme".to_string(),
    }
}

pub fn normalize_trail_trigger(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "drag" | "click" => raw.trim().to_ascii_lowercase(),
        _ => "always".to_string(),
    }
}

pub fn normalize_trail_intensity(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "subtle" | "bold" => raw.trim().to_ascii_lowercase(),
        _ => "medium".to_string(),
    }
}

pub fn normalize_trail_color(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "accent" | "accent2" | "rainbow" => raw.trim().to_ascii_lowercase(),
        _ => "theme".to_string(),
    }
}

impl Settings {
    pub fn is_extension_pinned(&self, id: &str) -> bool {
        self.pinned_extension_ids.iter().any(|p| p == id)
    }

    /// Pins or unpins an extension, preserving the existing pin order
    /// and never storing duplicates.
    pub fn set_extension_pinned(&mut self, id: &str, pinned: bool) {
        if pinned {
            if !self.is_extension_pinned(id) {
                self.pinned_extension_ids.push(id.to_string());
            }
        } else {
            self.pinned_extension_ids.retain(|p| p != id);
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            adblock_enabled: true,
            show_bookmarks_bar: true,
            search_engine: "grid".to_string(),
            homepage: "grid://newtab".to_string(),
            theme_accent: "arcade".to_string(),
            theme_mode: "dark".to_string(),
            crt_enabled: true,
            work_mode: true,
            block_popups: true,
            cosmetic_filtering: true,
            leaderboard_endpoint: "https://pacbrowse-leaderboard.pacbrowselb.workers.dev".to_string(),
            whitelisted_domains: HashSet::new(),
            custom_block_rules: Vec::new(),
            vpn_enabled: false,
            vpn_wireguard_config: String::new(),
            pinned_extension_ids: Vec::new(),
            diagnostics_remote_debugging: false,
            diagnostics_chrome_user_agent: false,
            split_ratio: DEFAULT_SPLIT_RATIO,
            default_browser_prompt_dismissed: false,
            search_engine_migrated_to_grid: true,
            custom_accent: String::new(),
            custom_accent_2: String::new(),
            custom_bg: String::new(),
            cursor_style: default_cursor_style(),
            cursor_size: default_cursor_size(),
            cursor_on_web: default_cursor_on_web(),
            trail_style: default_trail_style(),
            trail_trigger: default_trail_trigger(),
            trail_intensity: default_trail_intensity(),
            trail_color: default_trail_color(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LeaderboardEntry {
    pub score: u32,
    pub level: u32,
    pub achieved_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PacStyle {
    pub color: String,
    pub hat: String,
    pub trail: String,
}

impl Default for PacStyle {
    fn default() -> Self {
        Self {
            color: "#ffd700".to_string(),
            hat: "none".to_string(),
            trail: "classic".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PacManStats {
    pub player_id: String,
    pub username: Option<String>,
    pub high_score: u32,
    pub games_played: u32,
    pub best_level: u32,
    pub leaderboard: Vec<LeaderboardEntry>,
    pub pac_style: PacStyle,
}

fn generate_player_id() -> String {
    let nanos = Utc::now().timestamp_nanos_opt().unwrap_or(0);
    format!("pb-{:x}", nanos)
}

impl Default for PacManStats {
    fn default() -> Self {
        Self {
            player_id: generate_player_id(),
            username: None,
            high_score: 0,
            games_played: 0,
            best_level: 1,
            leaderboard: Vec::new(),
            pac_style: PacStyle::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct GameStats {
    pub high_score: u32,
    pub games_played: u32,
    pub best_level: u32,
    pub leaderboard: Vec<LeaderboardEntry>,
}

impl Default for GameStats {
    fn default() -> Self {
        Self {
            high_score: 0,
            games_played: 0,
            best_level: 1,
            leaderboard: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GridSave {
    pub version: u32,
    pub exported_at: DateTime<Utc>,
    pub pacman: PacManStats,
    #[serde(default)]
    pub invaders: GameStats,
    #[serde(default)]
    pub chess: GameStats,
    #[serde(default)]
    pub bookmarks: Vec<Bookmark>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedCredential {
    pub id: String,
    pub origin: String,
    pub username: String,
    pub password: String,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct CouchAddon {
    pub id: String,
    pub name: String,
    pub manifest_url: String,
    pub version: String,
    pub description: String,
    pub logo: String,
    pub configure_url: String,
    pub enabled: bool,
    pub manifest_json: Option<serde_json::Value>,
    pub builtin: bool,
}

impl Default for CouchAddon {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            manifest_url: String::new(),
            version: String::new(),
            description: String::new(),
            logo: String::new(),
            configure_url: String::new(),
            enabled: true,
            manifest_json: None,
            builtin: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct CouchSettings {
    pub resolution_mode: String,
    pub resolution_policy: String,
    pub allow_4k_on_1440p: bool,
    pub exclude_cam: bool,
    pub exclude_3d: bool,
    pub exclude_dolby_vision: bool,
    pub exclude_hdr: bool,
    pub max_size_gb: f64,
    pub prefer_direct_play: bool,
    pub hide_unplayable_torrents: bool,
    pub sort_mode: String,
    pub auto_play_best: bool,
    pub auto_fullscreen: bool,
    pub preferred_language: String,
    pub english_only: bool,
    pub exclude_hardcoded_subs: bool,
    pub subtitle_language: String,
    pub subtitle_size_px: u32,
    pub streaming_server_url: String,
    pub external_player: String,
    pub include_nsfw_addons: bool,
    pub community_catalog_url: String,
    pub auto_clear_cache: bool,
    pub max_cache_mb: u64,
}

impl Default for CouchSettings {
    fn default() -> Self {
        Self {
            resolution_mode: "auto".to_string(),
            resolution_policy: "cap".to_string(),
            allow_4k_on_1440p: false,
            exclude_cam: true,
            exclude_3d: true,
            exclude_dolby_vision: true,
            exclude_hdr: false,
            max_size_gb: 0.0,
            prefer_direct_play: true,
            hide_unplayable_torrents: false,
            sort_mode: "smart".to_string(),
            auto_play_best: false,
            auto_fullscreen: false,
            preferred_language: "en".to_string(),
            english_only: true,
            exclude_hardcoded_subs: true,
            subtitle_language: "off".to_string(),
            subtitle_size_px: 28,
            streaming_server_url: "http://127.0.0.1:11470".to_string(),
            external_player: "builtin".to_string(),
            include_nsfw_addons: false,
            community_catalog_url: "https://stremio-addons.net/api/v0".to_string(),
            auto_clear_cache: true,
            max_cache_mb: 512,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct CouchWatchItem {
    pub id: String,
    pub item_type: String,
    pub name: String,
    pub poster: String,
    pub background: String,
    pub year: String,
    pub video_id: Option<String>,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    pub episode_title: Option<String>,
    pub position_sec: f64,
    pub duration_sec: f64,
    pub updated_at: DateTime<Utc>,
}

impl Default for CouchWatchItem {
    fn default() -> Self {
        Self {
            id: String::new(),
            item_type: "movie".to_string(),
            name: String::new(),
            poster: String::new(),
            background: String::new(),
            year: String::new(),
            video_id: None,
            season: None,
            episode: None,
            episode_title: None,
            position_sec: 0.0,
            duration_sec: 0.0,
            updated_at: Utc::now(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct CouchLibraryItem {
    pub id: String,
    pub item_type: String,
    pub name: String,
    pub poster: String,
    pub background: String,
    pub year: String,
    pub added_at: DateTime<Utc>,
}

impl Default for CouchLibraryItem {
    fn default() -> Self {
        Self {
            id: String::new(),
            item_type: "movie".to_string(),
            name: String::new(),
            poster: String::new(),
            background: String::new(),
            year: String::new(),
            added_at: Utc::now(),
        }
    }
}

pub fn default_torrentio_addon() -> CouchAddon {
    CouchAddon {
        id: "com.stremio.torrentio.addon".to_string(),
        name: "Torrentio".to_string(),
        manifest_url: "https://torrentio.strem.fun/manifest.json".to_string(),
        version: "0.0.15".to_string(),
        description: "Torrent and optional Debrid streams for movies, series, and anime."
            .to_string(),
        logo: "https://torrentio.strem.fun/images/logo_v1.png".to_string(),
        configure_url: "https://torrentio.strem.fun/configure".to_string(),
        enabled: true,
        manifest_json: None,
        builtin: true,
    }
}

pub fn default_couch_addons() -> Vec<CouchAddon> {
    vec![
        CouchAddon {
            id: "com.linvo.cinemeta".to_string(),
            name: "Cinemeta".to_string(),
            manifest_url: "https://v3-cinemeta.strem.io/manifest.json".to_string(),
            version: "3.0.14".to_string(),
            description: "Official movie & series metadata, catalogs, and search.".to_string(),
            logo: String::new(),
            configure_url: String::new(),
            enabled: true,
            manifest_json: None,
            builtin: true,
        },
        default_torrentio_addon(),
        CouchAddon {
            id: "org.stremio.opensubtitlesv3".to_string(),
            name: "OpenSubtitles v3".to_string(),
            manifest_url: "https://opensubtitles-v3.strem.io/manifest.json".to_string(),
            version: "1.0.0".to_string(),
            description: "Multi-language community subtitles for movies and series.".to_string(),
            logo: String::new(),
            configure_url: String::new(),
            enabled: true,
            manifest_json: None,
            builtin: true,
        },
        CouchAddon {
            id: "pw.ers.netflix-catalog".to_string(),
            name: "Streaming Catalogs".to_string(),
            manifest_url: "https://7a82163c306e-stremio-netflix-catalog-addon.baby-beamup.club/manifest.json".to_string(),
            version: "1.0.0".to_string(),
            description: "Trending catalogs across Netflix, HBO, Disney+, Prime, and Apple TV+.".to_string(),
            logo: String::new(),
            configure_url: "https://7a82163c306e-stremio-netflix-catalog-addon.baby-beamup.club/configure".to_string(),
            enabled: true,
            manifest_json: None,
            builtin: true,
        },
        CouchAddon {
            id: "com.elfhosted.streailer".to_string(),
            name: "Streailer".to_string(),
            manifest_url: "https://streailer.elfhosted.com/manifest.json".to_string(),
            version: "1.0.0".to_string(),
            description: "Instant YouTube trailer streams for movies and shows.".to_string(),
            logo: String::new(),
            configure_url: String::new(),
            enabled: true,
            manifest_json: None,
            builtin: true,
        },
    ]
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct CouchState {
    pub settings: CouchSettings,
    pub addons: Vec<CouchAddon>,
    pub library: Vec<CouchLibraryItem>,
    pub continue_watching: Vec<CouchWatchItem>,
    #[serde(default)]
    pub torrentio_default_seeded: bool,
}

impl Default for CouchState {
    fn default() -> Self {
        Self {
            settings: CouchSettings::default(),
            addons: default_couch_addons(),
            library: Vec::new(),
            continue_watching: Vec::new(),
            torrentio_default_seeded: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchShortcut {
    pub title: String,
    pub url: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentCitation {
    pub idx: u32,
    pub title: String,
    pub url: String,
    pub domain: String,
    pub snippet: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentTurn {
    pub query: String,
    pub answer_md: String,
    pub citations: Vec<AgentCitation>,
    pub follow_ups: Vec<String>,
    pub steps: Vec<String>,
    pub provider_label: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentThread {
    pub id: String,
    pub title: String,
    pub focus: String,
    pub mode: String,
    pub updated_at: String,
    pub turns: Vec<AgentTurn>,
}

fn default_agent_enabled() -> bool {
    true
}
fn default_agent_mode() -> String {
    "quick".to_string()
}
fn default_agent_focus() -> String {
    "all".to_string()
}
fn default_agent_provider() -> String {
    "auto".to_string()
}
fn default_agent_personality() -> String {
    "balanced".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SearchState {
    pub safe_search: String,
    pub recent_queries: Vec<String>,
    pub pinned_shortcuts: Vec<SearchShortcut>,
    pub boosted_domains: Vec<String>,
    pub blocked_domains: Vec<String>,
    pub show_discover_strip: bool,
    pub default_weather_city: String,
    pub location_mode: String, // "off" | "auto" | "manual"
    pub location_label: String,
    pub language: String,
    pub google_api_key: String,
    pub google_cx: String,
    pub searxng_url: String,
    #[serde(default = "default_agent_enabled")]
    pub agent_enabled: bool,
    #[serde(default = "default_agent_mode")]
    pub agent_mode: String,
    #[serde(default = "default_agent_focus")]
    pub agent_focus: String,
    #[serde(default = "default_agent_provider")]
    pub agent_provider: String,
    #[serde(default = "default_agent_personality")]
    pub agent_personality: String,
    pub agent_api_key: String,
    pub agent_model: String,
    pub agent_endpoint: String,
    pub agent_threads: Vec<AgentThread>,
    #[serde(default)]
    pub agent_connected_accounts: Vec<String>,
}

impl Default for SearchState {
    fn default() -> Self {
        Self {
            safe_search: "moderate".to_string(),
            recent_queries: Vec::new(),
            pinned_shortcuts: Vec::new(),
            boosted_domains: Vec::new(),
            blocked_domains: Vec::new(),
            show_discover_strip: true,
            default_weather_city: String::new(),
            location_mode: "auto".to_string(),
            location_label: String::new(),
            language: "auto".to_string(),
            google_api_key: String::new(),
            google_cx: String::new(),
            searxng_url: String::new(),
            agent_enabled: true,
            agent_mode: "quick".to_string(),
            agent_focus: "all".to_string(),
            agent_provider: "auto".to_string(),
            agent_personality: "balanced".to_string(),
            agent_api_key: String::new(),
            agent_model: String::new(),
            agent_endpoint: String::new(),
            agent_threads: Vec::new(),
            agent_connected_accounts: Vec::new(),
        }
    }
}

fn normalize_search_domain(raw: &str) -> String {
    let trimmed = raw.trim().to_ascii_lowercase();
    let without_scheme = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .unwrap_or(&trimmed);
    let host = without_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .split(':')
        .next()
        .unwrap_or("")
        .trim_end_matches('.');
    host.strip_prefix("www.").unwrap_or(host).to_string()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct BrowserData {
    pub settings: Settings,
    pub bookmarks: Vec<Bookmark>,
    pub history: Vec<HistoryEntry>,
    pub downloads: Vec<DownloadEntry>,
    pub pacman: PacManStats,
    pub invaders: GameStats,
    pub chess: GameStats,
    pub total_ads_blocked: u64,
    pub saved_credentials: Vec<SavedCredential>,
    /// Credential entries whose protected secret could not be read at load
    /// (keyring locked, blob from another machine, ...). Kept verbatim and
    /// written back untouched so a temporary failure never destroys a login.
    #[serde(skip)]
    pub unreadable_credentials: Vec<serde_json::Value>,
    /// URLs from the last desktop session, offered for restore on next launch.
    pub last_session: Vec<String>,
    /// Runtime-only: previous session captured at startup for the restore prompt.
    #[serde(skip)]
    pub pending_restore_session: Vec<String>,
    /// Couch Streamer Mode state (addons, display filters, library, progress).
    pub couch: CouchState,
    /// Native Grid Search engine preferences, recent queries, shortcuts, and domain rules.
    pub search: SearchState,
}

impl BrowserData {
    pub fn app_storage_dir() -> PathBuf {
        if let Ok(exe) = std::env::current_exe()
            && let Some(exe_dir) = exe.parent()
        {
            let candidate_root = if exe_dir.ends_with("debug") || exe_dir.ends_with("release") {
                exe_dir
                    .parent()
                    .and_then(|p| p.parent())
                    .map(|p| p.to_path_buf())
                    .unwrap_or_else(|| exe_dir.to_path_buf())
            } else {
                exe_dir.to_path_buf()
            };
            let dir = candidate_root.join("profiles");
            if fs::create_dir_all(&dir).is_ok() {
                return dir;
            }
        }
        dirs::data_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("Grid")
    }

    pub fn data_file_path() -> PathBuf {
        Self::app_storage_dir().join("browser_data.json")
    }

    pub fn saves_dir_path() -> PathBuf {
        let dir = Self::app_storage_dir().join("saves");
        let _ = fs::create_dir_all(&dir);
        dir
    }

    pub fn save_file_name(&self) -> String {
        let raw = self.pacman.username.as_deref().unwrap_or("Player").trim();
        let clean: String = raw
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-' || *c == ' ')
            .collect();
        let name = if clean.trim().is_empty() { "Player" } else { clean.trim() };
        format!("{name}.grid")
    }

    pub fn load() -> Self {
        Self::load_from(&Self::data_file_path(), &PlatformBackend)
    }

    fn load_from(path: &Path, backend: &dyn SecretBackend) -> Self {
        if let Ok(raw) = fs::read_to_string(path)
            && let Ok(value) =
                serde_json::from_str::<serde_json::Value>(raw.trim_start_matches('\u{feff}'))
            && let Ok((mut data, legacy_plaintext)) = Self::from_disk_value(value, backend)
        {
            let mut dirty = false;
            // Clean up previously auto-seeded default bookmarks if present
            let seeded = ["bm-google", "bm-youtube", "bm-github", "bm-wiki"];
            if data.bookmarks.iter().any(|b| seeded.contains(&b.id.as_str())) {
                data.bookmarks.retain(|b| !seeded.contains(&b.id.as_str()));
                dirty = true;
            }
            if data.pacman.player_id.trim().is_empty() {
                data.pacman.player_id = generate_player_id();
                dirty = true;
            }
            if data.settings.leaderboard_endpoint.trim().is_empty() {
                data.settings.leaderboard_endpoint =
                    "https://pacbrowse-leaderboard.pacbrowselb.workers.dev".to_string();
                dirty = true;
            }
            if let Some(rest) = data.settings.homepage.strip_prefix("pacbrowse://") {
                data.settings.homepage = format!("grid://{rest}");
                dirty = true;
            }
            if !data.settings.search_engine_migrated_to_grid {
                data.settings.search_engine_migrated_to_grid = true;
                if data.settings.search_engine == "google" {
                    data.settings.search_engine = "grid".to_string();
                }
                dirty = true;
            }
            if !data.couch.torrentio_default_seeded {
                data.couch.torrentio_default_seeded = true;
                let has_torrentio = data.couch.addons.iter().any(|a| {
                    a.id.eq_ignore_ascii_case("com.stremio.torrentio.addon")
                        || a.manifest_url
                            .to_ascii_lowercase()
                            .contains("torrentio.strem.fun")
                });
                if !has_torrentio {
                    data.couch.addons.push(default_torrentio_addon());
                }
                dirty = true;
            }
            for entry in &mut data.last_session {
                if let Some(rest) = entry.strip_prefix("pacbrowse://") {
                    *entry = format!("grid://{rest}");
                    dirty = true;
                }
            }
            for dl in &mut data.downloads {
                if reconcile_stale_download(dl) {
                    dirty = true;
                }
            }
            if legacy_plaintext || dirty {
                // Migrating plaintext logins is verified before the legacy
                // file is replaced (see save_to). If protection is
                // unavailable right now the legacy file stays exactly as it
                // was and migration retries on a later save; the logins
                // remain usable for this session either way.
                if let Err(e) = data.save_to(path, backend, legacy_plaintext) {
                    eprintln!("Grid: could not save profile / migrate saved logins to encrypted storage: {e}");
                }
            }
            return data;
        }
        let mut default = Self::default();
        if !cfg!(test)
            && !path.exists()
            && let Some(raw_save) = Self::find_latest_backup_save()
        {
            let _ = default.import_save_json(&raw_save);
            return default;
        }
        let _ = default.save_to(path, backend, false);
        default
    }

    /// Parse the on-disk form: credential passwords are either legacy
    /// plaintext (`password`, pre-encryption profiles) or protected
    /// (`password_protected`, see `credential_store`). Returns the data and
    /// whether any legacy plaintext was found. Entries that cannot be
    /// decrypted are preserved verbatim in `unreadable_credentials`.
    fn from_disk_value(
        mut value: serde_json::Value,
        backend: &dyn SecretBackend,
    ) -> Result<(Self, bool), String> {
        let mut legacy_plaintext = false;
        let mut unreadable = Vec::new();
        if let Some(creds) = value
            .get_mut("saved_credentials")
            .and_then(|v| v.as_array_mut())
        {
            let entries = std::mem::take(creds);
            let mut kept = Vec::new();
            for mut entry in entries {
                let protected = entry.get("password_protected").cloned();
                match protected {
                    Some(raw_secret) => {
                        let recovered = serde_json::from_value::<ProtectedSecret>(raw_secret)
                            .map_err(|e| e.to_string())
                            .and_then(|secret| backend.unprotect(&secret));
                        match recovered {
                            Ok(password) => {
                                if let Some(obj) = entry.as_object_mut() {
                                    obj.remove("password_protected");
                                    obj.insert(
                                        "password".to_string(),
                                        serde_json::Value::String(password),
                                    );
                                }
                                kept.push(entry);
                            }
                            Err(e) => {
                                eprintln!("Grid: a saved login could not be decrypted and was kept untouched: {e}");
                                unreadable.push(entry);
                            }
                        }
                    }
                    None if entry.get("password").and_then(|v| v.as_str()).is_some() => {
                        legacy_plaintext = true;
                        kept.push(entry);
                    }
                    None => unreadable.push(entry),
                }
            }
            *creds = kept;
        }
        let mut data: BrowserData =
            serde_json::from_value(value).map_err(|e| format!("invalid profile: {e}"))?;
        data.unreadable_credentials = unreadable;
        Ok((data, legacy_plaintext))
    }

    /// Serialize for disk with every password protected. Fails rather than
    /// ever writing a plaintext password.
    fn to_disk_value(
        &self,
        backend: &dyn SecretBackend,
    ) -> Result<serde_json::Value, String> {
        let mut value =
            serde_json::to_value(self).map_err(|e| format!("could not serialize profile: {e}"))?;
        if let Some(creds) = value
            .get_mut("saved_credentials")
            .and_then(|v| v.as_array_mut())
        {
            for (cred, entry) in self.saved_credentials.iter().zip(creds.iter_mut()) {
                let secret = backend.protect_cached(&cred.id, &cred.password)?;
                let obj = entry
                    .as_object_mut()
                    .ok_or_else(|| "credential entry is not an object".to_string())?;
                obj.remove("password");
                obj.insert(
                    "password_protected".to_string(),
                    serde_json::to_value(&secret)
                        .map_err(|e| format!("could not serialize protected login: {e}"))?,
                );
            }
            creds.extend(self.unreadable_credentials.iter().cloned());
        }
        Ok(value)
    }

    /// Write the profile atomically (temp file, then rename over the old
    /// one). With `verify`, the temp file is read back and every login is
    /// decrypted and compared before it replaces the existing file, so a
    /// legacy plaintext store is only discarded once the migrated store is
    /// proven readable. Any failure leaves the existing file untouched.
    fn save_to(
        &self,
        path: &Path,
        backend: &dyn SecretBackend,
        verify: bool,
    ) -> Result<(), String> {
        let value = self.to_disk_value(backend)?;
        let json = serde_json::to_string_pretty(&value)
            .map_err(|e| format!("could not serialize profile: {e}"))?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("could not create profile folder: {e}"))?;
        }
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, &json).map_err(|e| format!("could not write profile: {e}"))?;
        if verify {
            let check = fs::read_to_string(&tmp)
                .map_err(|e| format!("could not read back migrated profile: {e}"))
                .and_then(|raw| {
                    serde_json::from_str::<serde_json::Value>(&raw)
                        .map_err(|e| format!("migrated profile does not parse: {e}"))
                })
                .and_then(|value| Self::from_disk_value(value, backend));
            let verified = match check {
                Ok((check_data, check_legacy)) => {
                    !check_legacy
                        && check_data.saved_credentials.len() == self.saved_credentials.len()
                        && check_data
                            .saved_credentials
                            .iter()
                            .zip(self.saved_credentials.iter())
                            .all(|(a, b)| a.id == b.id && a.password == b.password)
                        && check_data.unreadable_credentials.len()
                            == self.unreadable_credentials.len()
                }
                Err(_) => false,
            };
            if !verified {
                let _ = fs::remove_file(&tmp);
                return Err(
                    "migrated profile failed verification; existing profile left untouched"
                        .to_string(),
                );
            }
        }
        fs::rename(&tmp, path).map_err(|e| {
            let _ = fs::remove_file(&tmp);
            format!("could not replace profile: {e}")
        })
    }

    fn find_latest_backup_save() -> Option<String> {
        let dir = Self::saves_dir_path();
        let entries = fs::read_dir(dir).ok()?;
        let mut best: Option<(std::time::SystemTime, PathBuf)> = None;
        for entry in entries.flatten() {
            let p = entry.path();
            if matches!(p.extension().and_then(|e| e.to_str()), Some("grid" | "pacbrowse"))
                && let Ok(meta) = entry.metadata()
                && let Ok(mtime) = meta.modified()
                && best.as_ref().is_none_or(|(bt, _)| mtime > *bt)
            {
                best = Some((mtime, p));
            }
        }
        best.and_then(|(_, p)| fs::read_to_string(p).ok())
    }

    pub fn auto_backup_claimed_profile(&self) {
        if cfg!(test) {
            return;
        }
        let has_claimed = self
            .pacman
            .username
            .as_deref()
            .is_some_and(|u| !u.trim().is_empty());
        if !has_claimed {
            return;
        }
        let backup_path = Self::saves_dir_path().join(self.save_file_name());
        let _ = fs::write(backup_path, self.export_save_json());
    }

    pub fn save(&self) {
        if cfg!(test) {
            return;
        }
        // Fail closed: if logins cannot be protected right now (keyring
        // unavailable, ...), the existing profile file is left untouched
        // rather than writing plaintext passwords back to disk.
        if let Err(e) = self.save_to(&Self::data_file_path(), &PlatformBackend, false) {
            eprintln!("Grid: could not save profile: {e}");
        }
        self.auto_backup_claimed_profile();
    }

    pub fn save_debounced(&self) {
        if cfg!(test) {
            return;
        }
        use std::sync::{Arc, Condvar, Mutex, OnceLock};
        struct SaveSlot {
            pending: Mutex<Option<BrowserData>>,
            cv: Condvar,
        }
        static SAVER: OnceLock<Arc<SaveSlot>> = OnceLock::new();
        let slot = SAVER.get_or_init(|| {
            let s = Arc::new(SaveSlot {
                pending: Mutex::new(None),
                cv: Condvar::new(),
            });
            let worker = s.clone();
            std::thread::spawn(move || {
                loop {
                    let mut guard = worker.pending.lock().unwrap();
                    while guard.is_none() {
                        guard = worker.cv.wait(guard).unwrap();
                    }
                    drop(guard);
                    // Coalesce burst updates (e.g. AdBlocked, rapid URL redirects) off the UI thread
                    std::thread::sleep(std::time::Duration::from_millis(800));
                    let snap = worker.pending.lock().unwrap().take();
                    if let Some(data) = snap {
                        data.save();
                    }
                }
            });
            s
        });
        if let Ok(mut g) = slot.pending.lock() {
            *g = Some(self.clone());
            slot.cv.notify_one();
        }
    }

    pub fn add_history(&mut self, title: String, url: String) {
        if url.starts_with("grid://") || url.starts_with("pacbrowse://") || url.starts_with("about:") || url.is_empty() {
            return;
        }
        // Avoid duplicate consecutive entries
        if self.history.first().is_some_and(|first| first.url == url) {
            return;
        }
        let clean_title = if title.trim().is_empty() {
            url.clone()
        } else {
            title
        };
        self.history.insert(
            0,
            HistoryEntry {
                id: format!("h-{}", Utc::now().timestamp_millis()),
                title: clean_title,
                url,
                visited_at: Utc::now(),
            },
        );
        if self.history.len() > 2000 {
            self.history.truncate(2000);
        }
        // Coalesce the profile write off the UI thread: a synchronous pretty-JSON
        // dump of the whole profile on every navigation is needlessly expensive.
        self.save_debounced();
    }

    pub fn export_save_json(&self) -> String {
        let save = GridSave {
            version: 2,
            exported_at: Utc::now(),
            pacman: self.pacman.clone(),
            invaders: self.invaders.clone(),
            chess: self.chess.clone(),
            bookmarks: self.bookmarks.clone(),
        };
        serde_json::to_string_pretty(&save).unwrap_or_else(|_| "{}".to_string())
    }

    pub fn import_save_json(&mut self, raw: &str) -> Result<(), String> {
        let clean = raw.trim_start_matches('\u{feff}').trim();
        let save: GridSave =
            serde_json::from_str(clean).map_err(|e| format!("Invalid save file: {e}"))?;
        if save.pacman.player_id.trim().is_empty() {
            return Err("Save file is missing a valid player_id".to_string());
        }
        self.pacman = save.pacman;
        self.invaders = save.invaders;
        self.chess = save.chess;
        if !save.bookmarks.is_empty() {
            for bm in save.bookmarks {
                if !self.bookmarks.iter().any(|existing| existing.url == bm.url) {
                    self.bookmarks.push(bm);
                }
            }
        }
        self.save();
        Ok(())
    }

    pub fn is_bookmarked(&self, url: &str) -> bool {
        self.bookmarks.iter().any(|b| b.url == url)
    }

    pub fn toggle_bookmark(&mut self, title: String, url: String) -> bool {
        if let Some(pos) = self.bookmarks.iter().position(|b| b.url == url) {
            self.bookmarks.remove(pos);
            self.save();
            false
        } else {
            let clean_title = if title.trim().is_empty() {
                url.clone()
            } else {
                title
            };
            self.bookmarks.push(Bookmark {
                id: format!("bm-{}", Utc::now().timestamp_millis()),
                title: clean_title,
                url,
                folder: None,
                created_at: Utc::now(),
            });
            self.save();
            true
        }
    }

    pub fn upsert_credential(&mut self, origin: String, username: String, password: String) {
        let clean_origin = origin.trim().to_ascii_lowercase();
        let clean_user = username.trim().to_string();
        if clean_origin.is_empty() || clean_user.is_empty() || password.is_empty() {
            return;
        }
        if let Some(existing) = self
            .saved_credentials
            .iter_mut()
            .find(|c| c.origin.eq_ignore_ascii_case(&clean_origin) && c.username == clean_user)
        {
            existing.password = password;
            existing.updated_at = Utc::now();
        } else {
            self.saved_credentials.insert(
                0,
                SavedCredential {
                    id: format!("cred-{}-{}", Utc::now().timestamp_millis(), self.saved_credentials.len()),
                    origin: clean_origin,
                    username: clean_user,
                    password,
                    updated_at: Utc::now(),
                },
            );
        }
    }

    pub fn delete_credential(&mut self, id: &str) {
        self.saved_credentials.retain(|c| c.id != id);
        self.unreadable_credentials
            .retain(|e| e.get("id").and_then(|v| v.as_str()) != Some(id));
        crate::credential_store::forget_saved_login(id);
    }

    pub fn import_credentials_csv(&mut self, csv_text: &str) -> usize {
        fn parse_csv_line(line: &str) -> Vec<String> {
            let mut cols = Vec::new();
            let mut cur = String::new();
            let mut in_quotes = false;
            let mut chars = line.chars().peekable();
            while let Some(c) = chars.next() {
                if in_quotes {
                    if c == '"' {
                        if chars.peek() == Some(&'"') {
                            chars.next();
                            cur.push('"');
                        } else {
                            in_quotes = false;
                        }
                    } else {
                        cur.push(c);
                    }
                } else if c == '"' {
                    in_quotes = true;
                } else if c == ',' {
                    cols.push(cur.trim().to_string());
                    cur.clear();
                } else {
                    cur.push(c);
                }
            }
            cols.push(cur.trim().to_string());
            cols
        }

        let mut lines = csv_text.lines().filter(|l| !l.trim().is_empty());
        let Some(first) = lines.next() else {
            return 0;
        };
        let header = parse_csv_line(first);
        let lower_hdr: Vec<String> = header.iter().map(|h| h.to_ascii_lowercase()).collect();
        let is_header = lower_hdr.iter().any(|h| h == "url" || h == "username" || h == "password");
        let (url_idx, user_idx, pass_idx) = if is_header {
            let u = lower_hdr.iter().position(|h| h == "url" || h == "origin").unwrap_or(1);
            let usr = lower_hdr.iter().position(|h| h == "username" || h == "user").unwrap_or(2);
            let pwd = lower_hdr.iter().position(|h| h == "password" || h == "pass").unwrap_or(3);
            (u, usr, pwd)
        } else {
            (1, 2, 3)
        };

        let mut added = 0usize;
        let mut handle_row = |cols: Vec<String>| {
            let url_raw = cols.get(url_idx).cloned().unwrap_or_default();
            let user = cols.get(user_idx).cloned().unwrap_or_default();
            let pass = cols.get(pass_idx).cloned().unwrap_or_default();
            if user.is_empty() || pass.is_empty() || url_raw.is_empty() {
                return;
            }
            let origin = url::Url::parse(&url_raw)
                .ok()
                .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
                .unwrap_or_else(|| url_raw.to_ascii_lowercase());
            let before = self.saved_credentials.len();
            self.upsert_credential(origin, user, pass);
            if self.saved_credentials.len() > before {
                added += 1;
            }
        };

        if !is_header {
            handle_row(header);
        }
        for line in lines {
            handle_row(parse_csv_line(line));
        }
        if added > 0 {
            self.save();
        }
        added
    }

    pub fn upsert_couch_addon(&mut self, addon: CouchAddon) {
        let norm_url = addon.manifest_url.trim().to_ascii_lowercase();
        let norm_id = addon.id.trim().to_ascii_lowercase();
        if let Some(existing) = self.couch.addons.iter_mut().find(|a| {
            (!norm_url.is_empty() && a.manifest_url.trim().to_ascii_lowercase() == norm_url)
                || (!norm_id.is_empty() && a.id.trim().to_ascii_lowercase() == norm_id)
        }) {
            let preserve_builtin = existing.builtin;
            let preserve_enabled = existing.enabled;
            *existing = addon;
            if preserve_builtin {
                existing.builtin = true;
            }
            existing.enabled = preserve_enabled;
        } else {
            self.couch.addons.push(addon);
        }
        self.save();
    }

    pub fn remove_couch_addon(&mut self, id_or_url: &str) -> bool {
        let needle = id_or_url.trim().to_ascii_lowercase();
        let before = self.couch.addons.len();
        self.couch.addons.retain(|a| {
            a.id.trim().to_ascii_lowercase() != needle
                && a.manifest_url.trim().to_ascii_lowercase() != needle
        });
        let removed = self.couch.addons.len() != before;
        if removed {
            self.save();
        }
        removed
    }

    pub fn set_couch_addon_enabled(&mut self, id_or_url: &str, enabled: bool) {
        let needle = id_or_url.trim().to_ascii_lowercase();
        if let Some(a) = self.couch.addons.iter_mut().find(|a| {
            a.id.trim().to_ascii_lowercase() == needle
                || a.manifest_url.trim().to_ascii_lowercase() == needle
        }) {
            a.enabled = enabled;
            self.save();
        }
    }

    pub fn move_couch_addon(&mut self, id_or_url: &str, delta: i32) {
        let needle = id_or_url.trim().to_ascii_lowercase();
        let Some(pos) = self.couch.addons.iter().position(|a| {
            a.id.trim().to_ascii_lowercase() == needle
                || a.manifest_url.trim().to_ascii_lowercase() == needle
        }) else {
            return;
        };
        let target = (pos as isize + delta as isize)
            .clamp(0, self.couch.addons.len().saturating_sub(1) as isize) as usize;
        if target != pos {
            let item = self.couch.addons.remove(pos);
            self.couch.addons.insert(target, item);
            self.save();
        }
    }

    pub fn reset_couch_addons_to_defaults(&mut self) {
        self.couch.addons = default_couch_addons();
        self.couch.torrentio_default_seeded = true;
        self.save();
    }

    pub fn toggle_couch_library_item(&mut self, mut item: CouchLibraryItem) -> bool {
        if item.id.trim().is_empty() {
            return false;
        }
        let id = item.id.clone();
        let item_type = item.item_type.clone();
        if let Some(pos) = self
            .couch
            .library
            .iter()
            .position(|x| x.id == id && x.item_type == item_type)
        {
            self.couch.library.remove(pos);
            self.save();
            false
        } else {
            item.added_at = Utc::now();
            self.couch.library.insert(0, item);
            self.save();
            true
        }
    }

    pub fn upsert_couch_watch_progress(&mut self, mut item: CouchWatchItem) {
        if item.id.trim().is_empty() {
            return;
        }
        item.updated_at = Utc::now();
        self.couch
            .continue_watching
            .retain(|x| !(x.id == item.id && x.item_type == item.item_type));
        self.couch.continue_watching.insert(0, item);
        self.couch.continue_watching.truncate(60);
        self.save();
    }

    pub fn remove_couch_watch_progress(&mut self, id: &str) {
        let before = self.couch.continue_watching.len();
        self.couch.continue_watching.retain(|x| x.id != id);
        if self.couch.continue_watching.len() != before {
            self.save();
        }
    }

    pub fn record_search_query(&mut self, query: &str) {
        let clean = query.split_whitespace().collect::<Vec<_>>().join(" ");
        if clean.is_empty() || clean.len() > 240 {
            return;
        }
        let lower = clean.to_ascii_lowercase();
        self.search
            .recent_queries
            .retain(|q| q.to_ascii_lowercase() != lower);
        self.search.recent_queries.insert(0, clean);
        self.search.recent_queries.truncate(30);
        self.save_debounced();
    }

    pub fn remove_search_query(&mut self, query: &str) {
        let needle = query.trim().to_ascii_lowercase();
        let before = self.search.recent_queries.len();
        self.search
            .recent_queries
            .retain(|q| q.trim().to_ascii_lowercase() != needle);
        if self.search.recent_queries.len() != before {
            self.save();
        }
    }

    pub fn clear_search_queries(&mut self) {
        if !self.search.recent_queries.is_empty() {
            self.search.recent_queries.clear();
            self.save();
        }
    }

    pub fn upsert_agent_thread(&mut self, mut thread: AgentThread) {
        let id = thread.id.trim().to_string();
        if id.is_empty() {
            return;
        }
        thread.id = id.clone();
        if thread.turns.len() > 12 {
            let skip = thread.turns.len() - 12;
            thread.turns = thread.turns.into_iter().skip(skip).collect();
        }
        if thread.title.trim().is_empty() {
            thread.title = thread
                .turns
                .first()
                .map(|t| t.query.chars().take(60).collect())
                .unwrap_or_else(|| "Research Thread".to_string());
        } else {
            thread.title = thread.title.trim().chars().take(80).collect();
        }
        if thread.updated_at.trim().is_empty() {
            thread.updated_at = chrono::Utc::now().to_rfc3339();
        }
        self.search.agent_threads.retain(|t| t.id != id);
        self.search.agent_threads.insert(0, thread);
        self.search.agent_threads.truncate(20);
        self.save();
    }

    pub fn delete_agent_thread(&mut self, id: &str) {
        let before = self.search.agent_threads.len();
        self.search.agent_threads.retain(|t| t.id != id);
        if self.search.agent_threads.len() != before {
            self.save();
        }
    }

    pub fn clear_agent_threads(&mut self) {
        if !self.search.agent_threads.is_empty() {
            self.search.agent_threads.clear();
            self.save();
        }
    }

    pub fn connect_agent_account(&mut self, provider: &str) {
        let norm = match provider.trim().to_ascii_lowercase().as_str() {
            "web:gemini" | "gemini" => "web:gemini",
            "web:perplexity" | "perplexity" => "web:perplexity",
            "web:chatgpt" | "chatgpt" => "web:chatgpt",
            "web:claude" | "claude" => "web:claude",
            "web:muse" | "muse" => "web:muse",
            _ => return,
        };
        if !self.search.agent_connected_accounts.iter().any(|p| p == norm) {
            self.search.agent_connected_accounts.push(norm.to_string());
            self.save();
        }
    }

    pub fn disconnect_agent_account(&mut self, provider: &str) {
        let norm = match provider.trim().to_ascii_lowercase().as_str() {
            "web:gemini" | "gemini" => "web:gemini",
            "web:perplexity" | "perplexity" => "web:perplexity",
            "web:chatgpt" | "chatgpt" => "web:chatgpt",
            "web:claude" | "claude" => "web:claude",
            "web:muse" | "muse" => "web:muse",
            _ => return,
        };
        let before = self.search.agent_connected_accounts.len();
        self.search.agent_connected_accounts.retain(|p| p != norm);
        let mut changed = self.search.agent_connected_accounts.len() != before;
        if self.search.agent_provider.eq_ignore_ascii_case(norm) {
            self.search.agent_provider = "auto".to_string();
            changed = true;
        }
        if changed {
            self.save();
        }
    }

    pub fn set_search_domain_rule(&mut self, domain: &str, action: &str) {
        let clean = normalize_search_domain(domain);
        if clean.is_empty() || !clean.contains('.') {
            return;
        }
        self.search.boosted_domains.retain(|d| d != &clean);
        self.search.blocked_domains.retain(|d| d != &clean);
        match action.trim().to_ascii_lowercase().as_str() {
            "boost" => {
                self.search.boosted_domains.push(clean);
                self.search.boosted_domains.sort();
            }
            "block" => {
                self.search.blocked_domains.push(clean);
                self.search.blocked_domains.sort();
            }
            _ => {}
        }
        self.save();
    }

    pub fn set_search_shortcuts(&mut self, shortcuts: Vec<SearchShortcut>) {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        for s in shortcuts {
            let url = s.url.trim().to_string();
            let valid_url = url.starts_with("http://")
                || url.starts_with("https://")
                || url.starts_with("grid://");
            if !valid_url {
                continue;
            }
            let key = url.to_ascii_lowercase();
            if !seen.insert(key) {
                continue;
            }
            let title = {
                let t = s.title.trim();
                if t.is_empty() {
                    url::Url::parse(&url)
                        .ok()
                        .and_then(|u| u.host_str().map(|h| h.trim_start_matches("www.").to_string()))
                        .unwrap_or_else(|| url.clone())
                } else {
                    t.chars().take(40).collect()
                }
            };
            out.push(SearchShortcut { title, url });
            if out.len() >= 12 {
                break;
            }
        }
        self.search.pinned_shortcuts = out;
        self.save();
    }
}

/// Returns true when a download file exists at `path` with the exact
/// expected `total_bytes`, all bytes have been received, and no sibling
/// `.crdownload` temporary file remains.
pub fn is_download_finalized_on_disk(path: &str, bytes_received: u64, total_bytes: u64) -> bool {
    if path.trim().is_empty() || total_bytes == 0 || bytes_received < total_bytes {
        return false;
    }
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() || meta.len() != total_bytes {
        return false;
    }
    !PathBuf::from(format!("{path}.crdownload")).exists()
}

/// Reconciles an in-flight download record loaded from disk after a previous
/// session closed. Returns true if `dl.status` was changed.
pub fn reconcile_stale_download(dl: &mut DownloadEntry) -> bool {
    if matches!(dl.status.as_str(), "In Progress" | "Started" | "Paused") {
        dl.status = if is_download_finalized_on_disk(&dl.path, dl.bytes_received, dl.total_bytes) {
            "Completed"
        } else {
            "Interrupted"
        }
        .to_string();
        true
    } else {
        false
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct DetectedBrowser {
    pub id: String,
    pub name: String,
    pub count: usize,
    #[serde(skip_serializing)]
    pub path: PathBuf,
    #[serde(default)]
    pub has_logins: bool,
}

fn collect_chromium_bookmarks(node: &serde_json::Value, out: &mut Vec<(String, String)>) {
    if let Some(t) = node.get("type").and_then(|v| v.as_str())
        && t == "url"
        && let Some(url) = node.get("url").and_then(|v| v.as_str())
    {
        let title = node
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or(url)
            .to_string();
        if url.starts_with("http://") || url.starts_with("https://") {
            out.push((title, url.to_string()));
        }
    }
    if let Some(children) = node.get("children").and_then(|v| v.as_array()) {
        for c in children {
            collect_chromium_bookmarks(c, out);
        }
    }
}

fn read_firefox_bookmarks(path: &Path) -> Vec<(String, String)> {
    let tmp_dir = std::env::temp_dir();
    let stamp = format!(
        "grid-ff-{}-{}",
        std::process::id(),
        Utc::now().timestamp_nanos_opt().unwrap_or(0)
    );
    let tmp_db = tmp_dir.join(format!("{stamp}.sqlite"));
    if fs::copy(path, &tmp_db).is_err() {
        return Vec::new();
    }
    for suffix in ["-wal", "-shm"] {
        let src_side = PathBuf::from(format!("{}{}", path.display(), suffix));
        if src_side.is_file() {
            let dst_side = PathBuf::from(format!("{}{}", tmp_db.display(), suffix));
            let _ = fs::copy(&src_side, &dst_side);
        }
    }

    let mut out = Vec::new();
    if let Ok(conn) = rusqlite::Connection::open_with_flags(
        &tmp_db,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
    ) && let Ok(mut stmt) = conn.prepare(
        "SELECT COALESCE(NULLIF(mb.title, ''), NULLIF(mp.title, ''), mp.url), mp.url \
         FROM moz_bookmarks mb \
         JOIN moz_places mp ON mb.fk = mp.id \
         WHERE mb.type = 1 AND (mp.url LIKE 'http://%' OR mp.url LIKE 'https://%') \
         ORDER BY mb.dateAdded ASC",
    ) && let Ok(rows) = stmt.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    }) {
        for r in rows.flatten() {
            out.push(r);
        }
    }

    let _ = fs::remove_file(&tmp_db);
    for suffix in ["-wal", "-shm"] {
        let _ = fs::remove_file(format!("{}{}", tmp_db.display(), suffix));
    }
    out
}

pub fn read_chromium_bookmarks(path: &Path) -> Vec<(String, String)> {
    if path.file_name().and_then(|n| n.to_str()) == Some("places.sqlite") {
        return read_firefox_bookmarks(path);
    }
    let Ok(raw) = fs::read_to_string(path) else {
        return Vec::new();
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(raw.trim_start_matches('\u{feff}')) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if let Some(roots) = val.get("roots").and_then(|v| v.as_object()) {
        for (_k, root_node) in roots {
            collect_chromium_bookmarks(root_node, &mut out);
        }
    }
    out
}

fn friendly_browser_name(path: &Path) -> (String, String) {
    let full = path.to_string_lossy();
    let lower = full.to_ascii_lowercase().replace('\\', "/");
    let profile_tag = path
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        .filter(|p| *p != "Default" && *p != "Opera Stable" && *p != "Opera GX Stable")
        .map(|p| format!(" ({p})"))
        .unwrap_or_default();

    let (id_base, label) = if lower.contains("/perplexity/comet/") {
        ("comet", "Comet")
    } else if lower.contains("/org.mozilla.firefox/") || lower.contains("/mozilla/firefox/") {
        ("firefox", "Firefox")
    } else if lower.contains("librewolf") {
        ("librewolf", "LibreWolf")
    } else if lower.contains("waterfox") {
        ("waterfox", "Waterfox")
    } else if lower.contains("zen_browser") || lower.contains("/.zen/") || lower.contains("/zen/") {
        ("zen", "Zen Browser")
    } else if lower.contains("/floorp/") {
        ("floorp", "Floorp")
    } else if lower.contains("/google/chrome/") || lower.contains("/google-chrome/") || lower.contains("/com.google.chrome") {
        ("chrome", "Google Chrome")
    } else if lower.contains("/microsoft/edge/") || lower.contains("/microsoft-edge/") || lower.contains("/com.microsoft.edge") {
        ("edge", "Microsoft Edge")
    } else if lower.contains("/bravesoftware/brave-browser/") || lower.contains("/com.brave.browser") {
        ("brave", "Brave")
    } else if lower.contains("/opera gx stable/") {
        ("operagx", "Opera GX")
    } else if lower.contains("/opera stable/") || lower.contains("/opera/") {
        ("opera", "Opera")
    } else if lower.contains("/vivaldi/") || lower.contains("/com.vivaldi.vivaldi") {
        ("vivaldi", "Vivaldi")
    } else if lower.contains("/arc/") {
        ("arc", "Arc")
    } else if lower.contains("ungoogled") {
        ("ungoogled-chromium", "Ungoogled Chromium")
    } else if lower.contains("/chromium/") || lower.contains("/org.chromium.chromium") {
        ("chromium", "Chromium")
    } else {
        let fallback = path
            .parent()
            .and_then(|p| p.parent())
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .unwrap_or("Browser");
        return (
            format!("other-{}", fallback.to_ascii_lowercase()),
            format!("{fallback}{profile_tag}"),
        );
    };
    (format!("{id_base}{profile_tag}"), format!("{label}{profile_tag}"))
}

fn scan_for_bookmarks(dir: &Path, depth: usize, max_depth: usize, out: &mut Vec<PathBuf>) {
    if depth > max_depth {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() {
            continue;
        }
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        let p = entry.path();
        if ft.is_file() && (name_str == "Bookmarks" || name_str == "places.sqlite") {
            out.push(p);
            continue;
        }
        if !ft.is_dir() {
            continue;
        }
        if matches!(
            name_str.as_ref(),
            "Temp"
                | "Packages"
                | "CrashDumps"
                | "Crashpad"
                | "Crash Reports"
                | "Pending Pings"
                | "Programs"
                | "D3DSCache"
                | "CEF"
                | "pip"
                | "npm-cache"
                | "cache"
                | "Cache"
                | "Code Cache"
                | "GPUCache"
                | "DawnCache"
                | "GrShaderCache"
                | "ShaderCache"
                | "mesa_shader_cache"
                | "extensions"
                | "Extensions"
                | "Service Worker"
                | "IndexedDB"
                | "Local Storage"
                | "Session Storage"
                | "blob_storage"
                | "storage"
                | "datareporting"
                | "security_state"
                | ".ld.so"
                | "Application Data"
                | "node_modules"
                | ".git"
        ) {
            continue;
        }
        if depth == 0 && name_str == "Microsoft" {
            let edge = p.join("Edge");
            if edge.is_dir() {
                scan_for_bookmarks(&edge, depth + 1, max_depth, out);
            }
            continue;
        }
        scan_for_bookmarks(&p, depth + 1, max_depth, out);
    }
}

pub fn detect_installed_browsers() -> Vec<DetectedBrowser> {
    let mut bookmark_files = Vec::new();
    if let Some(local) = dirs::data_local_dir() {
        scan_for_bookmarks(&local, 0, 4, &mut bookmark_files);
    }
    if let Some(roaming) = dirs::data_dir() {
        scan_for_bookmarks(&roaming, 0, 4, &mut bookmark_files);
    }
    #[cfg(target_os = "linux")]
    {
        if let Some(cfg) = dirs::config_dir() {
            scan_for_bookmarks(&cfg, 0, 4, &mut bookmark_files);
        }
        if let Some(home) = dirs::home_dir() {
            for rel in [".mozilla", ".librewolf", ".waterfox", ".zen"] {
                let d = home.join(rel);
                if d.is_dir() {
                    scan_for_bookmarks(&d, 0, 4, &mut bookmark_files);
                }
            }
            for rel in [".var/app", "snap"] {
                let d = home.join(rel);
                if d.is_dir() {
                    scan_for_bookmarks(&d, 0, 6, &mut bookmark_files);
                }
            }
        }
    }

    let mut seen_paths = HashSet::new();
    let mut results = Vec::new();
    for path in bookmark_files {
        if !seen_paths.insert(path.clone()) {
            continue;
        }
        let count = read_chromium_bookmarks(&path).len();
        let has_logins = path
            .parent()
            .map(|dir| dir.join("Login Data").is_file() || dir.join("logins.json").is_file())
            .unwrap_or(false);
        if count == 0 && !has_logins {
            continue;
        }
        let (id, name) = friendly_browser_name(&path);
        results.push(DetectedBrowser {
            id,
            name,
            count,
            path,
            has_logins,
        });
    }
    results.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.name.cmp(&b.name)));
    results
}

/// Resolves user input from the omnibox or search bar into a navigable URL.
pub fn resolve_omnibox_input(raw: &str, search_engine: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "grid://newtab".to_string();
    }
    if let Some(rest) = trimmed.strip_prefix("pacbrowse://") {
        return format!("grid://{rest}");
    }
    if trimmed.starts_with("grid://")
        || trimmed.starts_with("stremio://")
        || trimmed.starts_with("http://")
        || trimmed.starts_with("https://")
        || trimmed.starts_with("file://")
        || trimmed.starts_with("about:")
    {
        return trimmed.to_string();
    }

    // Check if it looks like a domain or localhost:port
    let has_spaces = trimmed.contains(' ');
    let looks_like_host = !has_spaces
        && (trimmed.starts_with("localhost")
            || trimmed.starts_with("127.0.0.1")
            || (trimmed.contains('.')
                && !trimmed.starts_with('.')
                && !trimmed.ends_with('.')
                && trimmed
                    .split('.')
                    .next_back()
                    .map(|tld| tld.len() >= 2 && tld.chars().all(|c| c.is_ascii_alphanumeric() || c == ':' || c == '/'))
                    .unwrap_or(false)));

    if looks_like_host {
        return format!("https://{trimmed}");
    }

    let encoded: String = url::form_urlencoded::byte_serialize(trimmed.as_bytes()).collect();
    match search_engine {
        "grid" => format!("grid://search?q={encoded}"),
        "duckduckgo" => format!("https://duckduckgo.com/?q={encoded}"),
        "bing" => format!("https://www.bing.com/search?q={encoded}"),
        "brave" => format!("https://search.brave.com/search?q={encoded}"),
        _ => format!("https://www.google.com/search?q={encoded}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_extension_pins_roundtrip_and_legacy_default() {
        // Legacy profiles without the field load with no pins.
        let legacy: Settings = serde_json::from_str("{}").unwrap();
        assert!(legacy.pinned_extension_ids.is_empty());
        assert!(!legacy.is_extension_pinned("abcdefghijklmnopabcdefghijklmnop"));

        let mut s = Settings::default();
        s.set_extension_pinned("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", true);
        s.set_extension_pinned("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", true);
        // Re-pinning must not duplicate or reorder.
        s.set_extension_pinned("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", true);
        assert_eq!(
            s.pinned_extension_ids,
            vec![
                "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".to_string(),
                "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb".to_string()
            ]
        );
        assert!(s.is_extension_pinned("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"));
        s.set_extension_pinned("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", false);
        assert_eq!(
            s.pinned_extension_ids,
            vec!["bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb".to_string()]
        );
        // Serializes under the stable field name.
        let json = serde_json::to_string(&s).unwrap();
        assert!(json.contains("\"pinned_extension_ids\""));
    }

    #[test]
    fn test_resolve_omnibox_input() {
        assert_eq!(resolve_omnibox_input("", "google"), "grid://newtab");
        assert_eq!(
            resolve_omnibox_input("example.com", "google"),
            "https://example.com"
        );
        assert_eq!(
            resolve_omnibox_input("https://rust-lang.org", "google"),
            "https://rust-lang.org"
        );
        assert_eq!(
            resolve_omnibox_input("pacman arcade", "google"),
            "https://www.google.com/search?q=pacman+arcade"
        );
        assert_eq!(
            resolve_omnibox_input("localhost:8080", "google"),
            "https://localhost:8080"
        );
    }

    #[test]
    fn test_export_and_import_save() {
        let mut d1 = BrowserData::default();
        d1.pacman.username = Some("PacKing".to_string());
        d1.pacman.high_score = 4200;
        d1.pacman.best_level = 5;
        d1.invaders.high_score = 9800;
        d1.invaders.best_level = 7;
        d1.invaders.games_played = 3;
        d1.chess.high_score = 3600;
        d1.chess.best_level = 3;
        d1.chess.games_played = 2;
        let json = d1.export_save_json();

        let mut d2 = BrowserData::default();
        assert!(d2.import_save_json(&json).is_ok());
        assert_eq!(d2.pacman.username.as_deref(), Some("PacKing"));
        assert_eq!(d2.pacman.high_score, 4200);
        assert_eq!(d2.pacman.best_level, 5);
        assert_eq!(d2.pacman.player_id, d1.pacman.player_id);
        assert_eq!(d2.invaders.high_score, 9800);
        assert_eq!(d2.invaders.best_level, 7);
        assert_eq!(d2.invaders.games_played, 3);
        assert_eq!(d2.chess.high_score, 3600);
        assert_eq!(d2.chess.best_level, 3);
        assert_eq!(d2.chess.games_played, 2);
    }

    #[test]
    fn test_detect_installed_browsers_does_not_hang() {
        let start = std::time::Instant::now();
        let browsers = detect_installed_browsers();
        assert!(start.elapsed().as_secs_f32() < 5.0);
        let _ = browsers.len();
    }

    #[test]
    fn test_import_credentials_csv_and_firefox_sqlite() {
        let mut d = BrowserData::default();
        let csv = "name,url,username,password\nGoogle,https://accounts.google.com,sage@gmail.com,s3cr3t!\nGitHub,https://github.com,\"sage,dev\",\"p\"\"ass\"\n";
        let added = d.import_credentials_csv(csv);
        assert_eq!(added, 2);
        assert_eq!(d.saved_credentials[0].origin, "github.com");
        assert_eq!(d.saved_credentials[0].password, "p\"ass");
        assert_eq!(d.saved_credentials[1].origin, "accounts.google.com");

        let db_path = std::env::temp_dir().join("grid_test_places").join("places.sqlite");
        let _ = fs::create_dir_all(db_path.parent().unwrap());
        {
            let conn = rusqlite::Connection::open(&db_path).unwrap();
            conn.execute_batch(
                "CREATE TABLE moz_places (id INTEGER PRIMARY KEY, url TEXT, title TEXT);
                 CREATE TABLE moz_bookmarks (id INTEGER PRIMARY KEY, type INTEGER, fk INTEGER, title TEXT, dateAdded INTEGER);
                 INSERT INTO moz_places VALUES (1, 'https://example.org', 'Example');
                 INSERT INTO moz_bookmarks VALUES (1, 1, 1, 'My Example', 100);",
            )
            .unwrap();
        }
        let bms = read_chromium_bookmarks(&db_path);
        assert_eq!(bms, vec![("My Example".to_string(), "https://example.org".to_string())]);
        let _ = fs::remove_dir_all(db_path.parent().unwrap());
    }
    fn legacy_profile_json() -> String {
        // Synthetic credentials only: never test with real logins.
        serde_json::json!({
            "saved_credentials": [
                {
                    "id": "cred-synthetic-1",
                    "origin": "example.com",
                    "username": "synthetic-user",
                    "password": "synthetic-password-one",
                    "updated_at": "2026-12-14T00:00:00Z"
                },
                {
                    "id": "cred-synthetic-2",
                    "origin": "example.org",
                    "username": "synthetic-user-2",
                    "password": "synthetic-password-two",
                    "updated_at": "2026-12-14T00:00:00Z"
                }
            ]
        })
        .to_string()
    }

    fn temp_profile_path(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "grid-cred-test-{}-{}-{}",
            tag,
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        fs::create_dir_all(&dir).unwrap();
        dir.join("browser_data.json")
    }

    #[test]
    fn legacy_plaintext_logins_migrate_without_loss_or_plaintext() {
        use crate::credential_store::test_support::FakeBackend;
        let path = temp_profile_path("migrate");
        fs::write(&path, legacy_profile_json()).unwrap();
        let backend = FakeBackend::default();

        let data = BrowserData::load_from(&path, &backend);
        assert_eq!(data.saved_credentials.len(), 2);
        assert_eq!(data.saved_credentials[0].password, "synthetic-password-one");
        assert_eq!(data.saved_credentials[1].password, "synthetic-password-two");

        let on_disk = fs::read_to_string(&path).unwrap();
        assert!(!on_disk.contains("synthetic-password-one"));
        assert!(!on_disk.contains("synthetic-password-two"));
        assert!(!on_disk.contains("\"password\""));
        assert!(on_disk.contains("password_protected"));

        // Reloading the migrated store recovers the same logins.
        let reloaded = BrowserData::load_from(&path, &backend);
        assert_eq!(reloaded.saved_credentials.len(), 2);
        assert_eq!(reloaded.saved_credentials[0].username, "synthetic-user");
        assert_eq!(reloaded.saved_credentials[1].password, "synthetic-password-two");
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn failed_migration_leaves_legacy_store_untouched() {
        use crate::credential_store::test_support::FakeBackend;
        let path = temp_profile_path("fail");
        let legacy = legacy_profile_json();
        fs::write(&path, &legacy).unwrap();
        let backend = FakeBackend::failing();

        // Logins stay usable in memory, and the legacy file is byte-identical
        // so nothing is lost while protection is unavailable.
        let data = BrowserData::load_from(&path, &backend);
        assert_eq!(data.saved_credentials.len(), 2);
        assert_eq!(fs::read_to_string(&path).unwrap(), legacy);
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn unreadable_protected_login_is_preserved_verbatim() {
        use crate::credential_store::test_support::FakeBackend;
        let path = temp_profile_path("unreadable");
        // A protected entry whose secret is not in this backend's store
        // (keyring locked, profile copied from another machine, ...).
        let profile = serde_json::json!({
            "saved_credentials": [{
                "id": "cred-synthetic-3",
                "origin": "example.net",
                "username": "synthetic-user-3",
                "password_protected": {
                    "scheme": "secret-service-v1",
                    "account": "saved-login:cred-synthetic-3"
                },
                "updated_at": "2026-12-14T00:00:00Z"
            }]
        })
        .to_string();
        fs::write(&path, &profile).unwrap();
        let backend = FakeBackend::default();

        let data = BrowserData::load_from(&path, &backend);
        assert!(data.saved_credentials.is_empty());
        assert_eq!(data.unreadable_credentials.len(), 1);

        // Saving other profile changes must not drop the unreadable entry.
        data.save_to(&path, &backend, false).unwrap();
        let on_disk = fs::read_to_string(&path).unwrap();
        assert!(on_disk.contains("cred-synthetic-3"));
        assert!(on_disk.contains("saved-login:cred-synthetic-3"));
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn test_settings_diagnostics_default_off() {
        let defaults = Settings::default();
        assert!(!defaults.diagnostics_remote_debugging);
        assert!(!defaults.diagnostics_chrome_user_agent);

        let legacy: Settings = serde_json::from_str(r#"{"adblock_enabled": true}"#).unwrap();
        assert!(!legacy.diagnostics_remote_debugging);
        assert!(!legacy.diagnostics_chrome_user_agent);
    }

    #[test]
    fn test_grid_save_excludes_credentials() {
        let mut data = BrowserData::default();
        data.pacman.high_score = 12345;
        data.invaders.high_score = 23456;
        data.chess.high_score = 34567;
        // Synthetic credentials only — must never leak into .grid exports.
        data.upsert_credential(
            "secret-vault.example.test".to_string(),
            "synthetic-login-user".to_string(),
            "synthetic-top-secret-pass-999".to_string(),
        );
        assert_eq!(data.saved_credentials.len(), 1);

        let json = data.export_save_json();
        let parsed: GridSave = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed.pacman.high_score, 12345);
        assert_eq!(parsed.invaders.high_score, 23456);
        assert_eq!(parsed.chess.high_score, 34567);
        assert!(json.contains("12345"));
        assert!(json.contains("23456"));
        assert!(json.contains("34567"));

        for forbidden in [
            "saved_credentials",
            "secret-vault.example.test",
            "synthetic-login-user",
            "synthetic-top-secret-pass-999",
            "password",
        ] {
            assert!(
                !json.contains(forbidden),
                ".grid save export must not contain `{forbidden}`"
            );
        }
    }

    #[test]
    fn test_download_finalized_and_stale_reconciliation() {
        let dir = std::env::temp_dir().join(format!(
            "grid-dl-reconcile-test-{}",
            Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        fs::create_dir_all(&dir).unwrap();
        let final_path = dir.join("setup.exe");
        let payload = b"hello world 12345";
        fs::write(&final_path, payload).unwrap();
        let path_str = final_path.to_string_lossy().to_string();
        let len = payload.len() as u64;

        let make_dl = |status: &str, path: &str, recv: u64, tot: u64| DownloadEntry {
            id: "dl-test".to_string(),
            filename: "setup.exe".to_string(),
            url: "https://example.com/setup.exe".to_string(),
            path: path.to_string(),
            status: status.to_string(),
            started_at: Utc::now(),
            bytes_received: recv,
            total_bytes: tot,
        };

        // Exact-size file without .crdownload reconciles to Completed.
        assert!(is_download_finalized_on_disk(&path_str, len, len));
        let mut dl = make_dl("In Progress", &path_str, len, len);
        assert!(reconcile_stale_download(&mut dl));
        assert_eq!(dl.status, "Completed");

        // Already Completed entry is untouched.
        assert!(!reconcile_stale_download(&mut dl));
        assert_eq!(dl.status, "Completed");

        // Wrong size reconciles to Interrupted.
        assert!(!is_download_finalized_on_disk(&path_str, len + 10, len + 10));
        let mut dl_short = make_dl("Paused", &path_str, len + 10, len + 10);
        assert!(reconcile_stale_download(&mut dl_short));
        assert_eq!(dl_short.status, "Interrupted");

        // Missing file reconciles to Interrupted.
        let missing = dir.join("missing.exe").to_string_lossy().to_string();
        assert!(!is_download_finalized_on_disk(&missing, len, len));
        let mut dl_missing = make_dl("Started", &missing, len, len);
        assert!(reconcile_stale_download(&mut dl_missing));
        assert_eq!(dl_missing.status, "Interrupted");

        // Sibling .crdownload file prevents marking Completed.
        let crdl = PathBuf::from(format!("{path_str}.crdownload"));
        fs::write(&crdl, b"partial").unwrap();
        assert!(!is_download_finalized_on_disk(&path_str, len, len));
        let mut dl_crdl = make_dl("In Progress", &path_str, len, len);
        assert!(reconcile_stale_download(&mut dl_crdl));
        assert_eq!(dl_crdl.status, "Interrupted");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_couch_state_defaults_and_legacy_deserialization() {
        let legacy: BrowserData = serde_json::from_str("{}").unwrap();
        assert_eq!(legacy.couch.settings.resolution_mode, "auto");
        assert_eq!(legacy.couch.settings.resolution_policy, "cap");
        assert!(legacy.couch.settings.exclude_cam);
        assert!(legacy.couch.settings.exclude_3d);
        assert!(legacy.couch.settings.exclude_dolby_vision);
        assert!(legacy.couch.settings.english_only);
        assert!(legacy.couch.settings.exclude_hardcoded_subs);
        assert_eq!(legacy.couch.settings.subtitle_language, "off");
        assert!(legacy.couch.settings.prefer_direct_play);
        assert!(legacy.couch.settings.auto_clear_cache);
        assert_eq!(legacy.couch.settings.max_cache_mb, 512);
        assert_eq!(legacy.couch.addons.len(), 5);
        assert!(legacy.couch.torrentio_default_seeded);
        assert!(
            legacy
                .couch
                .addons
                .iter()
                .any(|a| a.id == "com.linvo.cinemeta")
        );
        assert!(legacy.couch.addons.iter().any(|a| {
            a.id == "com.stremio.torrentio.addon"
                && a.manifest_url == "https://torrentio.strem.fun/manifest.json"
                && a.builtin
                && a.enabled
        }));
        assert!(
            legacy
                .couch
                .addons
                .iter()
                .any(|a| a.id == "org.stremio.opensubtitlesv3")
        );
    }

    #[test]
    fn test_one_time_torrentio_default_migration() {
        let dir = std::env::temp_dir().join(format!(
            "grid-torrentio-migrate-test-{}",
            Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        fs::create_dir_all(&dir).unwrap();

        // Pre-v0.12.1 profile without Torrentio gets it seeded once.
        let p1 = dir.join("legacy_no_torrentio.json");
        fs::write(
            &p1,
            r#"{"couch":{"addons":[{"id":"com.linvo.cinemeta","name":"Cinemeta","manifest_url":"https://v3-cinemeta.strem.io/manifest.json","enabled":true,"builtin":true}]}}"#,
        )
        .unwrap();
        let d1 = BrowserData::load_from(&p1, &PlatformBackend);
        assert!(d1.couch.torrentio_default_seeded);
        assert!(
            d1.couch
                .addons
                .iter()
                .any(|a| a.id == "com.stremio.torrentio.addon"
                    && a.manifest_url == "https://torrentio.strem.fun/manifest.json")
        );

        // User who already removed Torrentio after seeding does not get it re-added.
        let p2 = dir.join("removed_after_seed.json");
        fs::write(
            &p2,
            r#"{"couch":{"torrentio_default_seeded":true,"addons":[{"id":"com.linvo.cinemeta","name":"Cinemeta","manifest_url":"https://v3-cinemeta.strem.io/manifest.json","enabled":true,"builtin":true}]}}"#,
        )
        .unwrap();
        let d2 = BrowserData::load_from(&p2, &PlatformBackend);
        assert!(d2.couch.torrentio_default_seeded);
        assert!(
            !d2.couch
                .addons
                .iter()
                .any(|a| a.id == "com.stremio.torrentio.addon")
        );

        // User with custom Debrid Torrentio URL is not duplicated or overwritten.
        let p3 = dir.join("custom_debrid.json");
        let custom_url = "https://torrentio.strem.fun/realdebrid=xxx/manifest.json";
        fs::write(
            &p3,
            format!(
                r#"{{"couch":{{"addons":[{{"id":"com.stremio.torrentio.addon","name":"Torrentio RD","manifest_url":"{custom_url}","enabled":true,"builtin":false}}]}}}}"#
            ),
        )
        .unwrap();
        let d3 = BrowserData::load_from(&p3, &PlatformBackend);
        assert!(d3.couch.torrentio_default_seeded);
        let t_matches: Vec<_> = d3
            .couch
            .addons
            .iter()
            .filter(|a| a.manifest_url.contains("torrentio.strem.fun"))
            .collect();
        assert_eq!(t_matches.len(), 1);
        assert_eq!(t_matches[0].manifest_url, custom_url);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_couch_addons_library_and_progress_crud() {
        let mut data = BrowserData::default();
        let initial_len = data.couch.addons.len();

        let custom = CouchAddon {
            id: "com.example.test".to_string(),
            name: "Test Addon".to_string(),
            manifest_url: "https://example.com/manifest.json".to_string(),
            version: "1.0.0".to_string(),
            ..Default::default()
        };
        data.upsert_couch_addon(custom.clone());
        assert_eq!(data.couch.addons.len(), initial_len + 1);

        // Re-upserting same id updates in place without duplicating and keeps enabled state.
        data.set_couch_addon_enabled("com.example.test", false);
        let mut updated = custom;
        updated.version = "2.0.0".to_string();
        updated.enabled = true;
        data.upsert_couch_addon(updated);
        assert_eq!(data.couch.addons.len(), initial_len + 1);
        let entry = data
            .couch
            .addons
            .iter()
            .find(|a| a.id == "com.example.test")
            .unwrap();
        assert_eq!(entry.version, "2.0.0");
        assert!(!entry.enabled);

        // Move up and remove.
        data.move_couch_addon("com.example.test", -1);
        assert_eq!(
            data.couch.addons[initial_len - 1].id,
            "com.example.test"
        );
        assert!(data.remove_couch_addon("com.example.test"));
        assert!(!data.remove_couch_addon("com.example.test"));
        assert_eq!(data.couch.addons.len(), initial_len);

        // Library toggle.
        let lib = CouchLibraryItem {
            id: "tt1234567".to_string(),
            item_type: "movie".to_string(),
            name: "Demo".to_string(),
            ..Default::default()
        };
        assert!(data.toggle_couch_library_item(lib.clone()));
        assert_eq!(data.couch.library.len(), 1);
        assert!(!data.toggle_couch_library_item(lib));
        assert!(data.couch.library.is_empty());

        // Watch progress dedup & cap at 60.
        for i in 0..65u32 {
            data.upsert_couch_watch_progress(CouchWatchItem {
                id: format!("tt{i:07}"),
                item_type: "movie".to_string(),
                name: format!("Movie {i}"),
                position_sec: 12.0,
                duration_sec: 120.0,
                ..Default::default()
            });
        }
        assert_eq!(data.couch.continue_watching.len(), 60);
        assert_eq!(data.couch.continue_watching[0].id, "tt0000064");
        data.remove_couch_watch_progress("tt0000064");
        assert_eq!(data.couch.continue_watching.len(), 59);
    }

    #[test]
    fn test_resolve_omnibox_stremio_passthrough() {
        assert_eq!(
            resolve_omnibox_input("stremio://torrentio.strem.fun/manifest.json", "google"),
            "stremio://torrentio.strem.fun/manifest.json"
        );
    }

    #[test]
    fn test_legacy_v051_pacbrowse_profile_migration() {
        let dir = std::env::temp_dir().join(format!(
            "grid-v051-migrate-test-{}",
            Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("browser_data.json");
        let legacy_json = r#"{
            "settings": { "homepage": "pacbrowse://newtab" },
            "last_session": ["pacbrowse://newtab", "https://example.com"]
        }"#;
        fs::write(&path, legacy_json).unwrap();

        let data = BrowserData::load_from(&path, &PlatformBackend);
        assert_eq!(data.settings.homepage, "grid://newtab");
        assert_eq!(
            data.last_session,
            vec!["grid://newtab".to_string(), "https://example.com".to_string()]
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_grid_search_omnibox_and_state() {
        assert_eq!(Settings::default().search_engine, "grid");
        assert!(Settings::default().search_engine_migrated_to_grid);
        assert_eq!(
            resolve_omnibox_input("rust async await", "grid"),
            "grid://search?q=rust+async+await"
        );
        assert_eq!(
            resolve_omnibox_input("rust async await", "google"),
            "https://www.google.com/search?q=rust+async+await"
        );

        let mut d = BrowserData::default();
        d.record_search_query("  Rust   Lang ");
        d.record_search_query("Grid Browser");
        d.record_search_query("rust lang");
        assert_eq!(
            d.search.recent_queries,
            vec!["rust lang".to_string(), "Grid Browser".to_string()]
        );
        d.remove_search_query("GRID BROWSER");
        assert_eq!(d.search.recent_queries, vec!["rust lang".to_string()]);
        d.clear_search_queries();
        assert!(d.search.recent_queries.is_empty());

        d.set_search_domain_rule("https://www.Rust-Lang.org/docs", "boost");
        assert_eq!(d.search.boosted_domains, vec!["rust-lang.org".to_string()]);
        d.set_search_domain_rule("rust-lang.org", "block");
        assert!(d.search.boosted_domains.is_empty());
        assert_eq!(d.search.blocked_domains, vec!["rust-lang.org".to_string()]);
        d.set_search_domain_rule("www.rust-lang.org", "clear");
        assert!(d.search.blocked_domains.is_empty());

        d.set_search_shortcuts(vec![
            SearchShortcut {
                title: "GitHub".to_string(),
                url: "https://github.com".to_string(),
            },
            SearchShortcut {
                title: "Bad".to_string(),
                url: "javascript:alert(1)".to_string(),
            },
            SearchShortcut {
                title: "Dup".to_string(),
                url: "https://github.com".to_string(),
            },
        ]);
        assert_eq!(d.search.pinned_shortcuts.len(), 1);
        assert_eq!(d.search.pinned_shortcuts[0].url, "https://github.com");
    }

    #[test]
    fn test_one_time_search_engine_migration_to_grid() {
        let dir = std::env::temp_dir().join(format!(
            "grid-search-migrate-test-{}",
            Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        fs::create_dir_all(&dir).unwrap();

        // Pre-v0.8.0 profile with default "google" migrates once to "grid".
        let p1 = dir.join("google_default.json");
        fs::write(&p1, r#"{"settings":{"search_engine":"google"}}"#).unwrap();
        let d1 = BrowserData::load_from(&p1, &PlatformBackend);
        assert_eq!(d1.settings.search_engine, "grid");
        assert!(d1.settings.search_engine_migrated_to_grid);

        // User who explicitly chose DuckDuckGo keeps DuckDuckGo.
        let p2 = dir.join("ddg_user.json");
        fs::write(&p2, r#"{"settings":{"search_engine":"duckduckgo"}}"#).unwrap();
        let d2 = BrowserData::load_from(&p2, &PlatformBackend);
        assert_eq!(d2.settings.search_engine, "duckduckgo");
        assert!(d2.settings.search_engine_migrated_to_grid);

        // User who switches back to Google after migration stays on Google.
        let p3 = dir.join("google_after.json");
        fs::write(
            &p3,
            r#"{"settings":{"search_engine":"google","search_engine_migrated_to_grid":true}}"#,
        )
        .unwrap();
        let d3 = BrowserData::load_from(&p3, &PlatformBackend);
        assert_eq!(d3.settings.search_engine, "google");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_agent_connected_accounts_and_legacy_deserialization() {
        let legacy: SearchState = serde_json::from_str(r#"{"safe_search":"strict"}"#).unwrap();
        assert!(legacy.agent_connected_accounts.is_empty());
        assert_eq!(legacy.agent_personality, "balanced");

        let mut d = BrowserData::default();
        d.connect_agent_account("web:gemini");
        d.connect_agent_account("web:gemini");
        d.connect_agent_account("perplexity");
        d.connect_agent_account("muse");
        d.connect_agent_account("web:muse");
        d.connect_agent_account("invalid:nope");
        assert_eq!(
            d.search.agent_connected_accounts,
            vec![
                "web:gemini".to_string(),
                "web:perplexity".to_string(),
                "web:muse".to_string(),
            ]
        );

        d.search.agent_provider = "web:gemini".to_string();
        d.disconnect_agent_account("web:gemini");
        assert_eq!(
            d.search.agent_connected_accounts,
            vec!["web:perplexity".to_string(), "web:muse".to_string()]
        );
        assert_eq!(d.search.agent_provider, "auto");

        d.search.agent_provider = "web:muse".to_string();
        d.disconnect_agent_account("muse");
        assert_eq!(d.search.agent_connected_accounts, vec!["web:perplexity".to_string()]);
        assert_eq!(d.search.agent_provider, "auto");
    }

    #[test]
    fn test_theme_cursor_trail_settings_defaults_and_normalization() {
        let legacy: Settings = serde_json::from_str(r#"{"theme_accent":"cyber"}"#).unwrap();
        assert_eq!(legacy.custom_accent, "");
        assert_eq!(legacy.cursor_style, "theme");
        assert_eq!(legacy.cursor_size, "medium");
        assert!(legacy.cursor_on_web);
        assert_eq!(legacy.trail_style, "theme");
        assert_eq!(legacy.trail_trigger, "always");
        assert_eq!(legacy.trail_intensity, "medium");
        assert_eq!(legacy.trail_color, "theme");

        assert_eq!(sanitize_hex_color("#AA11ff"), "#aa11ff");
        assert_eq!(sanitize_hex_color("red"), "");
        assert_eq!(sanitize_hex_color("#123"), "");
        assert_eq!(normalize_cursor_style("RETICLE"), "reticle");
        assert_eq!(normalize_cursor_style("bogus"), "theme");
        assert_eq!(normalize_cursor_size("large"), "large");
        assert_eq!(normalize_cursor_size("xl"), "medium");
        assert_eq!(normalize_trail_style("constellation"), "constellation");
        assert_eq!(normalize_trail_style("nope"), "theme");
        assert_eq!(normalize_trail_trigger("drag"), "drag");
        assert_eq!(normalize_trail_trigger("bad"), "always");
        assert_eq!(normalize_trail_intensity("bold"), "bold");
        assert_eq!(normalize_trail_intensity("max"), "medium");
        assert_eq!(normalize_trail_color("rainbow"), "rainbow");
        assert_eq!(normalize_trail_color("pink"), "theme");

        let mut s = Settings::default();
        s.custom_accent = "#ff5500".to_string();
        s.custom_accent_2 = "#00ccaa".to_string();
        s.custom_bg = "#101218".to_string();
        s.cursor_style = "pixel".to_string();
        s.cursor_size = "large".to_string();
        s.cursor_on_web = false;
        s.trail_style = "sparks".to_string();
        s.trail_trigger = "click".to_string();
        s.trail_intensity = "bold".to_string();
        s.trail_color = "rainbow".to_string();
        let json = serde_json::to_string(&s).unwrap();
        let back: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(back.custom_accent, "#ff5500");
        assert_eq!(back.cursor_style, "pixel");
        assert_eq!(back.cursor_size, "large");
        assert!(!back.cursor_on_web);
        assert_eq!(back.trail_style, "sparks");
        assert_eq!(back.trail_trigger, "click");
        assert_eq!(back.trail_intensity, "bold");
        assert_eq!(back.trail_color, "rainbow");
    }
}
