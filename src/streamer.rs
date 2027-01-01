use crate::couch::validate_proxy_url;
use axum::Router;
use axum::body::Body;
use axum::extract::{Path as AxumPath, Query as AxumQuery, State as AxumState};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use librqbit::api::TorrentIdOrHash;
use librqbit::{
    AddTorrent, AddTorrentOptions, DhtSessionConfig, ManagedTorrent, Session, SessionOptions,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::io::SeekFrom;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio::net::TcpListener;
use tokio::runtime::{Builder as RtBuilder, Runtime};
use tokio_util::io::ReaderStream;

const VIDEO_EXTENSIONS: &[&str] = &[
    "mp4", "mkv", "webm", "m4v", "mov", "avi", "ts", "m2ts", "flv", "wmv",
];

const DEFAULT_TRACKERS: &[&str] = &[
    "udp://tracker.opentrackr.org:1337/announce",
    "udp://open.stealth.si:80/announce",
    "udp://tracker.torrent.eu.org:451/announce",
    "udp://exodus.desync.com:6969/announce",
    "udp://open.demonii.com:1337/announce",
    "https://tracker.tamersunion.org:443/announce",
];

const ALLOWED_PROXY_HEADERS: &[&str] = &[
    "referer",
    "origin",
    "user-agent",
    "authorization",
    "cookie",
];

pub fn stream_cache_dir() -> PathBuf {
    std::env::temp_dir().join("grid-couch-stream-cache")
}

pub fn dir_size_bytes(path: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(path) else {
        return 0;
    };
    let mut total: u64 = 0;
    for entry in entries.flatten() {
        let p = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&p) else {
            continue;
        };
        if meta.is_file() {
            total = total.saturating_add(meta.len());
        } else if meta.is_dir() {
            total = total.saturating_add(dir_size_bytes(&p));
        }
    }
    total
}

pub fn clear_cache_dir(path: &Path) -> u64 {
    let freed = dir_size_bytes(path);
    if path.exists() {
        if let Ok(entries) = std::fs::read_dir(path) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_dir() {
                    let _ = std::fs::remove_dir_all(&p);
                } else {
                    let _ = std::fs::remove_file(&p);
                }
            }
        }
    }
    let _ = std::fs::create_dir_all(path);
    freed
}

pub fn parse_http_range(header_val: &str, total: u64) -> Option<(u64, u64)> {
    if total == 0 {
        return None;
    }
    let spec = header_val.trim().strip_prefix("bytes=")?.trim();
    // Single-range only; reject multipart ranges.
    if spec.contains(',') {
        return None;
    }
    let (start_s, end_s) = spec.split_once('-')?;
    let start_s = start_s.trim();
    let end_s = end_s.trim();

    if start_s.is_empty() {
        // Suffix range: bytes=-N
        let suffix: u64 = end_s.parse().ok()?;
        if suffix == 0 {
            return None;
        }
        let len = suffix.min(total);
        Some((total - len, total - 1))
    } else if end_s.is_empty() {
        // Open-ended: bytes=start-
        let start: u64 = start_s.parse().ok()?;
        if start >= total {
            return None;
        }
        Some((start, total - 1))
    } else {
        let start: u64 = start_s.parse().ok()?;
        let end: u64 = end_s.parse().ok()?;
        if start >= total || start > end {
            return None;
        }
        Some((start, end.min(total - 1)))
    }
}

pub fn infer_video_mime(name_or_url: &str) -> &'static str {
    let clean = name_or_url
        .split(['?', '#'])
        .next()
        .unwrap_or(name_or_url);
    let ext = clean
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "mkv" => "video/x-matroska",
        "mov" => "video/quicktime",
        "avi" => "video/x-msvideo",
        "ts" | "m2ts" => "video/mp2t",
        "m3u8" => "application/vnd.apple.mpegurl",
        "flv" => "video/x-flv",
        "wmv" => "video/x-ms-wmv",
        _ => "video/mp4",
    }
}

fn is_video_filename(name: &str) -> bool {
    let ext = name
        .split(['?', '#'])
        .next()
        .unwrap_or(name)
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    VIDEO_EXTENSIONS.contains(&ext.as_str())
}

fn basename_lower(path: &str) -> String {
    path.rsplit(['/', '\\'])
        .next()
        .unwrap_or(path)
        .trim()
        .to_ascii_lowercase()
}

pub fn pick_best_video_file(
    files: &[(usize, String, u64)],
    explicit_idx: Option<usize>,
    filename_hint: Option<&str>,
) -> Option<usize> {
    if files.is_empty() {
        return None;
    }
    if let Some(idx) = explicit_idx {
        if let Some((_, name, _)) = files.iter().find(|(i, _, _)| *i == idx) {
            if is_video_filename(name) || files.len() == 1 {
                return Some(idx);
            }
        }
    }
    if let Some(hint) = filename_hint.map(|s| s.trim()).filter(|s| !s.is_empty()) {
        let hint_base = basename_lower(hint);
        if let Some((idx, _, _)) = files
            .iter()
            .find(|(_, name, _)| basename_lower(name) == hint_base)
        {
            return Some(*idx);
        }
    }

    let videos: Vec<&(usize, String, u64)> = files
        .iter()
        .filter(|(_, name, _)| is_video_filename(name))
        .collect();
    if !videos.is_empty() {
        let non_samples: Vec<&&(usize, String, u64)> = videos
            .iter()
            .filter(|(_, name, _)| !basename_lower(name).contains("sample"))
            .collect();
        if let Some((idx, _, _)) = non_samples
            .iter()
            .max_by_key(|(_, _, size)| *size)
            .map(|x| **x)
        {
            return Some(*idx);
        }
        return videos.iter().max_by_key(|(_, _, size)| *size).map(|x| x.0);
    }

    files.iter().max_by_key(|(_, _, size)| *size).map(|x| x.0)
}

fn is_valid_info_hash(hash: &str) -> bool {
    let h = hash.trim();
    if h.len() == 40 && h.bytes().all(|b| b.is_ascii_hexdigit()) {
        return true;
    }
    if h.len() == 32
        && h.bytes()
            .all(|b| matches!(b, b'A'..=b'Z' | b'a'..=b'z' | b'2'..=b'7'))
    {
        return true;
    }
    false
}

