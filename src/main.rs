#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod adblock;
mod agent;
mod agent_web;
mod browser_import;
mod couch;
mod credential_store;
mod default_browser;
mod diagnostics;
mod events;
mod extension_id;
mod extensions;
mod fullscreen;
mod gamepad;
mod perf;
mod platform;
mod search;
mod side_panel;
mod split_view;
mod state;
mod streamer;
mod vpn;
mod window_ipc;

use chrono::Utc;
use events::UserEvent;
use platform::SharedBlockerState;
use serde::Deserialize;
use state::{Bookmark, BrowserData, DownloadEntry, LeaderboardEntry, resolve_omnibox_input};
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::{Arc, OnceLock, RwLock};
use tao::dpi::{LogicalPosition, LogicalSize};
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::window::{Window, WindowBuilder};
use wry::http::{Response, StatusCode};
use wry::{Rect, WebContext, WebView, WebViewBuilder};

const CHROME_HTML: &str = include_str!("../assets/chrome.html");
const COUCH_HTML: &str = include_str!("../assets/couch.html");
const SEARCH_HTML: &str = include_str!("../assets/search.html");
const AGENT_HTML: &str = include_str!("../assets/agent.html");
const FX_JS: &str = include_str!("../assets/fx.js");

/// The split-view divider strip (Windows and other non-Linux
/// platforms; Linux draws a native GTK divider instead). A thin
/// WebView filled with this page sits in the gap between the two
/// panes: themed to match the chrome (deep navy, gold accent on
/// hover/drag), with a dotted grip so it reads as draggable. The
/// host pushes the current geometry in via `__dividerGeom`; the page
/// reports drags back over IPC as absolute left-edge positions and
/// lets the host do the ratio math (`split_view::ratio_for_left`).
/// Double-click resets to an even split.
const SPLIT_DIVIDER_HTML: &str = r##"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="UTF-8">
<style>
    html, body {
        margin: 0; padding: 0; height: 100%; overflow: hidden;
    }
    body {
        box-sizing: border-box;
        background: #0e1014;
        border-left: 1px solid rgba(232, 226, 212, 0.14);
        border-right: 1px solid rgba(232, 226, 212, 0.14);
        cursor: ew-resize;
        display: flex; align-items: center; justify-content: center;
        -webkit-user-select: none; user-select: none;
        touch-action: none;
    }
    body:hover, body.drag { background: #1e222a; }
    .grip { display: flex; flex-direction: column; gap: 5px; align-items: center; }
    .grip i {
        width: 2px; height: 2px; border-radius: 50%;
        background: #999182; display: block;
    }
    body:hover .grip i, body.drag .grip i { background: #52b8ae; }
</style>
</head>
<body>
<div class="grip"><i></i><i></i><i></i><i></i><i></i></div>
<script>
    var geom = { x: 0, avail: 0 };
    window.__dividerGeom = function(x, avail) { geom.x = x; geom.avail = avail; };
    window.__applyDividerCursor = function(c) { document.body.style.cursor = c || 'ew-resize'; };
    if (window.__pendingDividerCursor) { window.__applyDividerCursor(window.__pendingDividerCursor); }
    var dragging = false, grab = 0;
    var rafId = 0, pendingX = null;
    function post(o) { if (window.ipc) window.ipc.postMessage(JSON.stringify(o)); }
    function flushDrag() {
        rafId = 0;
        if (pendingX === null) return;
        var x = pendingX;
        pendingX = null;
        post({ type: 'split_drag', left: geom.x + (x - grab), avail: geom.avail });
    }
    document.addEventListener('pointerdown', function(e) {
        if (e.button !== 0) return;
        dragging = true;
        grab = e.clientX;
        pendingX = null;
        if (rafId) { cancelAnimationFrame(rafId); rafId = 0; }
        document.body.classList.add('drag');
        if (document.body.setPointerCapture) {
            try { document.body.setPointerCapture(e.pointerId); } catch (err) {}
        }
        e.preventDefault();
    });
    document.addEventListener('pointermove', function(e) {
        if (!dragging) return;
        pendingX = e.clientX;
        if (!rafId) {
            if (window.requestAnimationFrame) {
                rafId = window.requestAnimationFrame(flushDrag);
            } else {
                flushDrag();
            }
        }
    });
    function endDrag(e) {
        if (!dragging) return;
        dragging = false;
        document.body.classList.remove('drag');
        if (rafId) { cancelAnimationFrame(rafId); rafId = 0; }
        if (e && e.type === 'pointerup' && typeof e.clientX === 'number' && (pendingX !== null || e.clientX !== grab)) {
            pendingX = e.clientX;
        }
        flushDrag();
    }
    document.addEventListener('pointerup', endDrag);
    document.addEventListener('pointercancel', endDrag);
    document.addEventListener('dblclick', function() { post({ type: 'split_reset' }); });
</script>
</body>
</html>
"##;
/// Work-mode ASCII backdrop. Two variants ship in the binary:
/// `assets/newtab.html` = simplified/low-lag (this Linux Mint build), and
/// `assets/newtab.detailed.html` = original detailed rendering.
#[cfg(target_os = "linux")]
const NEWTAB_SIMPLE_HTML: &str = include_str!("../assets/newtab.html");
const NEWTAB_DETAILED_HTML: &str = include_str!("../assets/newtab.detailed.html");

/// Detailed ASCII for Windows, Android, and Bazzite; simplified ASCII for this
/// Linux Mint build and other Linux systems.
#[cfg(not(target_os = "linux"))]
fn newtab_html() -> &'static str {
    NEWTAB_DETAILED_HTML
}

#[cfg(target_os = "linux")]
fn newtab_html() -> &'static str {
    if is_bazzite() {
        NEWTAB_DETAILED_HTML
    } else {
        NEWTAB_SIMPLE_HTML
    }
}

#[cfg(target_os = "linux")]
fn is_bazzite() -> bool {
    let s = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
    let id = s
        .lines()
        .find_map(|l| l.strip_prefix("ID="))
        .unwrap_or("")
        .trim_matches('"')
        .to_ascii_lowercase();
    let like = s
        .lines()
        .find_map(|l| l.strip_prefix("ID_LIKE="))
        .unwrap_or("")
        .trim_matches('"')
        .to_ascii_lowercase();
    id == "bazzite" || id.contains("bazzite") || like.contains("bazzite")
}
const OFFLINE_HTML: &str = include_str!("../assets/offline.html");
const INTERNAL_HTML: &str = include_str!("../assets/internal.html");
const PACMAN_CSS: &str = include_str!("../assets/pacman.css");
const PACMAN_JS: &str = include_str!("../assets/pacman.js");
const INVADERS_JS: &str = include_str!("../assets/invaders.js");
const CHESS_JS: &str = include_str!("../assets/chess.js");
const CONTROLLER_JS: &str = include_str!("../assets/controller.js");
const ICON_PNG: &[u8] = include_bytes!("../assets/icon.png");
const ICON_ICO: &[u8] = include_bytes!("../assets/icon.ico");
const ARCADE_BG_JPG: &[u8] = include_bytes!("../assets/arcade-bg.jpg");
const ZONE_1_WEBP: &[u8] = include_bytes!("../assets/art/zone-1-cyan-nebula.webp");
const ZONE_2_WEBP: &[u8] = include_bytes!("../assets/art/zone-2-solar-forge.webp");
const ZONE_3_WEBP: &[u8] = include_bytes!("../assets/art/zone-3-emerald-expanse.webp");
const ZONE_4_WEBP: &[u8] = include_bytes!("../assets/art/zone-4-crimson-void.webp");
const ZONE_5_WEBP: &[u8] = include_bytes!("../assets/art/zone-5-frostbite-belt.webp");
const CHESS_BACKDROP_JPG: &[u8] = include_bytes!("../assets/art/chess-backdrop.jpg");
const CHESS_EMBLEM_JPG: &[u8] = include_bytes!("../assets/art/chess-emblem.jpg");
const CHESS_DIVIDER_JPG: &[u8] = include_bytes!("../assets/art/chess-divider.jpg");
const CHESS_VICTORY_JPG: &[u8] = include_bytes!("../assets/art/chess-victory.jpg");
const ENEMY_SCOUT_WEBP: &[u8] = include_bytes!("../assets/art/enemy-scout.webp");
const ENEMY_ARMORED_WEBP: &[u8] = include_bytes!("../assets/art/enemy-armored.webp");
const ENEMY_BOMBER_WEBP: &[u8] = include_bytes!("../assets/art/enemy-bomber.webp");
const ENEMY_BOSS_WEBP: &[u8] = include_bytes!("../assets/art/enemy-boss.webp");

const SHORTCUT_INIT_SCRIPT: &str = r#"
(function() {
    if (window.__gridShortcuts) return;
    window.__gridShortcuts = true;
    window.addEventListener('keydown', function(e) {
        if (e.key === 'F11' && !e.ctrlKey && !e.altKey && !e.metaKey) {
            // True fullscreen, like other browsers. The host puts the
            // window itself into borderless fullscreen; the page never
            // sees the key. Injected into tab pages AND the chrome UI,
            // so F11 works whichever of them has focus.
            e.preventDefault();
            window.ipc.postMessage(JSON.stringify({ type: 'shortcut', action: 'toggle_fullscreen' }));
            return;
        }
        if (e.key === 'Escape' && !e.ctrlKey && !e.altKey && !e.metaKey) {
            const p = location.protocol || '';
            const h = location.hostname || '';
            const isChrome = p === 'grid-chrome:' || h === 'grid-chrome.index.html' || p === 'pacbrowse-chrome:' || h === 'pacbrowse-chrome.index.html';
            const isNewTab = (p === 'grid:' && h === 'newtab') || h.startsWith('grid.newtab') || (p === 'pacbrowse:' && h === 'newtab') || h.startsWith('pacbrowse.newtab');
            const isSearch = (p === 'grid:' && (h === 'search' || h === 'home')) || h.startsWith('grid.search') || h.startsWith('grid.home');
            const isArcade = (p === 'grid:' && h === 'arcade') || h.startsWith('grid.arcade') || (p === 'pacbrowse:' && h === 'arcade') || h.startsWith('pacbrowse.arcade');
            const isCouch = (p === 'grid:' && h === 'couch') || h.startsWith('grid.couch');
            if (!isChrome && !isNewTab && !isSearch && !isArcade && !isCouch) {
                window.ipc.postMessage(JSON.stringify({ type: 'shortcut', action: 'escape_focus' }));
            }
            return;
        }
        if (!e.ctrlKey && !e.altKey && e.key !== 'F5') return;
        const k = e.key.toLowerCase();
        let action = null;
        if (e.key === 'F5' || (e.ctrlKey && k === 'r')) action = 'reload';
        else if (e.ctrlKey && e.shiftKey && k === 't') action = 'reopen_tab';
        else if (e.ctrlKey && k === 't') action = 'new_tab';
        else if (e.ctrlKey && k === 'w') action = 'close_tab';
        else if (e.ctrlKey && k === 'l') action = 'focus_omnibox';
        else if (e.ctrlKey && k === 'f') action = 'open_find';
        else if (e.ctrlKey && k === 'h') action = 'open_history';
        else if (e.ctrlKey && k === 'j') action = 'open_downloads';
        else if (e.ctrlKey && k === 'd') action = 'toggle_bookmark';
        else if (e.ctrlKey && !e.shiftKey && !e.altKey && e.key === ',') action = 'open_settings';
        else if (e.ctrlKey && e.shiftKey && k === 'e') action = 'open_extensions_panel';
        else if (e.altKey && e.shiftKey && k === 's') action = 'toggle_adblock';
        else if (e.altKey && !e.ctrlKey && !e.shiftKey && k === 'w') action = 'toggle_work_mode';
        else if (e.altKey && !e.ctrlKey && !e.shiftKey && k === 'c') action = 'open_couch';
        else if (e.altKey && !e.ctrlKey && !e.shiftKey && k === 'a') action = 'open_agent';
        else if (e.ctrlKey && e.key === 'ArrowLeft') action = 'prev_tab';
        else if (e.ctrlKey && e.key === 'ArrowRight') action = 'next_tab';
        else if (e.ctrlKey && (k === '=' || k === '+')) action = 'zoom_in';
        else if (e.ctrlKey && k === '-') action = 'zoom_out';
        else if (e.ctrlKey && k === '0') action = 'zoom_reset';
        if (action) {
            e.preventDefault();
            window.ipc.postMessage(JSON.stringify({ type: 'shortcut', action: action }));
        }
    }, true);
})();
"#;

const WEBSTORE_INSTALL_SCRIPT: &str = r#"
(function() {
    if (window.__gridWebstore) return;
    const host = location.hostname || '';
    const isCws = host === 'chromewebstore.google.com' || (host === 'chrome.google.com' && location.pathname.startsWith('/webstore'));
    if (!isCws) return;
    window.__gridWebstore = true;

    let lastExtId = null;
    let installing = false;

    function currentExtId() {
        const parts = (location.pathname || '').split('/').filter(Boolean);
        for (let i = parts.length - 1; i >= 0; i--) {
            if (/^[a-p]{32}$/i.test(parts[i])) return parts[i].toLowerCase();
        }
        return null;
    }

    function ensureBanner() {
        const extId = currentExtId();
        let bar = document.getElementById('pb-cws-bar');
        if (!extId) {
            if (bar) bar.remove();
            lastExtId = null;
            return;
        }
        if (lastExtId !== extId) {
            lastExtId = extId;
            installing = false;
            if (bar) bar.remove();
            bar = null;
        }
        if (!bar) {
            bar = document.createElement('div');
            bar.id = 'pb-cws-bar';
            bar.style.cssText = 'position:fixed;bottom:18px;right:18px;z-index:2147483647;display:flex;align-items:center;gap:10px;padding:10px 14px;border-radius:4px;background:rgba(22,25,31,0.97);border:1px solid rgba(82,184,174,0.48);box-shadow:2px 2px 0 rgba(0,0,0,0.6);font-family:Bahnschrift,Trebuchet MS,sans-serif;color:#e8e2d4;font-size:13px;';
            const btn = document.createElement('button');
            btn.id = 'pb-cws-install-btn';
            btn.type = 'button';
            btn.textContent = '🧩 Add to Grid';
            btn.style.cssText = 'background:#df7d44;color:#0c0d10;border:none;border-radius:3px;padding:7px 14px;font-size:13px;font-weight:700;cursor:pointer;white-space:nowrap;font-family:Bahnschrift,Trebuchet MS,sans-serif;';
            const msg = document.createElement('span');
            msg.id = 'pb-cws-status';
            msg.style.cssText = 'max-width:280px;font-size:12px;color:#999182;line-height:1.3;';
            msg.textContent = 'Install directly via Grid';
            btn.addEventListener('click', () => {
                if (installing) return;
                installing = true;
                btn.disabled = true;
                btn.textContent = '⏳ Installing...';
                msg.style.color = '#52b8ae';
                msg.textContent = 'Downloading & unpacking .crx...';
                window.ipc.postMessage(JSON.stringify({ type: 'install_webstore_extension', input: extId }));
            });
            bar.appendChild(btn);
            bar.appendChild(msg);
            (document.body || document.documentElement).appendChild(bar);
        }

        // Also place a matching inline button beside disabled "Add to Chrome" button if present
        const buttons = document.querySelectorAll('button');
        for (const b of buttons) {
            if (b.id === 'pb-cws-install-btn' || b.dataset.pbCwsAttached) continue;
            const txt = (b.textContent || '').trim().toLowerCase();
            if (txt === 'add to chrome' || txt === 'add to brave' || txt === 'get') {
                b.dataset.pbCwsAttached = '1';
                const inlineBtn = document.createElement('button');
                inlineBtn.type = 'button';
                inlineBtn.textContent = '🧩 Add to Grid';
                inlineBtn.style.cssText = 'margin-left:10px;background:#df7d44;color:#0c0d10;border:none;border-radius:3px;padding:10px 18px;font-size:14px;font-weight:700;cursor:pointer;box-shadow:2px 2px 0 rgba(0,0,0,0.6);font-family:Bahnschrift,Trebuchet MS,sans-serif;';
                inlineBtn.addEventListener('click', (e) => {
                    e.preventDefault();
                    e.stopPropagation();
                    const barBtn = document.getElementById('pb-cws-install-btn');
                    if (barBtn) barBtn.click();
                });
                if (b.parentElement) b.parentElement.appendChild(inlineBtn);
                break;
            }
        }
    }

    window.__onPacWebstoreInstallStatus = function(ok, message) {
        installing = false;
        const btn = document.getElementById('pb-cws-install-btn');
        const msg = document.getElementById('pb-cws-status');
        if (btn) {
            btn.disabled = false;
            btn.textContent = ok ? '✓ Installed in Grid' : '🧩 Retry Install';
        }
        if (msg) {
            msg.style.color = ok ? '#6ee7b7' : '#fda4af';
            msg.textContent = message || (ok ? 'Installed!' : 'Install failed');
        }
    };

    if (document.readyState === 'loading') {
        document.addEventListener('DOMContentLoaded', ensureBanner);
    } else {
        ensureBanner();
    }
    const obs = new MutationObserver(() => ensureBanner());
    obs.observe(document.documentElement, { childList: true, subtree: true });
    setInterval(ensureBanner, 900);
})();
"#;

struct Tab {
    id: u64,
    title: String,
    url: String,
    blocked_count: u64,
    zoom: f64,
    native_controller_active: bool,
    webview: WebView,
}

#[derive(Clone, serde::Serialize)]
struct SplitGroup {
    left_id: u64,
    right_id: u64,
    ratio: f64,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum IpcMsg {
    Navigate { url: String },
    NavBack,
    NavForward,
    NavReload,
    /// Sent by the injected history hook when an SPA changes the address
    /// without a real navigation. The host validates the origin before use.
    UrlChanged { url: String },
    /// Sent by the injected popup shield when a popup or click-hijack overlay
    /// is suppressed inside a page.
    PopupBlocked,
    NewTab { url: Option<String> },
    CloseTab { id: u64 },
    SwitchTab { id: u64 },
    DetachTab { id: u64 },
    SplitTabs { source_id: u64, target_id: u64 },
    UnsplitTab { id: u64 },
    SwapSplit { id: u64 },
    SetSplitRatio { ratio: f64 },
    ReorderTab {
        source_id: u64,
        target_id: u64,
        #[serde(default)]
        after: bool,
    },
    QueryWindows,
    RejoinTab {
        tab_id: Option<u64>,
        target_pid: u32,
    },
    RestoreSession,
    DismissRestoreSession,
    SetDefaultBrowser,
    DismissDefaultBrowserPrompt,
    ToggleBookmark,
    ToggleAdblock,
    FindBarToggled { open: bool },
    OpenSettingsPopup,
    CloseSettingsPopup,
    OpenDownloadsPopup,
    CloseDownloadsPopup,
    ResizeSettingsPopup { width: f64, height: f64 },
    OmniboxDropdown {
        extra_height: u32,
        #[serde(default)]
        x: Option<f64>,
        #[serde(default)]
        y: Option<f64>,
        #[serde(default)]
        w: Option<f64>,
        #[serde(default)]
        h: Option<f64>,
    },
    FindText { query: String, backwards: bool },
    PacmanScore { score: u32, level: u32 },
    InvadersScore { score: u32, level: u32 },
    ChessScore { score: u32, level: u32 },
    ClaimUsername { username: String },
    SaveToDocuments,
    LoadFromDocuments,
    FocusTab,
    ToggleWorkMode,
    SetCrt { enabled: bool },
    UpdateSettings {
        adblock_enabled: bool,
        cosmetic_filtering: bool,
        block_popups: bool,
        show_bookmarks_bar: bool,
        search_engine: String,
        #[serde(default)]
        leaderboard_endpoint: Option<String>,
        #[serde(default)]
        theme_accent: Option<String>,
        #[serde(default)]
        theme_mode: Option<String>,
        #[serde(default)]
        crt_enabled: Option<bool>,
        #[serde(default)]
        work_mode: Option<bool>,
        #[serde(default)]
        diagnostics_remote_debugging: Option<bool>,
        #[serde(default)]
        diagnostics_chrome_user_agent: Option<bool>,
        #[serde(default)]
        custom_accent: Option<String>,
        #[serde(default)]
        custom_accent_2: Option<String>,
        #[serde(default)]
        custom_bg: Option<String>,
        #[serde(default)]
        cursor_style: Option<String>,
        #[serde(default)]
        cursor_size: Option<String>,
        #[serde(default)]
        cursor_on_web: Option<bool>,
        #[serde(default)]
        trail_style: Option<String>,
        #[serde(default)]
        trail_trigger: Option<String>,
        #[serde(default)]
        trail_intensity: Option<String>,
        #[serde(default)]
        trail_color: Option<String>,
    },
    UpdatePacStyle {
        color: String,
        hat: String,
        trail: String,
    },
    WhitelistAdd { domain: String },
    WhitelistRemove { domain: String },
    SaveCustomRules { rules: Vec<String> },
    SetVpn {
        enabled: bool,
        #[serde(default)]
        config: Option<String>,
    },
    AddBookmark { title: String, url: String },
    DeleteBookmark { id: String },
    InstallUpdate {
        url: String,
        #[serde(default)]
        is_setup_exe: bool,
    },
    MoveBookmark {
        source_id: String,
        target_id: String,
        mode: String,
        #[serde(default)]
        folder_name: Option<String>,
        #[serde(default)]
        source_folder: Option<String>,
    },
    SetBookmarkFolder {
        id: String,
        folder: Option<String>,
    },
    RenameBookmark {
        id: String,
        title: String,
    },
    RenameBookmarkFolder {
        old_name: String,
        new_name: String,
    },
    UngroupBookmarkFolder {
        folder: String,
    },
    ImportBrowserBookmarks {
        browser_ids: Vec<String>,
        /// Saved-login import is opt-in only; absent/false means bookmarks only.
        #[serde(default)]
        include_logins: bool,
    },
    SaveCredential {
        origin: String,
        username: String,
        password: String,
    },
    ImportPasswordsCsv { csv: String },
    DeleteCredential { id: String },
    ClearHistory,
    ClearDownloads,
    DownloadBarToggled { open: bool },
    OpenDownloadFile { path: String },
    ShowDownloadInFolder { path: String },
    CancelDownload { id: String },
    PauseDownload { id: String },
    ResumeDownload { id: String },
    RemoveDownload { id: String },
    DragWindow,
    MinimizeWindow,
    MaximizeWindow,
    ToggleFullscreen,
    CloseWindow,
    ChromeReady,
    Shortcut { action: String },
    GetExtensions,
    AddExtension,
    InstallWebstoreExtension { input: String },
    InstallExtensionArchive,
    ToggleExtension { id: String, enabled: bool },
    RemoveExtension { id: String },
    PinExtension { id: String, pinned: bool },
    OpenExtensionPopup { id: String },
    OpenExtensionOptions { id: String },
    CloseExtensionPopup,
    ControllerOpenOsk {
        source: Option<String>,
        value: Option<String>,
        placeholder: Option<String>,
        input_type: Option<String>,
    },
    ControllerOskSync {
        value: String,
        #[serde(default)]
        submit: bool,
    },
    ControllerCommandMenu,
    ControllerNativeState { active: bool },
    PrevTab,
    NextTab,
    LoadSfx { name: String },
    OpenCouchMode,
    CouchSaveSettings { settings: state::CouchSettings },
    CouchInstallAddonUrl { url: String },
    CouchInstallAddon { addon: state::CouchAddon },
    CouchRemoveAddon { id_or_url: String },
    CouchToggleAddon { id_or_url: String, enabled: bool },
    CouchMoveAddon { id_or_url: String, delta: i32 },
    CouchResetAddons,
    CouchImportAddons { addons: Vec<state::CouchAddon> },
    CouchToggleLibrary { item: state::CouchLibraryItem },
    CouchUpdateProgress { item: state::CouchWatchItem },
    CouchRemoveProgress { id: String },
    CouchProxyFetch { req_id: String, url: String },
    CouchRankStreams {
        req_id: String,
        streams: Vec<serde_json::Value>,
        server_connected: bool,
    },
    CouchSrtToVtt { req_id: String, srt: String },
    CouchOpenExternal { url: String, player: String },
    CouchRefreshDisplay,
    CouchStartTorrent {
        req_id: String,
        info_hash: String,
        #[serde(default)]
        file_idx: Option<usize>,
        #[serde(default)]
        filename: Option<String>,
        #[serde(default)]
        sources: Vec<String>,
    },
    CouchPrepareHttpStream {
        req_id: String,
        url: String,
        #[serde(default)]
        headers: HashMap<String, String>,
    },
    CouchStopStream {
        #[serde(default)]
        clear_cache: Option<bool>,
    },
    CouchClearCache,
    SearchExecute {
        req_id: String,
        query: String,
        #[serde(default)]
        vertical: String,
        #[serde(default)]
        timeframe: String,
        #[serde(default)]
        safesearch: String,
        #[serde(default = "default_search_page")]
        page: u32,
        #[serde(default)]
        feeling_lucky: bool,
    },
    SearchSuggest {
        req_id: String,
        query: String,
    },
    SearchFetchHeadlines,
    SearchSavePref {
        #[serde(default)]
        safe_search: Option<String>,
        #[serde(default)]
        show_discover_strip: Option<bool>,
        #[serde(default)]
        default_weather_city: Option<String>,
        #[serde(default)]
        location_mode: Option<String>,
        #[serde(default)]
        location_label: Option<String>,
        #[serde(default)]
        language: Option<String>,
        #[serde(default)]
        google_api_key: Option<String>,
        #[serde(default)]
        google_cx: Option<String>,
        #[serde(default)]
        searxng_url: Option<String>,
        #[serde(default)]
        agent_enabled: Option<bool>,
        #[serde(default)]
        agent_mode: Option<String>,
        #[serde(default)]
        agent_focus: Option<String>,
        #[serde(default)]
        agent_provider: Option<String>,
        #[serde(default)]
        agent_personality: Option<String>,
        #[serde(default)]
        agent_api_key: Option<String>,
        #[serde(default)]
        agent_model: Option<String>,
        #[serde(default)]
        agent_endpoint: Option<String>,
    },
    AgentExecute {
        req_id: String,
        query: String,
        #[serde(default)]
        mode: String,
        #[serde(default)]
        focus: String,
        #[serde(default)]
        muse_action: String,
        #[serde(default)]
        history: Vec<agent::AgentHistoryTurn>,
        #[serde(default)]
        page_context: Option<agent::AgentPageContext>,
    },
    AgentSaveThread {
        thread: state::AgentThread,
    },
    AgentDeleteThread {
        id: String,
    },
    AgentClearThreads,
    AgentOpenLogin {
        provider: String,
    },
    AgentDisconnectAccount {
        provider: String,
    },
    OpenAgentMode,
    SearchDomainRule {
        domain: String,
        action: String,
    },
    SearchRemoveRecent {
        query: String,
    },
    SearchClearRecent,
    SearchClearDomainRules,
    SearchSaveShortcuts {
        shortcuts: Vec<state::SearchShortcut>,
    },
    OpenSplitUrl {
        url: String,
    },
}

fn default_search_page() -> u32 {
    1
}

static COUCH_STREAMER_GLOBAL: OnceLock<Option<Arc<streamer::CouchStreamer>>> = OnceLock::new();

fn couch_streamer_info_json() -> String {
    match COUCH_STREAMER_GLOBAL.get().and_then(|o| o.as_ref()) {
        Some(s) => json_for_script(&serde_json::json!({
            "ready": true,
            "base_url": s.base_url(),
            "cache_bytes": s.cache_size_bytes(),
            "ffmpeg_available": s.ffmpeg_available(),
        })),
        None => json_for_script(&serde_json::json!({
            "ready": false,
            "base_url": "",
            "cache_bytes": 0,
            "ffmpeg_available": false,
        })),
    }
}

fn json_for_script<T: serde::Serialize>(val: &T) -> String {
    serde_json::to_string(val)
        .unwrap_or_else(|_| "{}".to_string())
        .replace("</", "<\\/")
}

fn sync_couch_tabs(tabs: &[Tab], data: &BrowserData, display: &couch::DisplayProfile) {
    let state_json = json_for_script(&data.couch);
    let disp_json = json_for_script(display);
    let js = format!(
        "window.__onCouchStateUpdated && window.__onCouchStateUpdated({state_json}); window.__onCouchDisplayChanged && window.__onCouchDisplayChanged({disp_json});"
    );
    for t in tabs {
        if t.url.starts_with("grid://couch") {
            let _ = t.webview.evaluate_script(&js);
        }
    }
}

fn push_couch_display(tabs: &[Tab], display: &couch::DisplayProfile) {
    let disp_json = json_for_script(display);
    let js = format!("window.__onCouchDisplayChanged && window.__onCouchDisplayChanged({disp_json});");
    for t in tabs {
        if t.url.starts_with("grid://couch") {
            let _ = t.webview.evaluate_script(&js);
        }
    }
}

fn collect_session_urls(tabs: &[Tab]) -> Vec<String> {
    tabs.iter()
        .map(|t| {
            // Prefer the live document URL: SPAs (YouTube, etc.) change the
            // address through the History API, which never fires a navigation
            // event, so `t.url` can be stale (e.g. the homepage instead of the
            // video actually being watched).
            let live = t.webview.url().unwrap_or_default();
            let url = if live.is_empty() || live == "about:blank" {
                t.url.clone()
            } else {
                live
            };
            normalize_display_url(&url)
        })
        .filter(|u| !u.is_empty() && u != "about:blank")
        .collect()
}

fn save_last_session(data: &Arc<RwLock<BrowserData>>, tabs: &[Tab]) {
    let urls = collect_session_urls(tabs);
    let mut g = data.write().unwrap();
    g.last_session = urls;
    g.save();
}

fn set_tab_controller_focused(tab: &Tab, focused: bool) {
    let js = format!(
        "window.__pacCtrl && window.__pacCtrl.setHostFocused && window.__pacCtrl.setHostFocused({focused});"
    );
    let _ = tab.webview.evaluate_script(&js);
}

fn sync_controller_tab_states(tabs: &[Tab], active_tab_id: u64, window_focused: bool) {
    for t in tabs {
        set_tab_controller_focused(t, window_focused && t.id == active_tab_id);
    }
}

fn refresh_controller_focus(
    window: &Window,
    tabs: &[Tab],
    active_tab_id: u64,
    ctrl_host_focused: &mut bool,
) {
    *ctrl_host_focused = platform::is_window_focused(window);
    sync_controller_tab_states(tabs, active_tab_id, *ctrl_host_focused);
}

#[allow(clippy::too_many_arguments)]
fn switch_relative_tab(
    window: &Window,
    chrome: &WebView,
    tabs: &[Tab],
    active_tab_id: &mut u64,
    active_tab_atomic: &std::sync::atomic::AtomicU64,
    split_groups: &[SplitGroup],
    data: &BrowserData,
    find_bar_open: bool,
    dl_bar_open: bool,
    forward: bool,
) {
    if tabs.len() > 1
        && let Some(pos) = tabs.iter().position(|t| t.id == *active_tab_id)
    {
        let next_pos = if forward {
            (pos + 1) % tabs.len()
        } else {
            (pos + tabs.len() - 1) % tabs.len()
        };
        *active_tab_id = tabs[next_pos].id;
        active_tab_atomic.store(*active_tab_id, std::sync::atomic::Ordering::Relaxed);
        let ch = chrome_height(
            data,
            find_bar_open,
            dl_bar_open,
            DEFAULT_BROWSER_BAR_OPEN.load(std::sync::atomic::Ordering::Relaxed),
        );
        invalidate_divider_z();
        layout_views(window, chrome, tabs, *active_tab_id, split_groups, ch, 0);
        sync_chrome_ui(chrome, tabs, *active_tab_id, split_groups, data);
        sync_controller_tab_states(tabs, *active_tab_id, platform::is_window_focused(window));
        let _ = tabs[next_pos].webview.focus();
    }
}

fn extract_grid_page<'a>(host: &'a str, path: &'a str) -> &'a str {
    let trimmed_path = path.trim_matches('/');
    if !trimmed_path.is_empty() {
        trimmed_path.split('/').next().unwrap_or("newtab")
    } else {
        let h = host
            .strip_prefix("grid.")
            .or_else(|| host.strip_prefix("pacbrowse."))
            .unwrap_or(host);
        if h.is_empty() || h == "localhost" {
            "newtab"
        } else {
            h
        }
    }
}

fn to_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        out.push(if chunk.len() > 1 { TABLE[((triple >> 6) & 0x3F) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[(triple & 0x3F) as usize] as char } else { '=' });
    }
    out
}

fn icon_data_uri() -> &'static str {
    static CELL: OnceLock<String> = OnceLock::new();
    CELL.get_or_init(|| format!("data:image/png;base64,{}", to_base64(ICON_PNG)))
}

fn arcade_bg_data_uri() -> &'static str {
    static CELL: OnceLock<String> = OnceLock::new();
    CELL.get_or_init(|| format!("data:image/jpeg;base64,{}", to_base64(ARCADE_BG_JPG)))
}

/// Optional painted chess art, injected into `assets/chess.js` as data URIs.
/// Every drawing in the game falls back to its procedural look when a key is
/// missing, so the art stays purely cosmetic.
fn chess_art_json() -> &'static str {
    static CELL: OnceLock<String> = OnceLock::new();
    CELL.get_or_init(|| {
        serde_json::json!({
            "backdrop": format!("data:image/jpeg;base64,{}", to_base64(CHESS_BACKDROP_JPG)),
            "emblem": format!("data:image/jpeg;base64,{}", to_base64(CHESS_EMBLEM_JPG)),
            "divider": format!("data:image/jpeg;base64,{}", to_base64(CHESS_DIVIDER_JPG)),
            "victory": format!("data:image/jpeg;base64,{}", to_base64(CHESS_VICTORY_JPG)),
        })
        .to_string()
    })
}

fn to_webview_url(url: &str) -> String {
    let normalized = if let Some(rest) = url
        .strip_prefix("grid://")
        .or_else(|| url.strip_prefix("pacbrowse://"))
    {
        format!("grid://{rest}")
    } else {
        url.to_string()
    };
    #[cfg(target_os = "windows")]
    if let Some(rest) = normalized.strip_prefix("grid://") {
        let split_at = rest.find(['?', '#']).unwrap_or(rest.len());
        let page = rest[..split_at].trim_matches('/');
        let suffix = &rest[split_at..];
        return format!("http://grid.{page}/{suffix}");
    }
    normalized
}

/// True when both URLs share scheme, host and port. Used to accept SPA URL
/// updates from a page only while it stays on the origin it actually loaded.
fn same_origin(claimed: &str, current: &str) -> bool {
    match (url::Url::parse(claimed), url::Url::parse(current)) {
        (Ok(a), Ok(b)) => {
            if a.scheme() == "grid" && b.scheme() == "grid" {
                a.host_str().is_some() && a.host_str() == b.host_str()
            } else {
                a.origin() == b.origin()
            }
        }
        _ => false,
    }
}

fn normalize_display_url(raw: &str) -> String {
    if let Some(rest) = raw
        .strip_prefix("grid://")
        .or_else(|| raw.strip_prefix("pacbrowse://"))
    {
        return format!("grid://{rest}");
    }
    for prefix in ["http://", "https://"] {
        if let Some(after_scheme) = raw.strip_prefix(prefix) {
            for host_prefix in ["grid.localhost/", "pacbrowse.localhost/"] {
                if let Some(rest) = after_scheme.strip_prefix(host_prefix) {
                    return format!("grid://{}", rest.trim_end_matches('/'));
                }
            }
            for host_prefix in ["grid.", "pacbrowse."] {
                if let Some(rest) = after_scheme.strip_prefix(host_prefix) {
                    let split_at = rest.find('/').unwrap_or(rest.len());
                    let page = &rest[..split_at];
                    let tail = &rest[split_at..];
                    let suffix = if let Some(q_pos) = tail.find(['?', '#']) {
                        &tail[q_pos..]
                    } else {
                        ""
                    };
                    if !page.is_empty() {
                        return format!("grid://{page}{suffix}");
                    }
                }
            }
        }
    }
    raw.to_string()
}

fn load_sized_icon(size: u32) -> Option<tao::window::Icon> {
    let img = image::load_from_memory(ICON_PNG).ok()?.into_rgba8();
    let resized = if img.width() == size && img.height() == size {
        img
    } else {
        image::imageops::resize(&img, size, size, image::imageops::FilterType::Lanczos3)
    };
    let (w, h) = resized.dimensions();
    tao::window::Icon::from_rgba(resized.into_raw(), w, h).ok()
}

fn load_app_icons() -> (Option<tao::window::Icon>, Option<tao::window::Icon>) {
    #[cfg(target_os = "windows")]
    {
        use tao::dpi::PhysicalSize;
        use tao::platform::windows::IconExtWindows;
        use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXICON, SM_CXSMICON};
        let sm = unsafe { GetSystemMetrics(SM_CXSMICON) }.clamp(16, 64) as u32;
        let big = unsafe { GetSystemMetrics(SM_CXICON) }.clamp(32, 128) as u32;
        let small_icon = tao::window::Icon::from_resource(1, Some(PhysicalSize::new(sm, sm)))
            .ok()
            .or_else(|| load_sized_icon(sm));
        let big_icon = tao::window::Icon::from_resource(1, Some(PhysicalSize::new(big, big)))
            .ok()
            .or_else(|| load_sized_icon(big));
        (small_icon, big_icon)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let icon = load_sized_icon(128);
        (icon.clone(), icon)
    }
}

fn prebaked_offline_base() -> &'static str {
    static BASE: OnceLock<String> = OnceLock::new();
    BASE.get_or_init(|| {
        OFFLINE_HTML
            .replace("/*GRID_FX_JS*/", FX_JS)
            .replace("/*PACMAN_CSS*/", PACMAN_CSS)
            .replace("/*PACMAN_JS*/", PACMAN_JS)
            .replace("/*ARCADE_BG_DATA_URI*/", arcade_bg_data_uri())
    })
}

fn prebaked_chrome_html() -> &'static str {
    static BASE: OnceLock<String> = OnceLock::new();
    BASE.get_or_init(|| CHROME_HTML.replace("/*GRID_FX_JS*/", FX_JS))
}

fn is_arcade_page_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    lower.starts_with("grid://arcade")
        || lower.starts_with("grid://pacman")
        || lower.starts_with("grid://invaders")
        || lower.starts_with("grid://chess")
        || (lower.starts_with("grid://newtab")
            && (lower.contains("customize=pac") || lower.contains("play=")))
}

fn build_theme_json_value(s: &state::Settings) -> serde_json::Value {
    serde_json::json!({
        "theme_accent": s.theme_accent,
        "theme_mode": s.theme_mode,
        "crt_enabled": s.crt_enabled,
        "work_mode": s.work_mode,
        "custom_accent": s.custom_accent,
        "custom_accent_2": s.custom_accent_2,
        "custom_bg": s.custom_bg,
        "cursor_style": s.cursor_style,
        "cursor_size": s.cursor_size,
        "cursor_on_web": s.cursor_on_web,
        "trail_style": s.trail_style,
        "trail_trigger": s.trail_trigger,
        "trail_intensity": s.trail_intensity,
        "trail_color": s.trail_color,
    })
}

fn build_arcade_theme_json_value(s: &state::Settings) -> serde_json::Value {
    let mut v = build_theme_json_value(s);
    if let Some(obj) = v.as_object_mut() {
        obj.insert("work_mode".to_string(), serde_json::Value::Bool(false));
    }
    v
}

fn encode_svg_data_uri(svg: &str) -> String {
    let mut out = String::with_capacity(svg.len() + 48);
    out.push_str("data:image/svg+xml,");
    for ch in svg.chars() {
        match ch {
            '%' => out.push_str("%25"),
            '#' => out.push_str("%23"),
            '<' => out.push_str("%3C"),
            '>' => out.push_str("%3E"),
            '"' => out.push('\''),
            ' ' => out.push_str("%20"),
            '\n' | '\r' | '\t' => {}
            _ => out.push(ch),
        }
    }
    out
}

fn build_cursor_css_values(s: &state::Settings) -> Option<Vec<(&'static str, &'static str, &'static str, String)>> {
    let raw_style = state::normalize_cursor_style(&s.cursor_style);
    if raw_style == "system" {
        return None;
    }
    let raw_theme = s.theme_accent.trim().to_ascii_lowercase();
    let theme_key = match raw_theme.as_str() {
        "matrix" => "emerald",
        "amber" => "crimson",
        "frost" => "midnight",
        k => k,
    };
    let is_light = s.theme_mode.eq_ignore_ascii_case("light");
    let (p_a, p_b, p_bg, p_cur) = match theme_key {
        "cyber" => (
            if is_light { "#8f3060" } else { "#cc6d9b" },
            if is_light { "#186470" } else { "#4aaeb8" },
            if is_light { "#dad4da" } else { "#0d0b12" },
            "neon",
        ),
        "emerald" => (
            if is_light { "#226646" } else { "#5ba87f" },
            if is_light { "#54661e" } else { "#a8b55c" },
            if is_light { "#d4dad3" } else { "#090e0c" },
            "pixel",
        ),
        "crimson" => (
            if is_light { "#942b33" } else { "#c96266" },
            if is_light { "#8a5e18" } else { "#cfa04e" },
            if is_light { "#dcd3d1" } else { "#110b0c" },
            "neon",
        ),
        "midnight" => (
            if is_light { "#1d5b82" } else { "#5c9cc4" },
            if is_light { "#464e59" } else { "#a6aeb8" },
            if is_light { "#d5d8dc" } else { "#0b0c0f" },
            "reticle",
        ),
        _ => (
            if is_light { "#a34717" } else { "#df7d44" },
            if is_light { "#126862" } else { "#52b8ae" },
            if is_light { "#dcd6c8" } else { "#0c0d10" },
            "cassette",
        ),
    };
    let ca = state::sanitize_hex_color(&s.custom_accent);
    let cb = state::sanitize_hex_color(&s.custom_accent_2);
    let cbg = state::sanitize_hex_color(&s.custom_bg);
    let a = if ca.is_empty() { p_a } else { &ca };
    let b = if cb.is_empty() { p_b } else { &cb };
    let bg = if cbg.is_empty() { p_bg } else { &cbg };
    let ink = if is_light { "#191714" } else { "#e8e2d4" };
    let style = if raw_style == "theme" { p_cur } else { raw_style.as_str() };
    let sz: u32 = match state::normalize_cursor_size(&s.cursor_size).as_str() {
        "small" => 20,
        "large" => 32,
        _ => 26,
    };
    let h = |n: f64| -> u32 { ((n * sz as f64) / 26.0).round().clamp(0.0, (sz - 1) as f64) as u32 };
    let is_pixel = style == "pixel";
    let crisp = if is_pixel { r#" shape-rendering="crispEdges""# } else { "" };
    let wrap = |inner: &str| -> String {
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{sz}" height="{sz}" viewBox="0 0 26 26"{crisp}>{inner}</svg>"#
        );
        encode_svg_data_uri(&svg)
    };
    let css_val = |inner: &str, hx: f64, hy: f64, fb: &str| -> String {
        format!(r#"url("{}") {} {}, {fb}"#, wrap(inner), h(hx), h(hy))
    };

    let (def_body, dx, dy, ptr_val) = match style {
        "reticle" => (
            format!(r#"<circle cx="13" cy="13" r="7" fill="none" stroke="{bg}" stroke-width="3.2"/><circle cx="13" cy="13" r="7" fill="none" stroke="{a}" stroke-width="1.8"/><line x1="13" y1="2" x2="13" y2="8" stroke="{b}" stroke-width="1.8"/><line x1="13" y1="18" x2="13" y2="24" stroke="{b}" stroke-width="1.8"/><line x1="2" y1="13" x2="8" y2="13" stroke="{b}" stroke-width="1.8"/><line x1="18" y1="13" x2="24" y2="13" stroke="{b}" stroke-width="1.8"/><circle cx="13" cy="13" r="2" fill="{ink}"/>"#),
            13.0, 13.0,
            css_val(&format!(r#"<circle cx="13" cy="13" r="8" fill="{a}" fill-opacity="0.24" stroke="{bg}" stroke-width="3.2"/><circle cx="13" cy="13" r="8" fill="none" stroke="{b}" stroke-width="2"/><polygon points="13,5 15.5,10.5 21,13 15.5,15.5 13,21 10.5,15.5 5,13 10.5,10.5" fill="none" stroke="{a}" stroke-width="1.4"/><circle cx="13" cy="13" r="2.2" fill="{ink}"/>"#), 13.0, 13.0, "pointer"),
        ),
        "pixel" => (
            format!(r#"<path d="M3 2h4v3h3v3h3v3h3v3h3v4h-6v4h-3v-4H7v3H3z" fill="{bg}"/><path d="M4 3h2v3h3v3h3v3h3v3h3v2h-6v4h-1v-4H6v3H4z" fill="{b}"/><rect x="4" y="3" width="2" height="2" fill="{a}"/>"#),
            4.0, 3.0,
            css_val(&format!(r#"<path d="M7 1h4v7h3v1h3v1h3v2h2v7h-1v3h-2v2H9v-2H7v-2H5v-2H3v-4h2v-1h2z" fill="{bg}"/><path d="M8 2h2v9h1V9h2v2h1v-1h2v2h1v-1h2v2h1v6h-1v2h-2v1h-7v-2H8v-2H6v-2H4v-2h2v2h2z" fill="{b}"/><rect x="8" y="2" width="2" height="2" fill="{a}"/><rect x="10" y="13" width="7" height="7" fill="{a}"/>"#), 9.0, 2.0, "pointer"),
        ),
        "neon" => (
            format!(r#"<path d="M4 3L20 12L12.5 14L10 21.5Z" fill="{bg}" stroke="{b}" stroke-width="2" stroke-linejoin="round"/><path d="M6.2 5.7L17.2 11.9L11.6 13.4L9.9 18.6Z" fill="{a}" fill-opacity="0.88"/>"#),
            4.0, 3.0,
            css_val(&format!(r#"<path d="M9 2a2 2 0 0 1 2 2v6.2h1.2a2 2 0 0 1 1.9 1.2h1a2 2 0 0 1 1.9 1.2h.9a2 2 0 0 1 2 2v3.6c0 3.2-2.2 5.8-5.4 5.8h-3.6c-2.2 0-3.9-1.2-5.1-3.1l-2.8-4.5a1.8 1.8 0 0 1 2.9-2.1L7 15.5V4a2 2 0 0 1 2-2Z" fill="{bg}" stroke="{b}" stroke-width="1.8" stroke-linejoin="round"/><path d="M9 4v11.5M12.2 11.5v3.5M15 12.6v2.8M17.8 13.8v2.4" stroke="{a}" stroke-width="1.4" stroke-linecap="round"/><circle cx="9" cy="4" r="1.4" fill="{ink}"/>"#), 9.0, 2.0, "pointer"),
        ),
        "dot" => (
            format!(r#"<circle cx="13" cy="13" r="6.5" fill="none" stroke="{bg}" stroke-width="3.2"/><circle cx="13" cy="13" r="6.5" fill="none" stroke="{a}" stroke-width="1.8"/><circle cx="13" cy="13" r="2.8" fill="{b}"/>"#),
            13.0, 13.0,
            css_val(&format!(r#"<circle cx="13" cy="13" r="8.5" fill="{b}" fill-opacity="0.22" stroke="{bg}" stroke-width="3.4"/><circle cx="13" cy="13" r="8.5" fill="none" stroke="{b}" stroke-width="2"/><circle cx="13" cy="13" r="3.4" fill="{a}"/>"#), 13.0, 13.0, "pointer"),
        ),
        _ => (
            format!(r#"<path d="M3 3L19.5 10.5L12.2 13L9.8 20.5Z" fill="{bg}" stroke="{ink}" stroke-width="1.6" stroke-linejoin="round"/><path d="M5.4 5.4L16.3 10.4L11 12.2L9.3 17.4Z" fill="{a}"/><rect x="14.5" y="15.5" width="4" height="4" rx="0.8" fill="{b}" stroke="{bg}" stroke-width="1"/>"#),
            3.0, 3.0,
            css_val(&format!(r#"<path d="M9 2a2 2 0 0 1 2 2v6.2h1.2a2 2 0 0 1 1.9 1.2h1a2 2 0 0 1 1.9 1.2h.9a2 2 0 0 1 2 2v3.6c0 3.2-2.2 5.8-5.4 5.8h-3.6c-2.2 0-3.9-1.2-5.1-3.1l-2.8-4.5a1.8 1.8 0 0 1 2.9-2.1L7 15.5V4a2 2 0 0 1 2-2Z" fill="{a}" stroke="{bg}" stroke-width="1.8" stroke-linejoin="round"/><rect x="8.8" y="19.2" width="7.2" height="2.6" rx="0.9" fill="{b}" stroke="{bg}" stroke-width="0.9"/><circle cx="9" cy="4.2" r="1.2" fill="{ink}"/>"#), 9.0, 2.0, "pointer"),
        ),
    };

    let badge_bg = if is_pixel {
        format!(r#"<rect x="14" y="14" width="11" height="11" fill="{bg}"/><rect x="15" y="15" width="9" height="9" fill="{bg}" stroke="{b}" stroke-width="1.5"/>"#)
    } else {
        format!(r#"<circle cx="19.5" cy="19.5" r="5.2" fill="{bg}" stroke="{b}" stroke-width="1.4"/>"#)
    };
    let progress_body = format!(
        "{def_body}{badge_bg}{}",
        if is_pixel {
            format!(r#"<rect x="17" y="17" width="3" height="2" fill="{a}"/><rect x="20" y="19" width="2" height="3" fill="{ink}"/>"#)
        } else {
            format!(r#"<path d="M19.5 16.5 A3 3 0 0 1 22.5 19.5" fill="none" stroke="{a}" stroke-width="1.9" stroke-linecap="round"/><circle cx="19.5" cy="19.5" r="1.1" fill="{ink}"/>"#)
        }
    );
    let help_body = format!(
        "{def_body}{badge_bg}{}",
        if is_pixel {
            format!(r#"<rect x="17" y="16" width="5" height="1.5" fill="{a}"/><rect x="20.5" y="17" width="1.5" height="2" fill="{a}"/><rect x="18.5" y="18.5" width="2" height="2" fill="{a}"/><rect x="18.5" y="21.5" width="2" height="1.5" fill="{ink}"/>"#)
        } else {
            format!(r#"<path d="M17.9 18.1a1.65 1.65 0 0 1 3.3 0c0 1-1.65 1.2-1.65 2.1" fill="none" stroke="{a}" stroke-width="1.6" stroke-linecap="round"/><circle cx="19.55" cy="22.1" r="0.9" fill="{ink}"/>"#)
        }
    );
    let copy_body = format!(
        "{def_body}{badge_bg}{}",
        if is_pixel {
            format!(r#"<rect x="18.7" y="16" width="1.6" height="7" fill="{a}"/><rect x="16" y="18.7" width="7" height="1.6" fill="{a}"/>"#)
        } else {
            format!(r#"<line x1="19.5" y1="16.8" x2="19.5" y2="22.2" stroke="{a}" stroke-width="1.8" stroke-linecap="round"/><line x1="16.8" y1="19.5" x2="22.2" y2="19.5" stroke="{a}" stroke-width="1.8" stroke-linecap="round"/>"#)
        }
    );

    let text_inner = if is_pixel {
        format!(r#"<path d="M8 3h10v4h-3v12h3v4H8v-4h3V7H8z" fill="{bg}"/><path d="M9 4h8v2h-3v14h3v2H9v-2h3V6H9z" fill="{b}"/><rect x="12" y="12" width="2" height="2" fill="{a}"/>"#)
    } else {
        format!(r#"<path d="M9 4.5H17M13 4.5V21.5M9 21.5H17" fill="none" stroke="{bg}" stroke-width="4.2" stroke-linecap="round"/><path d="M9 4.5H17M9 21.5H17" fill="none" stroke="{b}" stroke-width="2" stroke-linecap="round"/><line x1="13" y1="4.5" x2="13" y2="21.5" stroke="{a}" stroke-width="2" stroke-linecap="round"/><line x1="10.5" y1="13" x2="15.5" y2="13" stroke="{ink}" stroke-width="1.4" stroke-linecap="round"/>"#)
    };
    let vtext_inner = format!(r#"<g transform="rotate(90 13 13)">{text_inner}</g>"#);

    let (grab_fill, grab_stroke, grab_mid) = if style == "neon" { (bg, b, a) } else { (a, bg, b) };
    let grab_inner = if is_pixel {
        format!(r#"<path d="M6 5h3v2h1V4h3v2h1V4h3v3h1V6h3v10h-1v4h-2v2H8v-2H6v-3H4v-5h2z" fill="{bg}"/><path d="M7 6h1v7h1V5h1v7h1V5h1v7h1V7h1v6h1V8h1v8h-1v3h-2v2H9v-2H7v-3H5v-3h2z" fill="{b}"/><rect x="8" y="14" width="7" height="5" fill="{a}"/>"#)
    } else {
        format!(r#"<path d="M7 12.5V6.8a1.4 1.4 0 0 1 2.8 0V11V4.8a1.4 1.4 0 0 1 2.8 0V11V5.6a1.4 1.4 0 0 1 2.8 0V11.5V8a1.4 1.4 0 0 1 2.8 0v8.2c0 3.4-2.3 5.8-5.6 5.8h-2.1c-2.6 0-4.7-1.5-5.6-3.9L3.5 14a1.4 1.4 0 0 1 2.4-1.4Z" fill="{grab_fill}" stroke="{grab_stroke}" stroke-width="1.8" stroke-linejoin="round"/><path d="M9.8 10.5v2M12.6 10.5v2M15.4 11v2" stroke="{grab_mid}" stroke-width="1.4" stroke-linecap="round"/><circle cx="12.6" cy="17.5" r="1.4" fill="{ink}"/>"#)
    };
    let (gb_fill, gb_stroke) = if style == "neon" { (bg, b) } else { (b, bg) };
    let grabbing_inner = if is_pixel {
        format!(r#"<path d="M5 9h14v2h2v7h-2v3h-2v2H9v-2H7v-2H5v-3H4v-4h1z" fill="{bg}"/><path d="M6 10h12v2h2v5h-2v3h-2v1H9v-2H7v-3H5v-3h1z" fill="{a}"/><rect x="8" y="10" width="2" height="4" fill="{b}"/><rect x="11" y="10" width="2" height="4" fill="{b}"/><rect x="14" y="10" width="2" height="4" fill="{b}"/>"#)
    } else {
        format!(r#"<path d="M7.5 11.2a1.7 1.7 0 0 1 3.4 0v-.6a1.7 1.7 0 0 1 3.4 0v.4a1.65 1.65 0 0 1 3.3 0v1a1.5 1.5 0 0 1 2.4 1.2v3c0 3.3-2.3 5.8-5.6 5.8h-2.8c-2.6 0-4.8-1.6-5.5-4.1L5.2 14.5a1.5 1.5 0 0 1 2.3-1.6Z" fill="{gb_fill}" stroke="{gb_stroke}" stroke-width="1.8" stroke-linejoin="round"/><path d="M10.9 10.6v3.2M14.3 10.6v3.2M17.5 11.4v2.6" stroke="{a}" stroke-width="1.6" stroke-linecap="round"/><rect x="9.5" y="16.2" width="6.5" height="2.4" rx="1" fill="{a}"/>"#)
    };

    let wait_inner = if is_pixel {
        format!(r#"<path d="M5 3h16v4h-2v3h-2v2h-2v2h2v2h2v3h2v4H5v-4h2v-3h2v-2h2v-2H9v-2H7V7H5z" fill="{bg}"/><rect x="6" y="4" width="14" height="2" fill="{b}"/><rect x="6" y="20" width="14" height="2" fill="{b}"/><path d="M8 6h10v3h-2v2h-2v4h2v2h2v3H8v-3h2v-2h2v-4h-2V9H8z" fill="{ink}"/><path d="M9 7h8v2h-2v1h-4V9H9zM10 18h6v2h-6z" fill="{a}"/>"#)
    } else if style == "reticle" || style == "dot" {
        format!(r#"<circle cx="13" cy="13" r="8.5" fill="{bg}" fill-opacity="0.88" stroke="{b}" stroke-width="2" stroke-dasharray="5 3"/><path d="M13 4.5 A8.5 8.5 0 0 1 21.5 13" fill="none" stroke="{a}" stroke-width="2.6" stroke-linecap="round"/><circle cx="13" cy="13" r="2.3" fill="{ink}"/>"#)
    } else {
        format!(r#"<path d="M7 3.5H19V6.5L15 12V14L19 19.5V22.5H7V19.5L11 14V12L7 6.5Z" fill="{bg}" stroke="{b}" stroke-width="1.8" stroke-linejoin="round"/><path d="M9.5 6H16.5L13.6 10.2H12.4Z" fill="{a}"/><path d="M13 15.2L16.5 20H9.5Z" fill="{a}"/><line x1="6" y1="3.5" x2="20" y2="3.5" stroke="{ink}" stroke-width="2" stroke-linecap="round"/><line x1="6" y1="22.5" x2="20" y2="22.5" stroke="{ink}" stroke-width="2" stroke-linecap="round"/>"#)
    };

    let na_inner = if is_pixel {
        format!(r#"<path d="M8 3h10v2h3v3h2v10h-2v3h-3v2H8v-2H5v-3H3V8h2V5h3z" fill="{bg}"/><path d="M9 4h8v2h3v3h2v8h-2v3h-3v2H9v-2H6v-3H4V9h2V6h3z" fill="{a}"/><path d="M9 7h8v2h2v8h-2v2H9v-2H7V9h2z" fill="{bg}"/><path d="M7 18h2v-2h2v-2h2v-2h2v-2h2V8h2v2h-2v2h-2v2h-2v2h-2v2H9v2H7z" fill="{b}"/>"#)
    } else {
        format!(r#"<circle cx="13" cy="13" r="8.5" fill="{bg}" fill-opacity="0.78" stroke="{bg}" stroke-width="3.6"/><circle cx="13" cy="13" r="8.5" fill="none" stroke="{a}" stroke-width="2.4"/><line x1="7.2" y1="18.8" x2="18.8" y2="7.2" stroke="{bg}" stroke-width="4"/><line x1="7.2" y1="18.8" x2="18.8" y2="7.2" stroke="{b}" stroke-width="2.3" stroke-linecap="round"/>"#)
    };

    let move_inner = if is_pixel {
        format!(r#"<path d="M13 1l5 5h-3v5h5V8l5 5-5 5v-3h-5v5h3l-5 5-5-5h3v-5H6v3l-5-5 5-5v3h5V6H8z" fill="{bg}"/><path d="M13 3l3 3h-2v6h6v-2l3 3-3 3v-2h-6v6h2l-3 3-3-3h2v-6H6v2l-3-3 3-3v2h6V6h-2z" fill="{b}"/><rect x="11.5" y="11.5" width="3" height="3" fill="{a}"/>"#)
    } else {
        format!(r#"<path d="M13 3V23M3 13H23M13 3L9.5 6.8M13 3L16.5 6.8M13 23L9.5 19.2M13 23L16.5 19.2M3 13L6.8 9.5M3 13L6.8 16.5M23 13L19.2 9.5M23 13L19.2 16.5" fill="none" stroke="{bg}" stroke-width="4" stroke-linecap="round" stroke-linejoin="round"/><path d="M13 4.2V21.8M4.2 13H21.8" stroke="{b}" stroke-width="1.9" stroke-linecap="round"/><path d="M13 3L9.5 6.8H16.5ZM13 23L9.5 19.2H16.5ZM3 13L6.8 9.5V16.5ZM23 13L19.2 9.5V16.5Z" fill="{a}"/><circle cx="13" cy="13" r="1.9" fill="{ink}"/>"#)
    };

    let ch_inner = if is_pixel {
        format!(r#"<rect x="11" y="2" width="4" height="8" fill="{bg}"/><rect x="11" y="16" width="4" height="8" fill="{bg}"/><rect x="2" y="11" width="8" height="4" fill="{bg}"/><rect x="16" y="11" width="8" height="4" fill="{bg}"/><rect x="12" y="3" width="2" height="6" fill="{a}"/><rect x="12" y="17" width="2" height="6" fill="{a}"/><rect x="3" y="12" width="6" height="2" fill="{a}"/><rect x="17" y="12" width="6" height="2" fill="{a}"/><rect x="11" y="11" width="4" height="4" fill="{bg}"/><rect x="12" y="12" width="2" height="2" fill="{b}"/>"#)
    } else {
        format!(r#"<path d="M13 2V9M13 17V24M2 13H9M17 13H24" stroke="{bg}" stroke-width="3.8" stroke-linecap="round"/><circle cx="13" cy="13" r="5" fill="none" stroke="{bg}" stroke-width="3"/><circle cx="13" cy="13" r="5" fill="none" stroke="{b}" stroke-width="1.4"/><path d="M13 2.5V9M13 17V23.5M2.5 13H9M17 13H23.5" stroke="{a}" stroke-width="1.9" stroke-linecap="round"/><circle cx="13" cy="13" r="1.6" fill="{ink}"/>"#)
    };

    let ew_inner = if is_pixel {
        format!(r#"<path d="M1 13l6-6v4h4V7h4v4h4V7l6 6-6 6v-4h-4v4h-4v-4H7v4z" fill="{bg}"/><path d="M3 13l4-4v3h5V8h2v4h5V9l4 4-4 4v-3h-5v4h-2v-4H7v3z" fill="{a}"/><rect x="12" y="8" width="2" height="10" fill="{b}"/>"#)
    } else {
        format!(r#"<path d="M3 13H23M3 13L7.5 8.5M3 13L7.5 17.5M23 13L18.5 8.5M23 13L18.5 17.5M13 7.5V18.5" fill="none" stroke="{bg}" stroke-width="4.2" stroke-linecap="round" stroke-linejoin="round"/><line x1="5" y1="13" x2="21" y2="13" stroke="{b}" stroke-width="2" stroke-linecap="round"/><line x1="13" y1="7.5" x2="13" y2="18.5" stroke="{ink}" stroke-width="1.7" stroke-linecap="round"/><path d="M3 13L7.8 8.4V17.6ZM23 13L18.2 8.4V17.6Z" fill="{a}"/>"#)
    };
    let ns_inner = format!(r#"<g transform="rotate(90 13 13)">{ew_inner}</g>"#);
    let nwse_inner = if is_pixel {
        format!(r#"<path d="M3 3h9l-3 3 11 11 3-3v9h-9l3-3L6 9l-3 3z" fill="{bg}"/><path d="M4 4h6l-2 2 12 12 2-2v6h-6l2-2L6 8 4 10z" fill="{a}"/><rect x="11" y="11" width="4" height="4" fill="{b}"/>"#)
    } else {
        format!(r#"<g transform="rotate(45 13 13)">{ew_inner}</g>"#)
    };
    let nesw_inner = if is_pixel {
        format!(r#"<path d="M23 3h-9l3 3L6 17l-3-3v9h9l-3-3L20 9l3 3z" fill="{bg}"/><path d="M22 4h-6l2 2L6 18l-2-2v6h6l-2-2L20 8l2 2z" fill="{a}"/><rect x="11" y="11" width="4" height="4" fill="{b}"/>"#)
    } else {
        format!(r#"<g transform="rotate(-45 13 13)">{ew_inner}</g>"#)
    };

    let zoom_base = if is_pixel {
        format!(r#"<path d="M6 3h10v2h3v3h2v8h-1v2h4v4h-2v2h-4v-4h-2v1H6v-2H3v-3H1V8h2V5h3z" fill="{bg}"/><path d="M7 4h8v2h3v3h2v6h-2v3h-3v2H7v-2H4v-3H2V9h2V6h3z" fill="{b}"/><rect x="6" y="6" width="10" height="10" fill="{bg}"/><rect x="17" y="17" width="5" height="5" fill="{a}"/>"#)
    } else {
        format!(r#"<path d="M16.2 16.2L22.5 22.5" stroke="{bg}" stroke-width="5.2" stroke-linecap="round"/><circle cx="11" cy="11" r="7.5" fill="{bg}" fill-opacity="0.86" stroke="{bg}" stroke-width="3.6"/><line x1="16.2" y1="16.2" x2="22.5" y2="22.5" stroke="{b}" stroke-width="2.6" stroke-linecap="round"/><circle cx="11" cy="11" r="7.2" fill="none" stroke="{b}" stroke-width="2"/>"#)
    };
    let zi_inner = format!(
        "{zoom_base}{}",
        if is_pixel {
            format!(r#"<rect x="10" y="7.5" width="2" height="7" fill="{a}"/><rect x="7.5" y="10" width="7" height="2" fill="{a}"/>"#)
        } else {
            format!(r#"<line x1="11" y1="7.6" x2="11" y2="14.4" stroke="{a}" stroke-width="2" stroke-linecap="round"/><line x1="7.6" y1="11" x2="14.4" y2="11" stroke="{a}" stroke-width="2" stroke-linecap="round"/>"#)
        }
    );
    let zo_inner = format!(
        "{zoom_base}{}",
        if is_pixel {
            format!(r#"<rect x="7.5" y="10" width="7" height="2" fill="{a}"/>"#)
        } else {
            format!(r#"<line x1="7.6" y1="11" x2="14.4" y2="11" stroke="{a}" stroke-width="2" stroke-linecap="round"/>"#)
        }
    );

    Some(vec![
        ("default", "d", "auto", css_val(&def_body, dx, dy, "auto")),
        ("pointer", "p", "pointer", ptr_val),
        ("text", "t", "text", css_val(&text_inner, 13.0, 13.0, "text")),
        ("vertical-text", "vt", "vertical-text", css_val(&vtext_inner, 13.0, 13.0, "vertical-text")),
        ("grab", "g", "grab", css_val(&grab_inner, 13.0, 13.0, "grab")),
        ("grabbing", "gb", "grabbing", css_val(&grabbing_inner, 13.0, 13.0, "grabbing")),
        ("wait", "w", "wait", css_val(&wait_inner, 13.0, 13.0, "wait")),
        ("progress", "pr", "progress", css_val(&progress_body, dx, dy, "progress")),
        ("not-allowed", "na", "not-allowed", css_val(&na_inner, 13.0, 13.0, "not-allowed")),
        ("move", "m", "move", css_val(&move_inner, 13.0, 13.0, "move")),
        ("crosshair", "ch", "crosshair", css_val(&ch_inner, 13.0, 13.0, "crosshair")),
        ("ew-resize", "ew", "ew-resize", css_val(&ew_inner, 13.0, 13.0, "ew-resize")),
        ("ns-resize", "ns", "ns-resize", css_val(&ns_inner, 13.0, 13.0, "ns-resize")),
        ("nwse-resize", "nwse", "nwse-resize", css_val(&nwse_inner, 13.0, 13.0, "nwse-resize")),
        ("nesw-resize", "nesw", "nesw-resize", css_val(&nesw_inner, 13.0, 13.0, "nesw-resize")),
        ("zoom-in", "zi", "zoom-in", css_val(&zi_inner, 11.0, 11.0, "zoom-in")),
        ("zoom-out", "zo", "zoom-out", css_val(&zo_inner, 11.0, 11.0, "zoom-out")),
        ("help", "h", "help", css_val(&help_body, dx, dy, "help")),
        ("copy", "cp", "copy", css_val(&copy_body, dx, dy, "copy")),
    ])
}

fn build_divider_cursor_js(s: &state::Settings) -> String {
    let val = build_cursor_css_values(s)
        .and_then(|entries| entries.into_iter().find(|(k, _, _, _)| *k == "ew-resize").map(|(_, _, _, v)| v))
        .unwrap_or_else(|| "ew-resize".to_string());
    let val_json = json_for_script(&val);
    format!(
        "window.__pendingDividerCursor={val_json};window.__applyDividerCursor&&window.__applyDividerCursor({val_json});"
    )
}

fn build_web_cursor_doc_start_js(s: &state::Settings) -> String {
    let raw_style = state::normalize_cursor_style(&s.cursor_style);
    if !s.cursor_on_web || raw_style == "system" {
        String::new()
    } else {
        build_web_cursor_inject_js(s)
    }
}

fn build_web_cursor_inject_js(s: &state::Settings) -> String {
    let entries = if s.cursor_on_web {
        build_cursor_css_values(s)
    } else {
        None
    };
    let Some(entries) = entries else {
        return r#"(function(){var id='c_style_9f',k=Symbol.for('_c9f'),e=document.getElementById(id);if(e)e.remove();var st=document[k];if(st){try{if(st.o)st.o.disconnect();if(st.a&&st.a.removeAttribute)st.a.removeAttribute('data-c-m');if(st.ov)document.removeEventListener('pointerover',st.ov,true);if(st.mv)document.removeEventListener('pointermove',st.mv,true);if(st.ac){document.removeEventListener('pointerdown',st.ac,true);document.removeEventListener('pointerup',st.ac,true);document.removeEventListener('dragstart',st.ac,true);document.removeEventListener('dragend',st.ac,true);}if(st.lv)document.documentElement.removeEventListener('pointerleave',st.lv,true);if(st.sr)st.sr.forEach(function(r){var se=r.getElementById&&r.getElementById(id);if(se)se.remove();});st.pl=null;}catch(_){}delete document[k];}})();"#.to_string();
    };
    let mut vars = String::with_capacity(entries.len() * 120);
    let mut attr_rules = String::with_capacity(entries.len() * 72);
    let mut preload_uris: Vec<&str> = Vec::with_capacity(entries.len());
    for (key, short, _fb, val) in &entries {
        vars.push_str(&format!("--c-{short}:{val};"));
        attr_rules.push_str(&format!(
            ":not(#__c0):not(#__c1)[data-c-m=\"{key}\"]{{cursor:var(--c-{short})!important;}}"
        ));
        if let Some(uri) = val.split('"').nth(1) {
            preload_uris.push(uri);
        }
    }
    let css = format!(
        "@media (hover: hover) and (pointer: fine){{:root,:host{{{vars}}}html,body{{cursor:var(--c-d);}}a[href],button:not(:disabled),[role=\"button\"]:not([aria-disabled=\"true\"]),select:not(:disabled),summary,label[for],input[type=\"button\"],input[type=\"submit\"],input[type=\"reset\"],input[type=\"checkbox\"],input[type=\"radio\"],input[type=\"range\"],input[type=\"color\"],input[type=\"file\"]{{cursor:var(--c-p);}}button:disabled,input:disabled,select:disabled,textarea:disabled,[aria-disabled=\"true\"]{{cursor:var(--c-na);}}input[type=\"text\"],input[type=\"search\"],input[type=\"url\"],input[type=\"email\"],input[type=\"password\"],input[type=\"number\"],input[type=\"tel\"],input:not([type]),textarea,[contenteditable=\"true\"],[contenteditable=\"\"]{{cursor:var(--c-t);}}{attr_rules}}}"
    );
    let css_json = json_for_script(&css);
    let preload_json = json_for_script(&preload_uris);
    format!(
        r#"(function(){{if(location.protocol!=='http:'&&location.protocol!=='https:')return;var id='c_style_9f',k=Symbol.for('_c9f'),css={css_json},pu={preload_json};function preload(arr){{if(typeof Image!=='function')return [];var out=[];for(var i=0;i<arr.length;i++){{var im=new Image();im.src=arr[i];out.push(im);}}return out;}}function mount(){{var e=document.getElementById(id);if(!e){{e=document.createElement('style');e.id=id;}}if(e.textContent!==css)e.textContent=css;var tgt=document.head||document.documentElement;if(tgt&&e.parentNode!==tgt)tgt.appendChild(e);else if(document.head&&e.parentNode===document.head&&document.head.lastChild!==e)document.head.appendChild(e);}}if(document.head||document.documentElement){{mount();if(!document.head)document.addEventListener('DOMContentLoaded',mount,{{once:true}});}}else{{document.addEventListener('DOMContentLoaded',mount,{{once:true}});}}var st=document[k];if(st){{if(st.css!==css){{st.css=css;st.pl=preload(pu);}}if(st.sr)st.sr.forEach(function(r){{if(!r||(r.host&&!r.host.isConnected)){{st.sr.delete(r);return;}}var se=r.getElementById&&r.getElementById(id);if(!se){{se=document.createElement('style');se.id=id;r.appendChild(se);}}if(se.textContent!==css)se.textContent=css;}});return;}}var map={{auto:'default',default:'default','context-menu':'default',pointer:'pointer',text:'text','vertical-text':'vertical-text',grab:'grab',grabbing:'grabbing',wait:'wait',progress:'progress','not-allowed':'not-allowed','no-drop':'not-allowed',move:'move','all-scroll':'move',crosshair:'crosshair',cell:'crosshair','ew-resize':'ew-resize','e-resize':'ew-resize','w-resize':'ew-resize','col-resize':'ew-resize','ns-resize':'ns-resize','n-resize':'ns-resize','s-resize':'ns-resize','row-resize':'ns-resize','nwse-resize':'nwse-resize','nw-resize':'nwse-resize','se-resize':'nwse-resize','nesw-resize':'nesw-resize','ne-resize':'nesw-resize','sw-resize':'nesw-resize','zoom-in':'zoom-in','zoom-out':'zoom-out',help:'help',copy:'copy',alias:'copy'}};st={{a:null,o:null,sr:new Set(),css:css,pl:preload(pu),s:false,rf:0,ov:null,mv:null,ac:null,lv:null}};function clr(){{if(st.o)st.o.disconnect();if(st.a&&st.a.removeAttribute)st.a.removeAttribute('data-c-m');st.a=null;}}function sync(el){{if(!el||el.nodeType!==1||st.s)return;st.s=true;try{{if(el.getAttribute('data-c-m')!==null)el.removeAttribute('data-c-m');var c=(getComputedStyle(el).cursor||'').trim().toLowerCase();if(c!=='none'&&c.indexOf('url(')!==0){{var m=map[c];if(m)el.setAttribute('data-c-m',m);}}}}catch(_){{}}finally{{st.s=false;}}}}st.o=typeof MutationObserver==='function'?new MutationObserver(function(){{if(st.a)sync(st.a);}}):null;st.ov=function(ev){{var t=(ev.composedPath&&ev.composedPath()[0])||ev.target;while(t&&t.nodeType!==1)t=t.parentNode;if(!t||t===document.documentElement){{clr();return;}}if(t!==st.a){{clr();st.a=t;var r=t.getRootNode&&t.getRootNode();if(r&&r.nodeType===11&&!st.sr.has(r)){{st.sr.add(r);var se=r.getElementById&&r.getElementById(id);if(!se){{se=document.createElement('style');se.id=id;r.appendChild(se);}}if(st.css&&se.textContent!==st.css)se.textContent=st.css;}}if(st.o)st.o.observe(t,{{attributes:true,attributeFilter:['style','class','disabled','aria-disabled'],subtree:false}});}}sync(t);}};st.mv=function(ev){{var t=(ev.composedPath&&ev.composedPath()[0])||ev.target;while(t&&t.nodeType!==1)t=t.parentNode;if(t===st.a)return;st.ov(ev);}};st.ac=function(){{if(st.a)sync(st.a);if(!st.rf&&window.requestAnimationFrame)st.rf=window.requestAnimationFrame(function(){{st.rf=0;if(st.a)sync(st.a);}});}};st.lv=clr;document.addEventListener('pointerover',st.ov,true);document.addEventListener('pointermove',st.mv,{{capture:true,passive:true}});document.addEventListener('pointerdown',st.ac,true);document.addEventListener('pointerup',st.ac,true);document.addEventListener('dragstart',st.ac,true);document.addEventListener('dragend',st.ac,true);document.documentElement.addEventListener('pointerleave',st.lv,true);document[k]=st;}})();"#
    )
}

fn prebaked_newtab_base() -> &'static str {
    static BASE: OnceLock<String> = OnceLock::new();
    BASE.get_or_init(|| {
        let _s = perf::span("prebaked_newtab_base");
        newtab_html()
            .replace("/*GRID_FX_JS*/", FX_JS)
            .replace("/*PACMAN_CSS*/", PACMAN_CSS)
            .replace("/*PACMAN_JS*/", PACMAN_JS)
            .replace("/*INVADERS_JS*/", INVADERS_JS)
            .replace("/*CHESS_JS*/", CHESS_JS)
            .replace("/*ICON_DATA_URI*/", icon_data_uri())
            .replace("/*ARCADE_BG_DATA_URI*/", arcade_bg_data_uri())
    })
}

fn lookup_sfx_wav(path: &str) -> Option<&'static [u8]> {
    let name = path.trim_matches('/').strip_prefix("sfx/")?;
    Some(match name {
        "credit.wav" => include_bytes!("../assets/sfx/credit.wav"),
        "death_0.wav" => include_bytes!("../assets/sfx/death_0.wav"),
        "death_1.wav" => include_bytes!("../assets/sfx/death_1.wav"),
        "eat_dot_0.wav" => include_bytes!("../assets/sfx/eat_dot_0.wav"),
        "eat_dot_1.wav" => include_bytes!("../assets/sfx/eat_dot_1.wav"),
        "eat_fruit.wav" => include_bytes!("../assets/sfx/eat_fruit.wav"),
        "eat_ghost.wav" => include_bytes!("../assets/sfx/eat_ghost.wav"),
        "extend.wav" => include_bytes!("../assets/sfx/extend.wav"),
        "eyes.wav" => include_bytes!("../assets/sfx/eyes.wav"),
        "eyes_firstloop.wav" => include_bytes!("../assets/sfx/eyes_firstloop.wav"),
        "fright.wav" => include_bytes!("../assets/sfx/fright.wav"),
        "fright_firstloop.wav" => include_bytes!("../assets/sfx/fright_firstloop.wav"),
        "intermission.wav" => include_bytes!("../assets/sfx/intermission.wav"),
        "siren0.wav" => include_bytes!("../assets/sfx/siren0.wav"),
        "siren0_firstloop.wav" => include_bytes!("../assets/sfx/siren0_firstloop.wav"),
        "siren1.wav" => include_bytes!("../assets/sfx/siren1.wav"),
        "siren1_firstloop.wav" => include_bytes!("../assets/sfx/siren1_firstloop.wav"),
        "siren2.wav" => include_bytes!("../assets/sfx/siren2.wav"),
        "siren2_firstloop.wav" => include_bytes!("../assets/sfx/siren2_firstloop.wav"),
        "siren3.wav" => include_bytes!("../assets/sfx/siren3.wav"),
        "siren3_firstloop.wav" => include_bytes!("../assets/sfx/siren3_firstloop.wav"),
        "siren4.wav" => include_bytes!("../assets/sfx/siren4.wav"),
        "siren4_firstloop.wav" => include_bytes!("../assets/sfx/siren4_firstloop.wav"),
        "start.wav" => include_bytes!("../assets/sfx/start.wav"),
        // Neon Invaders arcade samples
        "invaders/shoot.wav" => include_bytes!("../assets/sfx/invaders/shoot.wav"),
        "invaders/invaderkilled.wav" => include_bytes!("../assets/sfx/invaders/invaderkilled.wav"),
        "invaders/explosion.wav" => include_bytes!("../assets/sfx/invaders/explosion.wav"),
        "invaders/fastinvader1.wav" => include_bytes!("../assets/sfx/invaders/fastinvader1.wav"),
        "invaders/fastinvader2.wav" => include_bytes!("../assets/sfx/invaders/fastinvader2.wav"),
        "invaders/fastinvader3.wav" => include_bytes!("../assets/sfx/invaders/fastinvader3.wav"),
        "invaders/fastinvader4.wav" => include_bytes!("../assets/sfx/invaders/fastinvader4.wav"),
        "invaders/ufo_highpitch.wav" => include_bytes!("../assets/sfx/invaders/ufo_highpitch.wav"),
        "invaders/ufo_lowpitch.wav" => include_bytes!("../assets/sfx/invaders/ufo_lowpitch.wav"),
        _ => return None,
    })
}

/// Raster art embedded in the binary and served through `grid://<name>`.
fn lookup_art(name: &str) -> Option<(&'static [u8], &'static str)> {
    Some(match name {
        "arcade-bg.jpg" => (ARCADE_BG_JPG, "image/jpeg"),
        "zone-1-cyan-nebula.webp" => (ZONE_1_WEBP, "image/webp"),
        "zone-2-solar-forge.webp" => (ZONE_2_WEBP, "image/webp"),
        "zone-3-emerald-expanse.webp" => (ZONE_3_WEBP, "image/webp"),
        "zone-4-crimson-void.webp" => (ZONE_4_WEBP, "image/webp"),
        "zone-5-frostbite-belt.webp" => (ZONE_5_WEBP, "image/webp"),
        "enemy-scout.webp" => (ENEMY_SCOUT_WEBP, "image/webp"),
        "enemy-armored.webp" => (ENEMY_ARMORED_WEBP, "image/webp"),
        "enemy-bomber.webp" => (ENEMY_BOMBER_WEBP, "image/webp"),
        "enemy-boss.webp" => (ENEMY_BOSS_WEBP, "image/webp"),
        _ => return None,
    })
}

const DETECTED_BROWSERS_TTL: std::time::Duration = std::time::Duration::from_secs(60);
static DETECTED_BROWSERS_CACHE: OnceLock<
    std::sync::Mutex<Option<(std::time::Instant, Vec<state::DetectedBrowser>)>>,
> = OnceLock::new();
static DETECTED_BROWSERS_REFRESHING: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

fn detected_browsers_cache()
-> &'static std::sync::Mutex<Option<(std::time::Instant, Vec<state::DetectedBrowser>)>> {
    DETECTED_BROWSERS_CACHE.get_or_init(|| std::sync::Mutex::new(None))
}

struct BrowserRefreshGuard;
impl Drop for BrowserRefreshGuard {
    fn drop(&mut self) {
        DETECTED_BROWSERS_REFRESHING.store(false, std::sync::atomic::Ordering::Release);
    }
}

fn refresh_detected_browsers_async() {
    if DETECTED_BROWSERS_REFRESHING
        .compare_exchange(
            false,
            true,
            std::sync::atomic::Ordering::AcqRel,
            std::sync::atomic::Ordering::Relaxed,
        )
        .is_err()
    {
        return;
    }
    std::thread::spawn(|| {
        let _guard = BrowserRefreshGuard;
        let detected = state::detect_installed_browsers();
        if let Ok(mut cache) = detected_browsers_cache().lock() {
            *cache = Some((std::time::Instant::now(), detected));
        }
    });
}

fn get_detected_browsers_cached() -> Vec<state::DetectedBrowser> {
    if let Ok(cache) = detected_browsers_cache().lock()
        && let Some((updated_at, list)) = cache.as_ref()
    {
        let out = list.clone();
        let stale = updated_at.elapsed() >= DETECTED_BROWSERS_TTL;
        drop(cache);
        if stale {
            refresh_detected_browsers_async();
        }
        return out;
    }
    // Cold miss before startup warm finishes: scan synchronously so Settings
    // and Bookmarks never render an empty browser list, then seed the cache.
    let detected = state::detect_installed_browsers();
    if let Ok(mut cache) = detected_browsers_cache().lock() {
        *cache = Some((std::time::Instant::now(), detected.clone()));
    }
    detected
}

fn grid_page_title(raw_url: &str) -> Option<String> {
    let rest = raw_url.strip_prefix("grid://")?;
    let split_at = rest.find(['?', '#']).unwrap_or(rest.len());
    let page = rest[..split_at].trim_matches('/').to_ascii_lowercase();
    let query = rest.get(split_at..).and_then(|s| s.strip_prefix('?')).map(|s| s.split('#').next().unwrap_or(s));
    match page.as_str() {
        "newtab" | "home" => Some("Grid Search".to_string()),
        "search" => {
            if let Some(qs) = query {
                for (k, v) in url::form_urlencoded::parse(qs.as_bytes()) {
                    if k == "q" {
                        let clean = v.trim();
                        if !clean.is_empty() {
                            return Some(format!("{clean} — Grid Search"));
                        }
                    }
                }
            }
            Some("Grid Search".to_string())
        }
        "agent" => Some("Grid Agent".to_string()),
        "arcade" | "pacman" | "invaders" | "chess" => Some("Grid Arcade".to_string()),
        "couch" => Some("Couch Streamer".to_string()),
        "settings" => Some("Settings — Grid".to_string()),
        "bookmarks" => Some("Bookmarks — Grid".to_string()),
        "history" => Some("History — Grid".to_string()),
        "downloads" => Some("Downloads — Grid".to_string()),
        _ => None,
    }
}

fn query_param_value(query_str: Option<&str>, key: &str) -> Option<String> {
    let qs = query_str?.trim_start_matches('?');
    for (k, v) in url::form_urlencoded::parse(qs.as_bytes()) {
        if k == key {
            return Some(v.into_owned());
        }
    }
    None
}

fn render_custom_page(
    page: &str,
    query_str: Option<&str>,
    data: &BrowserData,
    retry_url: &str,
    extensions: &[platform::BrowserExtensionInfo],
    display: &couch::DisplayProfile,
) -> Response<Cow<'static, [u8]>> {
    let _s = perf::span_with("render_custom_page", page);
    if page == "favicon.ico" {
        return Response::builder()
            .status(StatusCode::OK)
            .header("Content-Type", "image/x-icon")
            .body(Cow::Borrowed(ICON_ICO))
            .unwrap();
    }
    if page == "icon.png" {
        return Response::builder()
            .status(StatusCode::OK)
            .header("Content-Type", "image/png")
            .body(Cow::Borrowed(ICON_PNG))
            .unwrap();
    }
    if let Some((bytes, mime)) = lookup_art(page) {
        return Response::builder()
            .status(StatusCode::OK)
            .header("Content-Type", mime)
            .body(Cow::Borrowed(bytes))
            .unwrap();
    }
    let html = match page {
        "offline" => {
            let retry_json = serde_json::to_string(retry_url).unwrap_or_else(|_| "\"https://www.google.com\"".to_string());
            let theme_json = json_for_script(&build_arcade_theme_json_value(&data.settings));
            prebaked_offline_base()
                .replace("/*THEME_JSON*/{}", &theme_json)
                .replace("/*HIGH_SCORE*/0", &data.pacman.high_score.to_string())
                .replace("/*RETRY_URL_JSON*/\"https://www.google.com\"", &retry_json)
        }
        "couch" => {
            let couch_json = json_for_script(&data.couch);
            let display_json = json_for_script(display);
            let theme_json = json_for_script(&build_theme_json_value(&data.settings));
            let players_json = json_for_script(&couch::detect_external_players());
            let streamer_json = couch_streamer_info_json();
            COUCH_HTML
                .replace("/*GRID_FX_JS*/", FX_JS)
                .replace("/*COUCH_STATE_JSON*/{}", &couch_json)
                .replace("/*DISPLAY_PROFILE_JSON*/{}", &display_json)
                .replace("/*THEME_JSON*/{}", &theme_json)
                .replace("/*EXTERNAL_PLAYERS_JSON*/[]", &players_json)
                .replace("/*STREAMER_INFO_JSON*/{}", &streamer_json)
        }
        "settings" | "bookmarks" | "history" | "downloads" => {
            let page_json = serde_json::to_string(page).unwrap_or_else(|_| "\"settings\"".to_string());
            let data_json = serde_json::to_string(data).unwrap_or_else(|_| "{}".to_string());
            let browsers_json = if page == "bookmarks" || page == "settings" {
                let detected = {
                    let _s_db = perf::span("render.detect_browsers");
                    get_detected_browsers_cached()
                };
                serde_json::to_string(&detected)
                    .unwrap_or_else(|_| "[]".to_string())
            } else {
                "[]".to_string()
            };
            let ext_supported_json = if platform::extensions_supported() { "true" } else { "false" };
            let ext_json = serde_json::to_string(extensions).unwrap_or_else(|_| "[]".to_string());
            let is_default_json = if default_browser::is_default_browser() { "true" } else { "false" };
            INTERNAL_HTML
                .replace("/*GRID_FX_JS*/", FX_JS)
                .replace("/*PAGE_NAME_JSON*/\"settings\"", &page_json)
                .replace("/*BROWSER_DATA_JSON*/{}", &data_json)
                .replace("/*DETECTED_BROWSERS_JSON*/[]", &browsers_json)
                .replace("/*EXTENSIONS_SUPPORTED_JSON*/false", ext_supported_json)
                .replace("/*IS_DEFAULT_BROWSER_JSON*/false", is_default_json)
                .replace("/*EXTENSIONS_JSON*/[]", &ext_json)
        }
        "agent" => {
            let search_json = json_for_script(&data.search);
            let theme_json = json_for_script(&build_theme_json_value(&data.settings));
            let initial_q = query_param_value(query_str, "q").unwrap_or_default();
            let page_ctx_json = match query_param_value(query_str, "src_url") {
                Some(u) if u.starts_with("http://") || u.starts_with("https://") => {
                    let t = query_param_value(query_str, "src_title").unwrap_or_default();
                    json_for_script(&serde_json::json!({ "url": u, "title": t }))
                }
                _ => "null".to_string(),
            };
            let init_q_json = json_for_script(&initial_q);
            AGENT_HTML
                .replace("/*GRID_FX_JS*/", FX_JS)
                .replace("/*ICON_DATA_URI*/", icon_data_uri())
                .replace("/*THEME_JSON*/{}", &theme_json)
                .replace("/*SEARCH_STATE_JSON*/{}", &search_json)
                .replace("/*INITIAL_QUERY_JSON*/\"\"", &init_q_json)
                .replace("/*INITIAL_PAGE_CTX_JSON*/null", &page_ctx_json)
        }
        "newtab" | "home" | "search"
            if !(page == "newtab"
                && query_str.is_some_and(|qs| qs.contains("customize=pac") || qs.contains("play="))) =>
        {
            let bms_json = json_for_script(&data.bookmarks);
            let hist_json = json_for_script(&data.history.iter().take(100).collect::<Vec<_>>());
            let search_json = json_for_script(&data.search);
            let ab_json = json_for_script(&serde_json::json!({
                "enabled": data.settings.adblock_enabled,
                "totalBlocked": data.total_ads_blocked,
            }));
            let arcade_summary_json = json_for_script(&serde_json::json!({
                "pacman_high": data.pacman.high_score,
                "invaders_high": data.invaders.high_score,
                "chess_high": data.chess.high_score,
                "username": data.pacman.username,
            }));
            let theme_json = json_for_script(&build_theme_json_value(&data.settings));
            let restore_json = {
                let urls: Vec<&String> = data
                    .pending_restore_session
                    .iter()
                    .filter(|u| !u.is_empty() && *u != "about:blank")
                    .collect();
                let dominated_by_single_newtab = urls.len() == 1 && urls[0] == "grid://newtab";
                if urls.is_empty() || dominated_by_single_newtab {
                    "[]".to_string()
                } else {
                    json_for_script(&urls)
                }
            };
            let initial_q = query_param_value(query_str, "q").unwrap_or_default();
            let initial_t = query_param_value(query_str, "t").unwrap_or_else(|| "all".to_string());
            let init_q_json = json_for_script(&initial_q);
            let init_t_json = json_for_script(&initial_t);
            SEARCH_HTML
                .replace("/*GRID_FX_JS*/", FX_JS)
                .replace("/*ICON_DATA_URI*/", icon_data_uri())
                .replace("/*THEME_JSON*/{}", &theme_json)
                .replace("/*BOOKMARKS_JSON*/[]", &bms_json)
                .replace("/*HISTORY_JSON*/[]", &hist_json)
                .replace("/*SEARCH_STATE_JSON*/{}", &search_json)
                .replace("/*ADBLOCK_JSON*/{}", &ab_json)
                .replace("/*ARCADE_SUMMARY_JSON*/{}", &arcade_summary_json)
                .replace("/*RESTORE_SESSION_JSON*/[]", &restore_json)
                .replace("/*INITIAL_QUERY_JSON*/\"\"", &init_q_json)
                .replace("/*INITIAL_VERTICAL_JSON*/\"all\"", &init_t_json)
        }
        _ => {
            let bms_json = serde_json::to_string(&data.bookmarks).unwrap_or_else(|_| "[]".to_string());
            let hist_json = serde_json::to_string(&data.history.iter().take(80).collect::<Vec<_>>()).unwrap_or_else(|_| "[]".to_string());
            let ab_json = serde_json::json!({
                "enabled": data.settings.adblock_enabled,
                "totalBlocked": data.total_ads_blocked,
            })
            .to_string();
            let pac_json = serde_json::to_string(&data.pacman).unwrap_or_else(|_| "{}".to_string());
            let invaders_json = serde_json::to_string(&data.invaders).unwrap_or_else(|_| "{}".to_string());
            let chess_json = serde_json::to_string(&data.chess).unwrap_or_else(|_| "{}".to_string());
            let endpoint_json = serde_json::to_string(&data.settings.leaderboard_endpoint)
                .unwrap_or_else(|_| "\"\"".to_string());
            let is_arcade_route = matches!(page, "arcade" | "pacman" | "invaders" | "chess")
                || (page == "newtab"
                    && query_str.is_some_and(|qs| qs.contains("customize=pac") || qs.contains("play=")));
            let theme_json = json_for_script(&if is_arcade_route {
                build_arcade_theme_json_value(&data.settings)
            } else {
                build_theme_json_value(&data.settings)
            });
            let restore_json = {
                let urls: Vec<&String> = data.pending_restore_session.iter()
                    .filter(|u| !u.is_empty() && *u != "about:blank")
                    .collect();
                let dominated_by_single_newtab = urls.len() == 1 && urls[0] == "grid://newtab";
                if urls.is_empty() || dominated_by_single_newtab {
                    "[]".to_string()
                } else {
                    serde_json::to_string(&urls).unwrap_or_else(|_| "[]".to_string())
                }
            };
            prebaked_newtab_base()
                .replace("/*HIGH_SCORE*/0", &data.pacman.high_score.to_string())
                .replace("/*PACMAN_STATS_JSON*/{}", &pac_json)
                .replace("/*INVADERS_STATS_JSON*/{}", &invaders_json)
                .replace("/*CHESS_STATS_JSON*/{}", &chess_json)
                .replace("/*CHESS_ART_JSON*/{}", chess_art_json())
                .replace("/*LEADERBOARD_ENDPOINT_JSON*/\"\"", &endpoint_json)
                .replace("/*THEME_JSON*/{}", &theme_json)
                .replace("/*RESTORE_SESSION_JSON*/[]", &restore_json)
                .replace("/*BOOKMARKS_JSON*/[]", &bms_json)
                .replace("/*HISTORY_JSON*/[]", &hist_json)
                .replace("/*ADBLOCK_JSON*/{ enabled: true, totalBlocked: 0 }", &ab_json)
        }
    };

    Response::builder()
        .status(StatusCode::OK)
        .header("Content-Type", "text/html; charset=utf-8")
        .body(Cow::Owned(html.into_bytes()))
        .unwrap()
}

struct WebViewHost<'a> {
    #[allow(dead_code)]
    window: &'a Window,
    #[cfg(target_os = "linux")]
    gtk_container: &'a gtk::Container,
}

impl<'a> WebViewHost<'a> {
    fn build(&self, builder: WebViewBuilder<'_>) -> wry::Result<WebView> {
        #[cfg(target_os = "linux")]
        {
            use wry::WebViewBuilderExtUnix;
            builder.build_gtk(self.gtk_container)
        }
        #[cfg(not(target_os = "linux"))]
        {
            builder.build_as_child(self.window)
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn build_tab_webview(
    host: &WebViewHost<'_>,
    web_context: &mut WebContext,
    tab_id: u64,
    initial_url: &str,
    bounds: Rect,
    data: &Arc<RwLock<BrowserData>>,
    retry_urls: &Arc<RwLock<HashMap<u64, String>>>,
    shared_blocker: &Arc<RwLock<SharedBlockerState>>,
    proxy: &EventLoopProxy<UserEvent>,
    register_grid_protocol: bool,
    active_tab_atomic: &Arc<std::sync::atomic::AtomicU64>,
    extensions: &Arc<RwLock<Vec<platform::BrowserExtensionInfo>>>,
    display_profile: &Arc<RwLock<couch::DisplayProfile>>,
) -> Option<WebView> {
    let data_proto = data.clone();
    let retry_proto = retry_urls.clone();
    let active_proto = active_tab_atomic.clone();
    let ext_proto = extensions.clone();
    let disp_proto = display_profile.clone();
    let proxy_title = proxy.clone();
    let proxy_url = proxy.clone();
    let proxy_ipc = proxy.clone();
    let proxy_nav = proxy.clone();
    let shared_nav = shared_blocker.clone();

    let initial_webview_url = to_webview_url(initial_url);
    let mut builder = WebViewBuilder::new_with_web_context(web_context)
        .with_background_color((12, 13, 16, 255))
        .with_bounds(bounds)
        .with_autoplay(true)
        .with_url(&initial_webview_url)
        .with_initialization_script(SHORTCUT_INIT_SCRIPT)
        .with_initialization_script(WEBSTORE_INSTALL_SCRIPT)
        .with_initialization_script_for_main_only(CONTROLLER_JS, false);
    #[cfg(target_os = "windows")]
    {
        use wry::WebViewBuilderExtWindows;
        builder = builder.with_browser_extensions_enabled(true);
        // wry installs its own NewWindowRequested handler that marks every
        // popup as handled (killing window.opener) unless we provide one.
        // This is the hook that decides Allow (real popup), Deny or tab.
        let shared_pop = shared_blocker.clone();
        let proxy_pop = proxy.clone();
        let last_cross_site_popup_ms = std::sync::atomic::AtomicI64::new(0);
        builder = builder.with_new_window_req_handler(move |uri, features| {
            // Intercept stremio:// addon install links into Grid Couch Mode.
            if couch::is_stremio_install_url(&uri) {
                let _ = proxy_pop.send_event(UserEvent::CouchInstallAddonUrl {
                    url: uri,
                    open_couch: true,
                });
                return wry::NewWindowResponse::Deny;
            }
            // OAuth / SSO / payment / verification popups must stay real popups
            // so the provider can hand the token back to the opener script.
            if platform::is_auth_popup_url(&uri) || uri.is_empty() || uri == "about:blank" {
                return wry::NewWindowResponse::Allow;
            }
            let has_window_features = features.size.is_some() || features.position.is_some();
            let (block_popups, adblock_on, wl, rules, page_url) = shared_pop
                .read()
                .map(|g| {
                    (
                        g.block_popups,
                        g.adblock_enabled,
                        g.whitelisted_domains.clone(),
                        g.custom_block_rules.clone(),
                        g.tab_urls.get(&tab_id).cloned(),
                    )
                })
                .unwrap_or((true, true, Default::default(), Vec::new(), None));
            let page_whitelisted = !wl.is_empty()
                && page_url.as_deref().is_some_and(|p| {
                    url::Url::parse(p)
                        .ok()
                        .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
                        .is_some_and(|h| {
                            wl.iter().any(|w| {
                                let wc = w.trim().to_ascii_lowercase();
                                !wc.is_empty() && (h == wc || h.ends_with(&format!(".{wc}")))
                            })
                        })
                });
            // Explicit dialog popups (`window.open(url, name, 'width=...,height=...')`)
            // keep `window.opener` intact unless the target is an ad/tracker/popunder URL.
            if has_window_features {
                if block_popups
                    && !page_whitelisted
                    && (adblock::AdBlocker::should_block(
                        true,
                        &uri,
                        page_url.as_deref(),
                        &wl,
                        &rules,
                    ) || adblock::AdBlocker::has_blocked_popup_pattern(&uri))
                {
                    let _ = proxy_pop.send_event(UserEvent::AdBlocked { tab_id });
                    return wry::NewWindowResponse::Deny;
                }
                return wry::NewWindowResponse::Allow;
            }
            if adblock::AdBlocker::should_block_popup(
                block_popups,
                adblock_on,
                &uri,
                page_url.as_deref(),
                &wl,
                &rules,
                has_window_features,
            ) {
                let _ = proxy_pop.send_event(UserEvent::AdBlocked { tab_id });
                return wry::NewWindowResponse::Deny;
            }
            // Burst guard: block rapid cross-site popup floods from the same tab.
            if block_popups && !adblock::same_site(&uri, page_url.as_deref()) {
                let now_ms = chrono::Utc::now().timestamp_millis();
                let prev = last_cross_site_popup_ms.load(std::sync::atomic::Ordering::Relaxed);
                if prev > 0 && now_ms - prev < 600 {
                    let _ = proxy_pop.send_event(UserEvent::AdBlocked { tab_id });
                    return wry::NewWindowResponse::Deny;
                }
                last_cross_site_popup_ms.store(now_ms, std::sync::atomic::Ordering::Relaxed);
            }
            let _ = proxy_pop.send_event(UserEvent::OpenNewTab { url: uri });
            wry::NewWindowResponse::Deny
        });
    }
    if register_grid_protocol {
        builder = builder.with_custom_protocol("grid".to_string(), move |_webview_id, request| {
            let path = request.uri().path();
            if let Some(wav) = lookup_sfx_wav(path) {
                return Response::builder()
                    .status(StatusCode::OK)
                    .header("Content-Type", "audio/wav")
                    .header("Access-Control-Allow-Origin", "*")
                    .header("Cache-Control", "public, max-age=31536000, immutable")
                    .body(Cow::Borrowed(wav))
                    .unwrap();
            }
            let host = request.uri().host().unwrap_or("");
            let page = extract_grid_page(host, path);
            let query_str = request.uri().query();
            let guard = data_proto.read().unwrap();
            let cur_id = active_proto.load(std::sync::atomic::Ordering::Relaxed);
            let retry = retry_proto
                .read()
                .ok()
                .and_then(|m| m.get(&cur_id).or_else(|| m.get(&tab_id)).cloned())
                .unwrap_or_else(|| "https://www.google.com".to_string());
            let mut exts = ext_proto.read().map(|g| g.clone()).unwrap_or_default();
            merge_extension_pins(&mut exts, &guard);
            let disp = disp_proto.read().map(|g| g.clone()).unwrap_or_default();
            let resp = render_custom_page(page, query_str, &guard, &retry, &exts, &disp);
            drop(guard);
            // Keep `pending_restore_session` in memory until the user clicks
            // Restore or Dismiss: clearing it here made the Restore button a
            // no-op. It is already cleared in the saved profile at startup, so
            // it can't re-prompt after a relaunch.
            resp
        });
    }
    let builder = builder
        .with_document_title_changed_handler(move |title| {
            let _ = proxy_title.send_event(UserEvent::PageTitleChanged { tab_id, title });
        })
        .with_navigation_handler(move |url| {
            if couch::is_stremio_install_url(&url) {
                let _ = proxy_nav.send_event(UserEvent::CouchInstallAddonUrl {
                    url,
                    open_couch: true,
                });
                return false;
            }
            let clean = normalize_display_url(&url);
            {
                let _bw = perf::blocker_write_span();
                if let Ok(mut g) = shared_nav.write() {
                    g.tab_urls.insert(tab_id, clean.clone());
                }
            }
            let _ = proxy_nav.send_event(UserEvent::PageUrlChanged {
                tab_id,
                url: clean,
                record_history: false,
            });
            true
        })
        .with_on_page_load_handler(move |event, url| {
            if matches!(event, wry::PageLoadEvent::Finished) {
                let clean = normalize_display_url(&url);
                let _ = proxy_url.send_event(UserEvent::PageUrlChanged {
                    tab_id,
                    url: clean,
                    record_history: true,
                });
            }
        })
        .with_initialization_script(
            r#"
            (() => {
                try {
                    if (window.__pacUrlWatch) return;
                    window.__pacUrlWatch = true;
                    const ping = () => {
                        try {
                            if (window.ipc && typeof window.ipc.postMessage === 'function') {
                                window.ipc.postMessage(JSON.stringify({ type: 'url_changed', url: location.href }));
                            }
                        } catch (_) {}
                    };
                    for (const m of ['pushState', 'replaceState']) {
                        const orig = history[m];
                        if (typeof orig !== 'function') continue;
                        history[m] = function () {
                            const r = orig.apply(this, arguments);
                            ping();
                            return r;
                        };
                    }
                    window.addEventListener('popstate', ping);
                    window.addEventListener('hashchange', ping);
                } catch (_) {}
            })();
            "#,
        )
        .with_ipc_handler(move |req| {
            let _ = proxy_ipc.send_event(UserEvent::PageIpc {
                tab_id,
                raw: req.body().to_string(),
            });
        });
    let webview = match host.build(builder) {
        Ok(wv) => wv,
        Err(e) => {
            // No panic on the tab-creation path: extension clicks
            // (popup fallback, options, side panel) all land here, and
            // a failed controller creation must degrade to "no new
            // tab", never take the whole browser down.
            eprintln!("failed to build tab webview for {initial_url}: {e}");
            return None;
        }
    };

    platform::install_tab_hooks(&webview, tab_id, shared_blocker.clone(), proxy.clone());
    if let Ok(g) = data.read() {
        platform::set_webview_color_scheme(&webview, &g.settings.theme_mode);
    }
    Some(webview)
}

/// Merges persisted toolbar pins into an extension list before it is
/// cached or pushed to the chrome / settings UIs.
fn merge_extension_pins(
    list: &mut [platform::BrowserExtensionInfo],
    data: &BrowserData,
) {
    for info in list.iter_mut() {
        info.pinned = data.settings.is_extension_pinned(&info.id);
    }
}

/// Bounds of the extension action-popup overlay: a Chrome-sized panel
/// (360px wide, up to 480px tall) anchored under the nav bar at the
/// right edge of the window.
fn ext_popup_rect(window: &Window, chrome_h: u32) -> Rect {
    let (win_w, win_h) = platform::window_logical_size(window);
    let w = 360.0f64.min((win_w - 16.0).max(200.0));
    let h = 480.0f64.min((win_h - chrome_h as f64 - 16.0).max(160.0));
    Rect {
        position: LogicalPosition::new((win_w - w - 12.0).max(0.0), chrome_h as f64 + 4.0).into(),
        size: LogicalSize::new(w, h).into(),
    }
}

/// Builds the extension popup overlay webview with a BLANK page.
///
/// wry's `build_as_child` creates the WebView2 controller
/// synchronously: it blocks the event-loop thread until the runtime
/// hands the controller back. Doing that inside a click handler with
/// a `chrome-extension://` page as the initial load can stall the
/// whole UI indefinitely (Windows reports the app "not responding")
/// when the extension's service worker is slow to spin up. So the
/// overlay is only ever built blank (see the warm-up in the
/// ExtensionsUpdated handler) and extension pages are reached via
/// `load_url`, an async navigation that cannot block the UI thread.
fn build_ext_popup_overlay(
    host: &WebViewHost,
    web_context: &mut WebContext,
    proxy: &EventLoopProxy<UserEvent>,
    rect: Rect,
) -> Result<WebView, String> {
    let proxy_newwin = proxy.clone();
    // No IPC handler: extension pages must not reach ChromeIpc.
    #[allow(unused_mut)]
    let mut builder = WebViewBuilder::new_with_web_context(web_context)
        .with_bounds(rect)
        .with_visible(false)
        .with_url("about:blank");
    #[cfg(target_os = "windows")]
    {
        use wry::WebViewBuilderExtWindows;
        builder = builder.with_browser_extensions_enabled(true);
        // Links a popup opens in a new window become tabs instead of
        // dying in the overlay.
        builder = builder.with_new_window_req_handler(move |uri, features| {
            if platform::is_auth_popup_url(&uri)
                || uri.is_empty()
                || uri == "about:blank"
                || features.size.is_some()
                || features.position.is_some()
            {
                return wry::NewWindowResponse::Allow;
            }
            if uri.starts_with("http://") || uri.starts_with("https://") {
                let _ = proxy_newwin.send_event(UserEvent::OpenNewTab { url: uri });
            }
            wry::NewWindowResponse::Deny
        });
    }
    #[cfg(not(target_os = "windows"))]
    let _ = proxy_newwin;
    let wv = host.build(builder).map_err(|e| e.to_string())?;
    platform::configure_webview_defaults(&wv);
    Ok(wv)
}

thread_local! {
    /// The docked side-panel WebView, warmed up blank in the
    /// ExtensionsUpdated handler (never built in a click handler, for
    /// the same freeze reason as the popup overlay) and reached only
    /// via `load_url`. Kept in a thread-local so `layout_views` —
    /// which is called from many places that do not own the panel —
    /// can position it on every relayout. The event loop and layout
    /// all run on this thread.
    static SIDE_PANEL_WV: std::cell::RefCell<Option<WebView>> = const { std::cell::RefCell::new(None) };
    static AGENT_WORKER_WV: std::cell::RefCell<Option<WebView>> = const { std::cell::RefCell::new(None) };
    static AGENT_WEB_JOB: std::cell::RefCell<Option<AgentWebJob>> = const { std::cell::RefCell::new(None) };
    /// Whether the side panel is currently docked open. Separate from
    /// the WebView's own visibility so layout can reserve space for it
    /// before/without touching the WebView.
    static SIDE_PANEL_OPEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The split-view divider strip WebView (non-Linux only; Linux
    /// draws a native GTK divider). Built once at startup, hidden
    /// unless a split is active, and positioned by `layout_views` in
    /// the gap between the panes, exactly like the side panel.
    static SPLIT_DIVIDER_WV: std::cell::RefCell<Option<WebView>> = const { std::cell::RefCell::new(None) };
    /// Last geometry pushed into the divider page as
    /// `(left_w, avail_w)` (rounded), so `layout_views` only pays an
    /// `evaluate_script` when the divider actually moved.
    static SPLIT_DIVIDER_GEOM: std::cell::Cell<Option<(i64, i64)>> = const { std::cell::Cell::new(None) };
    static DIVIDER_CURSOR_JS: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
    static LAYOUT_CACHE: std::cell::RefCell<LayoutCache> = std::cell::RefCell::new(LayoutCache::new());
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct AppliedWvState {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    visible: bool,
}

impl AppliedWvState {
    const EPS: f64 = 0.01;

    fn rect_eq(&self, x: f64, y: f64, width: f64, height: f64) -> bool {
        (self.x - x).abs() <= Self::EPS
            && (self.y - y).abs() <= Self::EPS
            && (self.width - width).abs() <= Self::EPS
            && (self.height - height).abs() <= Self::EPS
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct ApplyActions {
    set_bounds: bool,
    set_visible: bool,
}

fn plan_slot_show(
    slot: &mut Option<AppliedWvState>,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
) -> ApplyActions {
    match slot {
        Some(prev) => {
            let (set_bounds, next_rect) = if prev.rect_eq(x, y, width, height) {
                (false, (prev.x, prev.y, prev.width, prev.height))
            } else {
                (true, (x, y, width, height))
            };
            let set_visible = !prev.visible;
            *slot = Some(AppliedWvState {
                x: next_rect.0,
                y: next_rect.1,
                width: next_rect.2,
                height: next_rect.3,
                visible: true,
            });
            ApplyActions {
                set_bounds,
                set_visible,
            }
        }
        None => {
            *slot = Some(AppliedWvState {
                x,
                y,
                width,
                height,
                visible: true,
            });
            ApplyActions {
                set_bounds: true,
                set_visible: true,
            }
        }
    }
}

fn plan_slot_hide(slot: &mut Option<AppliedWvState>) -> ApplyActions {
    match slot {
        Some(prev) => {
            let set_visible = prev.visible;
            prev.visible = false;
            ApplyActions {
                set_bounds: false,
                set_visible,
            }
        }
        None => {
            // NaN sentinel guarantees a never-positioned hidden slot cannot
            // falsely match a subsequent show at (0, 0, 0, 0).
            *slot = Some(AppliedWvState {
                x: f64::NAN,
                y: f64::NAN,
                width: f64::NAN,
                height: f64::NAN,
                visible: false,
            });
            ApplyActions {
                set_bounds: false,
                set_visible: true,
            }
        }
    }
}

#[derive(Debug, Default)]
struct LayoutCache {
    chrome: Option<AppliedWvState>,
    tabs: HashMap<u64, AppliedWvState>,
    side_panel: Option<AppliedWvState>,
    divider: Option<AppliedWvState>,
    divider_z_dirty: bool,
    scale_factor: Option<f64>,
}

impl LayoutCache {
    fn new() -> Self {
        Self::default()
    }

    fn invalidate(&mut self) {
        self.chrome = None;
        self.tabs.clear();
        self.side_panel = None;
        self.divider = None;
        self.divider_z_dirty = true;
    }

    fn invalidate_divider_z(&mut self) {
        self.divider_z_dirty = true;
    }

    fn update_scale_factor(&mut self, scale_factor: f64) -> bool {
        let changed = match self.scale_factor {
            Some(prev) => (prev - scale_factor).abs() > 1e-4,
            None => true,
        };
        self.scale_factor = Some(scale_factor);
        changed
    }

    fn plan_chrome_show(&mut self, x: f64, y: f64, width: f64, height: f64) -> ApplyActions {
        plan_slot_show(&mut self.chrome, x, y, width, height)
    }

    fn plan_chrome_hide(&mut self) -> ApplyActions {
        plan_slot_hide(&mut self.chrome)
    }

    fn plan_tab_show(&mut self, id: u64, x: f64, y: f64, width: f64, height: f64) -> ApplyActions {
        let mut slot = self.tabs.get(&id).copied();
        let actions = plan_slot_show(&mut slot, x, y, width, height);
        if let Some(state) = slot {
            self.tabs.insert(id, state);
        }
        actions
    }

    fn plan_tab_hide(&mut self, id: u64) -> ApplyActions {
        let mut slot = self.tabs.get(&id).copied();
        let actions = plan_slot_hide(&mut slot);
        if let Some(state) = slot {
            self.tabs.insert(id, state);
        }
        actions
    }

    fn remove_tab(&mut self, id: u64) {
        self.tabs.remove(&id);
    }

    fn plan_side_panel_show(&mut self, x: f64, y: f64, width: f64, height: f64) -> ApplyActions {
        plan_slot_show(&mut self.side_panel, x, y, width, height)
    }

    fn plan_side_panel_hide(&mut self) -> ApplyActions {
        plan_slot_hide(&mut self.side_panel)
    }

    /// Returns `(actions, bring_to_front)` for showing the split divider.
    fn plan_divider_show(
        &mut self,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
    ) -> (ApplyActions, bool) {
        let actions = plan_slot_show(&mut self.divider, x, y, width, height);
        let raise = actions.set_bounds || actions.set_visible || self.divider_z_dirty;
        self.divider_z_dirty = false;
        (actions, raise)
    }

    fn plan_divider_hide(&mut self) -> ApplyActions {
        self.divider_z_dirty = false;
        plan_slot_hide(&mut self.divider)
    }
}

fn invalidate_layout_cache() {
    LAYOUT_CACHE.with(|c| c.borrow_mut().invalidate());
}

fn invalidate_divider_z() {
    LAYOUT_CACHE.with(|c| c.borrow_mut().invalidate_divider_z());
}

fn side_panel_has_webview() -> bool {
    SIDE_PANEL_WV.with(|c| c.borrow().is_some())
}

fn side_panel_is_open() -> bool {
    SIDE_PANEL_OPEN.with(|c| c.get())
}

/// Closes the docked panel: clears the open flag and hides the
/// WebView. The caller relayouts so the tab content reclaims the
/// width. The WebView itself is kept alive (blank-warm for next use).
fn close_side_panel_view() {
    SIDE_PANEL_OPEN.with(|c| c.set(false));
    SIDE_PANEL_WV.with(|c| {
        if let Some(wv) = c.borrow().as_ref() {
            let _ = wv.set_visible(false);
        }
    });
    invalidate_layout_cache();
}

/// Remembers the split ratio in Settings (debounced save) so new
/// splits open where the user left the divider, across restarts.
/// Only writes when the value actually changed, so a drag does not
/// queue a save per pointer move.
fn persist_split_ratio(data: &Arc<RwLock<BrowserData>>, ratio: f64) {
    let mut g = data.write().unwrap();
    if (g.settings.split_ratio - ratio).abs() > f64::EPSILON {
        g.settings.split_ratio = ratio;
        let _sd = perf::save_debounced_clone_span();
        g.save_debounced();
    }
}

/// Serves the split divider page over its own custom protocol, the
/// same way the chrome page is served. The divider used to be the
/// app's only `with_html` WebView — and the only one that never
/// painted at runtime (v0.3.10 click-test: no strip, no dots, drags
/// went nowhere), while every URL-loaded WebView in the app paints.
/// Factored out of the builder so a unit test can pin the exact
/// bytes the protocol hands the strip.
#[cfg(not(target_os = "linux"))]
fn divider_protocol_response() -> Response<Cow<'static, [u8]>> {
    Response::builder()
        .status(StatusCode::OK)
        .header("Content-Type", "text/html; charset=utf-8")
        .body(Cow::Borrowed(SPLIT_DIVIDER_HTML.as_bytes()))
        .unwrap()
}

/// Where a divider build failure is recorded (see the build site in
/// `run`): the app data dir, next to the WebView profile. The
/// release GUI has no visible stderr, so without this file a failed
/// build would leave no trace at all.
#[cfg(not(target_os = "linux"))]
fn divider_error_path() -> std::path::PathBuf {
    dirs::data_dir()
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join("Grid")
        .join("divider-error.txt")
}

/// Handles IPC from the split divider page: drag moves arrive as
/// absolute left-edge positions (the page knows the divider's
/// current geometry because the host pushes it in), are converted to
/// a ratio with the pure `split_view` math, and then take exactly
/// the same path as a Linux GTK divider drag (`ResizeSplit` clamps,
/// relayouts, persists, and updates the chrome ratio label). A
/// double-click on the strip resets to an even split.
#[cfg(not(target_os = "linux"))]
fn handle_split_divider_ipc(body: &str, proxy: &EventLoopProxy<UserEvent>) {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(body) else {
        return;
    };
    match v.get("type").and_then(|t| t.as_str()) {
        Some("split_drag") => {
            let (Some(left), Some(avail)) = (
                v.get("left").and_then(|n| n.as_f64()),
                v.get("avail").and_then(|n| n.as_f64()),
            ) else {
                return;
            };
            let ratio = split_view::ratio_for_left(avail, left);
            let _ = proxy.send_event(UserEvent::ResizeSplit { ratio });
        }
        Some("split_reset") => {
            let _ = proxy.send_event(UserEvent::ResizeSplit {
                ratio: split_view::DEFAULT_RATIO,
            });
        }
        _ => {}
    }
}

/// Positions the split divider WebView in the gap between the panes
/// (or hides it). `geom` is `(left_w, avail_w)` when a split is on
/// screen; `None` hides the strip. Called from `layout_views` on
/// every relayout, mirroring the side panel block there.
#[cfg(not(target_os = "linux"))]
fn position_split_divider(geom: Option<(f64, f64)>, y: f64, h: f64) {
    SPLIT_DIVIDER_WV.with(|c| {
        let borrowed = c.borrow();
        let Some(wv) = borrowed.as_ref() else {
            return;
        };
        match geom {
            Some((left_w, avail_w)) => {
                let (actions, need_raise) = LAYOUT_CACHE.with(|lc| {
                    lc.borrow_mut()
                        .plan_divider_show(left_w, y, split_view::DIVIDER_WIDTH, h)
                });
                if actions.set_bounds {
                    let _ = wv.set_bounds(Rect {
                        position: LogicalPosition::new(left_w, y).into(),
                        size: LogicalSize::new(split_view::DIVIDER_WIDTH, h).into(),
                    });
                }
                if actions.set_visible {
                    let _ = wv.set_visible(true);
                    DIVIDER_CURSOR_JS.with(|cur| {
                        let js = cur.borrow();
                        if !js.is_empty() {
                            let _ = wv.evaluate_script(&js);
                        }
                    });
                }
                // The strip is built before every tab WebView, so in
                // child-window z-order it starts underneath them and
                // can end up painted over / unhittable; raise it
                // whenever it is shown, moved, resized, or its z-order
                // is invalidated.
                if need_raise {
                    platform::bring_to_front(wv);
                }
                let key = (left_w.round() as i64, avail_w.round() as i64);
                if SPLIT_DIVIDER_GEOM.with(|g| g.get()) != Some(key) {
                    SPLIT_DIVIDER_GEOM.with(|g| g.set(Some(key)));
                    let js = format!(
                        "window.__dividerGeom && window.__dividerGeom({left_w}, {avail_w});"
                    );
                    let _ = wv.evaluate_script(&js);
                }
            }
            None => {
                let actions = LAYOUT_CACHE.with(|lc| lc.borrow_mut().plan_divider_hide());
                if actions.set_visible {
                    let _ = wv.set_visible(false);
                }
                SPLIT_DIVIDER_GEOM.with(|g| g.set(None));
            }
        }
    });
}

/// Bounds of the docked side panel for the current window size, as a
/// wry `Rect`. Falls back to a small hidden rect when the window is
/// too small to host a panel.
fn side_panel_rect(window: &Window, chrome_h: u32) -> Rect {
    let (win_w, win_h) = platform::window_logical_size(window);
    match side_panel::panel_rect(win_w, win_h, chrome_h as f64, true, side_panel::DEFAULT_WIDTH) {
        Some((x, y, w, h)) => Rect {
            position: LogicalPosition::new(x, y).into(),
            size: LogicalSize::new(w, h).into(),
        },
        None => Rect {
            position: LogicalPosition::new(0.0, chrome_h as f64).into(),
            size: LogicalSize::new(200.0, 200.0).into(),
        },
    }
}

/// Builds the docked side-panel webview with a BLANK page, exactly
/// like the popup overlay: same shared WebContext/profile, browser
/// extensions enabled on Windows, no IPC handler (extension pages
/// must not reach ChromeIpc). Unlike the overlay it is NOT dismissed
/// on focus loss — it docks on the window beside whatever tab is
/// active, and closes only when its extension's toolbar button is
/// clicked again (or the extension is removed).
struct AgentWebJob {
    req_id: String,
    tab_id: u64,
    provider: agent_web::WebAiProvider,
    prompt: String,
    mode: String,
    started_at: std::time::Instant,
    last_injected_url: String,
    got_delta: bool,
}

fn ensure_agent_worker_webview(
    host: &WebViewHost,
    web_context: &mut WebContext,
    proxy: &EventLoopProxy<UserEvent>,
) -> Result<(), String> {
    let exists = AGENT_WORKER_WV.with(|c| c.borrow().is_some());
    if exists {
        return Ok(());
    }
    let proxy_ipc = proxy.clone();
    let proxy_load = proxy.clone();
    let rect = Rect {
        position: LogicalPosition::new(0.0, 0.0).into(),
        size: LogicalSize::new(1024.0, 768.0).into(),
    };
    #[allow(unused_mut)]
    let mut builder = WebViewBuilder::new_with_web_context(web_context)
        .with_bounds(rect)
        .with_visible(false)
        .with_url("about:blank")
        .with_ipc_handler(move |req| {
            let _ = proxy_ipc.send_event(UserEvent::AgentWorkerBridge {
                raw: req.body().to_string(),
            });
        })
        .with_on_page_load_handler(move |event, url| {
            if matches!(event, wry::PageLoadEvent::Finished) {
                let _ = proxy_load.send_event(UserEvent::AgentWebPageLoaded { url });
            }
        });
    #[cfg(target_os = "windows")]
    {
        use wry::WebViewBuilderExtWindows;
        builder = builder.with_browser_extensions_enabled(true);
    }
    let wv = host.build(builder).map_err(|e| e.to_string())?;
    platform::configure_webview_defaults(&wv);
    let _ = wv.set_visible(false);
    AGENT_WORKER_WV.with(|c| *c.borrow_mut() = Some(wv));
    Ok(())
}

fn build_side_panel_webview(
    host: &WebViewHost,
    web_context: &mut WebContext,
    proxy: &EventLoopProxy<UserEvent>,
    rect: Rect,
) -> Result<WebView, String> {
    let proxy_newwin = proxy.clone();
    #[allow(unused_mut)]
    let mut builder = WebViewBuilder::new_with_web_context(web_context)
        .with_bounds(rect)
        .with_visible(false)
        .with_url("about:blank");
    #[cfg(target_os = "windows")]
    {
        use wry::WebViewBuilderExtWindows;
        builder = builder.with_browser_extensions_enabled(true);
        builder = builder.with_new_window_req_handler(move |uri, features| {
            if platform::is_auth_popup_url(&uri)
                || uri.is_empty()
                || uri == "about:blank"
                || features.size.is_some()
                || features.position.is_some()
            {
                return wry::NewWindowResponse::Allow;
            }
            if uri.starts_with("http://") || uri.starts_with("https://") {
                let _ = proxy_newwin.send_event(UserEvent::OpenNewTab { url: uri });
            }
            wry::NewWindowResponse::Deny
        });
    }
    #[cfg(not(target_os = "windows"))]
    let _ = proxy_newwin;
    let wv = host.build(builder).map_err(|e| e.to_string())?;
    platform::configure_webview_defaults(&wv);
    Ok(wv)
}

fn chrome_height(data: &BrowserData, find_open: bool, dl_bar_open: bool, default_bar_open: bool) -> u32 {
    let mut h = 40 + 44; // custom titlebar + nav bar
    if data.settings.show_bookmarks_bar && !data.bookmarks.is_empty() {
        h += 30;
    }
    if find_open {
        h += 36;
    }
    if dl_bar_open {
        h += 42;
    }
    if default_bar_open {
        h += 38;
    }
    h
}

static FULLSCREEN_ACTIVE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static CHROME_HIDDEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static DEFAULT_BROWSER_BAR_OPEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
thread_local! {
    static CHROME_DROPDOWN_RECT: std::cell::Cell<Option<(f64, f64, f64, f64)>> = const { std::cell::Cell::new(None) };
}

#[cfg(target_os = "linux")]
thread_local! {
    static SETTINGS_POPUP: std::cell::RefCell<Option<(gtk::Window, WebView)>> = const { std::cell::RefCell::new(None) };
}

#[cfg(target_os = "linux")]
thread_local! {
    static DOWNLOADS_POPUP: std::cell::RefCell<Option<(gtk::Window, WebView)>> = const { std::cell::RefCell::new(None) };
}

/// Downloads dropdown rendered in its own opaque popup window.
#[cfg(target_os = "linux")]
fn open_downloads_popup(window: &Window, web_context: &mut WebContext, proxy: &EventLoopProxy<UserEvent>) {
    use gtk::prelude::*;
    use wry::WebViewBuilderExtUnix;

    DOWNLOADS_POPUP.with(|p| {
        if let Some((w, _)) = p.borrow_mut().take() { w.close(); }
    });

    let popup = gtk::Window::new(gtk::WindowType::Popup);
    popup.set_title("Downloads");
    popup.set_decorated(false);
    popup.set_resizable(false);
    popup.set_size_request(380, 200);
    popup.set_app_paintable(true);
    if let Some(screen) = gdk::Screen::default() {
        if let Some(visual) = screen.rgba_visual() { popup.set_visual(Some(&visual)); }
    }
    let container = gtk::Box::new(gtk::Orientation::Vertical, 0);
    popup.add(&container);

    let (ww, _wh) = platform::window_logical_size(window);
    popup.move_((ww as i32 - 380 - 10).max(0), 88);

    let proxy_popup = proxy.clone();
    let builder = WebViewBuilder::new_with_web_context(web_context)
        .with_bounds(Rect {
            position: LogicalPosition::new(0.0, 0.0).into(),
            size: LogicalSize::new(380.0, 200.0).into(),
        })
        .with_transparent(true)
        .with_url("grid-chrome://index.html?popup=downloads")
        .with_initialization_script(SHORTCUT_INIT_SCRIPT)
        .with_ipc_handler(move |req| {
            let _ = proxy_popup.send_event(UserEvent::ChromeIpc(req.body().to_string()));
        });

    match builder.build_gtk(&container.upcast::<gtk::Container>()) {
        Ok(wv) => { popup.connect_leave_notify_event(|w, _| { use gtk::prelude::*; w.close(); gtk::glib::Propagation::Stop }); popup.connect_destroy(|_| DOWNLOADS_POPUP.with(|p| *p.borrow_mut() = None)); popup.show_all(); DOWNLOADS_POPUP.with(|p| *p.borrow_mut() = Some((popup, wv))); }
        Err(e) => { eprintln!("failed to open downloads popup: {e}"); popup.close(); }
    }
}

#[cfg(target_os = "linux")]
fn toggle_downloads_popup(window: &Window, web_context: &mut WebContext, proxy: &EventLoopProxy<UserEvent>) {
    let open = DOWNLOADS_POPUP.with(|p| p.borrow().is_some());
    if open {
        close_downloads_popup();
    } else {
        open_downloads_popup(window, web_context, proxy);
    }
}

#[cfg(target_os = "linux")]
fn close_downloads_popup() {
    use gtk::prelude::*;
    DOWNLOADS_POPUP.with(|p| { if let Some((w, _)) = p.borrow_mut().take() { w.close(); } });
}

/// Settings dropdown rendered in its own opaque popup window instead of a
/// transparent chrome webview expanded over the page, which flashed on repaint.
#[cfg(target_os = "linux")]
fn open_settings_popup(window: &Window, web_context: &mut WebContext, proxy: &EventLoopProxy<UserEvent>) {
    use gtk::prelude::*;
    use wry::WebViewBuilderExtUnix;

    SETTINGS_POPUP.with(|p| {
        if let Some((w, _)) = p.borrow_mut().take() {
            w.close();
        }
    });

    let popup = gtk::Window::new(gtk::WindowType::Popup);
    popup.set_title("Settings");
    popup.set_decorated(false);
    popup.set_resizable(false);
    popup.set_size_request(560, 200);
    popup.set_app_paintable(true);
    if let Some(screen) = gdk::Screen::default() {
        if let Some(visual) = screen.rgba_visual() {
            popup.set_visual(Some(&visual));
        }
    }
    let container = gtk::Box::new(gtk::Orientation::Vertical, 0);
    popup.add(&container);

    let (ww, _wh) = platform::window_logical_size(window);
    // popup width is 560; right-align it just off the screen edge.
    popup.move_((ww as i32 - 560).max(0), 88);

    let proxy_popup = proxy.clone();
    let builder = WebViewBuilder::new_with_web_context(web_context)
        .with_bounds(Rect {
            position: LogicalPosition::new(0.0, 0.0).into(),
            size: LogicalSize::new(560.0, 200.0).into(),
        })
        .with_transparent(true)
        .with_url("grid-chrome://index.html?popup=settings")
        .with_initialization_script(SHORTCUT_INIT_SCRIPT)
        .with_ipc_handler(move |req| {
            let _ = proxy_popup.send_event(UserEvent::ChromeIpc(req.body().to_string()));
        });

    match builder.build_gtk(&container.upcast::<gtk::Container>()) {
        Ok(wv) => {
            // Close when the mouse/control leaves the popup box; clear state on destroy.
            popup.connect_leave_notify_event(|w, _| { use gtk::prelude::*; w.close(); gtk::glib::Propagation::Stop });
            popup.connect_destroy(|_| SETTINGS_POPUP.with(|p| *p.borrow_mut() = None));
            popup.show_all();
            SETTINGS_POPUP.with(|p| *p.borrow_mut() = Some((popup, wv)));
        }
        Err(e) => {
            eprintln!("failed to open settings popup: {e}");
            popup.close();
        }
    }
}

#[cfg(target_os = "linux")]
fn resize_settings_popup(width: f64, height: f64) {
    use gtk::prelude::*;
    let w = width.round().max(100.0) as i32;
    let h = height.round().max(80.0) as i32;
    SETTINGS_POPUP.with(|p| {
        if let Some((win, wv)) = p.borrow().as_ref() {
            win.set_size_request(w, h);
            win.resize(w, h);
            let _ = wv.set_bounds(Rect {
                position: LogicalPosition::new(0.0, 0.0).into(),
                size: LogicalSize::new(w as f64, h as f64).into(),
            });
        }
    });
}

#[cfg(target_os = "linux")]
fn toggle_settings_popup(window: &Window, web_context: &mut WebContext, proxy: &EventLoopProxy<UserEvent>) {
    let open = SETTINGS_POPUP.with(|p| p.borrow().is_some());
    if open {
        close_settings_popup();
    } else {
        open_settings_popup(window, web_context, proxy);
    }
}

#[cfg(target_os = "linux")]
fn close_settings_popup() {
    use gtk::prelude::*;
    SETTINGS_POPUP.with(|p| {
        if let Some((w, _)) = p.borrow_mut().take() {
            w.close();
        }
    });
}

fn layout_views(
    window: &Window,
    chrome: &WebView,
    tabs: &[Tab],
    active_tab_id: u64,
    split_groups: &[SplitGroup],
    chrome_h: u32,
    dropdown_extra: u32,
) {
    let _lv_perf = perf::layout_views_span();
    let (win_w, win_h) = platform::window_logical_size(window);
    let is_fs = FULLSCREEN_ACTIVE.load(std::sync::atomic::Ordering::Relaxed);
    let ch = if is_fs { 0.0 } else { chrome_h as f64 };
    let chrome_total_h = if is_fs {
        0.0
    } else {
        ((chrome_h + dropdown_extra) as f64).min(win_h)
    };
    let content_h = (win_h - ch).max(100.0);

    let prev_hidden = CHROME_HIDDEN.swap(is_fs, std::sync::atomic::Ordering::Relaxed);
    if is_fs {
        let actions = LAYOUT_CACHE.with(|lc| lc.borrow_mut().plan_chrome_hide());
        if actions.set_visible || !prev_hidden {
            let _ = chrome.set_visible(false);
            platform::set_chrome_overlay_visible(chrome, false);
        }
    } else {
        let actions = LAYOUT_CACHE.with(|lc| lc.borrow_mut().plan_chrome_show(0.0, 0.0, win_w, chrome_total_h));
        if actions.set_visible || prev_hidden {
            let _ = chrome.set_visible(true);
            platform::set_chrome_overlay_visible(chrome, true);
        }
        if actions.set_bounds {
            let _ = chrome.set_bounds(Rect {
                position: LogicalPosition::new(0.0, 0.0).into(),
                size: LogicalSize::new(win_w, chrome_total_h).into(),
            });
        }
        let dropdown_rect = CHROME_DROPDOWN_RECT.with(|c| c.get());
        platform::sync_chrome_overlay_size(chrome, win_w, chrome_total_h, chrome_h, dropdown_rect);
    }

    // When the extension side panel is docked, tab/split content only
    // gets the width left of it (panel + gap reserved at the right
    // edge). The chrome bar still spans the full window width above.
    // Fullscreen overrides the dock: content takes the whole window
    // and the panel hides, but its open flag is left untouched, so
    // exiting fullscreen docks it again exactly as it was.
    let panel_open = side_panel_is_open() && !is_fs;
    let avail_w = side_panel::content_width(win_w, panel_open, side_panel::DEFAULT_WIDTH);

    let active_split = split_groups
        .iter()
        .find(|sg| sg.left_id == active_tab_id || sg.right_id == active_tab_id);

    // Geometry for the WebView divider strip (non-Linux), filled in
    // when a split is laid out below.
    let mut divider_geom: Option<(f64, f64)> = None;
    if let Some(sg) = active_split {
        let (left_w, right_x, right_w) = split_view::pane_geometry(avail_w, sg.ratio);

        for tab in tabs {
            if tab.id == sg.left_id {
                let actions = LAYOUT_CACHE.with(|lc| lc.borrow_mut().plan_tab_show(tab.id, 0.0, ch, left_w, content_h));
                if actions.set_visible {
                    let _ = tab.webview.set_visible(true);
                }
                if actions.set_bounds {
                    let _ = tab.webview.set_bounds(Rect {
                        position: LogicalPosition::new(0.0, ch).into(),
                        size: LogicalSize::new(left_w, content_h).into(),
                    });
                }
            } else if tab.id == sg.right_id {
                let actions = LAYOUT_CACHE.with(|lc| lc.borrow_mut().plan_tab_show(tab.id, right_x, ch, right_w, content_h));
                if actions.set_visible {
                    let _ = tab.webview.set_visible(true);
                }
                if actions.set_bounds {
                    let _ = tab.webview.set_bounds(Rect {
                        position: LogicalPosition::new(right_x, ch).into(),
                        size: LogicalSize::new(right_w, content_h).into(),
                    });
                }
            } else {
                let actions = LAYOUT_CACHE.with(|lc| lc.borrow_mut().plan_tab_hide(tab.id));
                if actions.set_visible {
                    let _ = tab.webview.set_visible(false);
                }
            }
        }
        platform::update_split_divider(true, left_w, ch, content_h, avail_w);
        // Fullscreen hides the divider strip like the rest of the
        // chrome; the split itself keeps its ratio underneath.
        if !is_fs {
            divider_geom = Some((left_w, avail_w));
        }
    } else {
        for tab in tabs {
            let is_active = tab.id == active_tab_id;
            if is_active {
                let actions = LAYOUT_CACHE.with(|lc| lc.borrow_mut().plan_tab_show(tab.id, 0.0, ch, avail_w, content_h));
                if actions.set_visible {
                    let _ = tab.webview.set_visible(true);
                }
                if actions.set_bounds {
                    let _ = tab.webview.set_bounds(Rect {
                        position: LogicalPosition::new(0.0, ch).into(),
                        size: LogicalSize::new(avail_w, content_h).into(),
                    });
                }
            } else {
                let actions = LAYOUT_CACHE.with(|lc| lc.borrow_mut().plan_tab_hide(tab.id));
                if actions.set_visible {
                    let _ = tab.webview.set_visible(false);
                }
            }
        }
        platform::update_split_divider(false, 0.0, ch, content_h, avail_w);
    }
    #[cfg(target_os = "linux")]
    let _ = divider_geom;
    #[cfg(not(target_os = "linux"))]
    position_split_divider(divider_geom, ch, content_h);
    // Position the docked side panel (or keep it hidden). It docks on
    // the window, not on a tab, so it survives tab switches and is
    // repositioned by every relayout, resizes included. It is never
    // hidden by the popup overlay's focus-loss dismissal.
    SIDE_PANEL_WV.with(|c| {
        if let Some(wv) = c.borrow().as_ref() {
            match side_panel::panel_rect(win_w, win_h, ch, panel_open, side_panel::DEFAULT_WIDTH) {
                Some((x, y, w, h)) => {
                    let actions = LAYOUT_CACHE.with(|lc| lc.borrow_mut().plan_side_panel_show(x, y, w, h));
                    if actions.set_bounds {
                        let _ = wv.set_bounds(Rect {
                            position: LogicalPosition::new(x, y).into(),
                            size: LogicalSize::new(w, h).into(),
                        });
                    }
                    if actions.set_visible {
                        let _ = wv.set_visible(true);
                    }
                }
                None => {
                    let actions = LAYOUT_CACHE.with(|lc| lc.borrow_mut().plan_side_panel_hide());
                    if actions.set_visible {
                        let _ = wv.set_visible(false);
                    }
                }
            }
        }
    });
    if dropdown_extra > 0 {
        platform::bring_to_front(chrome);
        // Ensure the split divider re-raises once the dropdown closes.
        invalidate_divider_z();
    }
}

thread_local! {
    /// Last payload pushed to the chrome webview, so identical re-renders are
    /// skipped. Reset on ChromeReady so a reloaded chrome page always gets the
    /// current state.
    static LAST_CHROME_UI_JS: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

fn sync_chrome_ui(
    chrome: &WebView,
    tabs: &[Tab],
    active_tab_id: u64,
    split_groups: &[SplitGroup],
    data: &BrowserData,
) {
    let active_tab = tabs.iter().find(|t| t.id == active_tab_id);
    let active_url = active_tab.map(|t| t.url.as_str()).unwrap_or("");
    let active_blocked = active_tab.map(|t| t.blocked_count).unwrap_or(0);
    let is_bookmarked = data.is_bookmarked(active_url);

    let tab_summaries: Vec<serde_json::Value> = tabs
        .iter()
        .map(|t| {
            serde_json::json!({
                "id": t.id,
                "title": t.title,
                "url": t.url,
            })
        })
        .collect();

    let payload = serde_json::json!({
        "appVersion": env!("CARGO_PKG_VERSION"),
        "platform": std::env::consts::OS,
        "tabs": tab_summaries,
        "splitGroups": split_groups,
        "activeTabId": active_tab_id,
        "activeUrl": active_url,
        "isBookmarked": is_bookmarked,
        "adblockEnabled": data.settings.adblock_enabled,
        "activeBlockedCount": active_blocked,
        "totalBlocked": data.total_ads_blocked,
        "settings": data.settings,
        "username": data.pacman.username,
        "pacStyle": data.pacman.pac_style,
        "showBookmarksBar": data.settings.show_bookmarks_bar,
        "bookmarks": data.bookmarks,
        "history": data.history.iter().take(80).collect::<Vec<_>>(),
        "downloads": data.downloads.iter().take(40).collect::<Vec<_>>(),
        "defaultBrowserBarOpen": DEFAULT_BROWSER_BAR_OPEN.load(std::sync::atomic::Ordering::Relaxed),
    });

    let js = format!("window.renderChrome && window.renderChrome({});", payload);
    let changed = LAST_CHROME_UI_JS.with(|last| {
        let mut last = last.borrow_mut();
        if last.as_deref() == Some(js.as_str()) {
            false
        } else {
            *last = Some(js.clone());
            true
        }
    });
    if changed {
        let _ = chrome.evaluate_script(&js);
    }
    // Also sync any open popups (settings/downloads) built from the same chrome.html.
    sync_popups(&js);
}

fn sync_popups(js: &str) {
    #[cfg(target_os = "linux")]
    {
        SETTINGS_POPUP.with(|p| {
            if let Some((_, wv)) = p.borrow().as_ref() {
                let _ = wv.evaluate_script(js);
            }
        });
        DOWNLOADS_POPUP.with(|p| {
            if let Some((_, wv)) = p.borrow().as_ref() {
                let _ = wv.evaluate_script(js);
            }
        });
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = js;
    }
}

fn sync_downloads_ui(chrome: &WebView, data: &BrowserData, dl_bar_open: bool) {
    let payload = serde_json::json!({
        "downloads": data.downloads.iter().take(40).collect::<Vec<_>>(),
        "dlBarOpen": dl_bar_open,
    });
    let js = format!("window.__onDownloadsUpdated && window.__onDownloadsUpdated({});", payload);
    let _ = chrome.evaluate_script(&js);
    // keep an open downloads popup in sync
    #[cfg(target_os = "linux")]
    DOWNLOADS_POPUP.with(|p| {
        if let Some((_, wv)) = p.borrow().as_ref() {
            let _ = wv.evaluate_script(&js);
        }
    });
}

fn sync_downloads_page(tabs: &[Tab], downloads: &[DownloadEntry]) {
    let dl_json = serde_json::to_string(downloads).unwrap_or_else(|_| "[]".to_string());
    let js = format!("window.__onDownloadsPageUpdated && window.__onDownloadsPageUpdated({dl_json});");
    for t in tabs {
        if t.url.starts_with("grid://downloads") {
            let _ = t.webview.evaluate_script(&js);
        }
    }
}

fn prepare_for_exit(data: &Arc<RwLock<BrowserData>>, tabs: &[Tab], window: &Window) {
    let auto_clear = data
        .read()
        .map(|g| g.couch.settings.auto_clear_cache)
        .unwrap_or(true);
    if let Some(Some(s)) = COUCH_STREAMER_GLOBAL.get() {
        s.shutdown(auto_clear);
    }
    platform::reconcile_downloads_on_exit(data);
    save_last_session(data, tabs);
    window_ipc::cleanup_self();
    window.set_visible(false);
    perf::flush_counters();
}

fn refresh_other_windows_async(proxy: &EventLoopProxy<UserEvent>) {
    let p = proxy.clone();
    std::thread::spawn(move || {
        let list = window_ipc::list_other_windows();
        let _ = p.send_event(UserEvent::OtherWindows(list));
    });
}

fn publish_self_window(ipc_port: Option<u16>, tabs: &[Tab], active_tab_id: u64) {
    if let Some(port) = ipc_port {
        let title = tabs
            .iter()
            .find(|t| t.id == active_tab_id)
            .map(|t| t.title.as_str())
            .unwrap_or("Grid");
        window_ipc::publish_self(port, title, tabs.len());
    }
}

fn sync_shared_blocker(shared: &Arc<RwLock<SharedBlockerState>>, data: &BrowserData) {
    let _bw = perf::blocker_write_span();
    if let Ok(mut g) = shared.write() {
        g.adblock_enabled = data.settings.adblock_enabled;
        g.block_popups = data.settings.block_popups;
        g.cosmetic_filtering = data.settings.cosmetic_filtering;
        g.whitelisted_domains = data.settings.whitelisted_domains.clone();
        g.custom_block_rules = adblock::normalize_custom_rules(&data.settings.custom_block_rules);
        g.web_cursor_script = build_web_cursor_doc_start_js(&data.settings);
    }
}

fn cleanup_update_residuals() {
    let tmp = std::env::temp_dir();
    for name in [
        "grid-update.tar.gz",
        "grid-update.exe",
        "GridSetup-update.exe",
        "pacbrowse-update.tar.gz",
        "pacbrowse-update.exe",
        "PacBrowseSetup-update.exe",
    ] {
        let _ = std::fs::remove_file(tmp.join(name));
    }
    let _ = std::fs::remove_dir_all(tmp.join("grid-update-extract"));
    let _ = std::fs::remove_dir_all(tmp.join("pacbrowse-update-extract"));

    if let Ok(exe_path) = std::env::current_exe()
        && let Some(exe_dir) = exe_path.parent()
        && let Ok(entries) = std::fs::read_dir(exe_dir)
    {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() || path == exe_path {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_lowercase();
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_ascii_lowercase())
                .unwrap_or_default();
            let is_residual = matches!(ext.as_str(), "old" | "bak" | "tmp" | "new")
                || name.starts_with("grid-update")
                || name.starts_with("grid-old")
                || name.starts_with("grid.old")
                || name.starts_with("gridsetup-update")
                || name.starts_with("pacbrowse-update")
                || name.starts_with("pacbrowse-old")
                || name.starts_with("pacbrowse.old")
                || name.starts_with("pacbrowsesetup-update");
            if is_residual {
                let _ = std::fs::remove_file(&path);
            }
        }
    }
}

fn perform_self_update(url: &str, is_setup_exe: bool) -> Result<(), String> {
    cleanup_update_residuals();
    #[cfg(target_os = "linux")]
    {
        let _ = is_setup_exe;
        use std::os::unix::fs::PermissionsExt;
        let exe_path = std::env::current_exe().map_err(|e| e.to_string())?;
        let exe_dir = exe_path
            .parent()
            .ok_or_else(|| "Missing executable parent directory".to_string())?;
        let tmp_tar = std::env::temp_dir().join("grid-update.tar.gz");
        let tmp_dir = std::env::temp_dir().join("grid-update-extract");
        let _ = std::fs::remove_dir_all(&tmp_dir);
        std::fs::create_dir_all(&tmp_dir).map_err(|e| e.to_string())?;

        let status = std::process::Command::new("curl")
            .args(["-fL", "-sS", url, "-o"])
            .arg(&tmp_tar)
            .status()
            .map_err(|e| format!("Failed to run curl: {e}"))?;
        if !status.success() {
            let _ = std::fs::remove_file(&tmp_tar);
            let _ = std::fs::remove_dir_all(&tmp_dir);
            return Err("Failed to download update archive".to_string());
        }

        let untar = std::process::Command::new("tar")
            .arg("-xzf")
            .arg(&tmp_tar)
            .arg("-C")
            .arg(&tmp_dir)
            .status()
            .map_err(|e| format!("Failed to extract update: {e}"))?;
        if !untar.success() {
            let _ = std::fs::remove_file(&tmp_tar);
            let _ = std::fs::remove_dir_all(&tmp_dir);
            return Err("Failed to extract update archive".to_string());
        }

        let new_bin = tmp_dir.join("grid");
        if !new_bin.exists() {
            let _ = std::fs::remove_file(&tmp_tar);
            let _ = std::fs::remove_dir_all(&tmp_dir);
            return Err("Update archive missing grid binary".to_string());
        }
        let staged_bin = exe_dir.join("grid.new");
        std::fs::copy(&new_bin, &staged_bin).map_err(|e| format!("Failed to stage binary: {e}"))?;
        std::fs::set_permissions(&staged_bin, std::fs::Permissions::from_mode(0o755))
            .map_err(|e| format!("Failed to chmod binary: {e}"))?;
        std::fs::rename(&staged_bin, &exe_path)
            .map_err(|e| format!("Failed to replace binary: {e}"))?;

        let new_icon = tmp_dir.join("icon.png");
        if new_icon.exists() {
            let _ = std::fs::copy(&new_icon, exe_dir.join("icon.png"));
        }
        let _ = std::fs::remove_file(&tmp_tar);
        let _ = std::fs::remove_dir_all(&tmp_dir);
        cleanup_update_residuals();

        std::process::Command::new(&exe_path)
            .spawn()
            .map_err(|e| format!("Updated, but failed to relaunch: {e}"))?;
        Ok(())
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        let exe_path = std::env::current_exe().map_err(|e| e.to_string())?;
        let tmp_file = std::env::temp_dir().join(if is_setup_exe {
            "GridSetup-update.exe"
        } else {
            "grid-update.exe"
        });
        let dl_cmd = format!(
            "Invoke-WebRequest -Uri '{}' -OutFile '{}' -UseBasicParsing",
            url.replace('\'', "''"),
            tmp_file.display().to_string().replace('\'', "''")
        );
        let status = std::process::Command::new("powershell")
            .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &dl_cmd])
            .creation_flags(CREATE_NO_WINDOW)
            .status()
            .map_err(|e| format!("Download failed: {e}"))?;
        if !status.success() || !tmp_file.exists() {
            return Err("Failed to download Windows update".to_string());
        }
        if is_setup_exe {
            std::process::Command::new(&tmp_file)
                .spawn()
                .map_err(|e| format!("Failed to launch setup: {e}"))?;
            return Ok(());
        }
        let pid = std::process::id();
        let exe_dir_str = exe_path
            .parent()
            .map(|p| p.display().to_string())
            .unwrap_or_default()
            .replace('\'', "''");
        let swap_cmd = format!(
            "while (Get-Process -Id {} -ErrorAction SilentlyContinue) {{ Start-Sleep -Milliseconds 150 }}; Move-Item -Force '{}' '{}'; Get-ChildItem -Path '{}' -File -ErrorAction SilentlyContinue | Where-Object {{ $_.Extension -in '.old','.bak','.tmp','.new' }} | Remove-Item -Force -ErrorAction SilentlyContinue; Start-Process '{}'",
            pid,
            tmp_file.display().to_string().replace('\'', "''"),
            exe_path.display().to_string().replace('\'', "''"),
            exe_dir_str,
            exe_path.display().to_string().replace('\'', "''"),
        );
        std::process::Command::new("powershell")
            .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &swap_cmd])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| format!("Failed to schedule update swap: {e}"))?;
        Ok(())
    }

    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        let _ = (url, is_setup_exe);
        Err("Auto-update is not supported on this OS".to_string())
    }
}

fn resolve_cli_url(arg: &str, search_engine: &str) -> String {
    let s = arg.trim();
    if s.starts_with("http://")
        || s.starts_with("https://")
        || s.starts_with("grid://")
        || s.starts_with("file://")
    {
        return s.to_string();
    }
    let p = std::path::Path::new(s);
    if p.exists()
        && let Ok(abs) = std::fs::canonicalize(p)
        && let Ok(u) = url::Url::from_file_path(abs)
    {
        return u.to_string();
    }
    resolve_omnibox_input(s, search_engine)
}

fn main() {
    perf::mark("startup.begin", "");
    if let Some(arg) = std::env::args()
        .skip(1)
        .find(|a| !a.starts_with("--") && !a.trim().is_empty())
    {
        let others = window_ipc::list_other_windows();
        if let Some(win) = others.first() {
            let url = resolve_cli_url(&arg, "grid");
            if window_ipc::send_tabs_to_window(win.pid, vec![url]).is_ok() {
                return;
            }
        }
    }
    std::thread::spawn(cleanup_update_residuals);
    std::thread::spawn(|| {
        if let Ok(exe) = std::env::current_exe() {
            let _ = default_browser::register_as_browser(&exe);
        }
    });
    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    gamepad::start_gamepad_thread(proxy.clone());

    let (app_icon_small, app_icon_big) = {
        let _s = perf::span("startup.load_icon");
        load_app_icons()
    };
    #[cfg(target_os = "windows")]
    let window_builder = {
        use tao::platform::windows::WindowBuilderExtWindows;
        WindowBuilder::new()
            .with_title("Grid")
            .with_decorations(false)
            .with_visible(false)
            .with_maximized(true)
            .with_window_icon(app_icon_small)
            .with_taskbar_icon(app_icon_big)
            .with_inner_size(LogicalSize::new(1280.0, 840.0))
            .with_min_inner_size(LogicalSize::new(640.0, 480.0))
    };
    #[cfg(not(target_os = "windows"))]
    let window_builder = {
        let _ = app_icon_big;
        WindowBuilder::new()
            .with_title("Grid")
            .with_decorations(false)
            .with_visible(false)
            .with_maximized(true)
            .with_window_icon(app_icon_small)
            .with_inner_size(LogicalSize::new(1280.0, 840.0))
            .with_min_inner_size(LogicalSize::new(640.0, 480.0))
    };

    let window = window_builder
        .build(&event_loop)
        .expect("Failed to create window");

    let mut initial_data = {
        let _s = perf::span("startup.load_data");
        BrowserData::load()
    };
    // Cold-launch restore: capture previous session for a one-time prompt, then
    // clear the persisted field so it isn't re-offered until the next exit/crash.
    initial_data.pending_restore_session = std::mem::take(&mut initial_data.last_session);
    {
        let _s = perf::span("startup.initial_save");
        initial_data.save();
    }
    // Pairing diagnostics (Windows/WebView2 only, see `diagnostics`):
    // when a diagnostics toggle is on, hand the runtime its extra
    // browser arguments through the environment BEFORE the WebContext
    // — and with it the WebView2 environment — is created below; the
    // runtime reads the variable once, at environment creation. Both
    // toggles off (the default) returns `None` and the environment is
    // left exactly as found.
    #[cfg(target_os = "windows")]
    {
        let existing = std::env::var(diagnostics::ENV_VAR).ok();
        if let Some(args) = diagnostics::build_browser_args(
            existing.as_deref(),
            initial_data.settings.diagnostics_remote_debugging,
            initial_data.settings.diagnostics_chrome_user_agent,
        ) {
            // SAFETY: this runs before any WebView2 environment or
            // webview exists in the process, the value is a plain
            // string built by `build_browser_args`, and nothing else
            // in the process writes this variable.
            unsafe { std::env::set_var(diagnostics::ENV_VAR, args) };
        }
    }
    let shared_blocker = Arc::new(RwLock::new(SharedBlockerState {
        adblock_enabled: initial_data.settings.adblock_enabled,
        block_popups: initial_data.settings.block_popups,
        cosmetic_filtering: initial_data.settings.cosmetic_filtering,
        whitelisted_domains: initial_data.settings.whitelisted_domains.clone(),
        custom_block_rules: adblock::normalize_custom_rules(&initial_data.settings.custom_block_rules),
        tab_urls: HashMap::new(),
        saved_credentials: initial_data
            .saved_credentials
            .iter()
            .map(|c| (c.origin.clone(), c.username.clone(), c.password.clone()))
            .collect(),
        web_cursor_script: build_web_cursor_doc_start_js(&initial_data.settings),
    }));

    let mut default_browser_bar_open = !initial_data.settings.default_browser_prompt_dismissed
        && !default_browser::is_default_browser();
    DEFAULT_BROWSER_BAR_OPEN.store(default_browser_bar_open, std::sync::atomic::Ordering::Relaxed);

    let data = Arc::new(RwLock::new(initial_data));
    let retry_urls = Arc::new(RwLock::new(HashMap::<u64, String>::new()));

    let data_dir = dirs::data_dir()
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join("Grid")
        .join("webview_profile");
    let mut web_context = WebContext::new(Some(data_dir));

    let init_ch = {
        let g = data.read().unwrap();
        chrome_height(&g, false, false, default_browser_bar_open)
    };

    #[cfg(target_os = "linux")]
    let (chrome_container, tab_container) = {
        use tao::platform::unix::WindowExtUnix;
        let vbox = window.default_vbox().expect("Failed to get GTK vbox");
        platform::linux::setup_overlay_containers(vbox, proxy.clone())
    };

    let chrome_host = WebViewHost {
        window: &window,
        #[cfg(target_os = "linux")]
        gtk_container: &chrome_container,
    };
    let init_host = WebViewHost {
        window: &window,
        #[cfg(target_os = "linux")]
        gtk_container: &tab_container,
    };

    let proxy_chrome = proxy.clone();
    #[allow(unused_mut)]
    let mut chrome_builder = WebViewBuilder::new_with_web_context(&mut web_context)
        .with_bounds(Rect {
            position: LogicalPosition::new(0.0, 0.0).into(),
            size: LogicalSize::new(1280.0, init_ch as f64).into(),
        })
        .with_custom_protocol("grid-chrome".to_string(), |_id, _req| {
            Response::builder()
                .status(StatusCode::OK)
                .header("Content-Type", "text/html; charset=utf-8")
                .body(Cow::Borrowed(prebaked_chrome_html().as_bytes()))
                .unwrap()
        })
        .with_url("grid-chrome://index.html")
        .with_initialization_script(SHORTCUT_INIT_SCRIPT)
        .with_ipc_handler(move |req| {
            let _ = proxy_chrome.send_event(UserEvent::ChromeIpc(req.body().to_string()));
        });
    // No transparent chrome: a transparent webview clearing on repaint over the page
    // is what caused grey/see-through flicker. Keep chrome opaque; GTK shaping then
    // reveals the page behind the menu without any transparent-over-page pixels.
    chrome_builder = chrome_builder.with_transparent(true);
    #[cfg(target_os = "windows")]
    {
        use wry::WebViewBuilderExtWindows;
        chrome_builder = chrome_builder.with_browser_extensions_enabled(true);
    }
    let chrome_webview = {
        let _s = perf::span("startup.chrome_webview_build");
        chrome_host.build(chrome_builder)
    }
    .expect("Failed to build chrome WebView");
    platform::configure_webview_defaults(&chrome_webview);

    // Split-view divider strip (non-Linux; Linux draws a native GTK
    // divider in its overlay). Built once here — never inside a
    // click handler — hidden, and positioned by layout_views in the
    // gap whenever a split is active. Its IPC takes the same
    // ResizeSplit path as the Linux divider drag. The page is served
    // over a custom protocol and loaded by URL, exactly like the
    // chrome page: the previous `with_html` build was the app's only
    // WebView that never painted at runtime. Browser extensions are
    // enabled on Windows like every other builder on this shared
    // WebContext: without the flag, WebView2 refused to create the
    // divider's controller at all (HRESULT 0x8007139F, surfaced via
    // divider-error.txt at the v0.3.11 launch).
    #[cfg(not(target_os = "linux"))]
    {
        let proxy_divider = proxy.clone();
        let div_cur_js = {
            let g = data.read().unwrap();
            build_divider_cursor_js(&g.settings)
        };
        DIVIDER_CURSOR_JS.with(|cur| *cur.borrow_mut() = div_cur_js.clone());
        #[allow(unused_mut)]
        let mut divider_builder = WebViewBuilder::new_with_web_context(&mut web_context)
            .with_bounds(Rect {
                position: LogicalPosition::new(0.0, init_ch as f64).into(),
                size: LogicalSize::new(split_view::DIVIDER_WIDTH, 200.0).into(),
            })
            .with_visible(false)
            .with_background_color((14, 16, 20, 255))
            .with_custom_protocol("grid-divider".to_string(), |_id, _req| {
                divider_protocol_response()
            })
            .with_initialization_script(&div_cur_js)
            .with_url("grid-divider://index.html")
            .with_ipc_handler(move |req| {
                handle_split_divider_ipc(req.body(), &proxy_divider);
            });
        #[cfg(target_os = "windows")]
        {
            use wry::WebViewBuilderExtWindows;
            divider_builder = divider_builder.with_browser_extensions_enabled(true);
        }
        let divider_res = {
            let _s = perf::span("startup.split_divider_build");
            init_host.build(divider_builder)
        };
        match divider_res {
            Ok(wv) => {
                platform::configure_webview_defaults(&wv);
                SPLIT_DIVIDER_WV.with(|c| *c.borrow_mut() = Some(wv));
                // Clear any earlier failure report so the file's
                // presence means the latest start failed to build it.
                let _ = std::fs::remove_file(divider_error_path());
            }
            Err(e) => {
                eprintln!("failed to build split divider WebView: {e}");
                let _ = std::fs::write(divider_error_path(), format!("{e}\n"));
            }
        }
    }

    let extensions_dir = dirs::data_dir()
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join("Grid")
        .join("extensions");
    let cached_extensions: Arc<RwLock<Vec<platform::BrowserExtensionInfo>>> =
        Arc::new(RwLock::new(Vec::new()));
    let display_profile: Arc<RwLock<couch::DisplayProfile>> = Arc::new(RwLock::new({
        let g = data.read().unwrap();
        couch::detect_display_profile(&window, &g.couch.settings)
    }));
    let couch_streamer: Option<Arc<streamer::CouchStreamer>> = match streamer::CouchStreamer::start() {
        Ok(s) => Some(Arc::new(s)),
        Err(e) => {
            eprintln!("Grid: native couch streamer unavailable: {e}");
            None
        }
    };
    let _ = COUCH_STREAMER_GLOBAL.set(couch_streamer.clone());
    {
        let _s = perf::span("startup.sync_extensions_call");
        platform::sync_extensions_folder(&chrome_webview, &extensions_dir, proxy.clone());
    }
    #[cfg(target_os = "linux")]
    if std::env::var_os("GRID_DEBUG_CONSOLE").is_some()
        || std::env::var_os("PACBROWSE_DEBUG_CONSOLE").is_some()
    {
        use webkit2gtk::{SettingsExt, WebViewExt};
        use wry::WebViewExtUnix;
        if let Some(s) = WebViewExt::settings(&chrome_webview.webview()) {
            s.set_enable_write_console_messages_to_stdout(true);
        }
    }

    let mut next_tab_id: u64 = 1;
    let first_tab_id = next_tab_id;
    next_tab_id += 1;
    let active_tab_atomic = Arc::new(std::sync::atomic::AtomicU64::new(first_tab_id));

    let first_rect = Rect {
        position: LogicalPosition::new(0.0, init_ch as f64).into(),
        size: LogicalSize::new(1280.0, 840.0 - init_ch as f64).into(),
    };

    let initial_url = std::env::args()
        .skip(1)
        .find(|a| !a.starts_with("--") && !a.trim().is_empty())
        .map(|s| {
            let g = data.read().unwrap();
            resolve_cli_url(&s, &g.settings.search_engine)
        })
        .unwrap_or_else(|| "grid://newtab".to_string());

    let first_webview = {
        let _s = perf::span("startup.first_webview_build");
        build_tab_webview(
            &init_host,
            &mut web_context,
            first_tab_id,
            &initial_url,
            first_rect,
            &data,
            &retry_urls,
            &shared_blocker,
            &proxy,
            true,
            &active_tab_atomic,
            &cached_extensions,
            &display_profile,
        )
    }
    .expect("Failed to build initial tab WebView");

    let mut tabs = vec![Tab {
        id: first_tab_id,
        title: grid_page_title(&initial_url).unwrap_or_else(|| initial_url.clone()),
        url: initial_url,
        blocked_count: 0,
        zoom: 1.0,
        native_controller_active: false,
        webview: first_webview,
    }];
    let mut active_tab_id = first_tab_id;
    let mut split_groups: Vec<SplitGroup> = Vec::new();
    let mut closed_urls: Vec<String> = Vec::new();
    let mut find_bar_open = false;
    let mut dl_bar_open = false;
    let mut dropdown_extra: u32 = 0;
    // Extension action-popup overlay webview, created lazily on first
    // use and reused (hidden) between opens. `ext_popup_for` holds the
    // extension id currently shown; empty means hidden.
    let mut ext_popup: Option<WebView> = None;
    let mut ext_popup_for: String = String::new();
    // Extension id whose side panel is currently docked; empty means
    // no panel is open. The panel WebView itself lives in the
    // SIDE_PANEL_WV thread-local (see build_side_panel_webview).
    let mut side_panel_for: String = String::new();
    // Re-entrancy guard for the popup-open path (see OpenExtensionPopup).
    let mut ext_popup_busy = false;
    let mut ctrl_host_focused = false;
    let ipc_port = window_ipc::start_listener(proxy.clone());
    publish_self_window(ipc_port, &tabs, active_tab_id);

    {
        let g = data.read().unwrap();
        LAYOUT_CACHE.with(|c| {
            c.borrow_mut().update_scale_factor(window.scale_factor());
        });
        layout_views(&window, &chrome_webview, &tabs, active_tab_id, &split_groups, init_ch, 0);
        sync_chrome_ui(&chrome_webview, &tabs, active_tab_id, &split_groups, &g);
    }
    {
        let _s = perf::span("startup.save_last_session");
        save_last_session(&data, &tabs);
    }

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;

        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                prepare_for_exit(&data, &tabs, &window);
                *control_flow = ControlFlow::Exit;
            }
            Event::WindowEvent {
                event: WindowEvent::Focused(focused_ev),
                ..
            } => {
                if !focused_ev && !ext_popup_for.is_empty() {
                    // Extension popups dismiss when the app loses focus,
                    // like Chrome's. The docked side panel deliberately
                    // does NOT: it stays docked on the window until its
                    // extension's toolbar button is clicked again.
                    if let Some(wv) = &ext_popup {
                        let _ = wv.set_visible(false);
                    }
                    ext_popup_for.clear();
                    invalidate_layout_cache();
                }
                if focused_ev {
                    publish_self_window(ipc_port, &tabs, active_tab_id);
                    refresh_other_windows_async(&proxy);
                }
                let now_focused = platform::is_window_focused(&window);
                if now_focused != ctrl_host_focused {
                    ctrl_host_focused = now_focused;
                    sync_controller_tab_states(&tabs, active_tab_id, now_focused);
                }
            }
            Event::WindowEvent {
                event:
                    WindowEvent::Resized(_)
                    | WindowEvent::ScaleFactorChanged { .. },
                ..
            } => {
                let sf = window.scale_factor();
                LAYOUT_CACHE.with(|c| {
                    let mut cache = c.borrow_mut();
                    cache.update_scale_factor(sf);
                    cache.invalidate();
                });
                let ch = {
                    let g = data.read().unwrap();
                    chrome_height(&g, find_bar_open, dl_bar_open, default_browser_bar_open)
                };
                layout_views(&window, &chrome_webview, &tabs, active_tab_id, &split_groups, ch, dropdown_extra);
                let new_disp = {
                    let g = data.read().unwrap();
                    couch::detect_display_profile(&window, &g.couch.settings)
                };
                let changed_disp = {
                    let mut dp = display_profile.write().unwrap();
                    if dp.monitor_name != new_disp.monitor_name
                        || dp.physical_width != new_disp.physical_width
                        || dp.physical_height != new_disp.physical_height
                        || dp.effective_max_p != new_disp.effective_max_p
                    {
                        *dp = new_disp.clone();
                        true
                    } else {
                        false
                    }
                };
                if changed_disp {
                    push_couch_display(&tabs, &new_disp);
                }
            }
            Event::WindowEvent {
                event: WindowEvent::Moved(_),
                ..
            } => {
                // Ordinary moves on the same monitor keep identical logical
                // rects; only relayout when the window crosses DPI scales.
                let sf = window.scale_factor();
                let sf_changed = LAYOUT_CACHE.with(|c| {
                    let mut cache = c.borrow_mut();
                    if cache.update_scale_factor(sf) {
                        cache.invalidate();
                        true
                    } else {
                        false
                    }
                });
                if sf_changed {
                    let ch = {
                        let g = data.read().unwrap();
                        chrome_height(&g, find_bar_open, dl_bar_open, default_browser_bar_open)
                    };
                    layout_views(&window, &chrome_webview, &tabs, active_tab_id, &split_groups, ch, dropdown_extra);
                }
                let new_disp = {
                    let g = data.read().unwrap();
                    couch::detect_display_profile(&window, &g.couch.settings)
                };
                let changed_disp = {
                    let mut dp = display_profile.write().unwrap();
                    if dp.monitor_name != new_disp.monitor_name
                        || dp.physical_width != new_disp.physical_width
                        || dp.physical_height != new_disp.physical_height
                        || dp.effective_max_p != new_disp.effective_max_p
                    {
                        *dp = new_disp.clone();
                        true
                    } else {
                        false
                    }
                };
                if changed_disp {
                    push_couch_display(&tabs, &new_disp);
                }
            }
            Event::UserEvent(ue) => match ue {
                UserEvent::Gamepad(ev) => {
                    let focused = platform::is_window_focused(&window);
                    if !focused {
                        if ctrl_host_focused {
                            ctrl_host_focused = false;
                            sync_controller_tab_states(&tabs, active_tab_id, false);
                        }
                    } else {
                        let just_focused = !ctrl_host_focused;
                        if just_focused {
                            ctrl_host_focused = true;
                            sync_controller_tab_states(&tabs, active_tab_id, true);
                        }
                        let suppress_carryover = just_focused
                            && matches!(
                                ev,
                                gamepad::GamepadEvent::Button { repeat: true, .. }
                                    | gamepad::GamepadEvent::Button { pressed: false, .. }
                            );
                        if !suppress_carryover {
                            let ev_json = serde_json::to_string(&ev).unwrap_or_default();
                            let dispatch_to_chrome = dropdown_extra > 0
                                || matches!(ev, gamepad::GamepadEvent::ConnectionChanged { .. });
                            if dispatch_to_chrome && !ev_json.is_empty() {
                                let js = format!(
                                    "window.__pacChromeCtrl && window.__pacChromeCtrl.onEvent({ev_json});"
                                );
                                let _ = chrome_webview.evaluate_script(&js);
                            }
                            if dropdown_extra == 0
                                && let Some(t) = tabs.iter().find(|t| t.id == active_tab_id)
                                && !t.native_controller_active
                            {
                                match ev {
                                    gamepad::GamepadEvent::Button { button, pressed, repeat } => {
                                        let btn_json = serde_json::to_string(&button)
                                            .unwrap_or_else(|_| "\"\"".to_string());
                                        let js = format!(
                                            "window.__pacCtrl && window.__pacCtrl.handleButton({btn_json}, {pressed}, {repeat});"
                                        );
                                        let _ = t.webview.evaluate_script(&js);
                                    }
                                    gamepad::GamepadEvent::Analog { lx, ly, rx, ry, dt_ms } => {
                                        let js = format!(
                                            "window.__pacCtrl && window.__pacCtrl.handleAnalog({lx}, {ly}, {rx}, {ry}, {dt_ms});"
                                        );
                                        let _ = t.webview.evaluate_script(&js);
                                    }
                                    gamepad::GamepadEvent::ConnectionChanged { .. } => {}
                                }
                            }
                        }
                    }
                }
                UserEvent::Relayout => {
                    let ch = {
                        let g = data.read().unwrap();
                        chrome_height(&g, find_bar_open, dl_bar_open, default_browser_bar_open)
                    };
                    layout_views(&window, &chrome_webview, &tabs, active_tab_id, &split_groups, ch, dropdown_extra);
                }
                UserEvent::FullscreenChanged { fullscreen } => {
                    // The one apply path for every fullscreen driver:
                    // F11 / titlebar button / Esc (via the shortcut
                    // arms) and page HTML5 fullscreen requests (via
                    // the platform hooks). Duplicate reports resolve
                    // to a no-op so drivers can't fight each other.
                    let action = if fullscreen {
                        fullscreen::FullscreenAction::Enter
                    } else {
                        fullscreen::FullscreenAction::Exit
                    };
                    let current = FULLSCREEN_ACTIVE.load(std::sync::atomic::Ordering::Relaxed);
                    if let Some(target) = fullscreen::resolve(current, action) {
                        FULLSCREEN_ACTIVE.store(target, std::sync::atomic::Ordering::Relaxed);
                        // True fullscreen: the window itself goes
                        // borderless on its current monitor, not just
                        // the content filling a windowed frame.
                        // Clearing it restores the pre-fullscreen
                        // placement (maximised stays maximised).
                        window.set_fullscreen(if target {
                            Some(tao::window::Fullscreen::Borderless(None))
                        } else {
                            None
                        });
                        if target {
                            dropdown_extra = 0;
                            CHROME_DROPDOWN_RECT.with(|c| c.set(None));
                            // The extension popup overlay never
                            // floats over fullscreen content.
                            if !ext_popup_for.is_empty() {
                                if let Some(wv) = &ext_popup {
                                    let _ = wv.set_visible(false);
                                }
                                ext_popup_for.clear();
                            }
                        }
                        let ch = {
                            let g = data.read().unwrap();
                            chrome_height(&g, find_bar_open, dl_bar_open, default_browser_bar_open)
                        };
                        invalidate_layout_cache();
                        layout_views(&window, &chrome_webview, &tabs, active_tab_id, &split_groups, ch, dropdown_extra);
                    }
                }
                UserEvent::PageTitleChanged { tab_id, title } => {
                    let clean_title = if title.trim().is_empty() {
                        "New Tab".to_string()
                    } else {
                        title
                    };
                    let mut tab_url = None;
                    if let Some(t) = tabs.iter_mut().find(|t| t.id == tab_id) {
                        t.title = clean_title.clone();
                        tab_url = Some(t.url.clone());
                    }
                    let mut g = data.write().unwrap();
                    if let Some(ref u) = tab_url
                        && !u.starts_with("grid://")
                        && let Some(entry) = g.history.iter_mut().find(|h| &h.url == u)
                    {
                        entry.title = clean_title;
                        let _sd = perf::save_debounced_clone_span();
                        g.save_debounced();
                    }
                    sync_chrome_ui(&chrome_webview, &tabs, active_tab_id, &split_groups, &g);
                    publish_self_window(ipc_port, &tabs, active_tab_id);
                }
                UserEvent::PageUrlChanged {
                    tab_id,
                    url,
                    record_history,
                } => {
                    let mut title_for_hist = url.clone();
                    if let Some(t) = tabs.iter_mut().find(|t| t.id == tab_id) {
                        if t.url != url {
                            t.blocked_count = 0;
                            t.title = if let Some(gt) = grid_page_title(&url) {
                                gt
                            } else if let Ok(parsed) = url::Url::parse(&url) {
                                parsed
                                    .host_str()
                                    .map(|h| h.trim_start_matches("www.").to_string())
                                    .unwrap_or_else(|| url.clone())
                            } else {
                                url.clone()
                            };
                        }
                        if !record_history {
                            let prev_base = t.url.split('#').next().unwrap_or(&t.url);
                            let next_base = url.split('#').next().unwrap_or(&url);
                            if prev_base != next_base {
                                t.native_controller_active = false;
                            }
                        }
                        t.url = url.clone();
                        title_for_hist = t.title.clone();
                        set_tab_controller_focused(
                            t,
                            platform::is_window_focused(&window) && tab_id == active_tab_id,
                        );
                    }
                    {
                        let mut g = data.write().unwrap();
                        let is_web_url = url.starts_with("http://") || url.starts_with("https://");
                        if record_history
                            && !adblock::AdBlocker::is_polluting_history_url(
                                &url,
                                g.settings.block_popups,
                                g.settings.adblock_enabled,
                                &g.settings.whitelisted_domains,
                                &g.settings.custom_block_rules,
                            )
                        {
                            g.add_history(title_for_hist, url);
                        }
                        let cursor_js = if record_history && is_web_url {
                            Some(build_web_cursor_inject_js(&g.settings))
                        } else {
                            None
                        };
                        sync_chrome_ui(&chrome_webview, &tabs, active_tab_id, &split_groups, &g);
                        drop(g);
                        if let Some(cjs) = cursor_js
                            && let Some(t) = tabs.iter().find(|t| t.id == tab_id)
                        {
                            let _ = t.webview.evaluate_script(&cjs);
                        }
                    }
                    save_last_session(&data, &tabs);
                }
                UserEvent::AdBlocked { tab_id } => {
                    let _ab_h = perf::adblock_handler_span();
                    let mut active_count = None;
                    if let Some(t) = tabs.iter_mut().find(|t| t.id == tab_id) {
                        t.blocked_count += 1;
                        if tab_id == active_tab_id {
                            active_count = Some(t.blocked_count);
                        }
                    }
                    let mut g = data.write().unwrap();
                    g.total_ads_blocked += 1;
                    {
                        let _sd = perf::save_debounced_clone_span();
                        g.save_debounced();
                    }
                    if let Some(cnt) = active_count {
                        let js = format!("window.__onAdblockCount && window.__onAdblockCount({cnt});");
                        let _ = chrome_webview.evaluate_script(&js);
                    }
                }
                UserEvent::NavigationOffline { tab_id, failed_url } => {
                    if let Ok(mut map) = retry_urls.write() {
                        map.insert(tab_id, failed_url);
                    }
                    if let Some(t) = tabs.iter_mut().find(|t| t.id == tab_id) {
                        t.url = "grid://offline".to_string();
                        t.title = "No Internet — Pac-Man".to_string();
                        let _ = t.webview.load_url(&to_webview_url("grid://offline"));
                    }
                    let g = data.read().unwrap();
                    sync_chrome_ui(&chrome_webview, &tabs, active_tab_id, &split_groups, &g);
                }
                UserEvent::OpenNewTab { url } => {
                    let _s_open = perf::span_with(
                        "tab.open_new",
                        if url.starts_with("grid://") {
                            url.as_str()
                        } else {
                            "external"
                        },
                    );
                    let id = next_tab_id;
                    next_tab_id += 1;
                    let ch = {
                        let g = data.read().unwrap();
                        chrome_height(&g, find_bar_open, dl_bar_open, default_browser_bar_open)
                    };
                    let rect = Rect {
                        position: LogicalPosition::new(0.0, ch as f64).into(),
                        size: LogicalSize::new(1280.0, 720.0).into(),
                    };
                    let tab_host = WebViewHost {
                        window: &window,
                        #[cfg(target_os = "linux")]
                        gtk_container: &tab_container,
                    };
                    let wv = match {
                        let _s_bw = perf::span("tab.build_webview");
                        build_tab_webview(
                            &tab_host,
                            &mut web_context,
                            id,
                            &url,
                            rect,
                            &data,
                            &retry_urls,
                            &shared_blocker,
                            &proxy,
                            cfg!(target_os = "windows"),
                            &active_tab_atomic,
                            &cached_extensions,
                            &display_profile,
                        )
                    } {
                        Some(wv) => wv,
                        None => {
                            // Controller creation failed; skip the tab
                            // instead of panicking (see build_tab_webview).
                            return;
                        }
                    };
                    let is_newtab = url == "grid://newtab";
                    let initial_title = grid_page_title(&url).unwrap_or_else(|| "New Tab".to_string());
                    tabs.push(Tab {
                        id,
                        title: initial_title,
                        url,
                        blocked_count: 0,
                        zoom: 1.0,
                        native_controller_active: false,
                        webview: wv,
                    });
                    active_tab_id = id;
                    active_tab_atomic.store(active_tab_id, std::sync::atomic::Ordering::Relaxed);
                    dropdown_extra = 0;
                    CHROME_DROPDOWN_RECT.with(|c| c.set(None));let g = data.read().unwrap();
                    publish_self_window(ipc_port, &tabs, active_tab_id);
                    {
                        let _s_lv = perf::span("tab.layout_views");
                        invalidate_divider_z();
                        layout_views(&window, &chrome_webview, &tabs, active_tab_id, &split_groups, ch, 0);
                    }
                    {
                        let _s_sc = perf::span("tab.sync_chrome_ui");
                        sync_chrome_ui(&chrome_webview, &tabs, active_tab_id, &split_groups, &g);
                    }
                    drop(g);
                    refresh_controller_focus(&window, &tabs, active_tab_id, &mut ctrl_host_focused);
                    if is_newtab {
                        let _ = chrome_webview.evaluate_script("window.focusOmnibox && window.focusOmnibox()");
                    }
                    {
                        let _s_ss = perf::span("tab.save_last_session");
                        save_last_session(&data, &tabs);
                    }
                }
                UserEvent::DownloadStarted {
                    id,
                    filename,
                    url,
                    path,
                    total_bytes,
                } => {
                    let mut g = data.write().unwrap();
                    g.downloads.insert(
                        0,
                        DownloadEntry {
                            id,
                            filename,
                            url,
                            path,
                            status: "In Progress".to_string(),
                            started_at: Utc::now(),
                            bytes_received: 0,
                            total_bytes,
                        },
                    );
                    if g.downloads.len() > 100 {
                        g.downloads.truncate(100);
                    }
                    g.save();
                    dl_bar_open = true;
                    let ch = chrome_height(&g, find_bar_open, dl_bar_open, default_browser_bar_open);
                    layout_views(&window, &chrome_webview, &tabs, active_tab_id, &split_groups, ch, dropdown_extra);
                    sync_downloads_ui(&chrome_webview, &g, dl_bar_open);
                    sync_downloads_page(&tabs, &g.downloads);
                }
                UserEvent::DownloadProgress {
                    id,
                    bytes_received,
                    total_bytes,
                } => {
                    let mut g = data.write().unwrap();
                    if let Some(entry) = g.downloads.iter_mut().find(|d| d.id == id)
                        && matches!(entry.status.as_str(), "In Progress" | "Started" | "Paused")
                    {
                        entry.bytes_received = bytes_received;
                        if total_bytes > 0 {
                            entry.total_bytes = total_bytes;
                        }
                    }
                    sync_downloads_ui(&chrome_webview, &g, dl_bar_open);
                    sync_downloads_page(&tabs, &g.downloads);
                }
                UserEvent::DownloadStateChanged {
                    id,
                    status,
                    bytes_received,
                    total_bytes,
                    path,
                } => {
                    let mut g = data.write().unwrap();
                    if let Some(entry) = g.downloads.iter_mut().find(|d| d.id == id) {
                        if !(entry.status == "Completed" && status == "In Progress") {
                            entry.status = status;
                        }
                        if bytes_received >= entry.bytes_received || entry.status != "Completed" {
                            entry.bytes_received = bytes_received;
                        }
                        if total_bytes > 0 {
                            entry.total_bytes = total_bytes;
                        }
                        if let Some(p) = path
                            && !p.is_empty()
                        {
                            entry.filename = std::path::Path::new(&p)
                                .file_name()
                                .and_then(|n| n.to_str())
                                .unwrap_or(&entry.filename)
                                .to_string();
                            entry.path = p;
                        }
                    }
                    g.save();
                    sync_downloads_ui(&chrome_webview, &g, dl_bar_open);
                    sync_downloads_page(&tabs, &g.downloads);
                }
                UserEvent::PollActiveDownloads => {
                    platform::poll_active_downloads(&proxy);
                }
                UserEvent::UpdateStatus { ok, message } => {
                    if ok {
                        window_ipc::cleanup_self();
                        window.set_visible(false);
                        perf::flush_counters();
                        *control_flow = ControlFlow::Exit;
                    } else {
                        let msg_json = serde_json::to_string(&message)
                            .unwrap_or_else(|_| "\"Update failed\"".to_string());
                        let js = format!("window.__onUpdateStatus && window.__onUpdateStatus(false, {msg_json});");
                        let _ = chrome_webview.evaluate_script(&js);
                    }
                }
                UserEvent::FocusWindow => {
                    window.set_minimized(false);
                    window.set_visible(true);
                    window.set_focus();
                    publish_self_window(ipc_port, &tabs, active_tab_id);
                    refresh_controller_focus(&window, &tabs, active_tab_id, &mut ctrl_host_focused);
                }
                UserEvent::OtherWindows(list) => {
                    let list_json = serde_json::to_string(&list).unwrap_or_else(|_| "[]".to_string());
                    let js = format!("window.__onOtherWindows && window.__onOtherWindows({list_json});");
                    let _ = chrome_webview.evaluate_script(&js);
                }
                UserEvent::ExtensionsUpdated(mut list) => {
                    static EXT_UPDATED_FIRST: std::sync::atomic::AtomicBool =
                        std::sync::atomic::AtomicBool::new(false);
                    if !EXT_UPDATED_FIRST.swap(true, std::sync::atomic::Ordering::Relaxed)
                        && perf::enabled()
                    {
                        perf::mark(
                            "startup.extensions_updated_first",
                            &format!("count={}", list.len()),
                        );
                    }
                    {
                        let g = data.read().unwrap();
                        merge_extension_pins(&mut list, &g);
                    }
                    if let Ok(mut guard) = cached_extensions.write() {
                        *guard = list.clone();
                    }
                    // Warm up the popup overlay NOW, with a blank page,
                    // instead of building its WebView2 controller inside
                    // a toolbar click later: controller creation is
                    // synchronous and blocks this event loop, and doing
                    // it with an extension page as the first load is the
                    // freeze path (see build_ext_popup_overlay). Only
                    // native (WebView2) extensions with a real popup
                    // need the overlay at all.
                    if ext_popup.is_none()
                        && list.iter().any(|e| e.mode == "native" && !e.popup_path.is_empty())
                    {
                        let rect = {
                            let g = data.read().unwrap();
                            ext_popup_rect(&window, chrome_height(&g, find_bar_open, dl_bar_open, default_browser_bar_open))
                        };
                        let popup_host = WebViewHost {
                            window: &window,
                            #[cfg(target_os = "linux")]
                            gtk_container: &tab_container,
                        };
                        match build_ext_popup_overlay(&popup_host, &mut web_context, &proxy, rect) {
                            Ok(wv) => {
                                let _ = wv.set_visible(false);
                                ext_popup = Some(wv);
                            }
                            Err(e) => {
                                eprintln!("extension popup overlay warm-up failed: {e}");
                            }
                        }
                    }
                    // Same warm-up for the docked side panel: built
                    // blank here, never in a click handler, for any
                    // native extension that declares a side panel
                    // (side-panel-only extensions like Muse need it
                    // even though they have no popup at all).
                    if !side_panel_has_webview()
                        && list.iter().any(|e| e.mode == "native" && !e.side_panel_path.is_empty())
                    {
                        let rect = {
                            let g = data.read().unwrap();
                            side_panel_rect(&window, chrome_height(&g, find_bar_open, dl_bar_open, default_browser_bar_open))
                        };
                        let panel_host = WebViewHost {
                            window: &window,
                            #[cfg(target_os = "linux")]
                            gtk_container: &tab_container,
                        };
                        match build_side_panel_webview(&panel_host, &mut web_context, &proxy, rect) {
                            Ok(wv) => {
                                let _ = wv.set_visible(false);
                                SIDE_PANEL_WV.with(|c| *c.borrow_mut() = Some(wv));
                                invalidate_layout_cache();
                            }
                            Err(e) => {
                                eprintln!("extension side panel warm-up failed: {e}");
                            }
                        }
                    }
                    for t in &tabs {
                        platform::refresh_extensions(&t.webview);
                    }
                    let list_json = serde_json::to_string(&list).unwrap_or_else(|_| "[]".to_string());
                    let js = format!("window.__onExtensionsUpdated && window.__onExtensionsUpdated({list_json});");
                    // The chrome webview renders the toolbar pins and the
                    // extensions panel; settings tabs render the manager.
                    let _ = chrome_webview.evaluate_script(&js);
                    for t in &tabs {
                        if t.url.starts_with("grid://settings") {
                            let _ = t.webview.evaluate_script(&js);
                        }
                    }
                }
                UserEvent::DefaultBrowserStatus { is_default, message } => {
                    let msg_json = serde_json::to_string(&message).unwrap_or_else(|_| "\"\"".to_string());
                    let js = format!(
                        "window.__onDefaultBrowserStatus && window.__onDefaultBrowserStatus({is_default}, {msg_json});"
                    );
                    for t in &tabs {
                        if t.url.starts_with("grid://settings") {
                            let _ = t.webview.evaluate_script(&js);
                        }
                    }
                }
                UserEvent::ExtensionStatus { ok, message } => {
                    let msg_json = serde_json::to_string(&message).unwrap_or_else(|_| "\"\"".to_string());
                    let settings_js = format!("window.__onExtensionStatus && window.__onExtensionStatus({ok}, {msg_json});");
                    let cws_js = format!("window.__onPacWebstoreInstallStatus && window.__onPacWebstoreInstallStatus({ok}, {msg_json});");
                    // Toolbar actions (disabled pin, popup failures) happen
                    // in the chrome webview, so it needs the toast too.
                    let _ = chrome_webview.evaluate_script(&settings_js);
                    for t in &tabs {
                        if t.url.starts_with("grid://settings") {
                            let _ = t.webview.evaluate_script(&settings_js);
                        } else if t.url.contains("chromewebstore.google.com") || t.url.contains("chrome.google.com/webstore") {
                            let _ = t.webview.evaluate_script(&cws_js);
                        }
                    }
                }
                UserEvent::VpnStatus { ok, message, enabled } => {
                    // Reconcile the persisted flag with what actually happened
                    // (failed connect => off, failed disconnect => still on).
                    let applied = if ok { enabled } else { !enabled };
                    {
                        let mut g = data.write().unwrap();
                        if g.settings.vpn_enabled != applied {
                            g.settings.vpn_enabled = applied;
                            g.save();
                        }
                    }
                    // Refresh the toolbar (VPN pill) from reconciled settings,
                    // then deliver the status message to chrome + Settings page.
                    {
                        let g = data.read().unwrap();
                        sync_chrome_ui(&chrome_webview, &tabs, active_tab_id, &split_groups, &g);
                    }
                    let msg_json = serde_json::to_string(&message).unwrap_or_else(|_| "\"\"".to_string());
                    let js = format!("window.__onVpnStatus && window.__onVpnStatus({ok}, {msg_json});");
                    let _ = chrome_webview.evaluate_script(&js);
                    for t in &tabs {
                        if t.url.starts_with("grid://settings") {
                            let _ = t.webview.evaluate_script(&js);
                        }
                    }
                }
                UserEvent::DefaultBrowserStatus { is_default, message } => {
                    let msg_json = serde_json::to_string(&message).unwrap_or_else(|_| "\"\"".to_string());
                    let js = format!(
                        "window.__onDefaultBrowserStatus && window.__onDefaultBrowserStatus({is_default}, {msg_json});"
                    );
                    for t in &tabs {
                        if t.url.starts_with("grid://settings") {
                            let _ = t.webview.evaluate_script(&js);
                        }
                    }
                }
                UserEvent::ExtensionUnpacked {
                    id,
                    unpacked_dir,
                    info,
                } => {
                    platform::register_unpacked_extension(
                        &chrome_webview,
                        &id,
                        &unpacked_dir,
                        &info,
                        proxy.clone(),
                    );
                }
                UserEvent::CouchFetchResult {
                    tab_id,
                    req_id,
                    ok,
                    body,
                    error,
                } => {
                    let req_json = json_for_script(&req_id);
                    let body_json = json_for_script(&body);
                    let err_json = json_for_script(&error);
                    let js = format!(
                        "window.__onCouchFetchResult && window.__onCouchFetchResult({req_json}, {ok}, {body_json}, {err_json});"
                    );
                    if let Some(t) = tabs.iter().find(|t| t.id == tab_id) {
                        let _ = t.webview.evaluate_script(&js);
                    }
                }
                UserEvent::CouchInstallAddonUrl { url, open_couch } => {
                    let proxy_inst = proxy.clone();
                    std::thread::spawn(move || {
                        let res = couch::fetch_addon_from_url(&url);
                        match res {
                            Ok(addon) => {
                                let name = addon.name.clone();
                                let _ = proxy_inst.send_event(UserEvent::CouchAddonInstalled {
                                    ok: true,
                                    message: format!("Installed {name}"),
                                    addon: Some(addon),
                                    open_couch,
                                });
                            }
                            Err(err) => {
                                let _ = proxy_inst.send_event(UserEvent::CouchAddonInstalled {
                                    ok: false,
                                    message: err,
                                    addon: None,
                                    open_couch,
                                });
                            }
                        }
                    });
                }
                UserEvent::CouchAddonInstalled {
                    ok,
                    message,
                    addon,
                    open_couch,
                } => {
                    if let Some(a) = addon {
                        let mut g = data.write().unwrap();
                        g.upsert_couch_addon(a);
                        let dp = display_profile.read().unwrap().clone();
                        sync_couch_tabs(&tabs, &g, &dp);
                    }
                    let msg_json = json_for_script(&message);
                    let js = format!(
                        "window.__onCouchAddonStatus && window.__onCouchAddonStatus({ok}, {msg_json});"
                    );
                    for t in &tabs {
                        if t.url.starts_with("grid://couch") {
                            let _ = t.webview.evaluate_script(&js);
                        }
                    }
                    if open_couch {
                        if let Some(t) = tabs.iter().find(|t| t.url.starts_with("grid://couch")) {
                            active_tab_id = t.id;
                            active_tab_atomic.store(active_tab_id, std::sync::atomic::Ordering::Relaxed);
                            let g = data.read().unwrap();
                            let ch = chrome_height(&g, find_bar_open, dl_bar_open, default_browser_bar_open);
                            invalidate_divider_z();
                            layout_views(&window, &chrome_webview, &tabs, active_tab_id, &split_groups, ch, 0);
                            sync_chrome_ui(&chrome_webview, &tabs, active_tab_id, &split_groups, &g);
                            let _ = t.webview.evaluate_script(&js);
                        } else {
                            let _ = proxy.send_event(UserEvent::OpenNewTab {
                                url: "grid://couch".to_string(),
                            });
                        }
                    }
                }
                UserEvent::CouchExternalPlayerResult { tab_id, ok, message } => {
                    let msg_json = json_for_script(&message);
                    let js = format!(
                        "window.__onCouchExternalResult && window.__onCouchExternalResult({ok}, {msg_json});"
                    );
                    if let Some(t) = tabs.iter().find(|t| t.id == tab_id) {
                        let _ = t.webview.evaluate_script(&js);
                    }
                }
                UserEvent::CouchStreamStarted {
                    tab_id,
                    req_id,
                    ok,
                    payload,
                    error,
                } => {
                    let req_json = json_for_script(&req_id);
                    let payload_json = json_for_script(&payload);
                    let err_json = json_for_script(&error);
                    let js = format!(
                        "window.__onCouchStreamStarted && window.__onCouchStreamStarted({req_json}, {ok}, {payload_json}, {err_json});"
                    );
                    if let Some(t) = tabs.iter().find(|t| t.id == tab_id) {
                        let _ = t.webview.evaluate_script(&js);
                    }
                }
                UserEvent::CouchCacheCleared {
                    tab_id,
                    freed_bytes,
                    remaining_bytes,
                } => {
                    let js = format!(
                        "window.__onCouchCacheCleared && window.__onCouchCacheCleared({freed_bytes}, {remaining_bytes});"
                    );
                    for t in &tabs {
                        if t.url.starts_with("grid://couch")
                            && tab_id.is_none_or(|tid| tid == t.id)
                        {
                            let _ = t.webview.evaluate_script(&js);
                        }
                    }
                }
                UserEvent::SearchResponse {
                    tab_id,
                    req_id,
                    payload,
                } => {
                    let req_json = json_for_script(&req_id);
                    let pay_json = json_for_script(&payload);
                    let js = format!(
                        "window.__onGridSearchResult && window.__onGridSearchResult({req_json}, {pay_json});"
                    );
                    if let Some(t) = tabs.iter().find(|t| t.id == tab_id && t.url.starts_with("grid://")) {
                        let _ = t.webview.evaluate_script(&js);
                    }
                }
                UserEvent::SearchSuggestions {
                    tab_id,
                    req_id,
                    query,
                    payload,
                } => {
                    let req_json = json_for_script(&req_id);
                    let q_json = json_for_script(&query);
                    let pay_json = json_for_script(&payload);
                    if let Some(tid) = tab_id {
                        let js = format!(
                            "window.__onGridSearchSuggestions && window.__onGridSearchSuggestions({req_json}, {q_json}, {pay_json});"
                        );
                        if let Some(t) = tabs.iter().find(|t| t.id == tid && t.url.starts_with("grid://")) {
                            let _ = t.webview.evaluate_script(&js);
                        }
                    } else {
                        let js = format!(
                            "window.__onChromeSearchSuggestions && window.__onChromeSearchSuggestions({req_json}, {q_json}, {pay_json});"
                        );
                        let _ = chrome_webview.evaluate_script(&js);
                    }
                }
                UserEvent::SearchHeadlines { tab_id, payload } => {
                    let pay_json = json_for_script(&payload);
                    let js = format!(
                        "window.__onGridSearchHeadlines && window.__onGridSearchHeadlines({pay_json});"
                    );
                    if let Some(t) = tabs.iter().find(|t| t.id == tab_id && t.url.starts_with("grid://")) {
                        let _ = t.webview.evaluate_script(&js);
                    }
                }
                UserEvent::AgentEvent {
                    tab_id,
                    req_id,
                    payload,
                } => {
                    let req_json = json_for_script(&req_id);
                    let pay_json = json_for_script(&payload);
                    let js = format!(
                        "window.__onGridAgentEvent && window.__onGridAgentEvent({req_json}, {pay_json});"
                    );
                    if let Some(t) = tabs.iter().find(|t| t.id == tab_id && t.url.starts_with("grid://")) {
                        let _ = t.webview.evaluate_script(&js);
                    }
                }
                UserEvent::AgentWebPageLoaded { url } => {
                    if url == "about:blank" || url.is_empty() {
                        return;
                    }
                    let action = AGENT_WEB_JOB.with(|slot| {
                        let mut guard = slot.borrow_mut();
                        let Some(job) = guard.as_mut() else {
                            return None;
                        };
                        let timeout_secs = if job.provider == agent_web::WebAiProvider::Muse { 85 } else { 55 };
                        if job.started_at.elapsed().as_secs() > timeout_secs {
                            let stale = guard.take().unwrap();
                            return Some((stale.tab_id, stale.req_id, None, Some(serde_json::json!({
                                "kind": "error",
                                "message": format!("{} timed out. Please try again.", stale.provider.label())
                            }))));
                        }
                        if agent_web::WebAiProvider::is_auth_redirect(&url) {
                            let j = guard.take().unwrap();
                            return Some((j.tab_id, j.req_id, None, Some(serde_json::json!({
                                "kind": "auth_required",
                                "provider": j.provider.id(),
                                "label": j.provider.label(),
                                "login_url": j.provider.login_url(),
                                "message": format!("Please sign in to {} in Grid Browser to use your account.", j.provider.label())
                            }))));
                        }
                        if !job.got_delta && job.last_injected_url != url {
                            job.last_injected_url = url.clone();
                            let script = agent_web::build_runner_script(
                                &job.req_id,
                                job.provider,
                                &job.prompt,
                                &job.mode,
                            );
                            return Some((job.tab_id, job.req_id.clone(), Some(script), None));
                        }
                        None
                    });
                    if let Some((tab_id, req_id, maybe_script, maybe_err)) = action {
                        if let Some(script) = maybe_script {
                            AGENT_WORKER_WV.with(|c| {
                                if let Some(ref wv) = *c.borrow() {
                                    let _ = wv.evaluate_script(&script);
                                }
                            });
                        }
                        if let Some(payload) = maybe_err {
                            let req_json = json_for_script(&req_id);
                            let pay_json = json_for_script(&payload);
                            let js = format!("window.__onGridAgentEvent && window.__onGridAgentEvent({req_json}, {pay_json});");
                            if let Some(t) = tabs.iter().find(|t| t.id == tab_id && t.url.starts_with("grid://")) {
                                let _ = t.webview.evaluate_script(&js);
                            }
                        }
                    }
                }
                UserEvent::AgentWorkerBridge { raw } => {
                    let Ok(mut val) = serde_json::from_str::<serde_json::Value>(&raw) else {
                        return;
                    };
                    let msg_req = val.get("req_id").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    let kind = val.get("kind").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    if msg_req.is_empty() || kind.is_empty() {
                        return;
                    }
                    let matched = AGENT_WEB_JOB.with(|slot| {
                        let mut guard = slot.borrow_mut();
                        let Some(job) = guard.as_mut() else {
                            return None;
                        };
                        if job.req_id != msg_req {
                            return None;
                        }
                        if kind == "delta" {
                            job.got_delta = true;
                        }
                        let info = (job.tab_id, job.provider);
                        if matches!(kind.as_str(), "done" | "error" | "auth_required" | "approval_required") {
                            guard.take();
                        }
                        Some(info)
                    });
                    if let Some((tab_id, prov)) = matched {
                        if matches!(kind.as_str(), "done" | "approval_required") {
                            let search_json = {
                                let mut g = data.write().unwrap();
                                g.connect_agent_account(prov.id());
                                json_for_script(&g.search)
                            };
                            let sjs = format!("window.__onGridSearchStateUpdated && window.__onGridSearchStateUpdated({search_json});");
                            for t in &tabs {
                                if t.url.starts_with("grid://") {
                                    let _ = t.webview.evaluate_script(&sjs);
                                }
                            }
                        }
                        if let Some(obj) = val.as_object_mut() {
                            obj.remove("req_id");
                        }
                        let req_json = json_for_script(&msg_req);
                        let pay_json = json_for_script(&val);
                        let js = format!("window.__onGridAgentEvent && window.__onGridAgentEvent({req_json}, {pay_json});");
                        if let Some(t) = tabs.iter().find(|t| t.id == tab_id && t.url.starts_with("grid://")) {
                            let _ = t.webview.evaluate_script(&js);
                        }
                    }
                }
                UserEvent::ResizeSplit { ratio } => {
                    let clamped = split_view::clamp_ratio(ratio);
                    if let Some(sg) = split_groups
                        .iter_mut()
                        .find(|sg| sg.left_id == active_tab_id || sg.right_id == active_tab_id)
                    {
                        let sr_start = perf::start();
                        sg.ratio = clamped;
                        {
                            let _s_pr = perf::span("split.persist_ratio");
                            persist_split_ratio(&data, clamped);
                        }
                        let g = data.read().unwrap();
                        let ch = chrome_height(&g, find_bar_open, dl_bar_open, default_browser_bar_open);
                        {
                            let _s_lv = perf::span("split.layout_views");
                            layout_views(&window, &chrome_webview, &tabs, active_tab_id, &split_groups, ch, dropdown_extra);
                        }
                        let js = format!("window.__onSplitRatio && window.__onSplitRatio({clamped});");
                        let _ = chrome_webview.evaluate_script(&js);
                        if let Some(t) = sr_start {
                            let dur = t.elapsed();
                            perf::record("split.resize", dur, "");
                            perf::inc_split_resize(dur.as_micros().min(u64::MAX as u128) as u64);
                            perf::maybe_flush_counters();
                        }
                    }
                }
                ue @ (UserEvent::ChromeIpc(_) | UserEvent::PageIpc { .. }) => {
                    let (raw, page_tab_id) = match ue {
                        UserEvent::ChromeIpc(raw) => (raw, None),
                        UserEvent::PageIpc { tab_id, raw } => (raw, Some(tab_id)),
                        _ => return,
                    };
                    let Ok(msg) = serde_json::from_str::<IpcMsg>(&raw) else {
                        return;
                    };
                    // SPA URL update: only trust it when it stays on the same
                    // origin as the page actually loaded in that tab, so a page
                    // can never spoof the address bar onto another site.
                    if let Some(tid) = page_tab_id
                        && let IpcMsg::UrlChanged { url } = &msg
                    {
                        let claimed = normalize_display_url(url);
                        let mut accepted = false;
                        if let Some(t) = tabs.iter_mut().find(|t| t.id == tid) {
                            let current = t.webview.url().unwrap_or_else(|_| t.url.clone());
                            if (same_origin(url, &current)
                                || same_origin(&claimed, &normalize_display_url(&current)))
                                && claimed != t.url
                            {
                                t.url = claimed.clone();
                                accepted = true;
                            }
                        }
                        if accepted {
                            {
                                let _bw = perf::blocker_write_span();
                                if let Ok(mut g) = shared_blocker.write() {
                                    g.tab_urls.insert(tid, claimed);
                                }
                            }
                            let g = data.read().unwrap();
                            sync_chrome_ui(&chrome_webview, &tabs, active_tab_id, &split_groups, &g);
                        }
                        return;
                    }
                    if let Some(tid) = page_tab_id
                        && matches!(msg, IpcMsg::PopupBlocked)
                    {
                        let _ = proxy.send_event(UserEvent::AdBlocked { tab_id: tid });
                        return;
                    }
                    if let Some(tid) = page_tab_id
                        && let IpcMsg::ControllerNativeState { active } = msg
                    {
                        if let Some(t) = tabs.iter_mut().find(|t| t.id == tid) {
                            t.native_controller_active = active;
                        }
                        return;
                    }
                    match msg {
                        // Handled above for page IPC (origin-checked); chrome IPC never sends it.
                        IpcMsg::UrlChanged { .. }
                        | IpcMsg::PopupBlocked
                        | IpcMsg::ControllerNativeState { .. } => {}
                        IpcMsg::Navigate { url } => {
                            let resolved = {
                                let g = data.read().unwrap();
                                resolve_omnibox_input(&url, &g.settings.search_engine)
                            };
                            if couch::is_stremio_install_url(&resolved) {
                                let _ = proxy.send_event(UserEvent::CouchInstallAddonUrl {
                                    url: resolved,
                                    open_couch: true,
                                });
                            } else {
                                if let Some(t) = tabs.iter_mut().find(|t| t.id == active_tab_id) {
                                    t.url = resolved.clone();
                                    t.blocked_count = 0;
                                    let _ = t.webview.load_url(&to_webview_url(&resolved));
                                }
                                let g = data.read().unwrap();
                                sync_chrome_ui(&chrome_webview, &tabs, active_tab_id, &split_groups, &g);
                            }
                        }
                        IpcMsg::NavBack => {
                            if let Some(t) = tabs.iter().find(|t| t.id == active_tab_id) {
                                let _ = t.webview.evaluate_script("history.back()");
                            }
                        }
                        IpcMsg::NavForward => {
                            if let Some(t) = tabs.iter().find(|t| t.id == active_tab_id) {
                                let _ = t.webview.evaluate_script("history.forward()");
                            }
                        }
                        IpcMsg::NavReload => {
                            dropdown_extra = 0;
                            CHROME_DROPDOWN_RECT.with(|c| c.set(None));let g = data.read().unwrap();
                            let ch = chrome_height(&g, find_bar_open, dl_bar_open, default_browser_bar_open);
                            layout_views(&window, &chrome_webview, &tabs, active_tab_id, &split_groups, ch, 0);
                            if let Some(t) = tabs.iter().find(|t| t.id == active_tab_id) {
                                let _ = t.webview.evaluate_script("location.reload()");
                            }
                        }
                        IpcMsg::NewTab { url } => {
                            let target = match url {
                                Some(raw) => {
                                    let g = data.read().unwrap();
                                    resolve_omnibox_input(&raw, &g.settings.search_engine)
                                }
                                None => "grid://newtab".to_string(),
                            };
                            let _ = proxy.send_event(UserEvent::OpenNewTab { url: target });
                        }
                        IpcMsg::SwitchTab { id } => {
                            if tabs.iter().any(|t| t.id == id) {
                                let _s = perf::span("tab.switch");
                                if !ext_popup_for.is_empty() {
                                    if let Some(wv) = &ext_popup {
                                        let _ = wv.set_visible(false);
                                    }
                                    ext_popup_for.clear();
                                    invalidate_layout_cache();
                                }
                                active_tab_id = id;
                                active_tab_atomic.store(active_tab_id, std::sync::atomic::Ordering::Relaxed);
                                dropdown_extra = 0;
                                CHROME_DROPDOWN_RECT.with(|c| c.set(None));let g = data.read().unwrap();
                                let ch = chrome_height(&g, find_bar_open, dl_bar_open, default_browser_bar_open);
                                invalidate_divider_z();
                                layout_views(&window, &chrome_webview, &tabs, active_tab_id, &split_groups, ch, 0);
                                sync_chrome_ui(&chrome_webview, &tabs, active_tab_id, &split_groups, &g);
                                refresh_controller_focus(&window, &tabs, active_tab_id, &mut ctrl_host_focused);
                                if let Some(t) = tabs.iter().find(|t| t.id == active_tab_id) {
                                    let _ = t.webview.focus();
                                }
                            }
                        }
                        IpcMsg::CloseTab { id } => {
                            if let Some(pos) = tabs.iter().position(|t| t.id == id) {
                                let _s = perf::span("tab.close");
                                let removed = tabs.remove(pos);
                                let was_couch = removed.url.starts_with("grid://couch");
                                LAYOUT_CACHE.with(|c| c.borrow_mut().remove_tab(id));
                                closed_urls.push(removed.url);
                                if was_couch && !tabs.iter().any(|t| t.url.starts_with("grid://couch")) {
                                    let auto_clear = data
                                        .read()
                                        .map(|g| g.couch.settings.auto_clear_cache)
                                        .unwrap_or(true);
                                    if let Some(s) = couch_streamer.clone() {
                                        let proxy_cc = proxy.clone();
                                        std::thread::spawn(move || {
                                            let (freed, rem) = s.stop_active_stream(auto_clear);
                                            let _ = proxy_cc.send_event(UserEvent::CouchCacheCleared {
                                                tab_id: None,
                                                freed_bytes: freed,
                                                remaining_bytes: rem,
                                            });
                                        });
                                    }
                                }
                                split_groups.retain(|sg| sg.left_id != id && sg.right_id != id);
                                if tabs.is_empty() {
                                    prepare_for_exit(&data, &tabs, &window);
                                    *control_flow = ControlFlow::Exit;
                                    return;
                                } else if active_tab_id == id {
                                    let next_idx = pos.min(tabs.len() - 1);
                                    active_tab_id = tabs[next_idx].id;
                                    active_tab_atomic.store(active_tab_id, std::sync::atomic::Ordering::Relaxed);
                                }
                                dropdown_extra = 0;
                                CHROME_DROPDOWN_RECT.with(|c| c.set(None));let g = data.read().unwrap();
                                let ch = chrome_height(&g, find_bar_open, dl_bar_open, default_browser_bar_open);
                                layout_views(&window, &chrome_webview, &tabs, active_tab_id, &split_groups, ch, 0);
                                sync_chrome_ui(&chrome_webview, &tabs, active_tab_id, &split_groups, &g);
                                drop(g);
                                refresh_controller_focus(&window, &tabs, active_tab_id, &mut ctrl_host_focused);
                                if let Some(t) = tabs.iter().find(|t| t.id == active_tab_id) {
                                    let _ = t.webview.focus();
                                }
                                save_last_session(&data, &tabs);
                            }
                        }
                        IpcMsg::DetachTab { id } => {
                            if tabs.len() > 1
                                && let Some(pos) = tabs.iter().position(|t| t.id == id)
                                && let Ok(exe) = std::env::current_exe()
                            {
                                let url = tabs[pos].url.clone();
                                if std::process::Command::new(exe).arg(&url).spawn().is_ok() {
                                    tabs.remove(pos);
                                    LAYOUT_CACHE.with(|c| c.borrow_mut().remove_tab(id));
                                    split_groups.retain(|sg| sg.left_id != id && sg.right_id != id);
                                    if active_tab_id == id {
                                        let next_idx = pos.min(tabs.len() - 1);
                                        active_tab_id = tabs[next_idx].id;
                                        active_tab_atomic.store(active_tab_id, std::sync::atomic::Ordering::Relaxed);
                                    }
                                    let g = data.read().unwrap();
                                    let ch = chrome_height(&g, find_bar_open, dl_bar_open, default_browser_bar_open);
                                    layout_views(&window, &chrome_webview, &tabs, active_tab_id, &split_groups, ch, 0);
                                    sync_chrome_ui(&chrome_webview, &tabs, active_tab_id, &split_groups, &g);
                                    refresh_controller_focus(&window, &tabs, active_tab_id, &mut ctrl_host_focused);
                                    if let Some(t) = tabs.iter().find(|t| t.id == active_tab_id) {
                                        let _ = t.webview.focus();
                                    }
                                }
                            }
                        }
                        IpcMsg::SplitTabs { source_id, target_id } => {
                            if source_id != target_id
                                && tabs.iter().any(|t| t.id == source_id)
                                && tabs.iter().any(|t| t.id == target_id)
                            {
                                let _s = perf::span("split.tabs");
                                split_groups.retain(|sg| {
                                    sg.left_id != source_id
                                        && sg.right_id != source_id
                                        && sg.left_id != target_id
                                        && sg.right_id != target_id
                                });
                                if let Some(src_pos) = tabs.iter().position(|t| t.id == source_id) {
                                    let src_tab = tabs.remove(src_pos);
                                    if let Some(tgt_pos) = tabs.iter().position(|t| t.id == target_id) {
                                        tabs.insert(tgt_pos + 1, src_tab);
                                    } else {
                                        tabs.push(src_tab);
                                    }
                                }
                                let stored_ratio = {
                                    let g = data.read().unwrap();
                                    split_view::clamp_ratio(g.settings.split_ratio)
                                };
                                split_groups.push(SplitGroup {
                                    left_id: target_id,
                                    right_id: source_id,
                                    ratio: stored_ratio,
                                });
                                active_tab_id = source_id;
                                active_tab_atomic.store(active_tab_id, std::sync::atomic::Ordering::Relaxed);
                                dropdown_extra = 0;
                                CHROME_DROPDOWN_RECT.with(|c| c.set(None));let g = data.read().unwrap();
                                let ch = chrome_height(&g, find_bar_open, dl_bar_open, default_browser_bar_open);
                                invalidate_divider_z();
                                layout_views(&window, &chrome_webview, &tabs, active_tab_id, &split_groups, ch, 0);
                                sync_chrome_ui(&chrome_webview, &tabs, active_tab_id, &split_groups, &g);
                                refresh_controller_focus(&window, &tabs, active_tab_id, &mut ctrl_host_focused);
                            }
                        }
                        IpcMsg::UnsplitTab { id } => {
                            let _s = perf::span("split.unsplit");
                            split_groups.retain(|sg| sg.left_id != id && sg.right_id != id);
                            let g = data.read().unwrap();
                            let ch = chrome_height(&g, find_bar_open, dl_bar_open, default_browser_bar_open);
                            layout_views(&window, &chrome_webview, &tabs, active_tab_id, &split_groups, ch, dropdown_extra);
                            sync_chrome_ui(&chrome_webview, &tabs, active_tab_id, &split_groups, &g);
                        }
                        IpcMsg::SwapSplit { id } => {
                            if let Some(sg) = split_groups
                                .iter_mut()
                                .find(|sg| sg.left_id == id || sg.right_id == id)
                            {
                                let _s = perf::span("split.swap");
                                std::mem::swap(&mut sg.left_id, &mut sg.right_id);
                                sg.ratio = split_view::clamp_ratio(1.0 - sg.ratio);
                                persist_split_ratio(&data, sg.ratio);
                                let left = sg.left_id;
                                let right = sg.right_id;
                                if let Some(l_pos) = tabs.iter().position(|t| t.id == left)
                                    && let Some(r_pos) = tabs.iter().position(|t| t.id == right)
                                    && r_pos < l_pos
                                {
                                    tabs.swap(l_pos, r_pos);
                                }
                                let g = data.read().unwrap();
                                let ch = chrome_height(&g, find_bar_open, dl_bar_open, default_browser_bar_open);
                                invalidate_divider_z();
                                layout_views(&window, &chrome_webview, &tabs, active_tab_id, &split_groups, ch, dropdown_extra);
                                sync_chrome_ui(&chrome_webview, &tabs, active_tab_id, &split_groups, &g);
                            }
                        }
                        IpcMsg::SetSplitRatio { ratio } => {
                            let clamped = split_view::clamp_ratio(ratio);
                            if let Some(sg) = split_groups
                                .iter_mut()
                                .find(|sg| sg.left_id == active_tab_id || sg.right_id == active_tab_id)
                            {
                                let sr_start = perf::start();
                                sg.ratio = clamped;
                                {
                                    let _s_pr = perf::span("split.persist_ratio");
                                    persist_split_ratio(&data, clamped);
                                }
                                let g = data.read().unwrap();
                                let ch = chrome_height(&g, find_bar_open, dl_bar_open, default_browser_bar_open);
                                {
                                    let _s_lv = perf::span("split.layout_views");
                                    layout_views(&window, &chrome_webview, &tabs, active_tab_id, &split_groups, ch, dropdown_extra);
                                }
                                if let Some(t) = sr_start {
                                    let dur = t.elapsed();
                                    perf::record("split.resize", dur, "");
                                    perf::inc_split_resize(dur.as_micros().min(u64::MAX as u128) as u64);
                                    perf::maybe_flush_counters();
                                }
                            }
                        }
                        IpcMsg::ReorderTab { source_id, target_id, after } => {
                            if source_id != target_id
                                && let Some(src_pos) = tabs.iter().position(|t| t.id == source_id)
                            {
                                // Unsplit if dragging a tab out of a split pair unless reordering within same pair
                                let same_pair = split_groups.iter().any(|sg| {
                                    (sg.left_id == source_id && sg.right_id == target_id)
                                        || (sg.right_id == source_id && sg.left_id == target_id)
                                });
                                if !same_pair {
                                    split_groups.retain(|sg| sg.left_id != source_id && sg.right_id != source_id);
                                }
                                let moved = tabs.remove(src_pos);
                                if let Some(tgt_pos) = tabs.iter().position(|t| t.id == target_id) {
                                    let insert_idx = if after { tgt_pos + 1 } else { tgt_pos };
                                    tabs.insert(insert_idx.min(tabs.len()), moved);
                                } else {
                                    tabs.push(moved);
                                }
                                let g = data.read().unwrap();
                                let ch = chrome_height(&g, find_bar_open, dl_bar_open, default_browser_bar_open);
                                invalidate_divider_z();
                                layout_views(&window, &chrome_webview, &tabs, active_tab_id, &split_groups, ch, 0);
                                sync_chrome_ui(&chrome_webview, &tabs, active_tab_id, &split_groups, &g);
                            }
                        }
                        IpcMsg::QueryWindows => {
                            refresh_other_windows_async(&proxy);
                        }
                        IpcMsg::RejoinTab { tab_id, target_pid } => {
                            let urls: Vec<String> = match tab_id {
                                Some(id) => tabs.iter().filter(|t| t.id == id).map(|t| t.url.clone()).collect(),
                                None => tabs.iter().map(|t| t.url.clone()).collect(),
                            };
                            if !urls.is_empty() && window_ipc::send_tabs_to_window(target_pid, urls).is_ok() {
                                if let Some(id) = tab_id {
                                    if let Some(pos) = tabs.iter().position(|t| t.id == id) {
                                        tabs.remove(pos);
                                        LAYOUT_CACHE.with(|c| c.borrow_mut().remove_tab(id));
                                        split_groups.retain(|sg| sg.left_id != id && sg.right_id != id);
                                    }
                                    if tabs.is_empty() {
                                        window_ipc::cleanup_self();
                                        window.set_visible(false);
                                        perf::flush_counters();
                                        *control_flow = ControlFlow::Exit;
                                        return;
                                    }
                                    if active_tab_id == id {
                                        active_tab_id = tabs[0].id;
                                        active_tab_atomic.store(active_tab_id, std::sync::atomic::Ordering::Relaxed);
                                    }
                                    publish_self_window(ipc_port, &tabs, active_tab_id);
                                    let g = data.read().unwrap();
                                    let ch = chrome_height(&g, find_bar_open, dl_bar_open, default_browser_bar_open);
                                    layout_views(&window, &chrome_webview, &tabs, active_tab_id, &split_groups, ch, 0);
                                    sync_chrome_ui(&chrome_webview, &tabs, active_tab_id, &split_groups, &g);
                                    refresh_controller_focus(&window, &tabs, active_tab_id, &mut ctrl_host_focused);
                                } else {
                                    window_ipc::cleanup_self();
                                    window.set_visible(false);
                                    perf::flush_counters();
                                    *control_flow = ControlFlow::Exit;
                                }
                            }
                        }
                        IpcMsg::RestoreSession => {
                            let urls: Vec<String> = {
                                let mut g = data.write().unwrap();
                                let u = g.pending_restore_session.clone();
                                g.pending_restore_session.clear();
                                g.last_session.clear();
                                g.save();
                                u
                            };
                            if !urls.is_empty() {
                                let single_newtab = tabs.len() == 1
                                    && tabs[0].url == "grid://newtab";
                                for (i, url) in urls.into_iter().enumerate() {
                                    if i == 0 && single_newtab {
                                        if let Some(t) = tabs.iter().find(|t| t.id == active_tab_id) {
                                            let _ = t.webview.load_url(&to_webview_url(&url));
                                        }
                                    } else {
                                        let _ = proxy.send_event(UserEvent::OpenNewTab { url });
                                    }
                                }
                            }
                        }
                        IpcMsg::DismissRestoreSession => {
                            let mut g = data.write().unwrap();
                            g.pending_restore_session.clear();
                            g.last_session.clear();
                            g.save();
                        }
                        IpcMsg::SetDefaultBrowser => {
                            default_browser_bar_open = false;
                            DEFAULT_BROWSER_BAR_OPEN
                                .store(false, std::sync::atomic::Ordering::Relaxed);
                            let mut g = data.write().unwrap();
                            if !g.settings.default_browser_prompt_dismissed {
                                g.settings.default_browser_prompt_dismissed = true;
                                g.save();
                            }
                            let ch = chrome_height(&g, find_bar_open, dl_bar_open, default_browser_bar_open);
                            layout_views(&window, &chrome_webview, &tabs, active_tab_id, &split_groups, ch, dropdown_extra);
                            sync_chrome_ui(&chrome_webview, &tabs, active_tab_id, &split_groups, &g);
                            drop(g);
                            let proxy_db = proxy.clone();
                            std::thread::spawn(move || {
                                let message = match std::env::current_exe() {
                                    Ok(exe) => match default_browser::request_set_default_browser(&exe) {
                                        Ok(m) => m,
                                        Err(e) => e,
                                    },
                                    Err(e) => format!("Could not locate executable: {e}"),
                                };
                                let is_default = default_browser::is_default_browser();
                                let _ = proxy_db.send_event(UserEvent::DefaultBrowserStatus {
                                    is_default,
                                    message,
                                });
                            });
                        }
                        IpcMsg::DismissDefaultBrowserPrompt => {
                            default_browser_bar_open = false;
                            DEFAULT_BROWSER_BAR_OPEN
                                .store(false, std::sync::atomic::Ordering::Relaxed);
                            let mut g = data.write().unwrap();
                            g.settings.default_browser_prompt_dismissed = true;
                            g.save();
                            let ch = chrome_height(&g, find_bar_open, dl_bar_open, default_browser_bar_open);
                            layout_views(&window, &chrome_webview, &tabs, active_tab_id, &split_groups, ch, dropdown_extra);
                            sync_chrome_ui(&chrome_webview, &tabs, active_tab_id, &split_groups, &g);
                        }
                        IpcMsg::ToggleBookmark => {
                            if let Some(t) = tabs.iter().find(|t| t.id == active_tab_id) {
                                let mut g = data.write().unwrap();
                                g.toggle_bookmark(t.title.clone(), t.url.clone());
                                let ch = chrome_height(&g, find_bar_open, dl_bar_open, default_browser_bar_open);
                                layout_views(&window, &chrome_webview, &tabs, active_tab_id, &split_groups, ch, 0);
                                sync_chrome_ui(&chrome_webview, &tabs, active_tab_id, &split_groups, &g);
                            }
                        }
                        IpcMsg::ToggleAdblock => {
                            let (enabled, total) = {
                                let mut g = data.write().unwrap();
                                g.settings.adblock_enabled = !g.settings.adblock_enabled;
                                g.save();
                                sync_shared_blocker(&shared_blocker, &g);
                                sync_chrome_ui(&chrome_webview, &tabs, active_tab_id, &split_groups, &g);
                                (g.settings.adblock_enabled, g.total_ads_blocked)
                            };
                            for t in &tabs {
                                platform::refresh_adblock(&t.webview, &shared_blocker);
                                if t.url.starts_with("grid://newtab")
                                    || t.url.starts_with("grid://search")
                                    || t.url.starts_with("grid://home")
                                {
                                    let js = format!(
                                        "window.__onAdblockUpdated && window.__onAdblockUpdated({enabled}, {total});"
                                    );
                                    let _ = t.webview.evaluate_script(&js);
                                }
                            }
                        }
                        IpcMsg::FindBarToggled { open } => {
                            find_bar_open = open;
                            let g = data.read().unwrap();
                            let ch = chrome_height(&g, find_bar_open, dl_bar_open, default_browser_bar_open);
                            layout_views(&window, &chrome_webview, &tabs, active_tab_id, &split_groups, ch, 0);
                        }
                        IpcMsg::OpenSettingsPopup => {
                            #[cfg(target_os = "linux")]
                            toggle_settings_popup(&window, &mut web_context, &proxy);
                        }
                        IpcMsg::CloseSettingsPopup => {
                            #[cfg(target_os = "linux")]
                            close_settings_popup();
                        }
                        IpcMsg::OpenDownloadsPopup => {
                            #[cfg(target_os = "linux")]
                            toggle_downloads_popup(&window, &mut web_context, &proxy);
                        }
                        IpcMsg::CloseDownloadsPopup => {
                            #[cfg(target_os = "linux")]
                            close_downloads_popup();
                        }
                        IpcMsg::ResizeSettingsPopup { width, height } => {
                            #[cfg(target_os = "linux")]
                            resize_settings_popup(width, height);
                            #[cfg(not(target_os = "linux"))]
                            let _ = (width, height);
                        }
                        IpcMsg::OmniboxDropdown { extra_height, x, y, w, h } => {
                            dropdown_extra = extra_height.min(4000);
                            let rect = match (x, y, w, h) {
                                (Some(x), Some(y), Some(w), Some(h)) if dropdown_extra > 0 && w > 0.0 && h > 0.0 => Some((x, y, w, h)),
                                _ => None,
                            };
                            let g = data.read().unwrap();
                            let ch = chrome_height(&g, find_bar_open, dl_bar_open, default_browser_bar_open);
                            if let Some((_, ry, _, rh)) = rect {
                                let needed = ((ry + rh + 8.0) as u32).saturating_sub(ch);
                                dropdown_extra = dropdown_extra.max(needed).min(4000);
                            }
                            CHROME_DROPDOWN_RECT.with(|c| c.set(rect));
                            layout_views(&window, &chrome_webview, &tabs, active_tab_id, &split_groups, ch, dropdown_extra);
                        }
                        IpcMsg::FindText { query, backwards } => {
                            if let Some(t) = tabs.iter().find(|t| t.id == active_tab_id) {
                                let q_json = serde_json::to_string(&query).unwrap_or_else(|_| "\"\"".to_string());
                                let js = format!(
                                    "window.find({q_json}, false, {backwards}, true, false, false, false);"
                                );
                                let _ = t.webview.evaluate_script(&js);
                            }
                        }
                        IpcMsg::PacmanScore { score, level } => {
                            let mut g = data.write().unwrap();
                            if score > g.pacman.high_score {
                                g.pacman.high_score = score;
                            }
                            if level > g.pacman.best_level {
                                g.pacman.best_level = level;
                            }
                            g.pacman.games_played += 1;
                            if score >= 2000 {
                                g.pacman.leaderboard.push(LeaderboardEntry {
                                    score,
                                    level,
                                    achieved_at: Utc::now(),
                                });
                                g.pacman.leaderboard.sort_by_key(|a| std::cmp::Reverse(a.score));
                                g.pacman.leaderboard.truncate(5);
                            }
                            g.save();
                            let pac_json = serde_json::to_string(&g.pacman).unwrap_or_else(|_| "{}".to_string());
                            drop(g);
                            let js = format!("window.__onProfileUpdated && window.__onProfileUpdated({});", pac_json);
                            for t in &tabs {
                                if t.url.starts_with("grid://newtab")
                                    || t.url.starts_with("grid://arcade")
                                    || t.url.starts_with("grid://offline")
                                    || t.url.starts_with("grid://settings")
                                {
                                    let _ = t.webview.evaluate_script(&js);
                                }
                            }
                        }
                        IpcMsg::InvadersScore { score, level } => {
                            let mut g = data.write().unwrap();
                            if score > g.invaders.high_score {
                                g.invaders.high_score = score;
                            }
                            if level > g.invaders.best_level {
                                g.invaders.best_level = level;
                            }
                            g.invaders.games_played += 1;
                            if score >= 500 {
                                g.invaders.leaderboard.push(LeaderboardEntry {
                                    score,
                                    level,
                                    achieved_at: Utc::now(),
                                });
                                g.invaders.leaderboard.sort_by_key(|a| std::cmp::Reverse(a.score));
                                g.invaders.leaderboard.truncate(5);
                            }
                            g.save();
                            let inv_json = serde_json::to_string(&g.invaders).unwrap_or_else(|_| "{}".to_string());
                            drop(g);
                            let js = format!("window.__onInvadersProfileUpdated && window.__onInvadersProfileUpdated({});", inv_json);
                            for t in &tabs {
                                if t.url.starts_with("grid://newtab")
                                    || t.url.starts_with("grid://arcade")
                                    || t.url.starts_with("grid://settings")
                                {
                                    let _ = t.webview.evaluate_script(&js);
                                }
                            }
                        }
                        IpcMsg::ChessScore { score, level } => {
                            let mut g = data.write().unwrap();
                            if score > g.chess.high_score {
                                g.chess.high_score = score;
                            }
                            if level > g.chess.best_level {
                                g.chess.best_level = level;
                            }
                            g.chess.games_played += 1;
                            if score >= 500 {
                                g.chess.leaderboard.push(LeaderboardEntry {
                                    score,
                                    level,
                                    achieved_at: Utc::now(),
                                });
                                g.chess.leaderboard.sort_by_key(|a| std::cmp::Reverse(a.score));
                                g.chess.leaderboard.truncate(5);
                            }
                            g.save();
                            let chess_json = serde_json::to_string(&g.chess).unwrap_or_else(|_| "{}".to_string());
                            drop(g);
                            let js = format!("window.__onChessProfileUpdated && window.__onChessProfileUpdated({});", chess_json);
                            for t in &tabs {
                                if t.url.starts_with("grid://newtab")
                                    || t.url.starts_with("grid://arcade")
                                    || t.url.starts_with("grid://settings")
                                {
                                    let _ = t.webview.evaluate_script(&js);
                                }
                            }
                        }
                        IpcMsg::ClaimUsername { username } => {
                            let clean: String = username
                                .trim()
                                .chars()
                                .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                                .take(20)
                                .collect();
                            if clean.len() >= 2 {
                                let mut g = data.write().unwrap();
                                g.pacman.username = Some(clean.clone());
                                g.save();
                                sync_chrome_ui(&chrome_webview, &tabs, active_tab_id, &split_groups, &g);
                                let pac_json = serde_json::to_string(&g.pacman).unwrap_or_else(|_| "{}".to_string());
                                if let Some(t) = tabs.iter().find(|t| t.id == active_tab_id) {
                                    if t.url.starts_with("grid://settings") {
                                        let _ = t.webview.evaluate_script("location.reload()");
                                    } else {
                                        let js = format!("window.__onProfileUpdated && window.__onProfileUpdated({});", pac_json);
                                        let _ = t.webview.evaluate_script(&js);
                                    }
                                }
                            }
                        }
                        IpcMsg::FocusTab => {
                            dropdown_extra = 0;
                            CHROME_DROPDOWN_RECT.with(|c| c.set(None));let g = data.read().unwrap();
                            let ch = chrome_height(&g, find_bar_open, dl_bar_open, default_browser_bar_open);
                            layout_views(&window, &chrome_webview, &tabs, active_tab_id, &split_groups, ch, 0);
                            if let Some(t) = tabs.iter().find(|t| t.id == active_tab_id) {
                                let _ = t.webview.focus();
                            }
                        }
                        IpcMsg::SaveToDocuments => {
                            let (dir, filename, save_json) = {
                                let g = data.read().unwrap();
                                (
                                    BrowserData::saves_dir_path(),
                                    g.save_file_name(),
                                    g.export_save_json(),
                                )
                            };
                            let file_path = dir.join(&filename);
                            let res = std::fs::write(&file_path, save_json);
                            #[cfg(target_os = "windows")]
                            if res.is_ok() {
                                use std::os::windows::process::CommandExt;
                                let arg = format!("/select,\"{}\"", file_path.display());
                                let _ = std::process::Command::new("explorer.exe")
                                    .raw_arg(&arg)
                                    .spawn();
                            }
                            #[cfg(target_os = "linux")]
                            if res.is_ok()
                                && let Some(parent) = file_path.parent()
                            {
                                let _ = std::process::Command::new("xdg-open")
                                    .arg(parent)
                                    .spawn();
                            }
                            if let Some(t) = tabs.iter().find(|t| t.id == active_tab_id) {
                                let msg = match res {
                                    Ok(()) => format!("Saved {filename} in profiles\\saves"),
                                    Err(e) => format!("Could not save: {e}"),
                                };
                                let msg_json = serde_json::to_string(&msg).unwrap_or_else(|_| "\"Saved\"".to_string());
                                let js = format!("window.__onSaveStatus && window.__onSaveStatus({msg_json});");
                                let _ = t.webview.evaluate_script(&js);
                            }
                        }
                        IpcMsg::LoadFromDocuments => {
                            let dir = BrowserData::saves_dir_path();
                            let picked = rfd::FileDialog::new()
                                .set_title("Load Grid Save")
                                .set_directory(&dir)
                                .add_filter("Grid Save", &["grid", "pacbrowse", "json"])
                                .pick_file();
                            if let Some(path) = picked {
                                let res = match std::fs::read_to_string(&path) {
                                    Ok(raw_json) => {
                                        let mut g = data.write().unwrap();
                                        let r = g.import_save_json(&raw_json);
                                        if r.is_ok() {
                                            let ch = chrome_height(&g, find_bar_open, dl_bar_open, default_browser_bar_open);
                                            layout_views(&window, &chrome_webview, &tabs, active_tab_id, &split_groups, ch, 0);
                                            sync_chrome_ui(&chrome_webview, &tabs, active_tab_id, &split_groups, &g);
                                        }
                                        r
                                    }
                                    Err(e) => Err(format!("Could not read file: {e}")),
                                };
                                if let Some(t) = tabs.iter().find(|t| t.id == active_tab_id) {
                                    match res {
                                        Ok(()) => {
                                            let _ = t.webview.evaluate_script("location.reload()");
                                        }
                                        Err(err) => {
                                            let err_json = serde_json::to_string(&err).unwrap_or_else(|_| "\"Invalid save\"".to_string());
                                            let js = format!("window.__onSaveStatus && window.__onSaveStatus({err_json});");
                                            let _ = t.webview.evaluate_script(&js);
                                        }
                                    }
                                }
                            }
                        }
                        IpcMsg::GetExtensions => {
                            platform::list_extensions(&chrome_webview, proxy.clone());
                        }
                        IpcMsg::AddExtension => {
                            let picked = rfd::FileDialog::new()
                                .set_title("Select Unpacked Chrome Extension Folder")
                                .pick_folder();
                            if let Some(folder) = picked {
                                platform::add_extension(
                                    &chrome_webview,
                                    &folder,
                                    &extensions_dir,
                                    proxy.clone(),
                                );
                            }
                        }
                        IpcMsg::InstallWebstoreExtension { input } => {
                            if let Some(ext_id) = extensions::parse_webstore_extension_id(&input) {
                                let dir = extensions_dir.clone();
                                let proxy_ext = proxy.clone();
                                std::thread::spawn(move || {
                                    match extensions::download_and_unpack_webstore_extension(&ext_id, &dir) {
                                        Ok((unpacked_dir, info)) => {
                                            let _ = proxy_ext.send_event(UserEvent::ExtensionUnpacked {
                                                id: ext_id,
                                                unpacked_dir,
                                                info,
                                            });
                                        }
                                        Err(err) => {
                                            let _ = proxy_ext.send_event(UserEvent::ExtensionStatus {
                                                ok: false,
                                                message: err,
                                            });
                                        }
                                    }
                                });
                            } else {
                                let _ = proxy.send_event(UserEvent::ExtensionStatus {
                                    ok: false,
                                    message: "Enter a valid Chrome Web Store extension URL or 32-character extension ID.".to_string(),
                                });
                            }
                        }
                        IpcMsg::InstallExtensionArchive => {
                            let picked = rfd::FileDialog::new()
                                .set_title("Select Chrome Extension (.crx or .zip)")
                                .add_filter("Chrome Extension", &["crx", "zip"])
                                .pick_file();
                            if let Some(archive_path) = picked {
                                let dir = extensions_dir.clone();
                                let proxy_ext = proxy.clone();
                                std::thread::spawn(move || {
                                    match extensions::install_archive_file(&archive_path, &dir) {
                                        Ok((id, unpacked_dir, info)) => {
                                            let _ = proxy_ext.send_event(UserEvent::ExtensionUnpacked {
                                                id,
                                                unpacked_dir,
                                                info,
                                            });
                                        }
                                        Err(err) => {
                                            let _ = proxy_ext.send_event(UserEvent::ExtensionStatus {
                                                ok: false,
                                                message: err,
                                            });
                                        }
                                    }
                                });
                            }
                        }
                        IpcMsg::ToggleExtension { id, enabled } => {
                            platform::set_extension_enabled(&chrome_webview, &id, enabled, proxy.clone());
                        }
                        IpcMsg::RemoveExtension { id } => {
                            // A removed extension must not stay pinned or
                            // keep its popup overlay alive.
                            if ext_popup_for == id {
                                if let Some(wv) = &ext_popup {
                                    let _ = wv.set_visible(false);
                                }
                                ext_popup_for.clear();
                                invalidate_layout_cache();
                            }
                            // Nor keep its side panel docked.
                            if side_panel_for == id {
                                close_side_panel_view();
                                side_panel_for.clear();
                                let ch = {
                                    let g = data.read().unwrap();
                                    chrome_height(&g, find_bar_open, dl_bar_open, default_browser_bar_open)
                                };
                                layout_views(&window, &chrome_webview, &tabs, active_tab_id, &split_groups, ch, dropdown_extra);
                            }
                            {
                                let mut g = data.write().unwrap();
                                if g.settings.is_extension_pinned(&id) {
                                    g.settings.set_extension_pinned(&id, false);
                                    g.save();
                                }
                            }
                            platform::remove_extension(&chrome_webview, &id, proxy.clone());
                        }
                        IpcMsg::PinExtension { id, pinned } => {
                            {
                                let mut g = data.write().unwrap();
                                g.settings.set_extension_pinned(&id, pinned);
                                g.save();
                            }
                            // Re-push the cached list with fresh pin flags
                            // so toolbar, panel and manager update in
                            // place — no page reload needed.
                            let mut list = cached_extensions
                                .read()
                                .map(|g| g.clone())
                                .unwrap_or_default();
                            {
                                let g = data.read().unwrap();
                                merge_extension_pins(&mut list, &g);
                            }
                            if let Ok(mut guard) = cached_extensions.write() {
                                *guard = list.clone();
                            }
                            let list_json = serde_json::to_string(&list).unwrap_or_else(|_| "[]".to_string());
                            let js = format!("window.__onExtensionsUpdated && window.__onExtensionsUpdated({list_json});");
                            let _ = chrome_webview.evaluate_script(&js);
                            for t in &tabs {
                                if t.url.starts_with("grid://settings") {
                                    let _ = t.webview.evaluate_script(&js);
                                }
                            }
                        }
                        IpcMsg::OpenExtensionPopup { id } => {
                            // Re-entrancy guard: wry/WebView2 calls on
                            // this path can pump the Windows message
                            // queue, which can deliver a second click's
                            // IPC before the first open finishes.
                            // Interleaved show/hide calls on the overlay
                            // are a freeze risk, so a click that arrives
                            // mid-open is dropped.
                            if ext_popup_busy {
                                // dropped: an open for a previous click is in flight
                            } else {
                            ext_popup_busy = true;
                            // Clicking the same extension again closes its
                            // docked side panel, like Chrome.
                            if side_panel_for == id {
                                close_side_panel_view();
                                side_panel_for.clear();
                                let ch = {
                                    let g = data.read().unwrap();
                                    chrome_height(&g, find_bar_open, dl_bar_open, default_browser_bar_open)
                                };
                                layout_views(&window, &chrome_webview, &tabs, active_tab_id, &split_groups, ch, dropdown_extra);
                            } else if ext_popup_for == id {
                                if let Some(wv) = &ext_popup {
                                    let _ = wv.set_visible(false);
                                }
                                ext_popup_for.clear();
                                invalidate_layout_cache();
                            } else {
                                let info = cached_extensions
                                    .read()
                                    .ok()
                                    .and_then(|g| {
                                        g.iter().find(|e| e.id == id).cloned()
                                    });
                                match info {
                                    Some(info) if !info.enabled => {
                                        let _ = proxy.send_event(UserEvent::ExtensionStatus {
                                            ok: false,
                                            message: format!(
                                                "'{}' is turned off. Enable it from the extensions panel to use it.",
                                                info.name
                                            ),
                                        });
                                    }
                                    Some(info) => {
                                        // Only native WebView2 (Windows) can
                                        // load chrome-extension:// pages.
                                        // Linux enriches popup/options paths
                                        // for display, but WebKitGTK has no
                                        // such scheme, so fall back to the
                                        // details/manager tab there instead
                                        // of a blank overlay.
                                        let target = if cfg!(target_os = "windows")
                                            && info.mode == "native"
                                        {
                                            extensions::resolve_open_target(
                                                &info.popup_path,
                                                &info.side_panel_path,
                                                &info.options_page,
                                            )
                                        } else {
                                            extensions::ExtensionOpenTarget::Details
                                        };
                                        match target {
                                            extensions::ExtensionOpenTarget::Details => {
                                                // No popup and no options
                                                // page: the management view
                                                // is the details surface. Open
                                                // it in a new tab rather than
                                                // navigating the current page
                                                // away.
                                                let _ = proxy.send_event(UserEvent::OpenNewTab {
                                                    url: "grid://settings#extensions".to_string(),
                                                });
                                            }
                                            extensions::ExtensionOpenTarget::SidePanel(rel) => {
                                                if let Some(wv) = &ext_popup {
                                                    let _ = wv.set_visible(false);
                                                }
                                                ext_popup_for.clear();
                                                // Dock the panel page in the
                                                // side-panel WebView beside
                                                // the active tab. The panel
                                                // WebView was warmed up
                                                // blank in the
                                                // ExtensionsUpdated handler,
                                                // so this is only a
                                                // load_url — no controller
                                                // work on the click path.
                                                // Crucially the panel page
                                                // is NOT the active tab: a
                                                // real host tab stays
                                                // active beside it, which
                                                // is the context side-panel
                                                // extensions expect (as a
                                                // full tab, Muse's panel
                                                // had no host tab to
                                                // connect to and stalled on
                                                // "Couldn't connect").
                                                if side_panel_has_webview() {
                                                    let url = format!(
                                                        "chrome-extension://{}/{rel}",
                                                        info.id
                                                    );
                                                    SIDE_PANEL_WV.with(|c| {
                                                        if let Some(wv) = c.borrow().as_ref() {
                                                            let _ = wv.load_url(&url);
                                                        }
                                                    });
                                                    SIDE_PANEL_OPEN.with(|c| c.set(true));
                                                    side_panel_for = info.id.clone();
                                                    let ch = {
                                                        let g = data.read().unwrap();
                                                        chrome_height(&g, find_bar_open, dl_bar_open, default_browser_bar_open)
                                                    };
                                                    invalidate_layout_cache();
                                                    layout_views(&window, &chrome_webview, &tabs, active_tab_id, &split_groups, ch, dropdown_extra);
                                                    SIDE_PANEL_WV.with(|c| {
                                                        if let Some(wv) = c.borrow().as_ref() {
                                                            let _ = wv.focus();
                                                        }
                                                    });
                                                } else {
                                                    // The panel WebView was
                                                    // not warmed up (warm-up
                                                    // failed). Never build a
                                                    // WebView2 controller
                                                    // synchronously inside
                                                    // this click handler —
                                                    // fall back to the v0.3.2
                                                    // tab behaviour and say
                                                    // so.
                                                    let _ = proxy.send_event(UserEvent::ExtensionStatus {
                                                        ok: true,
                                                        message: format!(
                                                            "'{}' is a side-panel extension; opening its panel in a tab.",
                                                            info.name
                                                        ),
                                                    });
                                                    let _ = proxy.send_event(UserEvent::OpenNewTab {
                                                        url: format!(
                                                            "chrome-extension://{}/{rel}",
                                                            info.id
                                                        ),
                                                    });
                                                }
                                            }
                                            extensions::ExtensionOpenTarget::Options(rel) => {
                                                if !ext_popup_for.is_empty() {
                                                    if let Some(wv) = &ext_popup {
                                                        let _ = wv.set_visible(false);
                                                    }
                                                    ext_popup_for.clear();
                                                    invalidate_layout_cache();
                                                }
                                                // Options pages get a full-size
                                                // tab, not the popup-sized box.
                                                let _ = proxy.send_event(UserEvent::OpenNewTab {
                                                    url: format!(
                                                        "chrome-extension://{}/{rel}",
                                                        info.id
                                                    ),
                                                });
                                            }
                                            extensions::ExtensionOpenTarget::Popup(rel) => {
                                                let url = format!("chrome-extension://{}/{rel}", info.id);
                                                let ch = {
                                                    let g = data.read().unwrap();
                                                    chrome_height(&g, find_bar_open, dl_bar_open, default_browser_bar_open)
                                                };
                                                let rect = ext_popup_rect(&window, ch);
                                                if let Some(wv) = &ext_popup {
                                                    let _ = wv.set_bounds(rect);
                                                    let _ = wv.load_url(&url);
                                                    let _ = wv.set_visible(true);
                                                    platform::bring_to_front(wv);
                                                    ext_popup_for = info.id.clone();
                                                    invalidate_layout_cache();
                                                } else {
                                                    // The overlay was not warmed
                                                    // up (warm-up failed, or the
                                                    // list arrived without this
                                                    // extension in it). Never
                                                    // build a WebView2
                                                    // controller synchronously
                                                    // inside this click handler
                                                    // with an extension page as
                                                    // its first load — that is
                                                    // the freeze this arm used
                                                    // to risk. Fall back to a
                                                    // normal tab (the app's
                                                    // proven creation path) and
                                                    // say so.
                                                    let _ = proxy.send_event(UserEvent::ExtensionStatus {
                                                        ok: false,
                                                        message: format!(
                                                            "Opening '{}' in a tab instead of the popup overlay.",
                                                            info.name
                                                        ),
                                                    });
                                                    let _ = proxy.send_event(UserEvent::OpenNewTab {
                                                        url: url.clone(),
                                                    });
                                                }
                                            }
                                        }
                                    }
                                    None => {}
                                }
                            }
                            ext_popup_busy = false;
                            }
                        }
                        IpcMsg::OpenExtensionOptions { id } => {
                            if !ext_popup_for.is_empty() {
                                if let Some(wv) = &ext_popup {
                                    let _ = wv.set_visible(false);
                                }
                                ext_popup_for.clear();
                                invalidate_layout_cache();
                            }
                            let info = cached_extensions
                                .read()
                                .ok()
                                .and_then(|g| g.iter().find(|e| e.id == id).cloned());
                            if let Some(info) = info {
                                let rel = info
                                    .options_page
                                    .trim()
                                    .trim_start_matches('/')
                                    .to_string();
                                if !info.enabled {
                                    let _ = proxy.send_event(UserEvent::ExtensionStatus {
                                        ok: false,
                                        message: format!(
                                            "'{}' is turned off. Enable it to open its options.",
                                            info.name
                                        ),
                                    });
                                } else if !rel.is_empty()
                                    && cfg!(target_os = "windows")
                                    && info.mode == "native"
                                {
                                    let _ = proxy.send_event(UserEvent::OpenNewTab {
                                        url: format!("chrome-extension://{}/{rel}", info.id),
                                    });
                                } else {
                                    // No options page, or this platform
                                    // cannot load chrome-extension://
                                    // pages (Linux/WebKitGTK): details tab.
                                    if !rel.is_empty() {
                                        let _ = proxy.send_event(UserEvent::ExtensionStatus {
                                            ok: false,
                                            message: format!(
                                                "Options pages for '{}' need Windows/WebView2; opening extension details instead.",
                                                info.name
                                            ),
                                        });
                                    }
                                    let _ = proxy.send_event(UserEvent::OpenNewTab {
                                        url: "grid://settings#extensions".to_string(),
                                    });
                                }
                            }
                        }
                        IpcMsg::CloseExtensionPopup => {
                            if !ext_popup_for.is_empty() {
                                if let Some(wv) = &ext_popup {
                                    let _ = wv.set_visible(false);
                                }
                                ext_popup_for.clear();
                                invalidate_layout_cache();
                            }
                        }
                        IpcMsg::ToggleWorkMode | IpcMsg::SetCrt { .. } => {
                            let (theme_json, arcade_theme_json) = {
                                let mut g = data.write().unwrap();
                                match msg {
                                    IpcMsg::SetCrt { enabled } => g.settings.crt_enabled = enabled,
                                    IpcMsg::ToggleWorkMode => {
                                        let in_arcade = tabs
                                            .iter()
                                            .find(|t| t.id == active_tab_id)
                                            .is_some_and(|t| t.url.starts_with("grid://arcade"));
                                        if in_arcade {
                                            g.settings.work_mode = true;
                                            if let Some(t) = tabs.iter_mut().find(|t| t.id == active_tab_id) {
                                                t.url = "grid://newtab".to_string();
                                                t.blocked_count = 0;
                                                let _ = t.webview.load_url(&to_webview_url("grid://newtab"));
                                            }
                                        } else {
                                            g.settings.work_mode = false;
                                            if let Some(t) = tabs.iter_mut().find(|t| t.id == active_tab_id) {
                                                t.url = "grid://arcade".to_string();
                                                t.blocked_count = 0;
                                                let _ = t.webview.load_url(&to_webview_url("grid://arcade"));
                                            }
                                        }
                                    }
                                    _ => {}
                                }
                                g.save();
                                sync_chrome_ui(&chrome_webview, &tabs, active_tab_id, &split_groups, &g);
                                (
                                    build_theme_json_value(&g.settings).to_string(),
                                    build_arcade_theme_json_value(&g.settings).to_string(),
                                )
                            };
                            let js = format!("window.__applyTheme && window.__applyTheme({});", theme_json);
                            let arcade_js = format!("window.__applyTheme && window.__applyTheme({});", arcade_theme_json);
                            for t in &tabs {
                                if t.url.starts_with("grid://") {
                                    let script = if is_arcade_page_url(&t.url) { &arcade_js } else { &js };
                                    let _ = t.webview.evaluate_script(script);
                                }
                            }
                        }
                        IpcMsg::UpdateSettings {
                            adblock_enabled,
                            cosmetic_filtering,
                            block_popups,
                            show_bookmarks_bar,
                            search_engine,
                            leaderboard_endpoint,
                            theme_accent,
                            theme_mode,
                            crt_enabled,
                            work_mode,
                            diagnostics_remote_debugging,
                            diagnostics_chrome_user_agent,
                            custom_accent,
                            custom_accent_2,
                            custom_bg,
                            cursor_style,
                            cursor_size,
                            cursor_on_web,
                            trail_style,
                            trail_trigger,
                            trail_intensity,
                            trail_color,
                        } => {
                            let mut g = data.write().unwrap();
                            g.settings.adblock_enabled = adblock_enabled;
                            g.settings.cosmetic_filtering = cosmetic_filtering;
                            g.settings.block_popups = block_popups;
                            g.settings.show_bookmarks_bar = show_bookmarks_bar;
                            g.settings.search_engine = search_engine;
                            if let Some(ep) = leaderboard_endpoint {
                                g.settings.leaderboard_endpoint = ep.trim().trim_end_matches('/').to_string();
                            }
                            if let Some(theme) = theme_accent {
                                g.settings.theme_accent = theme;
                            }
                            if let Some(mode) = theme_mode {
                                g.settings.theme_mode = mode;
                            }
                            if let Some(crt) = crt_enabled {
                                g.settings.crt_enabled = crt;
                            }
                            if let Some(wm) = work_mode {
                                g.settings.work_mode = wm;
                            }
                            // Diagnostics toggles are restart-required:
                            // they are only read at startup (see the
                            // WebView2 environment setup in `main`), so
                            // storing them here is the whole job.
                            if let Some(diag) = diagnostics_remote_debugging {
                                g.settings.diagnostics_remote_debugging = diag;
                            }
                            if let Some(ua) = diagnostics_chrome_user_agent {
                                g.settings.diagnostics_chrome_user_agent = ua;
                            }
                            if let Some(v) = custom_accent {
                                g.settings.custom_accent = state::sanitize_hex_color(&v);
                            }
                            if let Some(v) = custom_accent_2 {
                                g.settings.custom_accent_2 = state::sanitize_hex_color(&v);
                            }
                            if let Some(v) = custom_bg {
                                g.settings.custom_bg = state::sanitize_hex_color(&v);
                            }
                            if let Some(v) = cursor_style {
                                g.settings.cursor_style = state::normalize_cursor_style(&v);
                            }
                            if let Some(v) = cursor_size {
                                g.settings.cursor_size = state::normalize_cursor_size(&v);
                            }
                            if let Some(v) = cursor_on_web {
                                g.settings.cursor_on_web = v;
                            }
                            if let Some(v) = trail_style {
                                g.settings.trail_style = state::normalize_trail_style(&v);
                            }
                            if let Some(v) = trail_trigger {
                                g.settings.trail_trigger = state::normalize_trail_trigger(&v);
                            }
                            if let Some(v) = trail_intensity {
                                g.settings.trail_intensity = state::normalize_trail_intensity(&v);
                            }
                            if let Some(v) = trail_color {
                                g.settings.trail_color = state::normalize_trail_color(&v);
                            }
                            g.save();
                            sync_shared_blocker(&shared_blocker, &g);
                            let ch = chrome_height(&g, find_bar_open, dl_bar_open, default_browser_bar_open);
                            layout_views(&window, &chrome_webview, &tabs, active_tab_id, &split_groups, ch, dropdown_extra);
                            sync_chrome_ui(&chrome_webview, &tabs, active_tab_id, &split_groups, &g);
                            let theme_json = build_theme_json_value(&g.settings).to_string();
                            let arcade_theme_json = build_arcade_theme_json_value(&g.settings).to_string();
                            let js = format!("window.__applyTheme && window.__applyTheme({});", theme_json);
                            let arcade_js = format!("window.__applyTheme && window.__applyTheme({});", arcade_theme_json);
                            let web_cursor_js = build_web_cursor_inject_js(&g.settings);
                            #[cfg(not(target_os = "linux"))]
                            {
                                let div_cur_js = build_divider_cursor_js(&g.settings);
                                DIVIDER_CURSOR_JS.with(|cur| *cur.borrow_mut() = div_cur_js.clone());
                                SPLIT_DIVIDER_WV.with(|c| {
                                    if let Some(wv) = c.borrow().as_ref() {
                                        let _ = wv.evaluate_script(&div_cur_js);
                                    }
                                });
                            }
                            for t in &tabs {
                                platform::refresh_adblock(&t.webview, &shared_blocker);
                                platform::set_webview_color_scheme(&t.webview, &g.settings.theme_mode);
                                if t.url.starts_with("grid://") {
                                    let script = if is_arcade_page_url(&t.url) { &arcade_js } else { &js };
                                    let _ = t.webview.evaluate_script(script);
                                } else if t.url.starts_with("http://") || t.url.starts_with("https://") {
                                    let _ = t.webview.evaluate_script(&web_cursor_js);
                                }
                            }
                        }
                        IpcMsg::UpdatePacStyle { color, hat, trail } => {
                            let mut g = data.write().unwrap();
                            g.pacman.pac_style = state::PacStyle {
                                color: if color.trim().is_empty() { "#ffd700".to_string() } else { color },
                                hat: if hat.trim().is_empty() { "none".to_string() } else { hat },
                                trail: if trail.trim().is_empty() { "classic".to_string() } else { trail },
                            };
                            g.save();
                            sync_chrome_ui(&chrome_webview, &tabs, active_tab_id, &split_groups, &g);
                            let pac_json = serde_json::to_string(&g.pacman).unwrap_or_else(|_| "{}".to_string());
                            let js = format!("window.__onProfileUpdated && window.__onProfileUpdated({});", pac_json);
                            for t in &tabs {
                                platform::refresh_adblock(&t.webview, &shared_blocker);
                                platform::set_webview_color_scheme(&t.webview, &g.settings.theme_mode);
                                if t.url.starts_with("grid://") {
                                    let _ = t.webview.evaluate_script(&js);
                                }
                            }
                        }
                        IpcMsg::WhitelistAdd { domain } => {
                            let mut g = data.write().unwrap();
                            g.settings
                                .whitelisted_domains
                                .insert(domain.trim().to_ascii_lowercase());
                            g.save();
                            sync_shared_blocker(&shared_blocker, &g);
                            // Re-bake document-start scripts with the new
                            // whitelist before reloading, or the reload would
                            // still run the old prune/cosmetic on this domain.
                            for t in &tabs {
                                platform::refresh_adblock(&t.webview, &shared_blocker);
                            }
                            if let Some(t) = tabs.iter().find(|t| t.id == active_tab_id) {
                                let _ = t.webview.evaluate_script("location.reload()");
                            }
                        }
                        IpcMsg::WhitelistRemove { domain } => {
                            let mut g = data.write().unwrap();
                            g.settings
                                .whitelisted_domains
                                .remove(&domain.trim().to_ascii_lowercase());
                            g.save();
                            sync_shared_blocker(&shared_blocker, &g);
                            for t in &tabs {
                                platform::refresh_adblock(&t.webview, &shared_blocker);
                            }
                            if let Some(t) = tabs.iter().find(|t| t.id == active_tab_id) {
                                let _ = t.webview.evaluate_script("location.reload()");
                            }
                        }
                        IpcMsg::SaveCustomRules { rules } => {
                            let mut g = data.write().unwrap();
                            g.settings.custom_block_rules = rules;
                            g.save();
                            sync_shared_blocker(&shared_blocker, &g);
                        }
                        IpcMsg::SetVpn { enabled, config } => {
                            let config_text = config.unwrap_or_default();
                            {
                                let mut g = data.write().unwrap();
                                g.settings.vpn_wireguard_config = config_text.clone();
                                g.settings.vpn_enabled = enabled;
                                g.save();
                            }
                            // Tunnel bring-up can block on an elevation prompt;
                            // run it off the event-loop thread and report back.
                            let proxy_vpn = proxy.clone();
                            std::thread::spawn(move || {
                                let (ok, message) =
                                    match platform::set_vpn(enabled, &config_text) {
                                        Ok(m) => (true, m),
                                        Err(e) => (false, e),
                                    };
                                let _ = proxy_vpn.send_event(UserEvent::VpnStatus {
                                    ok,
                                    message,
                                    enabled,
                                });
                            });
                        }
                        IpcMsg::AddBookmark { title, url } => {
                            let mut g = data.write().unwrap();
                            let resolved = resolve_omnibox_input(&url, &g.settings.search_engine);
                            g.bookmarks.push(Bookmark {
                                id: format!("bm-{}", Utc::now().timestamp_millis()),
                                title,
                                url: resolved,
                                folder: None,
                                created_at: Utc::now(),
                            });
                            g.save();
                            let ch = chrome_height(&g, find_bar_open, dl_bar_open, default_browser_bar_open);
                            layout_views(&window, &chrome_webview, &tabs, active_tab_id, &split_groups, ch, dropdown_extra);
                            sync_chrome_ui(&chrome_webview, &tabs, active_tab_id, &split_groups, &g);
                            if let Some(t) = tabs.iter().find(|t| t.id == active_tab_id) {
                                let _ = t.webview.evaluate_script("location.reload()");
                            }
                        }
                        IpcMsg::DeleteBookmark { id } => {
                            let mut g = data.write().unwrap();
                            g.bookmarks.retain(|b| b.id != id);
                            g.save();
                            let ch = chrome_height(&g, find_bar_open, dl_bar_open, default_browser_bar_open);
                            layout_views(&window, &chrome_webview, &tabs, active_tab_id, &split_groups, ch, dropdown_extra);
                            sync_chrome_ui(&chrome_webview, &tabs, active_tab_id, &split_groups, &g);
                            if let Some(t) = tabs.iter().find(|t| t.id == active_tab_id) {
                                let _ = t.webview.evaluate_script("location.reload()");
                            }
                        }
                        IpcMsg::MoveBookmark {
                            source_id,
                            target_id,
                            mode,
                            folder_name,
                            source_folder,
                        } => {
                            if source_id != target_id {
                                let mut g = data.write().unwrap();
                                if let Some(ref sf) = source_folder {
                                    // Move all bookmarks in the dragged folder together
                                    let mut moved = Vec::new();
                                    let mut remaining = Vec::with_capacity(g.bookmarks.len());
                                    for b in g.bookmarks.drain(..) {
                                        if b.folder.as_deref() == Some(sf.as_str()) {
                                            moved.push(b);
                                        } else {
                                            remaining.push(b);
                                        }
                                    }
                                    if let Some(tgt_idx) = remaining.iter().position(|b| b.id == target_id) {
                                        if mode == "group" {
                                            let chosen = folder_name
                                                .map(|s| s.trim().to_string())
                                                .filter(|s| !s.is_empty())
                                                .or_else(|| remaining[tgt_idx].folder.clone())
                                                .unwrap_or_else(|| sf.clone());
                                            remaining[tgt_idx].folder = Some(chosen.clone());
                                            for m in &mut moved {
                                                m.folder = Some(chosen.clone());
                                            }
                                            let insert_at = tgt_idx + 1;
                                            remaining.splice(insert_at..insert_at, moved);
                                        } else {
                                            let insert_at = if mode == "after" { tgt_idx + 1 } else { tgt_idx };
                                            remaining.splice(insert_at..insert_at, moved);
                                        }
                                    } else {
                                        remaining.extend(moved);
                                    }
                                    g.bookmarks = remaining;
                                    g.save();
                                    sync_chrome_ui(&chrome_webview, &tabs, active_tab_id, &split_groups, &g);
                                } else if let Some(src_idx) = g.bookmarks.iter().position(|b| b.id == source_id) {
                                    let mut item = g.bookmarks.remove(src_idx);
                                    if let Some(tgt_idx) = g.bookmarks.iter().position(|b| b.id == target_id) {
                                        if mode == "group" {
                                            let target_folder = g.bookmarks[tgt_idx].folder.clone();
                                            let chosen = folder_name
                                                .map(|s| s.trim().to_string())
                                                .filter(|s| !s.is_empty())
                                                .or(target_folder)
                                                .unwrap_or_else(|| "New Folder".to_string());
                                            g.bookmarks[tgt_idx].folder = Some(chosen.clone());
                                            item.folder = Some(chosen);
                                            g.bookmarks.insert(tgt_idx + 1, item);
                                        } else {
                                            item.folder = g.bookmarks[tgt_idx].folder.clone();
                                            let insert_at = if mode == "after" { tgt_idx + 1 } else { tgt_idx };
                                            g.bookmarks.insert(insert_at, item);
                                        }
                                    } else {
                                        g.bookmarks.push(item);
                                    }
                                    g.save();
                                    sync_chrome_ui(&chrome_webview, &tabs, active_tab_id, &split_groups, &g);
                                    if let Some(t) = tabs.iter().find(|t| t.id == active_tab_id)
                                        && t.url.starts_with("grid://bookmarks")
                                    {
                                        let _ = t.webview.evaluate_script("location.reload()");
                                    }
                                }
                            }
                        }
                        IpcMsg::SetBookmarkFolder { id, folder } => {
                            let mut g = data.write().unwrap();
                            if let Some(b) = g.bookmarks.iter_mut().find(|b| b.id == id) {
                                b.folder = folder.map(|f| f.trim().to_string()).filter(|f| !f.is_empty());
                                g.save();
                                sync_chrome_ui(&chrome_webview, &tabs, active_tab_id, &split_groups, &g);
                                if let Some(t) = tabs.iter().find(|t| t.id == active_tab_id)
                                    && t.url.starts_with("grid://bookmarks")
                                {
                                    let _ = t.webview.evaluate_script("location.reload()");
                                }
                            }
                        }
                        IpcMsg::RenameBookmark { id, title } => {
                            let clean = title.trim().to_string();
                            if !clean.is_empty() {
                                let mut g = data.write().unwrap();
                                if let Some(b) = g.bookmarks.iter_mut().find(|b| b.id == id) {
                                    b.title = clean;
                                    g.save();
                                    sync_chrome_ui(&chrome_webview, &tabs, active_tab_id, &split_groups, &g);
                                    if let Some(t) = tabs.iter().find(|t| t.id == active_tab_id)
                                        && t.url.starts_with("grid://bookmarks")
                                    {
                                        let _ = t.webview.evaluate_script("location.reload()");
                                    }
                                }
                            }
                        }
                        IpcMsg::RenameBookmarkFolder { old_name, new_name } => {
                            let clean = new_name.trim().to_string();
                            if !clean.is_empty() {
                                let mut g = data.write().unwrap();
                                for b in &mut g.bookmarks {
                                    if b.folder.as_deref() == Some(old_name.as_str()) {
                                        b.folder = Some(clean.clone());
                                    }
                                }
                                g.save();
                                sync_chrome_ui(&chrome_webview, &tabs, active_tab_id, &split_groups, &g);
                                if let Some(t) = tabs.iter().find(|t| t.id == active_tab_id)
                                    && t.url.starts_with("grid://bookmarks")
                                {
                                    let _ = t.webview.evaluate_script("location.reload()");
                                }
                            }
                        }
                        IpcMsg::UngroupBookmarkFolder { folder } => {
                            let mut g = data.write().unwrap();
                            for b in &mut g.bookmarks {
                                if b.folder.as_deref() == Some(folder.as_str()) {
                                    b.folder = None;
                                }
                            }
                            g.save();
                            sync_chrome_ui(&chrome_webview, &tabs, active_tab_id, &split_groups, &g);
                            if let Some(t) = tabs.iter().find(|t| t.id == active_tab_id)
                                && t.url.starts_with("grid://bookmarks")
                            {
                                let _ = t.webview.evaluate_script("location.reload()");
                            }
                        }
                        IpcMsg::ImportBrowserBookmarks { browser_ids, include_logins } => {
                            let detected = state::detect_installed_browsers();
                            let mut g = data.write().unwrap();
                            let mut seen: std::collections::HashSet<String> =
                                g.bookmarks.iter().map(|b| b.url.clone()).collect();
                            let mut added = 0usize;
                            let mut added_creds = 0usize;
                            let ts = Utc::now().timestamp_millis();
                            for id in &browser_ids {
                                if let Some(b) = detected.iter().find(|d| &d.id == id) {
                                    for (title, url) in state::read_chromium_bookmarks(&b.path) {
                                        if seen.insert(url.clone()) {
                                            added += 1;
                                            g.bookmarks.push(Bookmark {
                                                id: format!("bm-{}-{}", ts, added),
                                                title,
                                                url,
                                                folder: None,
                                                created_at: Utc::now(),
                                            });
                                        }
                                    }
                                    if include_logins {
                                        for (origin, username, password) in browser_import::read_browser_logins(&b.path) {
                                            let before = g.saved_credentials.len();
                                            g.upsert_credential(origin, username, password);
                                            if g.saved_credentials.len() > before {
                                                added_creds += 1;
                                            }
                                        }
                                    }
                                }
                            }
                            if added > 0 || added_creds > 0 {
                                g.save();
                            }
                            if added_creds > 0 {
                                let _bw = perf::blocker_write_span();
                                if let Ok(mut sb) = shared_blocker.write() {
                                    sb.saved_credentials = g
                                        .saved_credentials
                                        .iter()
                                        .map(|c| (c.origin.clone(), c.username.clone(), c.password.clone()))
                                        .collect();
                                }
                            }
                            sync_chrome_ui(&chrome_webview, &tabs, active_tab_id, &split_groups, &g);
                            if let Some(t) = tabs.iter().find(|t| t.id == active_tab_id) {
                                let js = format!(
                                    "window.__onImportResult && window.__onImportResult({added}, {added_creds});"
                                );
                                let _ = t.webview.evaluate_script(&js);
                            }
                        }
                        IpcMsg::SaveCredential { origin, username, password } => {
                            let mut g = data.write().unwrap();
                            g.upsert_credential(origin, username, password);
                            {
                                let _sd = perf::save_debounced_clone_span();
                                g.save_debounced();
                            }
                            let _bw = perf::blocker_write_span();
                            if let Ok(mut sb) = shared_blocker.write() {
                                sb.saved_credentials = g
                                    .saved_credentials
                                    .iter()
                                    .map(|c| (c.origin.clone(), c.username.clone(), c.password.clone()))
                                    .collect();
                            }
                        }
                        IpcMsg::ImportPasswordsCsv { csv } => {
                            let mut g = data.write().unwrap();
                            let added = g.import_credentials_csv(&csv);
                            {
                                let _bw = perf::blocker_write_span();
                                if let Ok(mut sb) = shared_blocker.write() {
                                    sb.saved_credentials = g
                                        .saved_credentials
                                        .iter()
                                        .map(|c| (c.origin.clone(), c.username.clone(), c.password.clone()))
                                        .collect();
                                }
                            }
                            if let Some(t) = tabs.iter().find(|t| t.id == active_tab_id) {
                                let js = format!(
                                    "window.__onPasswordImportResult && window.__onPasswordImportResult({});",
                                    added
                                );
                                let _ = t.webview.evaluate_script(&js);
                            }
                        }
                        IpcMsg::DeleteCredential { id } => {
                            let mut g = data.write().unwrap();
                            g.delete_credential(&id);
                            g.save();
                            {
                                let _bw = perf::blocker_write_span();
                                if let Ok(mut sb) = shared_blocker.write() {
                                    sb.saved_credentials = g
                                        .saved_credentials
                                        .iter()
                                        .map(|c| (c.origin.clone(), c.username.clone(), c.password.clone()))
                                        .collect();
                                }
                            }
                            if let Some(t) = tabs.iter().find(|t| t.id == active_tab_id)
                                && t.url.starts_with("grid://settings")
                            {
                                let _ = t.webview.evaluate_script("location.reload()");
                            }
                        }
                        IpcMsg::ClearHistory => {
                            let mut g = data.write().unwrap();
                            g.history.clear();
                            g.save();
                            if let Some(t) = tabs.iter().find(|t| t.id == active_tab_id) {
                                let _ = t.webview.evaluate_script("location.reload()");
                            }
                        }
                        IpcMsg::ClearDownloads => {
                            let mut g = data.write().unwrap();
                            g.downloads.retain(|d| d.status == "In Progress" || d.status == "Paused");
                            g.save();
                            if g.downloads.is_empty() {
                                dl_bar_open = false;
                            }
                            let ch = chrome_height(&g, find_bar_open, dl_bar_open, default_browser_bar_open);
                            layout_views(&window, &chrome_webview, &tabs, active_tab_id, &split_groups, ch, dropdown_extra);
                            sync_downloads_ui(&chrome_webview, &g, dl_bar_open);
                            if let Some(t) = tabs.iter().find(|t| t.id == active_tab_id)
                                && t.url.starts_with("grid://downloads")
                            {
                                let _ = t.webview.evaluate_script("location.reload()");
                            }
                        }
                        IpcMsg::DownloadBarToggled { open } => {
                            dl_bar_open = open;
                            let g = data.read().unwrap();
                            let ch = chrome_height(&g, find_bar_open, dl_bar_open, default_browser_bar_open);
                            layout_views(&window, &chrome_webview, &tabs, active_tab_id, &split_groups, ch, dropdown_extra);
                            sync_downloads_ui(&chrome_webview, &g, dl_bar_open);
                        }
                        IpcMsg::OpenDownloadFile { path } => {
                            platform::open_download_file(&path);
                        }
                        IpcMsg::ShowDownloadInFolder { path } => {
                            platform::show_in_folder(&path);
                        }
                        IpcMsg::CancelDownload { id } => {
                            platform::cancel_download(&id);
                            let mut g = data.write().unwrap();
                            if let Some(entry) = g.downloads.iter_mut().find(|d| d.id == id) {
                                entry.status = "Cancelled".to_string();
                            }
                            g.save();
                            sync_downloads_ui(&chrome_webview, &g, dl_bar_open);
                        }
                        IpcMsg::PauseDownload { id } => {
                            platform::pause_download(&id);
                        }
                        IpcMsg::ResumeDownload { id } => {
                            platform::resume_download(&id);
                        }
                        IpcMsg::RemoveDownload { id } => {
                            let mut g = data.write().unwrap();
                            g.downloads.retain(|d| d.id != id);
                            g.save();
                            if g.downloads.is_empty() {
                                dl_bar_open = false;
                            }
                            let ch = chrome_height(&g, find_bar_open, dl_bar_open, default_browser_bar_open);
                            layout_views(&window, &chrome_webview, &tabs, active_tab_id, &split_groups, ch, dropdown_extra);
                            sync_downloads_ui(&chrome_webview, &g, dl_bar_open);
                            let dl_json = serde_json::to_string(&g.downloads).unwrap_or_else(|_| "[]".to_string());
                            for t in &tabs {
                                if t.url.starts_with("grid://downloads") {
                                    let js = format!("window.__onDownloadsPageUpdated && window.__onDownloadsPageUpdated({dl_json});");
                                    let _ = t.webview.evaluate_script(&js);
                                }
                            }
                        }
                        IpcMsg::DragWindow => {
                            let _ = window.drag_window();
                        }
                        IpcMsg::MinimizeWindow => {
                            window.set_minimized(true);
                        }
                        IpcMsg::MaximizeWindow => {
                            window.set_maximized(!window.is_maximized());
                            if let Some(t) = tabs.iter().find(|t| t.id == active_tab_id) {
                                let _ = t.webview.focus();
                            }
                        }
                        IpcMsg::ToggleFullscreen => {
                            // Same single apply path as F11 and page
                            // fullscreen requests: the FullscreenChanged
                            // handler owns the window state change.
                            let current = FULLSCREEN_ACTIVE
                                .load(std::sync::atomic::Ordering::Relaxed);
                            if let Some(target) = fullscreen::resolve(
                                current,
                                fullscreen::FullscreenAction::Toggle,
                            ) {
                                let _ = proxy.send_event(UserEvent::FullscreenChanged {
                                    fullscreen: target,
                                });
                            }
                        }
                        IpcMsg::CloseWindow => {
                            prepare_for_exit(&data, &tabs, &window);
                            *control_flow = ControlFlow::Exit;
                        }
                        IpcMsg::InstallUpdate { url, is_setup_exe } => {
                            let valid = url.starts_with("https://github.com/sageajnz-create/Grid-Browser/")
                                || url.starts_with("https://github.com/sageajnz-create/Grid/")
                                || url.starts_with("https://github.com/sageajnz-create/PacBrowse/")
                                || url.starts_with("https://objects.githubusercontent.com/");
                            if !valid {
                                let _ = proxy.send_event(UserEvent::UpdateStatus {
                                    ok: false,
                                    message: "Invalid update URL".to_string(),
                                });
                            } else {
                                let proxy_upd = proxy.clone();
                                std::thread::spawn(move || {
                                    let res = perform_self_update(&url, is_setup_exe);
                                    match res {
                                        Ok(()) => {
                                            let _ = proxy_upd.send_event(UserEvent::UpdateStatus {
                                                ok: true,
                                                message: "Restarting...".to_string(),
                                            });
                                        }
                                        Err(e) => {
                                            let _ = proxy_upd.send_event(UserEvent::UpdateStatus {
                                                ok: false,
                                                message: e,
                                            });
                                        }
                                    }
                                });
                            }
                        }
                        IpcMsg::ControllerOpenOsk {
                            source,
                            value,
                            placeholder,
                            input_type,
                        } => {
                            dropdown_extra = 3200;
                            let g = data.read().unwrap();
                            let ch = chrome_height(&g, find_bar_open, dl_bar_open, default_browser_bar_open);
                            layout_views(&window, &chrome_webview, &tabs, active_tab_id, &split_groups, ch, dropdown_extra);
                            let _ = chrome_webview.focus();
                            let payload = serde_json::json!({
                                "source": source.unwrap_or_else(|| "omnibox".to_string()),
                                "value": value.unwrap_or_default(),
                                "placeholder": placeholder.unwrap_or_default(),
                                "input_type": input_type.unwrap_or_else(|| "text".to_string()),
                            });
                            let _ = chrome_webview.evaluate_script(&format!(
                                "window.__pacChromeCtrl && window.__pacChromeCtrl.openOsk({payload});"
                            ));
                        }
                        IpcMsg::ControllerOskSync { value, submit } => {
                            if submit {
                                dropdown_extra = 0;
                                CHROME_DROPDOWN_RECT.with(|c| c.set(None));let g = data.read().unwrap();
                                let ch = chrome_height(&g, find_bar_open, dl_bar_open, default_browser_bar_open);
                                layout_views(&window, &chrome_webview, &tabs, active_tab_id, &split_groups, ch, 0);
                            }
                            if let Some(t) = tabs.iter().find(|t| t.id == active_tab_id) {
                                let val_json = serde_json::to_string(&value).unwrap_or_else(|_| "\"\"".to_string());
                                let _ = t.webview.evaluate_script(&format!(
                                    "window.__pacCtrl && window.__pacCtrl.applyOskValue({val_json}, {submit});"
                                ));
                                if submit {
                                    let _ = t.webview.focus();
                                }
                            }
                        }
                        IpcMsg::ControllerCommandMenu => {
                            dropdown_extra = 3200;
                            let g = data.read().unwrap();
                            let ch = chrome_height(&g, find_bar_open, dl_bar_open, default_browser_bar_open);
                            layout_views(&window, &chrome_webview, &tabs, active_tab_id, &split_groups, ch, dropdown_extra);
                            let _ = chrome_webview.focus();
                            let _ = chrome_webview.evaluate_script(
                                "window.__pacChromeCtrl && window.__pacChromeCtrl.openCommandMenu();"
                            );
                        }
                        IpcMsg::PrevTab | IpcMsg::NextTab => {
                            let forward = matches!(msg, IpcMsg::NextTab);
                            dropdown_extra = 0;
                            CHROME_DROPDOWN_RECT.with(|c| c.set(None));let g = data.read().unwrap();
                            switch_relative_tab(
                                &window,
                                &chrome_webview,
                                &tabs,
                                &mut active_tab_id,
                                &active_tab_atomic,
                                &split_groups,
                                &g,
                                find_bar_open,
                                dl_bar_open,
                                forward,
                            );
                        }
                        IpcMsg::LoadSfx { name } => {
                            let valid = !name.is_empty()
                                && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
                            if valid && let Some(wav) = lookup_sfx_wav(&format!("/sfx/{name}.wav")) {
                                let name_json = serde_json::to_string(&name).unwrap_or_else(|_| "\"\"".to_string());
                                let b64_json = serde_json::to_string(&to_base64(wav)).unwrap_or_else(|_| "\"\"".to_string());
                                let js = format!(
                                    "window.__onPacSfxData && window.__onPacSfxData({name_json}, {b64_json});"
                                );
                                for t in &tabs {
                                    if t.url.starts_with("grid://newtab")
                                        || t.url.starts_with("grid://offline")
                                        || t.url.starts_with("grid://arcade")
                                    {
                                        let _ = t.webview.evaluate_script(&js);
                                    }
                                }
                            }
                        }
                        IpcMsg::ChromeReady => {
                            LAST_CHROME_UI_JS.with(|last| *last.borrow_mut() = None);
                            invalidate_layout_cache();
                            let g = data.read().unwrap();
                            let ch = chrome_height(&g, find_bar_open, dl_bar_open, default_browser_bar_open);
                            layout_views(&window, &chrome_webview, &tabs, active_tab_id, &split_groups, ch, dropdown_extra);
                            sync_chrome_ui(&chrome_webview, &tabs, active_tab_id, &split_groups, &g);
                            window.set_visible(true);
                            static CHROME_READY_MARKED: std::sync::atomic::AtomicBool =
                                std::sync::atomic::AtomicBool::new(false);
                            if !CHROME_READY_MARKED.swap(true, std::sync::atomic::Ordering::Relaxed) {
                                perf::mark("startup.chrome_ready", "");
                                refresh_detected_browsers_async();
                            }
                            refresh_controller_focus(&window, &tabs, active_tab_id, &mut ctrl_host_focused);
                            refresh_other_windows_async(&proxy);
                            std::thread::spawn(window_ipc::broadcast_refresh_windows);
                            let mut seen_hosts = std::collections::HashSet::new();
                            for bm in g.bookmarks.iter().take(12) {
                                if let Ok(u) = url::Url::parse(&bm.url)
                                    && let Some(h) = u.host_str()
                                    && seen_hosts.insert(h.to_string())
                                {
                                    platform::prefetch_dns(&chrome_webview, h);
                                }
                            }
                        }
                        IpcMsg::OpenCouchMode => {
                            let auto_fs = {
                                let g = data.read().unwrap();
                                g.couch.settings.auto_fullscreen
                            };
                            let new_disp = {
                                let g = data.read().unwrap();
                                couch::detect_display_profile(&window, &g.couch.settings)
                            };
                            *display_profile.write().unwrap() = new_disp.clone();
                            if let Some(t) = tabs.iter().find(|t| t.url.starts_with("grid://couch")) {
                                active_tab_id = t.id;
                                active_tab_atomic.store(active_tab_id, std::sync::atomic::Ordering::Relaxed);
                                dropdown_extra = 0;
                                CHROME_DROPDOWN_RECT.with(|c| c.set(None));
                                let g = data.read().unwrap();
                                let ch = chrome_height(&g, find_bar_open, dl_bar_open, default_browser_bar_open);
                                invalidate_divider_z();
                                layout_views(&window, &chrome_webview, &tabs, active_tab_id, &split_groups, ch, 0);
                                sync_chrome_ui(&chrome_webview, &tabs, active_tab_id, &split_groups, &g);
                                push_couch_display(&tabs, &new_disp);
                                let _ = t.webview.focus();
                            } else {
                                let _ = proxy.send_event(UserEvent::OpenNewTab {
                                    url: "grid://couch".to_string(),
                                });
                            }
                            if auto_fs && !FULLSCREEN_ACTIVE.load(std::sync::atomic::Ordering::Relaxed) {
                                let _ = proxy.send_event(UserEvent::FullscreenChanged {
                                    fullscreen: true,
                                });
                            }
                        }
                        IpcMsg::CouchSaveSettings { settings } => {
                            let (new_disp, g_snap) = {
                                let mut g = data.write().unwrap();
                                g.couch.settings = settings;
                                g.save();
                                let disp = couch::detect_display_profile(&window, &g.couch.settings);
                                (disp, g.clone())
                            };
                            *display_profile.write().unwrap() = new_disp.clone();
                            sync_couch_tabs(&tabs, &g_snap, &new_disp);
                        }
                        IpcMsg::CouchInstallAddonUrl { url } => {
                            let _ = proxy.send_event(UserEvent::CouchInstallAddonUrl {
                                url,
                                open_couch: false,
                            });
                        }
                        IpcMsg::CouchInstallAddon { addon } => {
                            let name = addon.name.clone();
                            let g_snap = {
                                let mut g = data.write().unwrap();
                                g.upsert_couch_addon(addon);
                                g.clone()
                            };
                            let dp = display_profile.read().unwrap().clone();
                            sync_couch_tabs(&tabs, &g_snap, &dp);
                            let msg_json = json_for_script(&format!("Installed {name}"));
                            let js = format!(
                                "window.__onCouchAddonStatus && window.__onCouchAddonStatus(true, {msg_json});"
                            );
                            for t in &tabs {
                                if t.url.starts_with("grid://couch") {
                                    let _ = t.webview.evaluate_script(&js);
                                }
                            }
                        }
                        IpcMsg::CouchRemoveAddon { id_or_url } => {
                            let g_snap = {
                                let mut g = data.write().unwrap();
                                g.remove_couch_addon(&id_or_url);
                                g.clone()
                            };
                            let dp = display_profile.read().unwrap().clone();
                            sync_couch_tabs(&tabs, &g_snap, &dp);
                        }
                        IpcMsg::CouchToggleAddon { id_or_url, enabled } => {
                            let g_snap = {
                                let mut g = data.write().unwrap();
                                g.set_couch_addon_enabled(&id_or_url, enabled);
                                g.clone()
                            };
                            let dp = display_profile.read().unwrap().clone();
                            sync_couch_tabs(&tabs, &g_snap, &dp);
                        }
                        IpcMsg::CouchMoveAddon { id_or_url, delta } => {
                            let g_snap = {
                                let mut g = data.write().unwrap();
                                g.move_couch_addon(&id_or_url, delta);
                                g.clone()
                            };
                            let dp = display_profile.read().unwrap().clone();
                            sync_couch_tabs(&tabs, &g_snap, &dp);
                        }
                        IpcMsg::CouchResetAddons => {
                            let g_snap = {
                                let mut g = data.write().unwrap();
                                g.reset_couch_addons_to_defaults();
                                g.clone()
                            };
                            let dp = display_profile.read().unwrap().clone();
                            sync_couch_tabs(&tabs, &g_snap, &dp);
                        }
                        IpcMsg::CouchImportAddons { addons } => {
                            let count = addons.len();
                            let g_snap = {
                                let mut g = data.write().unwrap();
                                for a in addons {
                                    if !a.manifest_url.trim().is_empty() && !a.id.trim().is_empty() {
                                        g.upsert_couch_addon(a);
                                    }
                                }
                                g.clone()
                            };
                            let dp = display_profile.read().unwrap().clone();
                            sync_couch_tabs(&tabs, &g_snap, &dp);
                            let msg_json = json_for_script(&format!("Imported {count} addon(s)"));
                            let js = format!(
                                "window.__onCouchAddonStatus && window.__onCouchAddonStatus(true, {msg_json});"
                            );
                            for t in &tabs {
                                if t.url.starts_with("grid://couch") {
                                    let _ = t.webview.evaluate_script(&js);
                                }
                            }
                        }
                        IpcMsg::CouchToggleLibrary { item } => {
                            let g_snap = {
                                let mut g = data.write().unwrap();
                                g.toggle_couch_library_item(item);
                                g.clone()
                            };
                            let dp = display_profile.read().unwrap().clone();
                            sync_couch_tabs(&tabs, &g_snap, &dp);
                        }
                        IpcMsg::CouchUpdateProgress { item } => {
                            let g_snap = {
                                let mut g = data.write().unwrap();
                                g.upsert_couch_watch_progress(item);
                                g.clone()
                            };
                            let dp = display_profile.read().unwrap().clone();
                            sync_couch_tabs(&tabs, &g_snap, &dp);
                        }
                        IpcMsg::CouchRemoveProgress { id } => {
                            let g_snap = {
                                let mut g = data.write().unwrap();
                                g.remove_couch_watch_progress(&id);
                                g.clone()
                            };
                            let dp = display_profile.read().unwrap().clone();
                            sync_couch_tabs(&tabs, &g_snap, &dp);
                        }
                        IpcMsg::CouchProxyFetch { req_id, url } => {
                            let tid = page_tab_id.unwrap_or(active_tab_id);
                            let allowed_local = {
                                let g = data.read().unwrap();
                                let s = g.couch.settings.streaming_server_url.trim().to_string();
                                if s.is_empty() { None } else { Some(s) }
                            };
                            let proxy_fetch = proxy.clone();
                            std::thread::spawn(move || {
                                match couch::proxy_fetch_text(&url, allowed_local.as_deref()) {
                                    Ok(body) => {
                                        let _ = proxy_fetch.send_event(UserEvent::CouchFetchResult {
                                            tab_id: tid,
                                            req_id,
                                            ok: true,
                                            body,
                                            error: String::new(),
                                        });
                                    }
                                    Err(err) => {
                                        let _ = proxy_fetch.send_event(UserEvent::CouchFetchResult {
                                            tab_id: tid,
                                            req_id,
                                            ok: false,
                                            body: String::new(),
                                            error: err,
                                        });
                                    }
                                }
                            });
                        }
                        IpcMsg::CouchRankStreams {
                            req_id,
                            streams,
                            server_connected,
                        } => {
                            let tid = page_tab_id.unwrap_or(active_tab_id);
                            let settings = {
                                let g = data.read().unwrap();
                                g.couch.settings.clone()
                            };
                            let dp = display_profile.read().unwrap().clone();
                            let native_ready = couch_streamer.is_some();
                            let ranked = couch::filter_and_rank_streams(
                                &streams,
                                &settings,
                                &dp,
                                server_connected || native_ready,
                            );
                            let req_json = json_for_script(&req_id);
                            let ranked_json = json_for_script(&ranked);
                            let js = format!(
                                "window.__onCouchStreamsRanked && window.__onCouchStreamsRanked({req_json}, {ranked_json});"
                            );
                            if let Some(t) = tabs.iter().find(|t| t.id == tid) {
                                let _ = t.webview.evaluate_script(&js);
                            }
                        }
                        IpcMsg::CouchSrtToVtt { req_id, srt } => {
                            let tid = page_tab_id.unwrap_or(active_tab_id);
                            let vtt = couch::srt_to_vtt(&srt);
                            let req_json = json_for_script(&req_id);
                            let vtt_json = json_for_script(&vtt);
                            let js = format!(
                                "window.__onCouchVttReady && window.__onCouchVttReady({req_json}, {vtt_json});"
                            );
                            if let Some(t) = tabs.iter().find(|t| t.id == tid) {
                                let _ = t.webview.evaluate_script(&js);
                            }
                        }
                        IpcMsg::CouchOpenExternal { url, player } => {
                            let tid = page_tab_id.unwrap_or(active_tab_id);
                            let proxy_ext = proxy.clone();
                            std::thread::spawn(move || {
                                let (ok, message) = match couch::launch_external_player(&url, &player) {
                                    Ok(m) => (true, m),
                                    Err(e) => (false, e),
                                };
                                let _ = proxy_ext.send_event(UserEvent::CouchExternalPlayerResult {
                                    tab_id: tid,
                                    ok,
                                    message,
                                });
                            });
                        }
                        IpcMsg::CouchRefreshDisplay => {
                            let new_disp = {
                                let g = data.read().unwrap();
                                couch::detect_display_profile(&window, &g.couch.settings)
                            };
                            *display_profile.write().unwrap() = new_disp.clone();
                            push_couch_display(&tabs, &new_disp);
                        }
                        IpcMsg::CouchStartTorrent {
                            req_id,
                            info_hash,
                            file_idx,
                            filename,
                            sources,
                        } => {
                            let tid = page_tab_id.unwrap_or(active_tab_id);
                            let auto_clear = data
                                .read()
                                .map(|g| g.couch.settings.auto_clear_cache)
                                .unwrap_or(true);
                            let Some(streamer) = couch_streamer.clone() else {
                                let _ = proxy.send_event(UserEvent::CouchStreamStarted {
                                    tab_id: tid,
                                    req_id,
                                    ok: false,
                                    payload: serde_json::json!({}),
                                    error: "Native streaming engine unavailable".to_string(),
                                });
                                return;
                            };
                            let proxy_st = proxy.clone();
                            std::thread::spawn(move || {
                                match streamer.start_torrent(
                                    &info_hash,
                                    file_idx,
                                    filename.as_deref(),
                                    &sources,
                                    auto_clear,
                                ) {
                                    Ok(started) => {
                                        let payload = serde_json::to_value(&started)
                                            .unwrap_or_else(|_| serde_json::json!({}));
                                        let _ = proxy_st.send_event(UserEvent::CouchStreamStarted {
                                            tab_id: tid,
                                            req_id,
                                            ok: true,
                                            payload,
                                            error: String::new(),
                                        });
                                    }
                                    Err(err) => {
                                        let _ = proxy_st.send_event(UserEvent::CouchStreamStarted {
                                            tab_id: tid,
                                            req_id,
                                            ok: false,
                                            payload: serde_json::json!({}),
                                            error: err,
                                        });
                                    }
                                }
                            });
                        }
                        IpcMsg::CouchPrepareHttpStream {
                            req_id,
                            url,
                            headers,
                        } => {
                            let tid = page_tab_id.unwrap_or(active_tab_id);
                            let allowed_local = {
                                let g = data.read().unwrap();
                                let s = g.couch.settings.streaming_server_url.trim().to_string();
                                if s.is_empty() { None } else { Some(s) }
                            };
                            match couch_streamer.as_ref() {
                                Some(streamer) => {
                                    match streamer.register_proxy_stream(
                                        &url,
                                        headers,
                                        allowed_local.as_deref(),
                                    ) {
                                        Ok(prepared) => {
                                            let payload = serde_json::to_value(&prepared)
                                                .unwrap_or_else(|_| serde_json::json!({}));
                                            let _ = proxy.send_event(UserEvent::CouchStreamStarted {
                                                tab_id: tid,
                                                req_id,
                                                ok: true,
                                                payload,
                                                error: String::new(),
                                            });
                                        }
                                        Err(err) => {
                                            let _ = proxy.send_event(UserEvent::CouchStreamStarted {
                                                tab_id: tid,
                                                req_id,
                                                ok: false,
                                                payload: serde_json::json!({}),
                                                error: err,
                                            });
                                        }
                                    }
                                }
                                None => {
                                    let _ = proxy.send_event(UserEvent::CouchStreamStarted {
                                        tab_id: tid,
                                        req_id,
                                        ok: false,
                                        payload: serde_json::json!({}),
                                        error: "Native streaming engine unavailable".to_string(),
                                    });
                                }
                            }
                        }
                        IpcMsg::CouchStopStream { clear_cache } => {
                            let tid = page_tab_id;
                            let auto_clear = clear_cache.unwrap_or_else(|| {
                                data.read()
                                    .map(|g| g.couch.settings.auto_clear_cache)
                                    .unwrap_or(true)
                            });
                            if let Some(streamer) = couch_streamer.clone() {
                                let proxy_cc = proxy.clone();
                                std::thread::spawn(move || {
                                    let (freed, rem) = streamer.stop_active_stream(auto_clear);
                                    let _ = proxy_cc.send_event(UserEvent::CouchCacheCleared {
                                        tab_id: tid,
                                        freed_bytes: freed,
                                        remaining_bytes: rem,
                                    });
                                });
                            }
                        }
                        IpcMsg::CouchClearCache => {
                            let tid = page_tab_id;
                            if let Some(streamer) = couch_streamer.clone() {
                                let proxy_cc = proxy.clone();
                                std::thread::spawn(move || {
                                    let (freed, rem) = streamer.clear_all_cache();
                                    let _ = proxy_cc.send_event(UserEvent::CouchCacheCleared {
                                        tab_id: tid,
                                        freed_bytes: freed,
                                        remaining_bytes: rem,
                                    });
                                });
                            }
                        }
                        IpcMsg::SearchExecute {
                            req_id,
                            query,
                            vertical,
                            timeframe,
                            safesearch,
                            page,
                            feeling_lucky,
                        } => {
                            let tid = page_tab_id.unwrap_or(active_tab_id);
                            if page_tab_id.is_some()
                                && !tabs.iter().any(|t| t.id == tid && t.url.starts_with("grid://"))
                            {
                                return;
                            }
                            let (
                                bookmarks,
                                history,
                                boosted_domains,
                                blocked_domains,
                                default_weather_city,
                                location_mode,
                                location_label,
                                language,
                                google_api_key,
                                google_cx,
                                searxng_url,
                                effective_safe,
                            ) = {
                                let mut g = data.write().unwrap();
                                if !query.trim().is_empty() && !query.trim().starts_with('!') && page == 1 {
                                    g.record_search_query(&query);
                                }
                                let bms = g
                                    .bookmarks
                                    .iter()
                                    .map(|b| search::LocalItem {
                                        title: b.title.clone(),
                                        url: b.url.clone(),
                                        kind: "bookmark".to_string(),
                                    })
                                    .collect::<Vec<_>>();
                                let hist = g
                                    .history
                                    .iter()
                                    .take(150)
                                    .map(|h| search::LocalItem {
                                        title: h.title.clone(),
                                        url: h.url.clone(),
                                        kind: "history".to_string(),
                                    })
                                    .collect::<Vec<_>>();
                                let safe = if safesearch.trim().is_empty() {
                                    g.search.safe_search.clone()
                                } else {
                                    safesearch
                                };
                                (
                                    bms,
                                    hist,
                                    g.search.boosted_domains.clone(),
                                    g.search.blocked_domains.clone(),
                                    g.search.default_weather_city.clone(),
                                    g.search.location_mode.clone(),
                                    g.search.location_label.clone(),
                                    g.search.language.clone(),
                                    g.search.google_api_key.clone(),
                                    g.search.google_cx.clone(),
                                    g.search.searxng_url.clone(),
                                    safe,
                                )
                            };
                            let req = search::SearchRequest {
                                query,
                                vertical,
                                timeframe,
                                safesearch: effective_safe,
                                page,
                                feeling_lucky,
                                bookmarks,
                                history,
                                boosted_domains,
                                blocked_domains,
                                default_weather_city,
                                location_mode,
                                location_label,
                                language,
                                google_api_key,
                                google_cx,
                                searxng_url,
                            };
                            let proxy_s = proxy.clone();
                            search::engine().spawn_search(req, move |resp| {
                                let payload = serde_json::to_value(&resp)
                                    .unwrap_or_else(|_| serde_json::json!({}));
                                let _ = proxy_s.send_event(UserEvent::SearchResponse {
                                    tab_id: tid,
                                    req_id,
                                    payload,
                                });
                            });
                        }
                        IpcMsg::SearchSuggest { req_id, query } => {
                            if let Some(tid) = page_tab_id
                                && !tabs.iter().any(|t| t.id == tid && t.url.starts_with("grid://"))
                            {
                                return;
                            }
                            let (bookmarks, history, recent_queries, language) = {
                                let g = data.read().unwrap();
                                (
                                    g.bookmarks
                                        .iter()
                                        .map(|b| search::LocalItem {
                                            title: b.title.clone(),
                                            url: b.url.clone(),
                                            kind: "bookmark".to_string(),
                                        })
                                        .collect::<Vec<_>>(),
                                    g.history
                                        .iter()
                                        .take(100)
                                        .map(|h| search::LocalItem {
                                            title: h.title.clone(),
                                            url: h.url.clone(),
                                            kind: "history".to_string(),
                                        })
                                        .collect::<Vec<_>>(),
                                    g.search.recent_queries.clone(),
                                    g.search.language.clone(),
                                )
                            };
                            let req = search::SuggestRequest {
                                query: query.clone(),
                                bookmarks,
                                history,
                                recent_queries,
                                language,
                            };
                            let proxy_s = proxy.clone();
                            search::engine().spawn_suggest(req, move |resp| {
                                let payload = serde_json::to_value(&resp)
                                    .unwrap_or_else(|_| serde_json::json!({}));
                                let _ = proxy_s.send_event(UserEvent::SearchSuggestions {
                                    tab_id: page_tab_id,
                                    req_id,
                                    query,
                                    payload,
                                });
                            });
                        }
                        IpcMsg::SearchFetchHeadlines => {
                            let tid = page_tab_id.unwrap_or(active_tab_id);
                            if page_tab_id.is_some()
                                && !tabs.iter().any(|t| t.id == tid && t.url.starts_with("grid://"))
                            {
                                return;
                            }
                            let lang = data.read().unwrap().search.language.clone();
                            let proxy_h = proxy.clone();
                            search::engine().spawn_headlines(lang, move |items| {
                                let payload = serde_json::to_value(&items)
                                    .unwrap_or_else(|_| serde_json::json!([]));
                                let _ = proxy_h.send_event(UserEvent::SearchHeadlines {
                                    tab_id: tid,
                                    payload,
                                });
                            });
                        }
                        IpcMsg::SearchSavePref {
                            safe_search,
                            show_discover_strip,
                            default_weather_city,
                            location_mode,
                            location_label,
                            language,
                            google_api_key,
                            google_cx,
                            searxng_url,
                            agent_enabled,
                            agent_mode,
                            agent_focus,
                            agent_provider,
                            agent_personality,
                            agent_api_key,
                            agent_model,
                            agent_endpoint,
                        } => {
                            if let Some(tid) = page_tab_id
                                && !tabs.iter().any(|t| t.id == tid && t.url.starts_with("grid://"))
                            {
                                return;
                            }
                            let search_json = {
                                let mut g = data.write().unwrap();
                                if let Some(ss) = safe_search {
                                    let norm = match ss.trim().to_ascii_lowercase().as_str() {
                                        "strict" => "strict",
                                        "off" => "off",
                                        _ => "moderate",
                                    };
                                    g.search.safe_search = norm.to_string();
                                }
                                if let Some(sd) = show_discover_strip {
                                    g.search.show_discover_strip = sd;
                                }
                                if let Some(city) = default_weather_city {
                                    g.search.default_weather_city = city.trim().chars().take(60).collect();
                                }
                                if let Some(lm) = location_mode {
                                    let norm = match lm.trim().to_ascii_lowercase().as_str() {
                                        "auto" => "auto",
                                        "manual" => "manual",
                                        _ => "off",
                                    };
                                    g.search.location_mode = norm.to_string();
                                }
                                if let Some(lbl) = location_label {
                                    g.search.location_label = lbl.trim().chars().take(80).collect();
                                }
                                if let Some(lang) = language {
                                    let cleaned = lang.trim().replace('_', "-");
                                    if cleaned.is_empty() || cleaned.eq_ignore_ascii_case("auto") {
                                        g.search.language = "auto".to_string();
                                    } else if cleaned.len() <= 16
                                        && cleaned.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                                    {
                                        g.search.language = cleaned;
                                    }
                                }
                                if let Some(k) = google_api_key {
                                    g.search.google_api_key = k.trim().chars().take(256).collect();
                                }
                                if let Some(cx) = google_cx {
                                    g.search.google_cx = cx.trim().chars().take(128).collect();
                                }
                                if let Some(u) = searxng_url {
                                    let t = u.trim();
                                    if t.is_empty() || t.starts_with("https://") || t.starts_with("http://") {
                                        g.search.searxng_url = t.chars().take(256).collect();
                                    }
                                }
                                if let Some(ae) = agent_enabled {
                                    g.search.agent_enabled = ae;
                                }
                                if let Some(am) = agent_mode {
                                    g.search.agent_mode = if am.trim().eq_ignore_ascii_case("deep") {
                                        "deep".to_string()
                                    } else {
                                        "quick".to_string()
                                    };
                                }
                                if let Some(af) = agent_focus {
                                    let norm = match af.trim().to_ascii_lowercase().as_str() {
                                        "academic" | "code" | "news" | "discussions" | "writing" => {
                                            af.trim().to_ascii_lowercase()
                                        }
                                        _ => "all".to_string(),
                                    };
                                    g.search.agent_focus = norm;
                                }
                                if let Some(ap) = agent_provider {
                                    let norm = match ap.trim().to_ascii_lowercase().as_str() {
                                        "native" | "gemini" | "openai" | "anthropic" | "ollama"
                                        | "web:gemini" | "web:perplexity" | "web:chatgpt" | "web:claude" | "web:muse" => {
                                            ap.trim().to_ascii_lowercase()
                                        }
                                        _ => "auto".to_string(),
                                    };
                                    g.search.agent_provider = norm;
                                }
                                if let Some(apers) = agent_personality {
                                    let norm = match apers.trim().to_ascii_lowercase().as_str() {
                                        "friendly" | "creative" | "concise" | "technical" => {
                                            apers.trim().to_ascii_lowercase()
                                        }
                                        _ => "balanced".to_string(),
                                    };
                                    g.search.agent_personality = norm;
                                }
                                if let Some(ak) = agent_api_key {
                                    g.search.agent_api_key = ak.trim().chars().take(256).collect();
                                }
                                if let Some(amdl) = agent_model {
                                    g.search.agent_model = amdl.trim().chars().take(128).collect();
                                }
                                if let Some(aep) = agent_endpoint {
                                    let t = aep.trim();
                                    if t.is_empty() || t.starts_with("https://") || t.starts_with("http://") {
                                        g.search.agent_endpoint = t.chars().take(256).collect();
                                    }
                                }
                                g.save();
                                json_for_script(&g.search)
                            };
                            let js = format!("window.__onGridSearchStateUpdated && window.__onGridSearchStateUpdated({search_json});");
                            for t in &tabs {
                                if t.url.starts_with("grid://") {
                                    let _ = t.webview.evaluate_script(&js);
                                }
                            }
                        }
                        IpcMsg::AgentExecute {
                            req_id,
                            query,
                            mode,
                            focus,
                            muse_action,
                            history,
                            page_context,
                        } => {
                            let tid = page_tab_id.unwrap_or(active_tab_id);
                            if page_tab_id.is_some()
                                && !tabs.iter().any(|t| t.id == tid && t.url.starts_with("grid://"))
                            {
                                return;
                            }
                            let (eff_mode, eff_focus, web_prov_opt, req) = {
                                let g = data.read().unwrap();
                                let eff_mode = if mode.trim().is_empty() {
                                    g.search.agent_mode.clone()
                                } else {
                                    mode
                                };
                                let eff_focus = if focus.trim().is_empty() {
                                    g.search.agent_focus.clone()
                                } else {
                                    focus
                                };
                                let web_prov_opt = if eff_mode.eq_ignore_ascii_case("overview") {
                                    None
                                } else {
                                    agent_web::resolve_web_provider(
                                        &g.search.agent_provider,
                                        &g.search.agent_api_key,
                                        &g.search.agent_connected_accounts,
                                    )
                                };
                                let req = agent::AgentRequest {
                                    req_id: req_id.clone(),
                                    query: query.clone(),
                                    mode: eff_mode.clone(),
                                    focus: eff_focus.clone(),
                                    history: history.clone(),
                                    page_context: page_context.clone(),
                                    location_mode: g.search.location_mode.clone(),
                                    location_label: g.search.location_label.clone(),
                                    language: g.search.language.clone(),
                                    google_api_key: g.search.google_api_key.clone(),
                                    google_cx: g.search.google_cx.clone(),
                                    searxng_url: g.search.searxng_url.clone(),
                                    agent_provider: g.search.agent_provider.clone(),
                                    agent_personality: g.search.agent_personality.clone(),
                                    agent_api_key: g.search.agent_api_key.clone(),
                                    agent_model: g.search.agent_model.clone(),
                                    agent_endpoint: g.search.agent_endpoint.clone(),
                                };
                                (eff_mode, eff_focus, web_prov_opt, req)
                            };
                            if let Some(wprov) = web_prov_opt {
                                let formatted = agent_web::format_web_prompt_for_provider(
                                    wprov,
                                    &query,
                                    &eff_mode,
                                    &eff_focus,
                                    &req.agent_personality,
                                    &muse_action,
                                    &history,
                                    page_context.as_ref(),
                                );
                                let worker_host = WebViewHost {
                                    window: &window,
                                    #[cfg(target_os = "linux")]
                                    gtk_container: &tab_container,
                                };
                                match ensure_agent_worker_webview(&worker_host, &mut web_context, &proxy) {
                                    Ok(()) => {
                                        let step_text = if wprov == agent_web::WebAiProvider::Muse {
                                            agent_web::muse_action_step_label(&muse_action).to_string()
                                        } else {
                                            format!("Connecting to {}...", wprov.label())
                                        };
                                        let step_payload = serde_json::json!({
                                            "kind": "step",
                                            "step": step_text
                                        });
                                        let req_json = json_for_script(&req_id);
                                        let pay_json = json_for_script(&step_payload);
                                        let js = format!("window.__onGridAgentEvent && window.__onGridAgentEvent({req_json}, {pay_json});");
                                        if let Some(t) = tabs.iter().find(|t| t.id == tid && t.url.starts_with("grid://")) {
                                            let _ = t.webview.evaluate_script(&js);
                                        }
                                        AGENT_WEB_JOB.with(|slot| {
                                            *slot.borrow_mut() = Some(AgentWebJob {
                                                req_id: req_id.clone(),
                                                tab_id: tid,
                                                provider: wprov,
                                                prompt: formatted.clone(),
                                                mode: eff_mode.clone(),
                                                started_at: std::time::Instant::now(),
                                                last_injected_url: String::new(),
                                                got_delta: false,
                                            });
                                        });
                                        let target_url = wprov.query_url(&formatted);
                                        AGENT_WORKER_WV.with(|c| {
                                            if let Some(ref wv) = *c.borrow() {
                                                let _ = wv.load_url(&target_url);
                                            }
                                        });
                                        return;
                                    }
                                    Err(e) => {
                                        eprintln!("agent worker webview init failed: {e}");
                                        let err_payload = serde_json::json!({
                                            "kind": "error",
                                            "message": format!("Could not initialize {} session worker: {e}", wprov.label())
                                        });
                                        let req_json = json_for_script(&req_id);
                                        let pay_json = json_for_script(&err_payload);
                                        let js = format!("window.__onGridAgentEvent && window.__onGridAgentEvent({req_json}, {pay_json});");
                                        if let Some(t) = tabs.iter().find(|t| t.id == tid && t.url.starts_with("grid://")) {
                                            let _ = t.webview.evaluate_script(&js);
                                        }
                                        return;
                                    }
                                }
                            }
                            let proxy_a = proxy.clone();
                            agent::spawn_agent(req, move |ev| {
                                let payload = serde_json::to_value(&ev)
                                    .unwrap_or_else(|_| serde_json::json!({}));
                                let _ = proxy_a.send_event(UserEvent::AgentEvent {
                                    tab_id: tid,
                                    req_id: req_id.clone(),
                                    payload,
                                });
                            });
                        }
                        IpcMsg::AgentSaveThread { thread } => {
                            if let Some(tid) = page_tab_id
                                && !tabs.iter().any(|t| t.id == tid && t.url.starts_with("grid://"))
                            {
                                return;
                            }
                            let search_json = {
                                let mut g = data.write().unwrap();
                                g.upsert_agent_thread(thread);
                                json_for_script(&g.search)
                            };
                            let js = format!("window.__onGridSearchStateUpdated && window.__onGridSearchStateUpdated({search_json});");
                            for t in &tabs {
                                if t.url.starts_with("grid://") {
                                    let _ = t.webview.evaluate_script(&js);
                                }
                            }
                        }
                        IpcMsg::AgentDeleteThread { id } => {
                            if let Some(tid) = page_tab_id
                                && !tabs.iter().any(|t| t.id == tid && t.url.starts_with("grid://"))
                            {
                                return;
                            }
                            let search_json = {
                                let mut g = data.write().unwrap();
                                g.delete_agent_thread(&id);
                                json_for_script(&g.search)
                            };
                            let js = format!("window.__onGridSearchStateUpdated && window.__onGridSearchStateUpdated({search_json});");
                            for t in &tabs {
                                if t.url.starts_with("grid://") {
                                    let _ = t.webview.evaluate_script(&js);
                                }
                            }
                        }
                        IpcMsg::AgentClearThreads => {
                            if let Some(tid) = page_tab_id
                                && !tabs.iter().any(|t| t.id == tid && t.url.starts_with("grid://"))
                            {
                                return;
                            }
                            let search_json = {
                                let mut g = data.write().unwrap();
                                g.clear_agent_threads();
                                json_for_script(&g.search)
                            };
                            let js = format!("window.__onGridSearchStateUpdated && window.__onGridSearchStateUpdated({search_json});");
                            for t in &tabs {
                                if t.url.starts_with("grid://") {
                                    let _ = t.webview.evaluate_script(&js);
                                }
                            }
                        }
                        IpcMsg::AgentOpenLogin { provider } => {
                            if let Some(tid) = page_tab_id
                                && !tabs.iter().any(|t| t.id == tid && t.url.starts_with("grid://"))
                            {
                                return;
                            }
                            if let Some(wprov) = agent_web::WebAiProvider::from_id(&provider) {
                                let search_json = {
                                    let mut g = data.write().unwrap();
                                    g.connect_agent_account(wprov.id());
                                    if matches!(g.search.agent_provider.as_str(), "auto" | "native" | "") {
                                        g.search.agent_provider = wprov.id().to_string();
                                        g.save();
                                    }
                                    json_for_script(&g.search)
                                };
                                let js = format!("window.__onGridSearchStateUpdated && window.__onGridSearchStateUpdated({search_json});");
                                for t in &tabs {
                                    if t.url.starts_with("grid://") {
                                        let _ = t.webview.evaluate_script(&js);
                                    }
                                }
                                let _ = proxy.send_event(UserEvent::OpenNewTab {
                                    url: wprov.login_url().to_string(),
                                });
                            }
                        }
                        IpcMsg::AgentDisconnectAccount { provider } => {
                            if let Some(tid) = page_tab_id
                                && !tabs.iter().any(|t| t.id == tid && t.url.starts_with("grid://"))
                            {
                                return;
                            }
                            let search_json = {
                                let mut g = data.write().unwrap();
                                g.disconnect_agent_account(&provider);
                                json_for_script(&g.search)
                            };
                            let js = format!("window.__onGridSearchStateUpdated && window.__onGridSearchStateUpdated({search_json});");
                            for t in &tabs {
                                if t.url.starts_with("grid://") {
                                    let _ = t.webview.evaluate_script(&js);
                                }
                            }
                        }
                        IpcMsg::OpenAgentMode => {
                            let target_url = if let Some(t) = tabs.iter().find(|t| t.id == active_tab_id)
                                && (t.url.starts_with("http://") || t.url.starts_with("https://"))
                            {
                                format!(
                                    "grid://agent?src_url={}&src_title={}",
                                    search::url_encode(&t.url),
                                    search::url_encode(&t.title)
                                )
                            } else {
                                "grid://agent".to_string()
                            };
                            if let Some(t) = tabs.iter().find(|t| t.url.starts_with("grid://agent")) {
                                active_tab_id = t.id;
                                active_tab_atomic.store(active_tab_id, std::sync::atomic::Ordering::Relaxed);
                                if target_url.contains("src_url=") {
                                    if let Some(tm) = tabs.iter_mut().find(|x| x.id == active_tab_id) {
                                        tm.url = target_url.clone();
                                        let _ = tm.webview.load_url(&to_webview_url(&target_url));
                                    }
                                }
                                let g = data.read().unwrap();
                                let ch = chrome_height(&g, find_bar_open, dl_bar_open, default_browser_bar_open);
                                layout_views(&window, &chrome_webview, &tabs, active_tab_id, &split_groups, ch, 0);
                                sync_chrome_ui(&chrome_webview, &tabs, active_tab_id, &split_groups, &g);
                            } else {
                                let _ = proxy.send_event(UserEvent::OpenNewTab { url: target_url });
                            }
                        }
                        IpcMsg::SearchDomainRule { domain, action } => {
                            if let Some(tid) = page_tab_id
                                && !tabs.iter().any(|t| t.id == tid && t.url.starts_with("grid://"))
                            {
                                return;
                            }
                            let search_json = {
                                let mut g = data.write().unwrap();
                                g.set_search_domain_rule(&domain, &action);
                                json_for_script(&g.search)
                            };
                            let js = format!("window.__onGridSearchStateUpdated && window.__onGridSearchStateUpdated({search_json});");
                            for t in &tabs {
                                if t.url.starts_with("grid://") {
                                    let _ = t.webview.evaluate_script(&js);
                                }
                            }
                        }
                        IpcMsg::SearchRemoveRecent { query } => {
                            if let Some(tid) = page_tab_id
                                && !tabs.iter().any(|t| t.id == tid && t.url.starts_with("grid://"))
                            {
                                return;
                            }
                            let search_json = {
                                let mut g = data.write().unwrap();
                                g.remove_search_query(&query);
                                json_for_script(&g.search)
                            };
                            let js = format!("window.__onGridSearchStateUpdated && window.__onGridSearchStateUpdated({search_json});");
                            for t in &tabs {
                                if t.url.starts_with("grid://") {
                                    let _ = t.webview.evaluate_script(&js);
                                }
                            }
                        }
                        IpcMsg::SearchClearRecent => {
                            if let Some(tid) = page_tab_id
                                && !tabs.iter().any(|t| t.id == tid && t.url.starts_with("grid://"))
                            {
                                return;
                            }
                            let search_json = {
                                let mut g = data.write().unwrap();
                                g.clear_search_queries();
                                json_for_script(&g.search)
                            };
                            let js = format!("window.__onGridSearchStateUpdated && window.__onGridSearchStateUpdated({search_json});");
                            for t in &tabs {
                                if t.url.starts_with("grid://") {
                                    let _ = t.webview.evaluate_script(&js);
                                }
                            }
                        }
                        IpcMsg::SearchClearDomainRules => {
                            if let Some(tid) = page_tab_id
                                && !tabs.iter().any(|t| t.id == tid && t.url.starts_with("grid://"))
                            {
                                return;
                            }
                            let search_json = {
                                let mut g = data.write().unwrap();
                                g.search.boosted_domains.clear();
                                g.search.blocked_domains.clear();
                                g.save();
                                json_for_script(&g.search)
                            };
                            let js = format!("window.__onGridSearchStateUpdated && window.__onGridSearchStateUpdated({search_json});");
                            for t in &tabs {
                                if t.url.starts_with("grid://") {
                                    let _ = t.webview.evaluate_script(&js);
                                }
                            }
                        }
                        IpcMsg::SearchSaveShortcuts { shortcuts } => {
                            if let Some(tid) = page_tab_id
                                && !tabs.iter().any(|t| t.id == tid && t.url.starts_with("grid://"))
                            {
                                return;
                            }
                            let search_json = {
                                let mut g = data.write().unwrap();
                                g.set_search_shortcuts(shortcuts);
                                json_for_script(&g.search)
                            };
                            let js = format!("window.__onGridSearchStateUpdated && window.__onGridSearchStateUpdated({search_json});");
                            for t in &tabs {
                                if t.url.starts_with("grid://") {
                                    let _ = t.webview.evaluate_script(&js);
                                }
                            }
                        }
                        IpcMsg::OpenSplitUrl { url } => {
                            let tid = page_tab_id.unwrap_or(active_tab_id);
                            if page_tab_id.is_some()
                                && !tabs.iter().any(|t| t.id == tid && t.url.starts_with("grid://"))
                            {
                                return;
                            }
                            let resolved = {
                                let g = data.read().unwrap();
                                resolve_omnibox_input(&url, &g.settings.search_engine)
                            };
                            let allowed = resolved.starts_with("http://")
                                || resolved.starts_with("https://")
                                || resolved.starts_with("grid://");
                            if !allowed {
                                return;
                            }
                            // If this tab is already split on the left, reuse its right pane.
                            if let Some(existing_right_id) = split_groups
                                .iter()
                                .find(|sg| sg.left_id == tid)
                                .map(|sg| sg.right_id)
                                && let Some(rt) = tabs.iter_mut().find(|t| t.id == existing_right_id)
                            {
                                rt.url = resolved.clone();
                                rt.blocked_count = 0;
                                let _ = rt.webview.load_url(&to_webview_url(&resolved));
                                let g = data.read().unwrap();
                                sync_chrome_ui(&chrome_webview, &tabs, active_tab_id, &split_groups, &g);
                                drop(g);
                                save_last_session(&data, &tabs);
                            } else {
                                let new_id = next_tab_id;
                                next_tab_id += 1;
                                let ch = {
                                    let g = data.read().unwrap();
                                    chrome_height(&g, find_bar_open, dl_bar_open, default_browser_bar_open)
                                };
                                let rect = Rect {
                                    position: LogicalPosition::new(0.0, ch as f64).into(),
                                    size: LogicalSize::new(640.0, 720.0).into(),
                                };
                                let tab_host = WebViewHost {
                                    window: &window,
                                    #[cfg(target_os = "linux")]
                                    gtk_container: &tab_container,
                                };
                                if let Some(wv) = build_tab_webview(
                                    &tab_host,
                                    &mut web_context,
                                    new_id,
                                    &resolved,
                                    rect,
                                    &data,
                                    &retry_urls,
                                    &shared_blocker,
                                    &proxy,
                                    cfg!(target_os = "windows"),
                                    &active_tab_atomic,
                                    &cached_extensions,
                                    &display_profile,
                                ) {
                                    let new_title = grid_page_title(&resolved).unwrap_or_else(|| {
                                        url::Url::parse(&resolved)
                                            .ok()
                                            .and_then(|u| u.host_str().map(|h| h.trim_start_matches("www.").to_string()))
                                            .unwrap_or_else(|| resolved.clone())
                                    });
                                    let new_tab = Tab {
                                        id: new_id,
                                        title: new_title,
                                        url: resolved,
                                        blocked_count: 0,
                                        zoom: 1.0,
                                        native_controller_active: false,
                                        webview: wv,
                                    };
                                    if let Some(pos) = tabs.iter().position(|t| t.id == tid) {
                                        tabs.insert(pos + 1, new_tab);
                                    } else {
                                        tabs.push(new_tab);
                                    }
                                    split_groups.retain(|sg| sg.left_id != tid && sg.right_id != tid);
                                    let ratio = data
                                        .read()
                                        .map(|g| split_view::clamp_ratio(g.settings.split_ratio))
                                        .unwrap_or(split_view::DEFAULT_RATIO);
                                    split_groups.push(SplitGroup {
                                        left_id: tid,
                                        right_id: new_id,
                                        ratio,
                                    });
                                    let g = data.read().unwrap();
                                    invalidate_divider_z();
                                    layout_views(&window, &chrome_webview, &tabs, active_tab_id, &split_groups, ch, 0);
                                    sync_chrome_ui(&chrome_webview, &tabs, active_tab_id, &split_groups, &g);
                                    drop(g);
                                    save_last_session(&data, &tabs);
                                }
                            }
                        }
                        IpcMsg::Shortcut { action } => match action.as_str() {
                            "new_tab" => {
                                let _ = proxy.send_event(UserEvent::OpenNewTab {
                                    url: "grid://newtab".to_string(),
                                });
                            }
                            "close_tab" => {
                                let _ = proxy.send_event(UserEvent::ChromeIpc(
                                    serde_json::json!({ "type": "close_tab", "id": active_tab_id })
                                        .to_string(),
                                ));
                            }
                            "reopen_tab" => {
                                if let Some(u) = closed_urls.pop() {
                                    let _ = proxy.send_event(UserEvent::OpenNewTab { url: u });
                                }
                            }
                            "focus_omnibox" => {
                                let _ = chrome_webview.focus();
                                let _ = chrome_webview.evaluate_script("window.focusOmnibox && window.focusOmnibox()");
                            }
                            "toggle_fullscreen" => {
                                // F11, from a page or the chrome UI (the
                                // shortcut init script is injected into
                                // both). Applied by the FullscreenChanged
                                // handler, the one owner of the state.
                                let current = FULLSCREEN_ACTIVE
                                    .load(std::sync::atomic::Ordering::Relaxed);
                                if let Some(target) = fullscreen::resolve(
                                    current,
                                    fullscreen::FullscreenAction::Toggle,
                                ) {
                                    let _ = proxy.send_event(UserEvent::FullscreenChanged {
                                        fullscreen: target,
                                    });
                                }
                            }
                            "escape_focus" => {
                                // Esc exits true fullscreen, like other
                                // browsers. When a page element is in
                                // HTML5 fullscreen the engine usually
                                // consumes Esc itself and reports the
                                // exit through the platform hook; if the
                                // key does reach this script, exiting
                                // here is still correct and the later
                                // platform event resolves to a no-op.
                                if FULLSCREEN_ACTIVE.load(std::sync::atomic::Ordering::Relaxed) {
                                    let _ = proxy.send_event(UserEvent::FullscreenChanged {
                                        fullscreen: false,
                                    });
                                } else if let Some(t) = tabs.iter().find(|t| t.id == active_tab_id) {
                                    if t.url.starts_with("grid://newtab")
                                        || t.url.starts_with("grid://search")
                                        || t.url.starts_with("grid://home")
                                        || t.url.starts_with("grid://arcade")
                                    {
                                        let _ = t.webview.focus();
                                        let _ = t.webview.evaluate_script("window.__focusHomeSearch && window.__focusHomeSearch()");
                                    } else {
                                        let _ = chrome_webview.focus();
                                        let _ = chrome_webview.evaluate_script("window.focusOmnibox && window.focusOmnibox()");
                                    }
                                }
                            }
                            "open_find" => {
                                let _ = chrome_webview.evaluate_script("window.openFindBar && window.openFindBar()");
                            }
                            "reload" => {
                                dropdown_extra = 0;
                                CHROME_DROPDOWN_RECT.with(|c| c.set(None));let g = data.read().unwrap();
                                let ch = chrome_height(&g, find_bar_open, dl_bar_open, default_browser_bar_open);
                                layout_views(&window, &chrome_webview, &tabs, active_tab_id, &split_groups, ch, 0);
                                if let Some(t) = tabs.iter().find(|t| t.id == active_tab_id) {
                                    let _ = t.webview.evaluate_script("location.reload()");
                                }
                            }
                            "open_history" => {
                                let _ = proxy.send_event(UserEvent::OpenNewTab {
                                    url: "grid://history".to_string(),
                                });
                            }
                            "open_downloads" => {
                                let _ = proxy.send_event(UserEvent::OpenNewTab {
                                    url: "grid://downloads".to_string(),
                                });
                            }
                            "open_settings" => {
                                if let Some(t) = tabs.iter().find(|t| t.url.starts_with("grid://settings")) {
                                    let _ = proxy.send_event(UserEvent::ChromeIpc(
                                        serde_json::json!({ "type": "switch_tab", "id": t.id })
                                            .to_string(),
                                    ));
                                } else {
                                    let _ = proxy.send_event(UserEvent::OpenNewTab {
                                        url: "grid://settings".to_string(),
                                    });
                                }
                            }
                            "open_extensions_panel" => {
                                let _ = chrome_webview.evaluate_script(
                                    "window.__openExtPanelFromShortcut && window.__openExtPanelFromShortcut();",
                                );
                            }
                            "toggle_adblock" => {
                                let _ = proxy.send_event(UserEvent::ChromeIpc(
                                    serde_json::json!({ "type": "toggle_adblock" }).to_string(),
                                ));
                            }
                            "toggle_work_mode" => {
                                let _ = proxy.send_event(UserEvent::ChromeIpc(
                                    serde_json::json!({ "type": "toggle_work_mode" }).to_string(),
                                ));
                            }
                            "open_couch" => {
                                let _ = proxy.send_event(UserEvent::ChromeIpc(
                                    serde_json::json!({ "type": "open_couch_mode" }).to_string(),
                                ));
                            }
                            "open_agent" => {
                                let _ = proxy.send_event(UserEvent::ChromeIpc(
                                    serde_json::json!({ "type": "open_agent_mode" }).to_string(),
                                ));
                            }
                            "toggle_bookmark" => {
                                if let Some(t) = tabs.iter().find(|t| t.id == active_tab_id) {
                                    let mut g = data.write().unwrap();
                                    g.toggle_bookmark(t.title.clone(), t.url.clone());
                                    let ch = chrome_height(&g, find_bar_open, dl_bar_open, default_browser_bar_open);
                                    layout_views(&window, &chrome_webview, &tabs, active_tab_id, &split_groups, ch, 0);
                                    sync_chrome_ui(&chrome_webview, &tabs, active_tab_id, &split_groups, &g);
                                }
                            }
                            "prev_tab" | "next_tab" => {
                                let g = data.read().unwrap();
                                switch_relative_tab(
                                    &window,
                                    &chrome_webview,
                                    &tabs,
                                    &mut active_tab_id,
                                    &active_tab_atomic,
                                    &split_groups,
                                    &g,
                                    find_bar_open,
                                    dl_bar_open,
                                    action == "next_tab",
                                );
                            }
                            "zoom_in" | "zoom_out" | "zoom_reset" => {
                                if let Some(t) = tabs.iter_mut().find(|t| t.id == active_tab_id) {
                                    t.zoom = match action.as_str() {
                                        "zoom_in" => (t.zoom + 0.1).min(2.5),
                                        "zoom_out" => (t.zoom - 0.1).max(0.5),
                                        _ => 1.0,
                                    };
                                    platform::set_zoom(&t.webview, t.zoom);
                                }
                            }
                            _ => {}
                        },
                    }
                }
            },
            _ => {}
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_auth_popup_detection() {
        // Google Identity Services / OAuth popups must stay real popups.
        assert!(platform::is_auth_popup_url(
            "https://accounts.google.com/gsi/select?client_id=x&ux_mode=popup"
        ));
        assert!(platform::is_auth_popup_url(
            "https://accounts.google.com/o/oauth2/v2/auth?client_id=x"
        ));
        assert!(platform::is_auth_popup_url(
            "https://login.microsoftonline.com/common/oauth2/v2.0/authorize"
        ));
        assert!(platform::is_auth_popup_url("https://github.com/login/oauth/authorize"));
        assert!(platform::is_auth_popup_url("https://example.com/oauth/callback"));
        assert!(platform::is_auth_popup_url(
            "https://payments.google.com/payments/u/3/ui/buyflow"
        ));
        assert!(platform::is_auth_popup_url("https://pay.google.com/gp/p/ui/pay"));
        assert!(platform::is_auth_popup_url("https://gds.google.com/gms/choice"));
        assert!(platform::is_auth_popup_url(
            "https://hooks.stripe.com/3d_secure_2/hosted"
        ));
        assert!(platform::is_auth_popup_url(
            "https://myapp.firebaseapp.com/__/auth/handler"
        ));
        assert!(platform::is_auth_popup_url(
            "https://id.custom-corp.co.nz/popup?client_id=abc&response_type=code"
        ));
        assert!(platform::is_auth_popup_url("https://bank.example.co.nz/3ds/verify"));
        // Ad domains with auth-looking paths must still be rejected.
        assert!(!platform::is_auth_popup_url("https://ad.doubleclick.net/verify"));
        // Ordinary popups still become tabs.
        assert!(!platform::is_auth_popup_url("https://example.com/article"));
        assert!(!platform::is_auth_popup_url("https://github.com/sageajnz-create/Grid-Browser"));
        assert!(!platform::is_auth_popup_url("about:blank"));
        assert!(!platform::is_auth_popup_url("not a url"));
    }

    #[test]
    fn test_same_origin_for_spa_url_updates() {
        // Same origin, different path/query: accepted (e.g. YouTube video).
        assert!(same_origin(
            "https://www.youtube.com/watch?v=abc123",
            "https://www.youtube.com/"
        ));
        assert!(same_origin("https://example.com/a", "https://example.com/b"));
        // Cross-origin claims are rejected.
        assert!(!same_origin("https://evil.com/", "https://example.com/"));
        assert!(!same_origin("http://example.com/", "https://example.com/"));
        assert!(!same_origin("https://sub.example.com/", "https://example.com/"));
        assert!(!same_origin("not a url", "https://example.com/"));
        // Custom grid:// scheme SPA pushState updates.
        assert!(same_origin("grid://newtab?q=rust", "grid://newtab"));
        assert!(same_origin("grid://search?q=a", "grid://search?q=b"));
        assert!(!same_origin("grid://newtab?q=rust", "grid://settings"));
        assert!(!same_origin("grid://newtab", "https://example.com/"));
    }

    #[test]
    fn test_extract_grid_page() {
        assert_eq!(extract_grid_page("grid.settings", "/"), "settings");
        assert_eq!(extract_grid_page("grid.bookmarks", "/"), "bookmarks");
        assert_eq!(extract_grid_page("grid.history", "/"), "history");
        assert_eq!(extract_grid_page("grid.downloads", "/"), "downloads");
        assert_eq!(extract_grid_page("grid.localhost", "/settings"), "settings");
        assert_eq!(extract_grid_page("pacbrowse.settings", "/"), "settings");
        assert_eq!(extract_grid_page("newtab", ""), "newtab");
    }

    #[cfg(not(target_os = "linux"))]
    #[test]
    fn test_divider_protocol_serves_divider_html() {
        // The divider strip's whole UI rides on this response: the
        // custom protocol must hand the page the divider HTML bytes.
        let resp = divider_protocol_response();
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(resp.body().as_ref(), SPLIT_DIVIDER_HTML.as_bytes());
    }

    #[test]
    fn test_normalize_display_url() {
        assert_eq!(normalize_display_url("http://grid.settings/"), "grid://settings");
        assert_eq!(normalize_display_url("https://grid.localhost/history/"), "grid://history");
        assert_eq!(normalize_display_url("http://pacbrowse.settings/"), "grid://settings");
        assert_eq!(normalize_display_url("https://pacbrowse.localhost/history/"), "grid://history");
        assert_eq!(normalize_display_url("pacbrowse://settings"), "grid://settings");
        assert_eq!(normalize_display_url("pacbrowse://newtab"), "grid://newtab");
        assert_eq!(normalize_display_url("https://example.com"), "https://example.com");
    }

    #[test]
    fn test_default_bookmarks_empty_and_bar_collapsed() {
        let data = BrowserData::default();
        assert!(data.bookmarks.is_empty());
        assert_eq!(chrome_height(&data, false, false, false), 84);
        assert_eq!(chrome_height(&data, true, false, false), 120);
        assert_eq!(chrome_height(&data, false, true, false), 126);
        assert_eq!(chrome_height(&data, false, false, true), 122);
    }

    #[test]
    fn test_to_webview_url() {
        #[cfg(target_os = "windows")]
        assert_eq!(to_webview_url("grid://settings"), "http://grid.settings/");
        #[cfg(target_os = "windows")]
        assert_eq!(to_webview_url("pacbrowse://settings"), "http://grid.settings/");
        #[cfg(target_os = "windows")]
        assert_eq!(to_webview_url("pacbrowse://newtab"), "http://grid.newtab/");
        #[cfg(not(target_os = "windows"))]
        assert_eq!(to_webview_url("pacbrowse://settings"), "grid://settings");
        #[cfg(not(target_os = "windows"))]
        assert_eq!(to_webview_url("pacbrowse://newtab"), "grid://newtab");
        assert_eq!(to_webview_url("https://www.google.com"), "https://www.google.com");
    }

    #[test]
    fn test_sfx_assets_embedded() {
        let names = [
            "credit.wav", "death_0.wav", "death_1.wav", "eat_dot_0.wav", "eat_dot_1.wav",
            "eat_fruit.wav", "eat_ghost.wav", "extend.wav", "eyes.wav", "eyes_firstloop.wav",
            "fright.wav", "fright_firstloop.wav", "intermission.wav", "siren0.wav",
            "siren0_firstloop.wav", "siren1.wav", "siren1_firstloop.wav", "siren2.wav",
            "siren2_firstloop.wav", "siren3.wav", "siren3_firstloop.wav", "siren4.wav",
            "siren4_firstloop.wav", "start.wav",
        ];
        for n in names {
            let bytes = lookup_sfx_wav(&format!("/sfx/{n}")).expect(n);
            assert!(bytes.starts_with(b"RIFF"), "{n} should be RIFF WAV");
        }
        assert!(lookup_sfx_wav("/sfx/missing.wav").is_none());
    }

    #[test]
    fn test_layout_cache_skips_unchanged_and_applies_moved_or_resized() {
        let mut cache = LayoutCache::new();
        assert_eq!(
            cache.plan_chrome_show(0.0, 0.0, 1280.0, 84.0),
            ApplyActions {
                set_bounds: true,
                set_visible: true,
            }
        );
        // Identical rect and tiny sub-0.01 drift are skipped.
        assert_eq!(
            cache.plan_chrome_show(0.0, 0.0, 1280.0, 84.0),
            ApplyActions {
                set_bounds: false,
                set_visible: false,
            }
        );
        assert_eq!(
            cache.plan_chrome_show(0.005, -0.004, 1280.009, 83.995),
            ApplyActions {
                set_bounds: false,
                set_visible: false,
            }
        );
        // Move or resize beyond 0.01 px reapplies bounds only.
        assert_eq!(
            cache.plan_chrome_show(0.0, 0.0, 1280.5, 84.0),
            ApplyActions {
                set_bounds: true,
                set_visible: false,
            }
        );
        assert_eq!(
            cache.plan_tab_show(1, 0.0, 84.0, 1280.0, 636.0),
            ApplyActions {
                set_bounds: true,
                set_visible: true,
            }
        );
        assert_eq!(
            cache.plan_tab_show(1, 0.0, 84.0, 1280.0, 636.0),
            ApplyActions {
                set_bounds: false,
                set_visible: false,
            }
        );
        assert_eq!(
            cache.plan_tab_show(1, 10.0, 84.0, 1270.0, 636.0),
            ApplyActions {
                set_bounds: true,
                set_visible: false,
            }
        );
        // Divider skips bounds, visibility, and z-raise when unchanged.
        assert_eq!(
            cache.plan_divider_show(640.0, 84.0, 6.0, 636.0),
            (
                ApplyActions {
                    set_bounds: true,
                    set_visible: true,
                },
                true
            )
        );
        assert_eq!(
            cache.plan_divider_show(640.0, 84.0, 6.0, 636.0),
            (
                ApplyActions {
                    set_bounds: false,
                    set_visible: false,
                },
                false
            )
        );
    }

    #[test]
    fn test_layout_cache_visibility_toggles_and_invalidate() {
        let mut cache = LayoutCache::new();
        assert_eq!(
            cache.plan_tab_show(7, 0.0, 84.0, 1280.0, 636.0),
            ApplyActions {
                set_bounds: true,
                set_visible: true,
            }
        );
        // First hide toggles visibility only; second hide is a no-op.
        assert_eq!(
            cache.plan_tab_hide(7),
            ApplyActions {
                set_bounds: false,
                set_visible: true,
            }
        );
        assert_eq!(
            cache.plan_tab_hide(7),
            ApplyActions {
                set_bounds: false,
                set_visible: false,
            }
        );
        // Re-showing at the same rect toggles visibility without set_bounds.
        assert_eq!(
            cache.plan_tab_show(7, 0.0, 84.0, 1280.0, 636.0),
            ApplyActions {
                set_bounds: false,
                set_visible: true,
            }
        );
        // Side panel starts unpositioned; hiding records hidden and never
        // falsely matches a zero rect on a later show.
        assert_eq!(
            cache.plan_side_panel_hide(),
            ApplyActions {
                set_bounds: false,
                set_visible: true,
            }
        );
        assert_eq!(
            cache.plan_side_panel_hide(),
            ApplyActions {
                set_bounds: false,
                set_visible: false,
            }
        );
        assert_eq!(
            cache.plan_side_panel_show(0.0, 0.0, 0.0, 0.0),
            ApplyActions {
                set_bounds: true,
                set_visible: true,
            }
        );
        // Divider z-order invalidation raises without touching bounds/visibility.
        assert_eq!(
            cache.plan_divider_show(640.0, 84.0, 6.0, 636.0),
            (
                ApplyActions {
                    set_bounds: true,
                    set_visible: true,
                },
                true
            )
        );
        cache.invalidate_divider_z();
        assert_eq!(
            cache.plan_divider_show(640.0, 84.0, 6.0, 636.0),
            (
                ApplyActions {
                    set_bounds: false,
                    set_visible: false,
                },
                true
            )
        );
        // Full invalidation forces reapply across every slot.
        cache.invalidate();
        assert_eq!(
            cache.plan_tab_show(7, 0.0, 84.0, 1280.0, 636.0),
            ApplyActions {
                set_bounds: true,
                set_visible: true,
            }
        );
        assert_eq!(
            cache.plan_divider_show(640.0, 84.0, 6.0, 636.0),
            (
                ApplyActions {
                    set_bounds: true,
                    set_visible: true,
                },
                true
            )
        );
    }

    #[test]
    fn test_layout_cache_remove_tab_and_scale_factor() {
        let mut cache = LayoutCache::new();
        cache.plan_tab_show(42, 0.0, 84.0, 1280.0, 636.0);
        assert!(cache.tabs.contains_key(&42));
        cache.remove_tab(42);
        assert!(!cache.tabs.contains_key(&42));
        // After pruning, showing the same id again reapplies bounds & visibility.
        assert_eq!(
            cache.plan_tab_show(42, 0.0, 84.0, 1280.0, 636.0),
            ApplyActions {
                set_bounds: true,
                set_visible: true,
            }
        );
        assert!(cache.update_scale_factor(1.0));
        assert!(!cache.update_scale_factor(1.0));
        assert!(cache.update_scale_factor(1.5));
    }

    #[test]
    fn test_invaders_sfx_and_art_embedded() {
        let invaders_sfx = [
            "invaders/shoot.wav",
            "invaders/invaderkilled.wav",
            "invaders/explosion.wav",
            "invaders/fastinvader1.wav",
            "invaders/fastinvader2.wav",
            "invaders/fastinvader3.wav",
            "invaders/fastinvader4.wav",
            "invaders/ufo_highpitch.wav",
            "invaders/ufo_lowpitch.wav",
        ];
        for n in invaders_sfx {
            let bytes = lookup_sfx_wav(&format!("/sfx/{n}")).expect(n);
            assert!(bytes.starts_with(b"RIFF"), "{n} should be RIFF WAV");
        }

        let invaders_art = [
            "zone-1-cyan-nebula.webp",
            "zone-2-solar-forge.webp",
            "zone-3-emerald-expanse.webp",
            "zone-4-crimson-void.webp",
            "zone-5-frostbite-belt.webp",
            "enemy-scout.webp",
            "enemy-armored.webp",
            "enemy-bomber.webp",
            "enemy-boss.webp",
        ];
        for name in invaders_art {
            let (bytes, mime) = lookup_art(name).expect(name);
            assert_eq!(mime, "image/webp", "{name} should have image/webp mime");
            assert!(bytes.starts_with(b"RIFF"), "{name} should be RIFF WebP");
        }
        assert!(lookup_art("missing.webp").is_none());

        let chess_art: serde_json::Value =
            serde_json::from_str(chess_art_json()).expect("chess_art_json should be valid JSON");
        for key in ["backdrop", "divider", "emblem", "victory"] {
            let uri = chess_art
                .get(key)
                .and_then(|v| v.as_str())
                .unwrap_or_else(|| panic!("chess_art_json missing key `{key}`"));
            assert!(
                uri.starts_with("data:image/jpeg;base64,") && uri.len() > 64,
                "chess_art_json[{key}] should be a non-empty JPEG data URI"
            );
        }
    }

    #[test]
    fn test_newtab_templates_parity_and_placeholders() {
        let placeholders = [
            "/*ADBLOCK_JSON*/",
            "/*ARCADE_BG_DATA_URI*/",
            "/*BOOKMARKS_JSON*/",
            "/*CHESS_JS*/",
            "/*CHESS_STATS_JSON*/",
            "/*HIGH_SCORE*/",
            "/*HISTORY_JSON*/",
            "/*ICON_DATA_URI*/",
            "/*INVADERS_JS*/",
            "/*INVADERS_STATS_JSON*/",
            "/*LEADERBOARD_ENDPOINT_JSON*/",
            "/*PACMAN_CSS*/",
            "/*PACMAN_JS*/",
            "/*PACMAN_STATS_JSON*/",
            "/*RESTORE_SESSION_JSON*/",
            "/*THEME_JSON*/",
        ];
        let templates = [
            ("assets/newtab.html", include_str!("../assets/newtab.html")),
            (
                "assets/newtab.detailed.html",
                include_str!("../assets/newtab.detailed.html"),
            ),
        ];
        for (name, html) in templates {
            for token in placeholders {
                assert!(html.contains(token), "{name} missing placeholder {token}");
            }
            for marker in [
                "arcade-fire-btn",
                "__setTvMode",
                "daily-run-chip",
                "tab-best",
                "body.work-mode",
                "user-select: none",
                "workTrail",
                "pointerup",
                "/*GRID_FX_JS*/",
                "hadArcadeOnly",
            ] {
                assert!(html.contains(marker), "{name} missing parity marker `{marker}`");
            }
            assert!(
                !html.contains("document.body.classList.toggle('game-active', isArcadeOnly)"),
                "{name} must not unconditionally toggle game-active on theme updates"
            );
            assert!(
                !html.contains("Segoe UI"),
                "{name} must not reference legacy `Segoe UI`"
            );
            assert!(
                !html.to_ascii_lowercase().contains("#fefce8"),
                "{name} must not reference legacy `#fefce8`"
            );
        }
    }

    #[test]
    fn test_chrome_html_contracts() {
        for id in [
            "btn-extensions",
            "btn-modes",
            "modes-panel",
            "btn-theme-studio",
            "theme-studio-panel",
            "btn-search-mode",
            "btn-agent",
            "btn-workmode",
            "pinned-exts",
            "ext-panel",
            "split-pill",
            "pm-find",
            "pm-debug-targets",
            "btn-adblock",
            "btn-update",
            "btn-couch",
        ] {
            let attr = format!("id=\"{id}\"");
            assert!(CHROME_HTML.contains(&attr), "CHROME_HTML missing {attr}");
        }
        assert!(
            CHROME_HTML.contains("/*GRID_FX_JS*/"),
            "CHROME_HTML must embed /*GRID_FX_JS*/ placeholder"
        );
        assert!(
            CHROME_HTML.contains("function closeOtherPopups("),
            "CHROME_HTML must define closeOtherPopups"
        );
        assert!(
            CHROME_HTML.contains("__openExtPanelFromShortcut"),
            "CHROME_HTML must define __openExtPanelFromShortcut"
        );
        assert!(
            !CHROME_HTML.contains("0.1.34"),
            "CHROME_HTML must not contain stale 0.1.34 fallback string"
        );
        let html_body_idx = CHROME_HTML
            .find("html, body {")
            .expect("CHROME_HTML missing `html, body {` rule");
        let html_body_block = &CHROME_HTML[html_body_idx..];
        let close_brace = html_body_block
            .find('}')
            .expect("unclosed `html, body {` CSS block");
        assert!(
            html_body_block[..close_brace].contains("background: transparent;"),
            "CHROME_HTML must keep `html, body` transparent"
        );
    }

    #[test]
    fn test_internal_html_trust_and_diagnostics_contracts() {
        for id in [
            "set-diag-debug",
            "set-diag-chrome-ua",
            "extensions-card",
            "vpn-config",
            "wl-list",
            "custom-rules",
            "set-lb-endpoint",
        ] {
            let attr = format!("id=\"{id}\"");
            assert!(INTERNAL_HTML.contains(&attr), "INTERNAL_HTML missing {attr}");
        }

        let marker = "id=\"bm-import-logins\"";
        let pos = INTERNAL_HTML
            .find(marker)
            .expect("INTERNAL_HTML missing bm-import-logins checkbox");
        let tag_start = INTERNAL_HTML[..pos]
            .rfind('<')
            .expect("bm-import-logins must be inside an HTML tag");
        let tag_end = INTERNAL_HTML[pos..]
            .find('>')
            .map(|offset| pos + offset + 1)
            .expect("unclosed bm-import-logins tag");
        let tag = &INTERNAL_HTML[tag_start..tag_end];
        assert!(
            tag.to_ascii_lowercase().starts_with("<input"),
            "bm-import-logins should be an <input> element, got: {tag}"
        );
        assert!(
            !tag.to_ascii_lowercase().contains("checked"),
            "bm-import-logins must stay unchecked by default (opt-in trust invariant), got: {tag}"
        );
    }

    #[test]
    fn test_shortcuts_script_actions_handled() {
        for action in [
            "open_settings",
            "open_extensions_panel",
            "toggle_adblock",
            "toggle_work_mode",
            "open_couch",
            "focus_omnibox",
        ] {
            assert!(
                SHORTCUT_INIT_SCRIPT.contains(action),
                "SHORTCUT_INIT_SCRIPT missing action `{action}`"
            );
        }
        assert!(
            !SHORTCUT_INIT_SCRIPT.contains("e.key === '/'")
                && !SHORTCUT_INIT_SCRIPT.contains("k === '/'"),
            "SHORTCUT_INIT_SCRIPT must not bind `/` to focus search"
        );
    }

    #[test]
    fn test_readme_disclosure_intact() {
        let readme = include_str!("../README.md");
        for required in ["unticked by default", "SHA256SUMS.txt", "DPAPI"] {
            assert!(
                readme.contains(required),
                "README.md missing required disclosure text `{required}`"
            );
        }
        assert!(
            !readme.contains("checksum generation is being added"),
            "README.md must not contain outdated `checksum generation is being added` text"
        );
    }

    #[test]
    fn test_controller_js_native_handoff_contracts() {
        for required in [
            "navProto",
            "webkitGetGamepads",
            "EventTarget.prototype.addEventListener",
            "ongamepadconnected",
            "ongamepaddisconnected",
            "window.top.postMessage",
            "stopImmediatePropagation",
            "pagehide",
            "controller_native_state",
            "isGridOrigin",
            "__nctrl_active_v1",
            "__nctrl_inactive_v1",
        ] {
            assert!(
                CONTROLLER_JS.contains(required),
                "controller.js missing required native-controller handoff symbol `{required}`"
            );
        }
        assert!(
            !CONTROLLER_JS.contains("__gridNative") && !CONTROLLER_JS.contains("__pacbrowse"),
            "controller.js must not leak branded globals"
        );

        let on: IpcMsg =
            serde_json::from_str(r#"{"type":"controller_native_state","active":true}"#)
                .expect("deserialize active=true");
        assert!(matches!(on, IpcMsg::ControllerNativeState { active: true }));
        let off: IpcMsg =
            serde_json::from_str(r#"{"type":"controller_native_state","active":false}"#)
                .expect("deserialize active=false");
        assert!(matches!(off, IpcMsg::ControllerNativeState { active: false }));
    }

    #[test]
    fn test_couch_html_and_render_contracts() {
        for required in [
            "__pacCouchCtrl",
            "__onCouchDisplayChanged",
            "__onCouchStateUpdated",
            "__onCouchFetchResult",
            "__onCouchStreamsRanked",
            "__onCouchVttReady",
            "__onCouchStreamStarted",
            "__onCouchCacheCleared",
            "__applyTheme",
            "stremio-addons.net",
            "id=\"couch-player\"",
            "id=\"detail-modal\"",
            "id=\"hud-monitor\"",
            "id=\"hud-cache\"",
            "id=\"pl-vol\"",
            "id=\"pl-btn-audio\"",
            "object-fit: contain",
            "COUCH_STATE_JSON",
            "DISPLAY_PROFILE_JSON",
            "THEME_JSON",
            "EXTERNAL_PLAYERS_JSON",
            "STREAMER_INFO_JSON",
        ] {
            assert!(
                COUCH_HTML.contains(required),
                "COUCH_HTML missing required marker `{required}`"
            );
        }
        assert!(
            !COUCH_HTML.contains("Segoe UI"),
            "COUCH_HTML must not reference legacy `Segoe UI`"
        );
        assert!(
            !COUCH_HTML.to_ascii_lowercase().contains("#fefce8"),
            "COUCH_HTML must not reference legacy `#fefce8`"
        );

        let data = BrowserData::default();
        let disp = couch::DisplayProfile {
            physical_width: 3840,
            physical_height: 2160,
            tier_label: "4K UHD".to_string(),
            recommended_max_p: 2160,
            effective_max_p: 2160,
            ..Default::default()
        };
        let resp = render_custom_page("couch", None, &data, "https://example.com", &[], &disp);
        assert_eq!(resp.status(), StatusCode::OK);
        let html = String::from_utf8(resp.body().to_vec()).expect("utf8 html");
        assert!(html.contains("3840"));
        assert!(html.contains("4K UHD"));
        assert!(html.contains("com.linvo.cinemeta"));
        assert!(html.contains("com.stremio.torrentio.addon"));
        assert!(!html.contains("/*COUCH_STATE_JSON*/{}"));
        assert!(!html.contains("/*DISPLAY_PROFILE_JSON*/{}"));
    }

    #[test]
    fn test_couch_ipc_deserialization() {
        let open: IpcMsg = serde_json::from_str(r#"{"type":"open_couch_mode"}"#).unwrap();
        assert!(matches!(open, IpcMsg::OpenCouchMode));
        let inst: IpcMsg = serde_json::from_str(
            r#"{"type":"couch_install_addon_url","url":"stremio://example.com/manifest.json"}"#,
        )
        .unwrap();
        assert!(matches!(inst, IpcMsg::CouchInstallAddonUrl { .. }));
        let rank: IpcMsg = serde_json::from_str(
            r#"{"type":"couch_rank_streams","req_id":"r1","streams":[],"server_connected":false}"#,
        )
        .unwrap();
        assert!(matches!(rank, IpcMsg::CouchRankStreams { .. }));
        let vtt: IpcMsg =
            serde_json::from_str(r#"{"type":"couch_srt_to_vtt","req_id":"v1","srt":"hi"}"#)
                .unwrap();
        assert!(matches!(vtt, IpcMsg::CouchSrtToVtt { .. }));
        let tor: IpcMsg = serde_json::from_str(
            r#"{"type":"couch_start_torrent","req_id":"t1","info_hash":"0123456789abcdef0123456789abcdef01234567"}"#,
        )
        .unwrap();
        assert!(matches!(tor, IpcMsg::CouchStartTorrent { .. }));
        let prx: IpcMsg = serde_json::from_str(
            r#"{"type":"couch_prepare_http_stream","req_id":"p1","url":"https://example.com/v.mp4"}"#,
        )
        .unwrap();
        assert!(matches!(prx, IpcMsg::CouchPrepareHttpStream { .. }));
        let stp: IpcMsg = serde_json::from_str(r#"{"type":"couch_stop_stream"}"#).unwrap();
        assert!(matches!(stp, IpcMsg::CouchStopStream { .. }));
        let clr: IpcMsg = serde_json::from_str(r#"{"type":"couch_clear_cache"}"#).unwrap();
        assert!(matches!(clr, IpcMsg::CouchClearCache));
    }

    #[test]
    fn test_normalize_display_url_preserves_grid_query() {
        assert_eq!(
            normalize_display_url("http://grid.search/?q=rust+lang&t=images"),
            "grid://search?q=rust+lang&t=images"
        );
        assert_eq!(
            normalize_display_url("http://grid.newtab/?q=hello"),
            "grid://newtab?q=hello"
        );
        assert_eq!(
            normalize_display_url("http://grid.arcade/?play=1&game=pacman"),
            "grid://arcade?play=1&game=pacman"
        );
        assert_eq!(
            grid_page_title("grid://search?q=rust+async").as_deref(),
            Some("rust async — Grid Search")
        );
        assert_eq!(grid_page_title("grid://newtab").as_deref(), Some("Grid Search"));
        assert_eq!(grid_page_title("grid://arcade").as_deref(), Some("Grid Arcade"));
    }

    #[test]
    fn test_render_custom_page_search_and_arcade_routing() {
        let data = BrowserData::default();
        let disp = couch::DisplayProfile::default();

        let nt = render_custom_page("newtab", None, &data, "https://example.com", &[], &disp);
        let nt_html = String::from_utf8(nt.body().to_vec()).unwrap();
        assert!(nt_html.contains("__onGridSearchResult"));
        assert!(nt_html.contains("GRID SEARCH"));

        let sr = render_custom_page("search", Some("q=grid+browser&t=code"), &data, "https://example.com", &[], &disp);
        let sr_html = String::from_utf8(sr.body().to_vec()).unwrap();
        assert!(sr_html.contains("\"grid browser\""));
        assert!(sr_html.contains("\"code\""));

        let ag = render_custom_page("agent", Some("q=test+research&src_url=https://example.com/a&src_title=Doc"), &data, "https://example.com", &[], &disp);
        let ag_html = String::from_utf8(ag.body().to_vec()).unwrap();
        assert!(ag_html.contains("ag-sidebar"));
        assert!(ag_html.contains("\"test research\""));
        assert!(ag_html.contains("https://example.com/a"));
        assert!(!ag_html.contains("id=\"home-view\""));
        assert!(!ag_html.contains("id=\"results-view\""));

        let arc = render_custom_page("arcade", None, &data, "https://example.com", &[], &disp);
        let arc_html = String::from_utf8(arc.body().to_vec()).unwrap();
        assert!(arc_html.contains("pacman-canvas"));
        assert!(
            arc_html.contains("\"work_mode\":false"),
            "arcade route must render work_mode:false even when settings.work_mode is true"
        );

        assert!(is_arcade_page_url("grid://arcade"));
        assert!(is_arcade_page_url("grid://arcade?play=1&game=pacman"));
        assert!(is_arcade_page_url("grid://pacman"));
        assert!(is_arcade_page_url("grid://invaders"));
        assert!(is_arcade_page_url("grid://chess"));
        assert!(is_arcade_page_url("grid://newtab?customize=pac"));
        assert!(is_arcade_page_url("grid://newtab?play=1"));
        assert!(!is_arcade_page_url("grid://newtab"));
        assert!(!is_arcade_page_url("grid://search?q=pacman"));
        assert!(!is_arcade_page_url("grid://settings"));

        let cust = render_custom_page("newtab", Some("customize=pac"), &data, "https://example.com", &[], &disp);
        let cust_html = String::from_utf8(cust.body().to_vec()).unwrap();
        assert!(cust_html.contains("pacman-canvas"));
        assert!(cust_html.contains("\"work_mode\":false"));
    }

    #[test]
    fn test_search_html_contracts() {
        for required in [
            "__onGridSearchResult",
            "__onGridSearchSuggestions",
            "__onGridSearchHeadlines",
            "__onGridSearchStateUpdated",
            "__focusHomeSearch",
            "__applyTheme",
            "data-theme=\"cyber\"",
            "data-theme=\"emerald\"",
            "data-theme=\"crimson\"",
            "data-theme=\"midnight\"",
            "data-mode=\"light\"",
            "work-mode",
            "no-crt",
            "home-bg-canvas",
            "HOME_BG_THEMES",
            "body.mode-home #home-view",
            "user-select: none",
            "bg-dragging",
            "bgTrail",
            "pointerup",
            "/*GRID_FX_JS*/",
            "__gridFx",
            "/*ICON_DATA_URI*/",
            "/*THEME_JSON*/{}",
            "/*BOOKMARKS_JSON*/[]",
            "/*HISTORY_JSON*/[]",
            "/*SEARCH_STATE_JSON*/{}",
            "/*ADBLOCK_JSON*/{}",
            "/*ARCADE_SUMMARY_JSON*/{}",
            "/*RESTORE_SESSION_JSON*/[]",
            "/*INITIAL_QUERY_JSON*/\"\"",
            "/*INITIAL_VERTICAL_JSON*/\"all\"",
            "__onGridAgentEvent",
            "agent-overview",
        ] {
            assert!(SEARCH_HTML.contains(required), "SEARCH_HTML missing `{required}`");
        }
        assert!(!SEARCH_HTML.contains("id=\"agent-view\""), "SEARCH_HTML must not embed standalone agent-view");
        assert!(!SEARCH_HTML.contains("Segoe UI"), "SEARCH_HTML must not reference legacy `Segoe UI`");
        assert!(!SEARCH_HTML.to_ascii_lowercase().contains("#fefce8"), "SEARCH_HTML must not reference legacy `#fefce8`");
        assert!(!SEARCH_HTML.contains("tools-providers"), "SEARCH_HTML must not expose upstream provider badges");
        assert!(!SEARCH_HTML.contains("prov-badge"), "SEARCH_HTML must not contain unused prov-badge styles");
        assert!(!SEARCH_HTML.contains("id=\"arcade-deck\""), "SEARCH_HTML must not include Arcade deck");
        assert!(!SEARCH_HTML.contains("data-nav=\"grid://arcade\""), "SEARCH_HTML must not include Arcade nav button");
        assert!(!SEARCH_HTML.contains("data-nav=\"grid://couch\""), "SEARCH_HTML must not include Couch nav button");
        assert!(!SEARCH_HTML.contains("Special:Random"), "SEARCH_HTML Lucky button must not jump to Wikipedia Special:Random");
    }

    #[test]
    fn test_agent_html_contracts() {
        for required in [
            "__onGridAgentEvent",
            "__onGridSearchStateUpdated",
            "__applyTheme",
            "ag-sidebar",
            "ag-stream",
            "/*ICON_DATA_URI*/",
            "/*THEME_JSON*/{}",
            "/*SEARCH_STATE_JSON*/{}",
            "/*INITIAL_QUERY_JSON*/\"\"",
            "/*INITIAL_PAGE_CTX_JSON*/null",
            "agent_open_login",
            "auth_required",
            "approval_required",
            "web:gemini",
            "web:perplexity",
            "web:muse",
            "ag-muse-dock",
            "ag-bg-canvas",
            "HOME_BG_THEMES",
            "bg-dragging",
            "bgTrail",
            "pointerup",
            "/*GRID_FX_JS*/",
            "__gridFx",
            "open_split_url",
            "agent_personality",
        ] {
            assert!(AGENT_HTML.contains(required), "AGENT_HTML missing `{required}`");
        }
        assert!(!AGENT_HTML.contains("Segoe UI"), "AGENT_HTML must not reference legacy `Segoe UI`");
        assert!(!AGENT_HTML.to_ascii_lowercase().contains("#fefce8"), "AGENT_HTML must not reference legacy `#fefce8`");
    }

    #[test]
    fn test_search_ipc_deserialization() {
        let ex: IpcMsg = serde_json::from_str(
            r#"{"type":"search_execute","req_id":"r1","query":"rust","vertical":"code","page":1}"#,
        )
        .unwrap();
        assert!(matches!(ex, IpcMsg::SearchExecute { .. }));
        let sg: IpcMsg = serde_json::from_str(
            r#"{"type":"search_suggest","req_id":"s1","query":"ru"}"#,
        )
        .unwrap();
        assert!(matches!(sg, IpcMsg::SearchSuggest { .. }));
        let hl: IpcMsg = serde_json::from_str(r#"{"type":"search_fetch_headlines"}"#).unwrap();
        assert!(matches!(hl, IpcMsg::SearchFetchHeadlines));
        let dr: IpcMsg = serde_json::from_str(
            r#"{"type":"search_domain_rule","domain":"example.com","action":"boost"}"#,
        )
        .unwrap();
        assert!(matches!(dr, IpcMsg::SearchDomainRule { .. }));
        let ag: IpcMsg = serde_json::from_str(
            r#"{"type":"agent_execute","req_id":"a1","query":"compare rust and go","mode":"deep","focus":"code","muse_action":"task"}"#,
        )
        .unwrap();
        assert!(matches!(ag, IpcMsg::AgentExecute { .. }));
        let login_msg: IpcMsg = serde_json::from_str(
            r#"{"type":"agent_open_login","provider":"web:muse"}"#,
        )
        .unwrap();
        assert!(matches!(login_msg, IpcMsg::AgentOpenLogin { .. }));
        let disc_msg: IpcMsg = serde_json::from_str(
            r#"{"type":"agent_disconnect_account","provider":"web:muse"}"#,
        )
        .unwrap();
        assert!(matches!(disc_msg, IpcMsg::AgentDisconnectAccount { .. }));
        assert_eq!(grid_page_title("grid://agent").as_deref(), Some("Grid Agent"));
        let pref: IpcMsg = serde_json::from_str(
            r#"{"type":"search_save_pref","google_api_key":"k","google_cx":"c","searxng_url":"https://searx.example.com","location_mode":"manual","location_label":"Auckland, NZ"}"#,
        )
        .unwrap();
        assert!(matches!(pref, IpcMsg::SearchSavePref { .. }));
        let sp: IpcMsg = serde_json::from_str(
            r#"{"type":"open_split_url","url":"https://rust-lang.org"}"#,
        )
        .unwrap();
        assert!(matches!(sp, IpcMsg::OpenSplitUrl { .. }));
    }

    #[test]
    fn test_web_cursor_inject_js_contracts() {
        const ALL_VARS: [&str; 19] = [
            "--c-d", "--c-p", "--c-t", "--c-vt", "--c-g", "--c-gb", "--c-w", "--c-pr",
            "--c-na", "--c-m", "--c-ch", "--c-ew", "--c-ns", "--c-nwse", "--c-nesw",
            "--c-zi", "--c-zo", "--c-h", "--c-cp",
        ];
        const ALL_KEYS: [&str; 19] = [
            "default", "pointer", "text", "vertical-text", "grab", "grabbing", "wait",
            "progress", "not-allowed", "move", "crosshair", "ew-resize", "ns-resize",
            "nwse-resize", "nesw-resize", "zoom-in", "zoom-out", "help", "copy",
        ];
        for style in ["cassette", "reticle", "pixel", "neon", "dot"] {
            let mut s = state::Settings::default();
            s.cursor_style = style.to_string();
            s.cursor_size = "large".to_string();
            s.custom_accent = "#ff6600".to_string();
            let js = build_web_cursor_inject_js(&s);
            assert!(js.contains("data:image/svg+xml,"), "style {style} missing svg uri");
            assert!(js.contains("%23ff6600"), "style {style} missing custom accent");
            assert!(js.contains("c_style_9f"), "style {style} missing style id");
            assert!(js.contains("location.protocol!=='http:'&&location.protocol!=='https:'"), "style {style} missing protocol guard");
            assert!(js.contains("c!=='none'"), "style {style} missing cursor:none guard");
            assert!(js.contains("c.indexOf('url(')!==0"), "style {style} missing url() guard");
            assert!(js.contains("e.textContent!==css"), "style {style} missing style cache guard");
            assert!(js.contains("pointermove"), "style {style} missing pointermove fast path");
            assert!(js.contains("@media (hover: hover) and (pointer: fine)"));
            assert!(!js.contains("__grid") && !js.contains("__pacbrowse") && !js.contains("grid-cursor"), "style {style} leaked branding");
            for v in ALL_VARS {
                assert!(js.contains(v), "style {style} missing CSS var {v}");
            }
            for k in ALL_KEYS {
                assert!(js.contains(&format!("data-c-m=\\\"{k}\\\"")), "style {style} missing selector for {k}");
            }
            assert!(!build_web_cursor_doc_start_js(&s).is_empty());
            let div_js = build_divider_cursor_js(&s);
            assert!(div_js.contains("data:image/svg+xml,") && div_js.contains("__applyDividerCursor"));
        }

        let mut s = state::Settings::default();
        s.cursor_style = "system".to_string();
        let off_js = build_web_cursor_inject_js(&s);
        assert!(off_js.contains("e.remove()"));
        assert!(!off_js.contains("data:image/svg+xml,"));
        assert!(build_web_cursor_doc_start_js(&s).is_empty());
        let off_div = build_divider_cursor_js(&s);
        assert!(off_div.contains("ew-resize") && !off_div.contains("data:image/svg+xml,"));

        s.cursor_style = "cassette".to_string();
        s.cursor_on_web = false;
        let disabled_js = build_web_cursor_inject_js(&s);
        assert!(disabled_js.contains("e.remove()"));
        assert!(!disabled_js.contains("data:image/svg+xml,"));
        assert!(build_web_cursor_doc_start_js(&s).is_empty());

        for k in ALL_KEYS {
            assert!(FX_JS.contains(&format!("'{k}'")) || FX_JS.contains(&format!("{k}:")), "fx.js missing cursor key {k}");
        }
        assert!(OFFLINE_HTML.contains("/*GRID_FX_JS*/") && OFFLINE_HTML.contains("/*THEME_JSON*/{}"));
        assert!(include_str!("../assets/installer.html").contains("/*GRID_FX_JS*/"));
        assert!(FX_JS.contains("styleEl.textContent !== css") && FX_JS.contains("pointermove"));
        assert!(CHROME_HTML.contains("cursor: var(--c-p, pointer);"));
        assert!(INTERNAL_HTML.contains("cursor: var(--c-p, pointer);") && INTERNAL_HTML.contains("cursor: var(--c-g, grab);"));
    }
}
