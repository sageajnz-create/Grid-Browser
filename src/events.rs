use crate::extensions::ExtensionManifestInfo;
use crate::gamepad::GamepadEvent;
use crate::platform::BrowserExtensionInfo;
use std::path::PathBuf;

#[derive(Debug, Clone)]
pub enum UserEvent {
    ChromeIpc(String),
    PageIpc { tab_id: u64, raw: String },
    PageTitleChanged { tab_id: u64, title: String },
    PageUrlChanged { tab_id: u64, url: String, record_history: bool },
    AdBlocked { tab_id: u64 },
    NavigationOffline { tab_id: u64, failed_url: String },
    OpenNewTab { url: String },
    DownloadStarted {
        id: String,
        filename: String,
        url: String,
        path: String,
        total_bytes: u64,
    },
    DownloadProgress {
        id: String,
        bytes_received: u64,
        total_bytes: u64,
    },
    DownloadStateChanged {
        id: String,
        status: String,
        bytes_received: u64,
        total_bytes: u64,
        path: Option<String>,
    },
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    PollActiveDownloads,
    UpdateStatus { ok: bool, message: String },
    // Constructed by the WebKitGTK backend on Linux only.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    ResizeSplit { ratio: f64 },
    FocusWindow,
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    Relayout,
    /// True-fullscreen state changes: page HTML5 fullscreen requests
    /// (WebKitGTK signals on Linux, WebView2's
    /// ContainsFullScreenElementChanged on Windows) and the host's
    /// own F11 / Esc / titlebar drivers. The main.rs handler is the
    /// single applier and also drives the tao window state.
    FullscreenChanged { fullscreen: bool },
    OtherWindows(Vec<crate::window_ipc::WindowInfo>),
    ExtensionsUpdated(Vec<BrowserExtensionInfo>),
    ExtensionStatus { ok: bool, message: String },
    /// Result of a WireGuard connect/disconnect attempt. `enabled` is the
    /// state the user requested; the handler reconciles the persisted flag
    /// to `ok ? enabled : !enabled`.
    VpnStatus {
        ok: bool,
        message: String,
        enabled: bool,
    },
    DefaultBrowserStatus {
        is_default: bool,
        message: String,
    },
    ExtensionUnpacked {
        id: String,
        unpacked_dir: PathBuf,
        info: ExtensionManifestInfo,
    },
    Gamepad(GamepadEvent),
    CouchFetchResult {
        tab_id: u64,
        req_id: String,
        ok: bool,
        body: String,
        error: String,
    },
    CouchAddonInstalled {
        ok: bool,
        message: String,
        addon: Option<crate::state::CouchAddon>,
        open_couch: bool,
    },
    CouchInstallAddonUrl {
        url: String,
        open_couch: bool,
    },
    CouchExternalPlayerResult {
        tab_id: u64,
        ok: bool,
        message: String,
    },
    CouchStreamStarted {
        tab_id: u64,
        req_id: String,
        ok: bool,
        payload: serde_json::Value,
        error: String,
    },
    CouchCacheCleared {
        tab_id: Option<u64>,
        freed_bytes: u64,
        remaining_bytes: u64,
    },
    SearchResponse {
        tab_id: u64,
        req_id: String,
        payload: serde_json::Value,
    },
    SearchSuggestions {
        tab_id: Option<u64>,
        req_id: String,
        query: String,
        payload: serde_json::Value,
    },
    SearchHeadlines {
        tab_id: u64,
        payload: serde_json::Value,
    },
    AgentEvent {
        tab_id: u64,
        req_id: String,
        payload: serde_json::Value,
    },
    AgentWebPageLoaded {
        url: String,
    },
    AgentWorkerBridge {
        raw: String,
    },
}