pub fn build_magnet_uri(info_hash: &str, sources: &[String]) -> Result<String, String> {
    let clean_hash = info_hash.trim();
    if !is_valid_info_hash(clean_hash) {
        return Err("Invalid torrent infoHash (expected 40 hex or 32 base32 chars)".to_string());
    }
    let normalized = if clean_hash.len() == 40 {
        clean_hash.to_ascii_lowercase()
    } else {
        clean_hash.to_ascii_uppercase()
    };

    let mut seen = HashSet::new();
    let mut trackers: Vec<String> = Vec::new();
    for s in sources {
        if let Some(tr) = s.trim().strip_prefix("tracker:") {
            let t = tr.trim();
            if !t.is_empty() && seen.insert(t.to_ascii_lowercase()) {
                trackers.push(t.to_string());
            }
        }
    }
    for t in DEFAULT_TRACKERS {
        if seen.insert(t.to_ascii_lowercase()) {
            trackers.push((*t).to_string());
        }
    }

    let mut uri = format!("magnet:?xt=urn:btih:{normalized}");
    for tr in trackers {
        let encoded: String = url::form_urlencoded::byte_serialize(tr.as_bytes()).collect();
        uri.push_str("&tr=");
        uri.push_str(&encoded);
    }
    Ok(uri)
}

fn find_tool_binary(name: &str, win_fallbacks: &[&str]) -> Option<String> {
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate.to_string_lossy().to_string());
            }
        }
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            let cand = PathBuf::from(local)
                .join("Microsoft")
                .join("WinGet")
                .join("Links")
                .join(name);
            if cand.is_file() {
                return Some(cand.to_string_lossy().to_string());
            }
        }
        for fb in win_fallbacks {
            if Path::new(fb).is_file() {
                return Some((*fb).to_string());
            }
        }
    }
    #[cfg(not(target_os = "windows"))]
    let _ = win_fallbacks;
    None
}

fn resolve_ffmpeg_binary() -> Option<String> {
    #[cfg(target_os = "windows")]
    {
        find_tool_binary(
            "ffmpeg.exe",
            &[
                r"C:\ProgramData\chocolatey\bin\ffmpeg.exe",
                r"C:\ffmpeg\bin\ffmpeg.exe",
            ],
        )
    }
    #[cfg(not(target_os = "windows"))]
    {
        find_tool_binary("ffmpeg", &[])
    }
}

fn resolve_ffprobe_binary() -> Option<String> {
    #[cfg(target_os = "windows")]
    {
        find_tool_binary(
            "ffprobe.exe",
            &[
                r"C:\ProgramData\chocolatey\bin\ffprobe.exe",
                r"C:\ffmpeg\bin\ffprobe.exe",
            ],
        )
    }
    #[cfg(not(target_os = "windows"))]
    {
        find_tool_binary("ffprobe", &[])
    }
}

pub fn is_browser_native_audio_codec(codec: &str) -> bool {
    let c = codec.trim().to_ascii_lowercase();
    matches!(
        c.as_str(),
        "aac" | "opus" | "vorbis" | "mp3" | "mp2" | "flac"
    ) || c.starts_with("pcm_")
}

fn has_audio_token(lower: &str, token: &str) -> bool {
    let bytes = lower.as_bytes();
    let t = token.as_bytes();
    if t.is_empty() || t.len() > bytes.len() {
        return false;
    }
    let is_word = |b: u8| b.is_ascii_alphanumeric();
    let mut start = 0;
    while let Some(rel) = lower[start..].find(token) {
        let idx = start + rel;
        let end = idx + t.len();
        let left_ok = idx == 0 || !is_word(bytes[idx - 1]);
        let right_ok = end == bytes.len() || !is_word(bytes[end]);
        if left_ok && right_ok {
            return true;
        }
        start = idx + 1;
    }
    false
}

pub fn filename_is_hevc(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    has_audio_token(&lower, "hevc")
        || has_audio_token(&lower, "h265")
        || has_audio_token(&lower, "h.265")
        || has_audio_token(&lower, "x265")
}

pub fn filename_needs_audio_remux(text: &str) -> bool {
    let lower = text
        .split(['?', '#'])
        .next()
        .unwrap_or(text)
        .to_ascii_lowercase();
    for tok in [
        "ac3", "ac-3", "eac3", "e-ac-3", "ddp", "dd+", "dd5.1", "dd2.0", "dts", "dtshd", "dts-hd",
        "truehd", "atmos", "5.1", "7.1",
    ] {
        if has_audio_token(&lower, tok) {
            return true;
        }
    }
    let is_risky_container = lower.ends_with(".mkv") || lower.ends_with(".avi") || lower.ends_with(".ts");
    let explicit_native = has_audio_token(&lower, "aac")
        || has_audio_token(&lower, "opus")
        || has_audio_token(&lower, "mp3");
    is_risky_container && !explicit_native
}

pub fn build_ffmpeg_remux_args(
    input_url: &str,
    start_sec: f64,
    audio_idx: usize,
    is_hevc: bool,
) -> Vec<String> {
    let mut args = vec![
        "-hide_banner".to_string(),
        "-loglevel".to_string(),
        "error".to_string(),
        "-fflags".to_string(),
        "+genpts+discardcorrupt".to_string(),
    ];
    if start_sec.is_finite() && start_sec > 0.5 {
        args.push("-ss".to_string());
        args.push(format!("{start_sec:.2}"));
    }
    args.push("-i".to_string());
    args.push(input_url.to_string());
    args.push("-map".to_string());
    args.push("0:v:0".to_string());
    args.push("-map".to_string());
    args.push(format!("0:a:{audio_idx}?"));
    args.push("-sn".to_string());
    args.push("-dn".to_string());
    args.push("-c:v".to_string());
    args.push("copy".to_string());
    if is_hevc {
        args.push("-tag:v".to_string());
        args.push("hvc1".to_string());
    }
    args.push("-c:a".to_string());
    args.push("aac".to_string());
    args.push("-ac".to_string());
    args.push("2".to_string());
    args.push("-ar".to_string());
    args.push("48000".to_string());
    args.push("-b:a".to_string());
    args.push("192k".to_string());
    args.push("-af".to_string());
    args.push("aresample=async=1:first_pts=0".to_string());
    args.push("-avoid_negative_ts".to_string());
    args.push("make_zero".to_string());
    args.push("-max_muxing_queue_size".to_string());
    args.push("1024".to_string());
    args.push("-f".to_string());
    args.push("mp4".to_string());
    args.push("-movflags".to_string());
    args.push("frag_keyframe+empty_moov+default_base_moof".to_string());
    args.push("pipe:1".to_string());
    args
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioTrackInfo {
    pub index: usize,
    pub codec: String,
    pub language: String,
    pub title: String,
    pub channels: u64,
    pub native: bool,
}

#[derive(Debug, Clone, Default)]
struct MediaProbe {
    probed: bool,
    duration_sec: f64,
    video_codec: String,
    is_hevc: bool,
    audio_tracks: Vec<AudioTrackInfo>,
}

fn lang_aliases(pref: &str) -> &'static [&'static str] {
    match pref {
        "en" | "eng" | "english" => &["en", "eng", "english"],
        "es" | "spa" | "spanish" => &["es", "spa", "spanish"],
        "fr" | "fre" | "fra" | "french" => &["fr", "fre", "fra", "french"],
        "de" | "ger" | "deu" | "german" => &["de", "ger", "deu", "german"],
        "ja" | "jpn" | "japanese" => &["ja", "jpn", "japanese"],
        "it" | "ita" | "italian" => &["it", "ita", "italian"],
        "pt" | "por" | "portuguese" => &["pt", "por", "portuguese"],
        _ => &[],
    }
}

fn track_matches_lang(track: &AudioTrackInfo, pref_lower: &str, aliases: &[&str]) -> bool {
    let lang = track.language.trim().to_ascii_lowercase();
    let title = track.title.trim().to_ascii_lowercase();
    if !aliases.is_empty() {
        if aliases.iter().any(|a| lang == *a || lang.starts_with(&format!("{a}-"))) {
            return true;
        }
        if aliases.iter().any(|a| a.len() >= 3 && has_audio_token(&title, a)) {
            return true;
        }
        return false;
    }
    lang == pref_lower
        || lang.starts_with(pref_lower)
        || (pref_lower.len() >= 3 && has_audio_token(&title, pref_lower))
}

fn is_commentary_or_ad_track(track: &AudioTrackInfo) -> bool {
    let t = track.title.to_ascii_lowercase();
    t.contains("commentary") || t.contains("description") || t.contains("ad ") || t.contains("(ad)")
}

pub fn pick_preferred_audio_track(tracks: &[AudioTrackInfo], preferred_lang: &str) -> usize {
    if tracks.is_empty() {
        return 0;
    }
    let pref_lower = preferred_lang.trim().to_ascii_lowercase();
    if !pref_lower.is_empty() {
        let aliases = lang_aliases(&pref_lower);
        // First pass: matching language AND not commentary/audio description.
        if let Some(tr) = tracks
            .iter()
            .find(|t| track_matches_lang(t, &pref_lower, aliases) && !is_commentary_or_ad_track(t))
        {
            return tr.index;
        }
        // Second pass: any track matching language.
        if let Some(tr) = tracks
            .iter()
            .find(|t| track_matches_lang(t, &pref_lower, aliases))
        {
            return tr.index;
        }
    }
    // Fallback to undetermined language track.
    if let Some(tr) = tracks
        .iter()
        .find(|t| t.language.trim().eq_ignore_ascii_case("und") && !is_commentary_or_ad_track(t))
        .or_else(|| tracks.iter().find(|t| t.language.trim().eq_ignore_ascii_case("und")))
    {
        return tr.index;
    }
    tracks[0].index
}

#[derive(Debug, Clone, Serialize)]
pub struct StartedTorrent {
    pub stream_url: String,
    pub remux_url: Option<String>,
    pub probe_url: String,
    pub torrent_id: usize,
    pub file_idx: usize,
    pub file_name: String,
    pub file_size: u64,
    pub mime_type: String,
    pub recommended_remux: bool,
    pub is_hevc: bool,
    pub ffmpeg_available: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct PreparedHttpStream {
    pub stream_url: String,
    pub remux_url: Option<String>,
    pub probe_url: String,
    pub mime_type: String,
    pub recommended_remux: bool,
    pub is_hevc: bool,
    pub ffmpeg_available: bool,
}

#[derive(Debug, Deserialize, Default)]
struct RemuxQuery {
    #[serde(default)]
    t: f64,
    #[serde(default)]
    a: Option<usize>,
    #[serde(default)]
    lang: Option<String>,
    #[serde(default)]
    hevc: Option<u8>,
}

#[derive(Debug, Deserialize, Default)]
struct ProbeQuery {
    #[serde(default)]
    lang: Option<String>,
}

#[derive(Debug, Clone)]
struct ActiveTorrentInfo {
    torrent_id: usize,
    info_hash: String,
    file_idx: usize,
    file_name: String,
    file_size: u64,
    mime_type: String,
}

#[derive(Debug, Clone)]
struct ProxyTarget {
    url: String,
    headers: HashMap<String, String>,
}

struct StreamerState {
    cache_dir: PathBuf,
    local_addr: String,
    ffmpeg_path: Option<String>,
    ffprobe_path: Option<String>,
    active_remux_cancel: tokio::sync::Mutex<Option<tokio::sync::oneshot::Sender<()>>>,
    probe_cache: tokio::sync::Mutex<HashMap<String, MediaProbe>>,
    session: Mutex<Option<Arc<Session>>>,
    session_init_lock: tokio::sync::Mutex<()>,
    active: RwLock<Option<ActiveTorrentInfo>>,
    proxy_streams: RwLock<HashMap<String, ProxyTarget>>,
    proxy_order: Mutex<Vec<String>>,
    token_seq: AtomicU64,
    http_client: reqwest::Client,
}

impl StreamerState {
    async fn cancel_active_remux(&self) {
        if let Some(tx) = self.active_remux_cancel.lock().await.take() {
            let _ = tx.send(());
        }
    }

    async fn ensure_session(&self) -> Result<Arc<Session>, String> {
        if let Some(s) = self.session.lock().unwrap().clone() {
            return Ok(s);
        }
        let _guard = self.session_init_lock.lock().await;
        if let Some(s) = self.session.lock().unwrap().clone() {
            return Ok(s);
        }
        let _ = std::fs::create_dir_all(&self.cache_dir);
        let opts = SessionOptions {
            dht: Some(DhtSessionConfig {
                bootstrap_addrs: None,
                port: None,
                persistence: None,
            }),
            persistence: None,
            fastresume: false,
            ..Default::default()
        };
        let session = Session::new_with_opts(self.cache_dir.clone(), opts)
            .await
            .map_err(|e| format!("Failed to start torrent engine: {e}"))?;
        *self.session.lock().unwrap() = Some(session.clone());
        Ok(session)
    }

    fn current_session(&self) -> Option<Arc<Session>> {
        self.session.lock().unwrap().clone()
    }

    fn get_torrent_handle(&self, tid: usize) -> Option<Arc<ManagedTorrent>> {
        let session = self.current_session()?;
        session.get(TorrentIdOrHash::Id(tid))
    }

    async fn clear_torrents(&self, delete_files: bool) -> (u64, u64) {
        self.cancel_active_remux().await;
        self.probe_cache.lock().await.clear();
        let before = dir_size_bytes(&self.cache_dir);
        *self.active.write().unwrap() = None;
        if let Some(session) = self.current_session() {
            let ids: Vec<usize> = session.with_torrents(|iter| iter.map(|(id, _)| id).collect());
            for id in ids {
                let _ = session.delete(TorrentIdOrHash::Id(id), delete_files).await;
            }
        }
        if delete_files {
            // Brief yield so file handles released by torrent drop are closed on Windows.
            tokio::time::sleep(Duration::from_millis(80)).await;
            let freed_dir = clear_cache_dir(&self.cache_dir);
            let remaining = dir_size_bytes(&self.cache_dir);
            let freed = before.max(freed_dir).saturating_sub(remaining);
            (freed, remaining)
        } else {
            (0, before)
        }
    }
}

pub struct CouchStreamer {
    runtime: Runtime,
    base_url: String,
    state: Arc<StreamerState>,
}

impl CouchStreamer {
    pub fn start() -> Result<Self, String> {
        let cache_dir = stream_cache_dir();
        // Sweep any orphaned files left behind by an earlier crash.
        let _ = clear_cache_dir(&cache_dir);

        let runtime = RtBuilder::new_multi_thread()
            .worker_threads(2)
            .thread_name("grid-streamer")
            .enable_all()
            .build()
            .map_err(|e| format!("Failed to build streamer runtime: {e}"))?;

        let http_client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::limited(10))
            .connect_timeout(Duration::from_secs(12))
            .build()
            .map_err(|e| format!("Failed to build stream HTTP client: {e}"))?;

        let (listener, addr) = runtime
            .block_on(async {
                let l = TcpListener::bind("127.0.0.1:0").await?;
                let a = l.local_addr()?;
                Ok::<_, std::io::Error>((l, a))
            })
            .map_err(|e| format!("Failed to bind local streamer port: {e}"))?;
        let base_url = format!("http://{addr}");

        let ffmpeg_path = resolve_ffmpeg_binary();
        let ffprobe_path = resolve_ffprobe_binary();

        let state = Arc::new(StreamerState {
            cache_dir,
            local_addr: base_url.clone(),
            ffmpeg_path,
            ffprobe_path,
            active_remux_cancel: tokio::sync::Mutex::new(None),
            probe_cache: tokio::sync::Mutex::new(HashMap::new()),
            session: Mutex::new(None),
            session_init_lock: tokio::sync::Mutex::new(()),
            active: RwLock::new(None),
            proxy_streams: RwLock::new(HashMap::new()),
            proxy_order: Mutex::new(Vec::new()),
            token_seq: AtomicU64::new(1),
            http_client,
        });

        let app = Router::new()
            .route("/status", get(handle_status))
            .route(
                "/torrent/{tid}/file/{fid}",
                get(handle_torrent_stream).head(handle_torrent_stream),
            )
            .route(
                "/proxy/{token}",
                get(handle_proxy_stream).head(handle_proxy_stream),
            )
            .route(
                "/remux/torrent/{tid}/file/{fid}",
                get(handle_remux_torrent),
            )
            .route("/remux/proxy/{token}", get(handle_remux_proxy))
            .route(
                "/probe/torrent/{tid}/file/{fid}",
                get(handle_probe_torrent),
            )
            .route("/probe/proxy/{token}", get(handle_probe_proxy))
            .with_state(state.clone());

        runtime.spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        Ok(Self {
            runtime,
            base_url,
            state,
        })
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    pub fn ffmpeg_available(&self) -> bool {
        self.state.ffmpeg_path.is_some()
    }

    pub fn cache_size_bytes(&self) -> u64 {
        dir_size_bytes(&self.state.cache_dir)
    }

    pub fn register_proxy_stream(
        &self,
        raw_url: &str,
        raw_headers: HashMap<String, String>,
        allowed_local_origin: Option<&str>,
    ) -> Result<PreparedHttpStream, String> {
        let parsed = validate_proxy_url(raw_url, allowed_local_origin)?;
        let clean_url = parsed.to_string();
        let mime = infer_video_mime(&clean_url).to_string();

        let mut headers = HashMap::new();
        for (k, v) in raw_headers {
            let kl = k.trim().to_ascii_lowercase();
            if ALLOWED_PROXY_HEADERS.contains(&kl.as_str()) && !v.contains('\r') && !v.contains('\n')
            {
                headers.insert(kl, v);
            }
        }

        let token = format!("p{}", self.state.token_seq.fetch_add(1, Ordering::Relaxed));
        {
            let mut map = self.state.proxy_streams.write().unwrap();
            let mut order = self.state.proxy_order.lock().unwrap();
            map.insert(
                token.clone(),
                ProxyTarget {
                    url: clean_url.clone(),
                    headers,
                },
            );
            order.push(token.clone());
            while order.len() > 24 {
                let oldest = order.remove(0);
                map.remove(&oldest);
            }
        }
        let has_ffmpeg = self.state.ffmpeg_path.is_some();
        let is_hls = mime == "application/vnd.apple.mpegurl";
        let remux_url = if has_ffmpeg && !is_hls {
            Some(format!("{}/remux/proxy/{token}", self.base_url))
        } else {
            None
        };
        Ok(PreparedHttpStream {
            stream_url: format!("{}/proxy/{token}", self.base_url),
            remux_url,
            probe_url: format!("{}/probe/proxy/{token}", self.base_url),
            mime_type: mime,
            recommended_remux: has_ffmpeg && !is_hls && filename_needs_audio_remux(&clean_url),
            is_hevc: filename_is_hevc(&clean_url),
            ffmpeg_available: has_ffmpeg,
        })
    }

    pub fn start_torrent(
        &self,
        info_hash: &str,
        file_idx: Option<usize>,
        filename_hint: Option<&str>,
        sources: &[String],
        auto_clear_prev: bool,
    ) -> Result<StartedTorrent, String> {
        let magnet = build_magnet_uri(info_hash, sources)?;
        let hash_norm = info_hash.trim().to_ascii_lowercase();
        let state = self.state.clone();
        let base_url = self.base_url.clone();
        let hint_owned = filename_hint.map(|s| s.to_string());

        self.runtime.block_on(async move {
            let _ = state.clear_torrents(auto_clear_prev).await;
            let session = state.ensure_session().await?;

            let add_resp = session
                .add_torrent(
                    AddTorrent::from_url(magnet),
                    Some(AddTorrentOptions {
                        overwrite: true,
                        ..Default::default()
                    }),
                )
                .await
                .map_err(|e| format!("Failed to add torrent stream: {e}"))?;

            let handle = add_resp
                .into_handle()
                .ok_or_else(|| "Torrent engine did not return a handle".to_string())?;
            let tid = handle.id();

            let init_res = tokio::time::timeout(
                Duration::from_secs(45),
                handle.wait_until_initialized(),
            )
            .await;

            match init_res {
                Ok(Ok(())) => {}
                Ok(Err(e)) => {
                    let _ = session.delete(TorrentIdOrHash::Id(tid), auto_clear_prev).await;
                    return Err(format!("Failed to fetch torrent metadata: {e}"));
                }
                Err(_) => {
                    let _ = session.delete(TorrentIdOrHash::Id(tid), auto_clear_prev).await;
                    return Err("Timed out waiting for torrent peers/metadata (45s). Try another source.".to_string());
                }
            }

            let files: Vec<(usize, String, u64)> = handle
                .with_metadata(|meta| {
                    meta.file_infos
                        .iter()
                        .enumerate()
                        .map(|(idx, fi)| {
                            (idx, fi.relative_filename.to_string_lossy().to_string(), fi.len)
                        })
                        .collect()
                })
                .map_err(|e| format!("Could not read torrent file list: {e}"))?;

            let chosen_idx = pick_best_video_file(&files, file_idx, hint_owned.as_deref())
                .ok_or_else(|| "Torrent contains no playable files".to_string())?;
            let (_, chosen_name, chosen_size) = files
                .iter()
                .find(|(i, _, _)| *i == chosen_idx)
                .cloned()
                .ok_or_else(|| "Selected file index not found in torrent".to_string())?;

            let mut only = HashSet::new();
            only.insert(chosen_idx);
            let _ = session.update_only_files(&handle, &only).await;

            let mime = infer_video_mime(&chosen_name).to_string();
            *state.active.write().unwrap() = Some(ActiveTorrentInfo {
                torrent_id: tid,
                info_hash: hash_norm,
                file_idx: chosen_idx,
                file_name: chosen_name.clone(),
                file_size: chosen_size,
                mime_type: mime.clone(),
            });

            let has_ffmpeg = state.ffmpeg_path.is_some();
            let remux_url = if has_ffmpeg {
                Some(format!("{base_url}/remux/torrent/{tid}/file/{chosen_idx}"))
            } else {
                None
            };
            Ok(StartedTorrent {
                stream_url: format!("{base_url}/torrent/{tid}/file/{chosen_idx}"),
                remux_url,
                probe_url: format!("{base_url}/probe/torrent/{tid}/file/{chosen_idx}"),
                torrent_id: tid,
                file_idx: chosen_idx,
                file_name: chosen_name.clone(),
                file_size: chosen_size,
                mime_type: mime,
                recommended_remux: has_ffmpeg && filename_needs_audio_remux(&chosen_name),
                is_hevc: filename_is_hevc(&chosen_name),
                ffmpeg_available: has_ffmpeg,
            })
        })
    }

    pub fn stop_active_stream(&self, clear_files: bool) -> (u64, u64) {
        let state = self.state.clone();
        self.runtime
            .block_on(async move { state.clear_torrents(clear_files).await })
    }

    pub fn clear_all_cache(&self) -> (u64, u64) {
        let state = self.state.clone();
        self.runtime
            .block_on(async move { state.clear_torrents(true).await })
    }

    pub fn shutdown(&self, clear_cache: bool) {
        let state = self.state.clone();
        let _ = self.runtime.block_on(async move {
            let _ = tokio::time::timeout(
                Duration::from_secs(3),
                state.clear_torrents(clear_cache),
            )
            .await;
        });
        if clear_cache {
            let _ = clear_cache_dir(&self.state.cache_dir);
        }
    }
}

async fn handle_status(AxumState(state): AxumState<Arc<StreamerState>>) -> Response {
    let active = state.active.read().unwrap().clone();
    let cache_bytes = dir_size_bytes(&state.cache_dir);
    let mut json = serde_json::json!({
        "ready": true,
        "active": active.is_some(),
        "cache_bytes": cache_bytes,
        "ffmpeg_available": state.ffmpeg_path.is_some(),
    });
    if let Some(info) = active {
        json["torrent_id"] = serde_json::json!(info.torrent_id);
        json["info_hash"] = serde_json::json!(info.info_hash);
        json["file_name"] = serde_json::json!(info.file_name);
        json["file_size"] = serde_json::json!(info.file_size);
        json["mime_type"] = serde_json::json!(info.mime_type);
        if let Some(handle) = state.get_torrent_handle(info.torrent_id) {
            let st = handle.stats();
            let file_prog = st.file_progress.get(info.file_idx).copied().unwrap_or(st.progress_bytes);
            let pct = if info.file_size > 0 {
                ((file_prog as f64 / info.file_size as f64) * 100.0).clamp(0.0, 100.0)
            } else {
                0.0
            };
            json["state"] = serde_json::json!(st.state.to_string());
            json["progress_bytes"] = serde_json::json!(file_prog);
            json["downloaded_bytes"] = serde_json::json!(file_prog);
            json["progress_pct"] = serde_json::json!((pct * 10.0).round() / 10.0);
            if let Some(live) = st.live {
                json["download_speed_mbps"] = serde_json::json!((live.download_speed.mbps * 100.0).round() / 100.0);
                json["peers_live"] = serde_json::json!(live.snapshot.peer_stats.live);
                json["peers_seen"] = serde_json::json!(live.snapshot.peer_stats.seen);
                json["seeders_live"] = serde_json::json!(live.snapshot.peer_stats.live_seeders);
            }
        }
    }
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
        .header(header::CACHE_CONTROL, "no-store")
        .body(Body::from(json.to_string()))
        .unwrap()
}

async fn handle_torrent_stream(
    method: Method,
    AxumState(state): AxumState<Arc<StreamerState>>,
    AxumPath((tid, fid)): AxumPath<(usize, usize)>,
    req_headers: HeaderMap,
) -> Response {
    let Some(handle) = state.get_torrent_handle(tid) else {
        return (StatusCode::NOT_FOUND, "Stream not found").into_response();
    };
    let meta_res = handle.with_metadata(|m| {
        m.file_infos
            .get(fid)
            .map(|fi| (fi.relative_filename.to_string_lossy().to_string(), fi.len))
    });
    let Ok(Some((file_name, file_size))) = meta_res else {
        return (StatusCode::NOT_FOUND, "File not found in torrent").into_response();
    };
    let mime = infer_video_mime(&file_name);

    let range_hdr = req_headers
        .get(header::RANGE)
        .and_then(|v| v.to_str().ok());
    let (status, start, end) = if let Some(rh) = range_hdr {
        match parse_http_range(rh, file_size) {
            Some((s, e)) => (StatusCode::PARTIAL_CONTENT, s, e),
            None => {
                return Response::builder()
                    .status(StatusCode::RANGE_NOT_SATISFIABLE)
                    .header(header::CONTENT_RANGE, format!("bytes */{file_size}"))
                    .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
                    .body(Body::empty())
                    .unwrap();
            }
        }
    } else {
        (StatusCode::OK, 0, file_size.saturating_sub(1))
    };
    let content_len = if file_size == 0 { 0 } else { end - start + 1 };

    let mut builder = Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, mime)
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CONTENT_LENGTH, content_len.to_string())
        .header(header::CONTENT_DISPOSITION, "inline")
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
        .header(header::CACHE_CONTROL, "no-store");
    if status == StatusCode::PARTIAL_CONTENT {
        builder = builder.header(
            header::CONTENT_RANGE,
            format!("bytes {start}-{end}/{file_size}"),
        );
    }
    if method == Method::HEAD || content_len == 0 {
        return builder.body(Body::empty()).unwrap();
    }

    let mut stream = match handle.stream(fid).await {
        Ok(s) => s,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Failed to open stream: {e}"),
            )
                .into_response();
        }
    };
    if start > 0 && let Err(e) = stream.seek(SeekFrom::Start(start)).await {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Failed to seek stream: {e}"),
        )
            .into_response();
    }

    let limited = stream.take(content_len);
    let body = Body::from_stream(ReaderStream::with_capacity(limited, 64 * 1024));
    builder.body(body).unwrap()
}

async fn handle_proxy_stream(
    method: Method,
    AxumState(state): AxumState<Arc<StreamerState>>,
    AxumPath(token): AxumPath<String>,
    req_headers: HeaderMap,
) -> Response {
    let target = state.proxy_streams.read().unwrap().get(&token).cloned();
    let Some(target) = target else {
        return (StatusCode::NOT_FOUND, "Proxy stream expired").into_response();
    };

    let req_method = if method == Method::HEAD {
        reqwest::Method::HEAD
    } else {
        reqwest::Method::GET
    };
    let mut out_req = state.http_client.request(req_method, &target.url);
    if let Some(range) = req_headers.get(header::RANGE).and_then(|v| v.to_str().ok()) {
        out_req = out_req.header(reqwest::header::RANGE, range);
    }
    for (k, v) in &target.headers {
        if let (Ok(hn), Ok(hv)) = (
            reqwest::header::HeaderName::from_bytes(k.as_bytes()),
            reqwest::header::HeaderValue::from_str(v),
        ) {
            out_req = out_req.header(hn, hv);
        }
    }

    let upstream = match out_req.send().await {
        Ok(r) => r,
        Err(e) => {
            return (
                StatusCode::BAD_GATEWAY,
                format!("Upstream stream error: {e}"),
            )
                .into_response();
        }
    };

    let status = StatusCode::from_u16(upstream.status().as_u16())
        .unwrap_or(StatusCode::BAD_GATEWAY);
    let up_ct = upstream
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    let final_ct = if up_ct.is_empty()
        || up_ct.starts_with("application/octet-stream")
        || up_ct.starts_with("binary/octet-stream")
    {
        infer_video_mime(&target.url).to_string()
    } else {
        up_ct
    };

    let mut builder = Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, final_ct)
        .header(header::CONTENT_DISPOSITION, "inline")
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
        .header(header::CACHE_CONTROL, "no-store");

    for pass_name in ["content-length", "content-range", "accept-ranges"] {
        if let Some(val) = upstream.headers().get(pass_name)
            && let (Ok(hn), Ok(hv)) = (
                HeaderName::from_bytes(pass_name.as_bytes()),
                HeaderValue::from_bytes(val.as_bytes()),
            )
        {
            builder = builder.header(hn, hv);
        }
    }

    if method == Method::HEAD {
        return builder.body(Body::empty()).unwrap();
    }
    let body = Body::from_stream(upstream.bytes_stream());
    builder.body(body).unwrap()
}

async fn probe_url_cached(state: &Arc<StreamerState>, input_url: &str) -> MediaProbe {
    if let Some(cached) = state.probe_cache.lock().await.get(input_url).cloned() {
        return cached;
    }
    let Some(ffprobe) = state.ffprobe_path.clone() else {
        return MediaProbe::default();
    };

    let mut cmd = tokio::process::Command::new(&ffprobe);
    cmd.args([
        "-v",
        "quiet",
        "-print_format",
        "json",
        "-show_format",
        "-show_streams",
        input_url,
    ])
    .stdout(std::process::Stdio::piped())
    .stderr(std::process::Stdio::null())
    .stdin(std::process::Stdio::null())
    .kill_on_drop(true);
    #[cfg(target_os = "windows")]
    {
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let out_res = tokio::time::timeout(Duration::from_secs(8), cmd.output()).await;
    let Ok(Ok(out)) = out_res else {
        return MediaProbe::default();
    };

    let parsed: serde_json::Value =
        serde_json::from_slice(&out.stdout).unwrap_or_else(|_| serde_json::json!({}));
    let duration_sec = parsed
        .get("format")
        .and_then(|f| f.get("duration"))
        .and_then(|v| v.as_str())
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or(0.0);

    let mut video_codec = String::new();
    let mut audio_tracks = Vec::new();
    let mut a_idx = 0usize;
    if let Some(streams) = parsed.get("streams").and_then(|v| v.as_array()) {
        for s in streams {
            let ct = s.get("codec_type").and_then(|v| v.as_str()).unwrap_or("");
            let cn = s
                .get("codec_name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if ct == "video" && video_codec.is_empty() {
                video_codec = cn;
            } else if ct == "audio" {
                let lang = s
                    .get("tags")
                    .and_then(|t| t.get("language"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("und")
                    .to_string();
                let title = s
                    .get("tags")
                    .and_then(|t| t.get("title"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let channels = s.get("channels").and_then(|v| v.as_u64()).unwrap_or(0);
                let native = is_browser_native_audio_codec(&cn);
                audio_tracks.push(AudioTrackInfo {
                    index: a_idx,
                    codec: cn,
                    language: lang,
                    title,
                    channels,
                    native,
                });
                a_idx += 1;
            }
        }
    }

    let is_hevc = matches!(video_codec.as_str(), "hevc" | "h265");
    let probe = MediaProbe {
        probed: true,
        duration_sec,
        video_codec,
        is_hevc,
        audio_tracks,
    };
    state
        .probe_cache
        .lock()
        .await
        .insert(input_url.to_string(), probe.clone());
    probe
}

async fn spawn_ffmpeg_remux(
    state: Arc<StreamerState>,
    input_url: String,
    q: RemuxQuery,
) -> Response {
    let Some(ffmpeg) = state.ffmpeg_path.clone() else {
        return (StatusCode::SERVICE_UNAVAILABLE, "FFmpeg not installed").into_response();
    };
    state.cancel_active_remux().await;

    let preferred_lang = q.lang.as_deref().unwrap_or("en");
    let (chosen_a, chosen_hevc) = if q.a.is_none() || q.hevc.is_none() {
        let probe = probe_url_cached(&state, &input_url).await;
        let auto_a = pick_preferred_audio_track(&probe.audio_tracks, preferred_lang);
        (
            q.a.unwrap_or(auto_a),
            q.hevc.map(|v| v != 0).unwrap_or(probe.is_hevc),
        )
    } else {
        (q.a.unwrap_or(0), q.hevc.unwrap_or(0) != 0)
    };

    let (cancel_tx, mut cancel_rx) = tokio::sync::oneshot::channel::<()>();
    *state.active_remux_cancel.lock().await = Some(cancel_tx);

    let args = build_ffmpeg_remux_args(&input_url, q.t.max(0.0), chosen_a, chosen_hevc);
    let mut cmd = tokio::process::Command::new(&ffmpeg);
    cmd.args(&args)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true);
    #[cfg(target_os = "windows")]
    {
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Failed to start ffmpeg: {e}"),
            )
                .into_response();
        }
    };
    let Some(stdout) = child.stdout.take() else {
        let _ = child.kill().await;
        return (StatusCode::INTERNAL_SERVER_ERROR, "Missing ffmpeg stdout").into_response();
    };

    let (writer, reader) = tokio::io::duplex(256 * 1024);
    tokio::spawn(async move {
        let mut reader_in = tokio::io::BufReader::with_capacity(64 * 1024, stdout);
        let mut writer = writer;
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            tokio::select! {
                _ = &mut cancel_rx => {
                    let _ = child.kill().await;
                    break;
                }
                n = tokio::io::AsyncReadExt::read(&mut reader_in, &mut buf) => {
                    match n {
                        Ok(0) => break,
                        Ok(sz) => {
                            if tokio::io::AsyncWriteExt::write_all(&mut writer, &buf[..sz]).await.is_err() {
                                let _ = child.kill().await;
                                break;
                            }
                        }
                        Err(_) => {
                            let _ = child.kill().await;
                            break;
                        }
                    }
                }
            }
        }
        let _ = child.wait().await;
    });

    let stream = ReaderStream::with_capacity(reader, 64 * 1024);
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "video/mp4")
        .header(header::CONTENT_DISPOSITION, "inline")
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
        .header(header::CACHE_CONTROL, "no-store")
        .body(Body::from_stream(stream))
        .unwrap()
}

async fn handle_remux_torrent(
    AxumState(state): AxumState<Arc<StreamerState>>,
    AxumPath((tid, fid)): AxumPath<(usize, usize)>,
    AxumQuery(q): AxumQuery<RemuxQuery>,
) -> Response {
    let input_url = format!("{}/torrent/{tid}/file/{fid}", state.local_addr);
    spawn_ffmpeg_remux(state, input_url, q).await
}

async fn handle_remux_proxy(
    AxumState(state): AxumState<Arc<StreamerState>>,
    AxumPath(token): AxumPath<String>,
    AxumQuery(q): AxumQuery<RemuxQuery>,
) -> Response {
    let input_url = format!("{}/proxy/{token}", state.local_addr);
    spawn_ffmpeg_remux(state, input_url, q).await
}

async fn run_ffprobe(state: Arc<StreamerState>, input_url: String, preferred_lang: &str) -> Response {
    let ffmpeg_avail = state.ffmpeg_path.is_some();
    let probe = probe_url_cached(&state, &input_url).await;
    if !probe.probed {
        return Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
            .body(Body::from(
                serde_json::json!({
                    "probed": false,
                    "ffmpeg_available": ffmpeg_avail,
                    "audio_tracks": [],
                    "selected_audio_idx": 0,
                    "needs_remux": false
                })
                .to_string(),
            ))
            .unwrap();
    }

    let selected_audio_idx = pick_preferred_audio_track(&probe.audio_tracks, preferred_lang);
    let selected_native = probe
        .audio_tracks
        .iter()
        .find(|t| t.index == selected_audio_idx)
        .map(|t| t.native)
        .unwrap_or(true);
    let needs_remux = !probe.audio_tracks.is_empty() && (!selected_native || selected_audio_idx != 0);

    let body = serde_json::json!({
        "probed": true,
        "duration_sec": probe.duration_sec,
        "video_codec": probe.video_codec,
        "is_hevc": probe.is_hevc,
        "audio_tracks": probe.audio_tracks,
        "selected_audio_idx": selected_audio_idx,
        "needs_remux": needs_remux,
        "ffmpeg_available": ffmpeg_avail,
    });
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
        .header(header::CACHE_CONTROL, "no-store")
        .body(Body::from(body.to_string()))
        .unwrap()
}

async fn handle_probe_torrent(
    AxumState(state): AxumState<Arc<StreamerState>>,
    AxumPath((tid, fid)): AxumPath<(usize, usize)>,
    AxumQuery(q): AxumQuery<ProbeQuery>,
) -> Response {
    let input_url = format!("{}/torrent/{tid}/file/{fid}", state.local_addr);
    run_ffprobe(state, input_url, q.lang.as_deref().unwrap_or("en")).await
}

async fn handle_probe_proxy(
    AxumState(state): AxumState<Arc<StreamerState>>,
    AxumPath(token): AxumPath<String>,
    AxumQuery(q): AxumQuery<ProbeQuery>,
) -> Response {
    let input_url = format!("{}/proxy/{token}", state.local_addr);
    run_ffprobe(state, input_url, q.lang.as_deref().unwrap_or("en")).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_http_range() {
        assert_eq!(parse_http_range("bytes=0-99", 1000), Some((0, 99)));
        assert_eq!(parse_http_range("bytes=500-", 1000), Some((500, 999)));
        assert_eq!(parse_http_range("bytes=-200", 1000), Some((800, 999)));
        assert_eq!(parse_http_range("bytes=-5000", 1000), Some((0, 999)));
        assert_eq!(parse_http_range("bytes=0-9999", 1000), Some((0, 999)));
        assert_eq!(parse_http_range("bytes=1000-", 1000), None);
        assert_eq!(parse_http_range("bytes=500-100", 1000), None);
        assert_eq!(parse_http_range("bytes=0-10,20-30", 1000), None);
        assert_eq!(parse_http_range("bytes=0-10", 0), None);
        assert_eq!(parse_http_range("items=0-5", 100), None);
    }

    #[test]
    fn test_infer_video_mime() {
        assert_eq!(infer_video_mime("movie.mp4"), "video/mp4");
        assert_eq!(infer_video_mime("https://cdn.test/ep1.MKV?token=abc"), "video/x-matroska");
        assert_eq!(infer_video_mime("clip.webm"), "video/webm");
        assert_eq!(infer_video_mime("live.m3u8"), "application/vnd.apple.mpegurl");
        assert_eq!(infer_video_mime("unknown.bin"), "video/mp4");
    }

    #[test]
    fn test_pick_best_video_file() {
        let files = vec![
            (0, "Show/Sample/sample.mkv".to_string(), 50_000_000),
            (1, "Show/Show.S01E01.1080p.mkv".to_string(), 1_200_000_000),
            (2, "Show/Show.S01E02.1080p.mkv".to_string(), 1_500_000_000),
            (3, "Show/readme.nfo".to_string(), 1024),
        ];
        assert_eq!(pick_best_video_file(&files, Some(1), None), Some(1));
        assert_eq!(
            pick_best_video_file(&files, None, Some("Show.S01E01.1080p.mkv")),
            Some(1)
        );
        // Non-video explicit index falls back to largest non-sample video.
        assert_eq!(pick_best_video_file(&files, Some(3), None), Some(2));
        // Only sample + nfo still picks sample video.
        let sample_only = vec![
            (0, "sample.mp4".to_string(), 1000),
            (1, "poster.jpg".to_string(), 99999),
        ];
        assert_eq!(pick_best_video_file(&sample_only, None, None), Some(0));
    }

    #[test]
    fn test_build_magnet_uri() {
        let hash = "0123456789ABCDEF0123456789abcdef01234567";
        let sources = vec![
            "tracker:udp://custom.tracker:1337/announce".to_string(),
            "tracker:udp://tracker.opentrackr.org:1337/announce".to_string(),
            "dht:ignored".to_string(),
        ];
        let uri = build_magnet_uri(hash, &sources).unwrap();
        assert!(uri.starts_with("magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567"));
        assert!(uri.contains("custom.tracker"));
        // Deduplicated opentrackr tracker appears only once.
        assert_eq!(uri.matches("opentrackr.org").count(), 1);
        assert!(build_magnet_uri("not-a-hash", &[]).is_err());
    }

    #[test]
    fn test_clear_cache_dir_and_size() {
        let dir = std::env::temp_dir().join(format!(
            "grid-streamer-cache-test-{}",
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("a.bin"), vec![1u8; 4096]).unwrap();
        std::fs::write(dir.join("sub/b.bin"), vec![2u8; 2048]).unwrap();
        assert_eq!(dir_size_bytes(&dir), 6144);
        let freed = clear_cache_dir(&dir);
        assert_eq!(freed, 6144);
        assert_eq!(dir_size_bytes(&dir), 0);
        assert!(dir.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_audio_codec_and_remux_helpers() {
        assert!(is_browser_native_audio_codec("aac"));
        assert!(is_browser_native_audio_codec("OPUS"));
        assert!(is_browser_native_audio_codec("pcm_s16le"));
        assert!(!is_browser_native_audio_codec("eac3"));
        assert!(!is_browser_native_audio_codec("ac3"));
        assert!(!is_browser_native_audio_codec("dts"));
        assert!(!is_browser_native_audio_codec("truehd"));

        assert!(filename_needs_audio_remux("Movie.2025.1080p.WEB-DL.DDP5.1.Atmos.H.265.mkv"));
        assert!(filename_needs_audio_remux("Show.S01E01.720p.HDTV.mkv"));
        assert!(filename_needs_audio_remux("Film.AC3.mp4"));
        assert!(!filename_needs_audio_remux("Film.1080p.WEB-DL.AAC.mp4"));
        assert!(!filename_needs_audio_remux("Clip.AAC.mkv"));

        assert!(filename_is_hevc("Movie.2160p.HEVC.x265.mkv"));
        assert!(!filename_is_hevc("Movie.1080p.x264.mp4"));

        let args = build_ffmpeg_remux_args("http://127.0.0.1:9999/torrent/0/file/1", 125.5, 2, true);
        assert!(args.windows(2).any(|w| w == ["-fflags", "+genpts+discardcorrupt"]));
        assert!(args.windows(2).any(|w| w == ["-ss", "125.50"]));
        assert!(args.windows(2).any(|w| w == ["-map", "0:a:2?"]));
        assert!(args.contains(&"-sn".to_string()));
        assert!(args.contains(&"-dn".to_string()));
        assert!(args.windows(2).any(|w| w == ["-tag:v", "hvc1"]));
        assert!(args.windows(2).any(|w| w == ["-c:v", "copy"]));
        assert!(args.windows(2).any(|w| w == ["-c:a", "aac"]));
        assert!(args.windows(2).any(|w| w == ["-af", "aresample=async=1:first_pts=0"]));
        assert!(args.windows(2).any(|w| w == ["-avoid_negative_ts", "make_zero"]));
        assert!(args.windows(2).any(|w| w == ["-max_muxing_queue_size", "1024"]));
        let fflags_pos = args.iter().position(|a| a == "-fflags").unwrap();
        let ss_pos = args.iter().position(|a| a == "-ss").unwrap();
        let i_pos = args.iter().position(|a| a == "-i").unwrap();
        assert!(fflags_pos < ss_pos && ss_pos < i_pos);
        assert_eq!(args.last().map(|s| s.as_str()), Some("pipe:1"));

        let args_no_seek = build_ffmpeg_remux_args("http://127.0.0.1:9999/proxy/p1", 0.0, 0, false);
        assert!(!args_no_seek.iter().any(|a| a == "-ss"));
        assert!(!args_no_seek.iter().any(|a| a == "-tag:v"));
    }

    #[test]
    fn test_pick_preferred_audio_track() {
        let tracks = vec![
            AudioTrackInfo {
                index: 0,
                codec: "ac3".to_string(),
                language: "rus".to_string(),
                title: "Russian Dub".to_string(),
                channels: 6,
                native: false,
            },
            AudioTrackInfo {
                index: 1,
                codec: "eac3".to_string(),
                language: "eng".to_string(),
                title: "Director Commentary".to_string(),
                channels: 2,
                native: false,
            },
            AudioTrackInfo {
                index: 2,
                codec: "eac3".to_string(),
                language: "eng".to_string(),
                title: "Original".to_string(),
                channels: 6,
                native: false,
            },
        ];
        // Skips Russian track 0 and commentary track 1, picks track 2.
        assert_eq!(pick_preferred_audio_track(&tracks, "en"), 2);
        // Picks Russian when preferred.
        assert_eq!(pick_preferred_audio_track(&tracks, "rus"), 0);

        let und_tracks = vec![
            AudioTrackInfo {
                index: 0,
                codec: "ac3".to_string(),
                language: "spa".to_string(),
                title: "".to_string(),
                channels: 6,
                native: false,
            },
            AudioTrackInfo {
                index: 1,
                codec: "aac".to_string(),
                language: "und".to_string(),
                title: "".to_string(),
                channels: 2,
                native: true,
            },
        ];
        // No English track -> falls back to "und" track.
        assert_eq!(pick_preferred_audio_track(&und_tracks, "en"), 1);

        let foreign_only = vec![AudioTrackInfo {
            index: 0,
            codec: "aac".to_string(),
            language: "jpn".to_string(),
            title: "".to_string(),
            channels: 2,
            native: true,
        }];
        assert_eq!(pick_preferred_audio_track(&foreign_only, "en"), 0);
        assert_eq!(pick_preferred_audio_track(&[], "en"), 0);
    }
}
