use crate::state::{CouchAddon, CouchSettings};
use serde::{Deserialize, Serialize};
use std::net::IpAddr;
#[cfg(target_os = "windows")]
use std::path::Path;
use std::process::Command;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DisplayProfile {
    pub monitor_name: String,
    pub physical_width: u32,
    pub physical_height: u32,
    pub logical_width: u32,
    pub logical_height: u32,
    pub scale_factor: f64,
    pub refresh_hz: Option<u32>,
    pub tier_label: String,
    pub recommended_max_p: u32,
    pub effective_max_p: u32,
}

impl Default for DisplayProfile {
    fn default() -> Self {
        Self {
            monitor_name: "Primary Display".to_string(),
            physical_width: 1920,
            physical_height: 1080,
            logical_width: 1920,
            logical_height: 1080,
            scale_factor: 1.0,
            refresh_hz: None,
            tier_label: "1080p Full HD".to_string(),
            recommended_max_p: 1080,
            effective_max_p: 1080,
        }
    }
}

pub fn classify_resolution_tier(phys_w: u32, phys_h: u32) -> (u32, &'static str) {
    let short_side = phys_w.min(phys_h);
    if short_side >= 2000 {
        (2160, "4K UHD")
    } else if short_side >= 1350 {
        (1440, "1440p QHD")
    } else if short_side >= 960 {
        (1080, "1080p Full HD")
    } else {
        (720, "720p HD")
    }
}

pub fn resolve_effective_max_p(recommended: u32, settings: &CouchSettings) -> u32 {
    match settings.resolution_mode.trim().to_ascii_lowercase().as_str() {
        "any" => 0,
        "2160p" | "4k" | "uhd" => 2160,
        "1440p" | "qhd" | "2k" => 1440,
        "1080p" | "fhd" => 1080,
        "720p" | "hd" => 720,
        "480p" | "sd" => 480,
        _ => {
            if recommended == 1440 && settings.allow_4k_on_1440p {
                2160
            } else {
                recommended
            }
        }
    }
}

pub fn detect_display_profile(
    window: &tao::window::Window,
    settings: &CouchSettings,
) -> DisplayProfile {
    let scale = window.scale_factor().max(0.5);
    let monitor = window.current_monitor().or_else(|| window.primary_monitor());
    let (monitor_name, phys_w, phys_h, refresh_hz) = if let Some(m) = monitor {
        let name = m
            .name()
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| "Display".to_string());
        let size = m.size();
        let hz = m
            .video_modes()
            .filter(|vm| vm.size().width == size.width && vm.size().height == size.height)
            .map(|vm| vm.refresh_rate() as u32)
            .max();
        (name, size.width, size.height, hz)
    } else {
        let inner = window.inner_size();
        (
            "Primary Display".to_string(),
            inner.width.max(640),
            inner.height.max(480),
            None,
        )
    };
    let logical_w = ((phys_w as f64) / scale).round().max(1.0) as u32;
    let logical_h = ((phys_h as f64) / scale).round().max(1.0) as u32;
    let (recommended_max_p, tier_label) = classify_resolution_tier(phys_w, phys_h);
    let effective_max_p = resolve_effective_max_p(recommended_max_p, settings);
    DisplayProfile {
        monitor_name,
        physical_width: phys_w,
        physical_height: phys_h,
        logical_width: logical_w,
        logical_height: logical_h,
        scale_factor: scale,
        refresh_hz,
        tier_label: tier_label.to_string(),
        recommended_max_p,
        effective_max_p,
    }
}

pub fn is_stremio_install_url(url: &str) -> bool {
    let t = url.trim();
    t.len() >= 10 && t[..10].eq_ignore_ascii_case("stremio://")
}

pub fn normalize_addon_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let converted = if is_stremio_install_url(trimmed) {
        let rest = &trimmed[10..];
        let rest_lower = rest.to_ascii_lowercase();
        let scheme = if rest_lower.starts_with("localhost")
            || rest_lower.starts_with("127.0.0.1")
            || rest_lower.starts_with("[::1]")
        {
            "http"
        } else {
            "https"
        };
        format!("{scheme}://{rest}")
    } else if trimmed.len() >= 7 && trimmed[..7].eq_ignore_ascii_case("http://")
        || trimmed.len() >= 8 && trimmed[..8].eq_ignore_ascii_case("https://")
    {
        trimmed.to_string()
    } else {
        return None;
    };

    let mut parsed = url::Url::parse(&converted).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    parsed.host_str().filter(|h| !h.trim().is_empty())?;
    parsed.set_fragment(None);

    let mut path = parsed.path().trim_end_matches('/').to_string();
    if path.ends_with("/configure") {
        path.truncate(path.len() - "/configure".len());
        path = path.trim_end_matches('/').to_string();
    }
    if !path.ends_with("/manifest.json") {
        path = if path.is_empty() {
            "/manifest.json".to_string()
        } else {
            format!("{path}/manifest.json")
        };
    }
    parsed.set_path(&path);
    Some(parsed.to_string())
}

pub fn derive_configure_url(manifest_url: &str, configurable: bool) -> String {
    if !configurable {
        return String::new();
    }
    if let Ok(mut parsed) = url::Url::parse(manifest_url) {
        let path = parsed.path().to_string();
        if let Some(prefix) = path.strip_suffix("/manifest.json") {
            let new_path = if prefix.is_empty() {
                "/configure".to_string()
            } else {
                format!("{prefix}/configure")
            };
            parsed.set_path(&new_path);
            return parsed.to_string();
        }
    }
    String::new()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StreamMetadata {
    pub resolution_p: Option<u32>,
    pub resolution_label: String,
    pub source: String,
    pub codec: String,
    pub hdr: Vec<String>,
    pub audio: Vec<String>,
    pub languages: Vec<String>,
    pub is_foreign_only: bool,
    pub is_multi_audio: bool,
    pub has_hardcoded_subs: bool,
    pub display_title: String,
    pub size_gb: Option<f64>,
    pub seeders: Option<u32>,
    pub is_cam: bool,
    pub is_3d: bool,
    pub is_dv: bool,
    pub is_hdr: bool,
    pub is_cached: bool,
    pub play_kind: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RankedStream {
    pub raw: serde_json::Value,
    pub meta: StreamMetadata,
    pub score: i32,
    pub matched_monitor: bool,
    pub filtered_out: bool,
    pub filter_reasons: Vec<String>,
}

fn stream_text(stream: &serde_json::Value) -> String {
    let mut parts = Vec::with_capacity(4);
    if let Some(n) = stream.get("name").and_then(|v| v.as_str()) {
        parts.push(n);
    }
    if let Some(t) = stream.get("title").and_then(|v| v.as_str()) {
        parts.push(t);
    }
    if let Some(d) = stream.get("description").and_then(|v| v.as_str()) {
        parts.push(d);
    }
    if let Some(fn_name) = stream
        .get("behaviorHints")
        .and_then(|b| b.get("filename"))
        .and_then(|v| v.as_str())
    {
        parts.push(fn_name);
    }
    parts.join(" ")
}

fn contains_token(haystack_lower: &str, token: &str) -> bool {
    let bytes = haystack_lower.as_bytes();
    let t = token.as_bytes();
    if t.is_empty() || t.len() > bytes.len() {
        return false;
    }
    let is_word = |b: u8| b.is_ascii_alphanumeric();
    let mut start = 0;
    while let Some(rel) = haystack_lower[start..].find(token) {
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

fn parse_size_gb(text: &str) -> Option<f64> {
    let bytes = text.as_bytes();
    let lower = text.to_ascii_lowercase();
    let lb = lower.as_bytes();
    for unit in ["gib", "gb", "mib", "mb"] {
        let ub = unit.as_bytes();
        let mut search_from = 0;
        while let Some(rel) = lower[search_from..].find(unit) {
            let u_idx = search_from + rel;
            search_from = u_idx + ub.len();
            let u_end = u_idx + ub.len();
            if u_end < lb.len() && lb[u_end].is_ascii_alphabetic() {
                continue;
            }
            // Walk backward over optional whitespace to read a number.
            let mut end = u_idx;
            while end > 0 && bytes[end - 1].is_ascii_whitespace() {
                end -= 1;
            }
            let mut start = end;
            while start > 0 && (bytes[start - 1].is_ascii_digit() || bytes[start - 1] == b'.') {
                start -= 1;
            }
            if start < end
                && let Ok(val) = text[start..end].parse::<f64>()
                && val > 0.0
                && val < 50000.0
            {
                let gb = if unit.starts_with('m') {
                    val / 1024.0
                } else {
                    val
                };
                if gb >= 0.01 && gb <= 500.0 {
                    return Some((gb * 100.0).round() / 100.0);
                }
            }
        }
    }
    None
}

fn parse_uint_after(text: &str, marker: &str) -> Option<u32> {
    let mut start = 0;
    while let Some(rel) = text[start..].find(marker) {
        let mut idx = start + rel + marker.len();
        start = idx;
        let bytes = text.as_bytes();
        while idx < bytes.len()
            && (bytes[idx].is_ascii_whitespace() || bytes[idx] == b':' || bytes[idx] == b'=')
        {
            idx += 1;
        }
        let num_start = idx;
        while idx < bytes.len() && bytes[idx].is_ascii_digit() {
            idx += 1;
        }
        if num_start < idx
            && let Ok(n) = text[num_start..idx].parse::<u32>()
        {
            return Some(n);
        }
    }
    None
}

fn parse_seeders(text: &str) -> Option<u32> {
    for emoji in ["👤", "🌱", "▲"] {
        if let Some(n) = parse_uint_after(text, emoji) {
            return Some(n);
        }
    }
    let lower = text.to_ascii_lowercase();
    for label in ["seeders", "seeds"] {
        if let Some(n) = parse_uint_after(&lower, label) {
            return Some(n);
        }
    }
    // Common short form like "S: 85" or "S:85"
    for marker in ["s:", "s :"] {
        if let Some(rel) = lower.find(marker) {
            let left_ok = rel == 0 || !lower.as_bytes()[rel - 1].is_ascii_alphanumeric();
            if left_ok && let Some(n) = parse_uint_after(&lower[rel..], marker) {
                return Some(n);
            }
        }
    }
    None
}

fn clean_display_title(stream: &serde_json::Value) -> String {
    let pick_first_line = |s: &str| -> Option<String> {
        s.lines()
            .map(|line| {
                line.split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .map(|line| {
                line.trim_matches(|c: char| {
                    matches!(c, '-' | '–' | '—' | '|' | '•' | '·' | ':' | '/' | ' ')
                })
                .to_string()
            })
            .find(|line| !line.is_empty())
    };

    if let Some(fname) = stream
        .get("behaviorHints")
        .and_then(|b| b.get("filename"))
        .and_then(|v| v.as_str())
        .and_then(pick_first_line)
    {
        return fname;
    }
    if let Some(t) = stream
        .get("title")
        .and_then(|v| v.as_str())
        .and_then(pick_first_line)
    {
        return t;
    }
    if let Some(d) = stream
        .get("description")
        .and_then(|v| v.as_str())
        .and_then(pick_first_line)
    {
        return d;
    }
    if let Some(n) = stream
        .get("name")
        .and_then(|v| v.as_str())
        .and_then(pick_first_line)
    {
        return n;
    }
    "Stream".to_string()
}

fn push_unique_lang(langs: &mut Vec<String>, code: &str) {
    if !langs.iter().any(|l| l == code) {
        langs.push(code.to_string());
    }
}

fn detect_languages_and_subs(raw_text: &str, lower: &str) -> (Vec<String>, bool, bool, bool) {
    let mut languages: Vec<String> = Vec::new();
    let has_explicit_en = raw_text.contains("🇬🇧")
        || raw_text.contains("🇺🇸")
        || contains_token(lower, "eng")
        || contains_token(lower, "english");
    let is_multi_audio = contains_token(lower, "multi")
        || lower.contains("dual audio")
        || lower.contains("dual-audio")
        || lower.contains("dual.audio")
        || lower.contains("dual_audio")
        || contains_token(lower, "dual");

    if has_explicit_en {
        push_unique_lang(&mut languages, "EN");
    }
    if is_multi_audio {
        push_unique_lang(&mut languages, "MULTI");
    }

    let foreign_markers: &[(&str, &[&str], &[&str])] = &[
        ("RU", &["🇷🇺"], &["rus", "russian", "rutor", "rutracker", "eniahd", "selezen"]),
        ("IT", &["🇮🇹"], &["ita", "italian", "ilcorsaronero"]),
        ("ES", &["🇪🇸", "🇲🇽"], &["spanish", "castellano", "latino", "mejortorrent", "cinecalidad", "wolfmax4k"]),
        ("FR", &["🇫🇷"], &["french", "truefrench", "vostfr", "torrent9"]),
        ("DE", &["🇩🇪"], &["german", "deutsch"]),
        ("PT", &["🇵🇹", "🇧🇷"], &["portuguese", "dublado", "bludv", "comando", "micoleaodublado"]),
        ("IN", &["🇮🇳"], &["hindi", "tamil", "telugu"]),
        ("PL", &["🇵🇱"], &["polish"]),
        ("UK", &["🇺🇦"], &["ukrainian"]),
        ("TR", &["🇹🇷"], &["turkish"]),
        ("JA", &["🇯🇵"], &["japanese"]),
        ("KO", &["🇰🇷"], &["korean"]),
        ("ZH", &["🇨🇳"], &["chinese"]),
        ("AR", &["🇦🇪"], &["arabic"]),
    ];

    let mut found_foreign = false;
    for (code, emojis, tokens) in foreign_markers {
        let matched = emojis.iter().any(|e| raw_text.contains(e))
            || tokens.iter().any(|t| contains_token(lower, t));
        if matched {
            found_foreign = true;
            push_unique_lang(&mut languages, code);
        }
    }

    let is_foreign_only = found_foreign && !has_explicit_en && !is_multi_audio;
    if languages.is_empty() {
        languages.push("EN".to_string());
    }

    let has_hardcoded_subs = contains_token(lower, "hc")
        || contains_token(lower, "hardsub")
        || contains_token(lower, "hardsubs")
        || contains_token(lower, "hardcoded")
        || contains_token(lower, "korsub")
        || contains_token(lower, "chnsub")
        || contains_token(lower, "hcsub")
        || contains_token(lower, "vostfr")
        || contains_token(lower, "subbed")
        || lower.contains("sub ita")
        || lower.contains("sub.ita")
        || lower.contains("sub-ita")
        || lower.contains("sub_ita");

    (languages, is_foreign_only, is_multi_audio, has_hardcoded_subs)
}

pub fn parse_stream_metadata(stream: &serde_json::Value, server_connected: bool) -> StreamMetadata {
    let raw_text = stream_text(stream);
    let lower = raw_text.to_ascii_lowercase();
    let display_title = clean_display_title(stream);
    let (languages, is_foreign_only, is_multi_audio, has_hardcoded_subs) =
        detect_languages_and_subs(&raw_text, &lower);

    let (resolution_p, resolution_label) = if contains_token(&lower, "2160p")
        || contains_token(&lower, "4k")
        || contains_token(&lower, "uhd")
    {
        (Some(2160), "4K".to_string())
    } else if contains_token(&lower, "1440p")
        || contains_token(&lower, "2k")
        || contains_token(&lower, "qhd")
    {
        (Some(1440), "1440p".to_string())
    } else if contains_token(&lower, "1080p") || contains_token(&lower, "fhd") {
        (Some(1080), "1080p".to_string())
    } else if contains_token(&lower, "720p") {
        (Some(720), "720p".to_string())
    } else if contains_token(&lower, "480p") || contains_token(&lower, "dvdrip") {
        (Some(480), "480p".to_string())
    } else if contains_token(&lower, "360p") {
        (Some(360), "SD".to_string())
    } else {
        (None, String::new())
    };

    let is_cam = contains_token(&lower, "cam")
        || contains_token(&lower, "camrip")
        || contains_token(&lower, "hdcam")
        || contains_token(&lower, "hdts")
        || contains_token(&lower, "telesync")
        || contains_token(&lower, "telecine")
        || contains_token(&lower, "workprint")
        || contains_token(&lower, "ts");
    let is_3d = contains_token(&lower, "3d")
        || contains_token(&lower, "hsbs")
        || contains_token(&lower, "hou")
        || contains_token(&lower, "half-sbs")
        || contains_token(&lower, "half-ou");

    let source = if is_cam {
        "CAM".to_string()
    } else if contains_token(&lower, "remux") {
        "Remux".to_string()
    } else if contains_token(&lower, "bluray")
        || contains_token(&lower, "blu-ray")
        || contains_token(&lower, "bdrip")
        || contains_token(&lower, "brrip")
    {
        "BluRay".to_string()
    } else if contains_token(&lower, "web-dl") || contains_token(&lower, "webdl") {
        "WEB-DL".to_string()
    } else if contains_token(&lower, "webrip") || contains_token(&lower, "web") {
        "WEBRip".to_string()
    } else if contains_token(&lower, "hdtv") {
        "HDTV".to_string()
    } else {
        String::new()
    };

    let codec = if contains_token(&lower, "av1") {
        "AV1".to_string()
    } else if contains_token(&lower, "hevc")
        || contains_token(&lower, "h265")
        || contains_token(&lower, "h.265")
        || contains_token(&lower, "x265")
    {
        "HEVC".to_string()
    } else if contains_token(&lower, "x264")
        || contains_token(&lower, "h264")
        || contains_token(&lower, "h.264")
        || contains_token(&lower, "avc")
    {
        "H.264".to_string()
    } else {
        String::new()
    };

    let mut hdr = Vec::new();
    let is_dv = contains_token(&lower, "dolby vision")
        || contains_token(&lower, "dovi")
        || contains_token(&lower, "dv");
    if is_dv {
        hdr.push("DV".to_string());
    }
    if contains_token(&lower, "hdr10+") || lower.contains("hdr10plus") {
        hdr.push("HDR10+".to_string());
    } else if contains_token(&lower, "hdr10") {
        hdr.push("HDR10".to_string());
    } else if contains_token(&lower, "hdr") {
        hdr.push("HDR".to_string());
    }
    let is_hdr = !hdr.is_empty();

    let mut audio = Vec::new();
    if contains_token(&lower, "atmos") {
        audio.push("Atmos".to_string());
    }
    if contains_token(&lower, "truehd") {
        audio.push("TrueHD".to_string());
    }
    if contains_token(&lower, "dts-hd") || contains_token(&lower, "dtshd") {
        audio.push("DTS-HD".to_string());
    }
    if contains_token(&lower, "ddp")
        || contains_token(&lower, "dd+")
        || contains_token(&lower, "eac3")
    {
        audio.push("DD+".to_string());
    }
    if lower.contains("7.1") {
        audio.push("7.1".to_string());
    } else if lower.contains("5.1") {
        audio.push("5.1".to_string());
    }

    let size_gb = stream
        .get("behaviorHints")
        .and_then(|b| b.get("videoSize"))
        .and_then(|v| v.as_f64())
        .filter(|b| *b > 0.0)
        .map(|b| ((b / (1024.0 * 1024.0 * 1024.0)) * 100.0).round() / 100.0)
        .or_else(|| parse_size_gb(&raw_text));

    let seeders = parse_seeders(&raw_text);

    let is_cached = raw_text.contains('⚡')
        || raw_text.contains("[+]")
        || ["rd+", "tb+", "ad+", "pm+", "dl+", "ed+", "oc+"]
            .iter()
            .any(|tag| lower.contains(tag));

    let url_str = stream
        .get("url")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let has_info_hash = stream
        .get("infoHash")
        .and_then(|v| v.as_str())
        .is_some_and(|s| !s.trim().is_empty());
    let has_yt = stream
        .get("ytId")
        .and_then(|v| v.as_str())
        .is_some_and(|s| !s.trim().is_empty());
    let has_external = stream
        .get("externalUrl")
        .and_then(|v| v.as_str())
        .is_some_and(|s| !s.trim().is_empty());

    let play_kind = if !url_str.is_empty() {
        if url_str.contains(".m3u8") {
            "hls"
        } else {
            "direct"
        }
    } else if has_info_hash {
        if server_connected {
            "torrent_native"
        } else {
            "torrent_external"
        }
    } else if has_yt {
        "youtube"
    } else if has_external {
        "external"
    } else {
        "external"
    }
    .to_string();

    StreamMetadata {
        resolution_p,
        resolution_label,
        source,
        codec,
        hdr,
        audio,
        languages,
        is_foreign_only,
        is_multi_audio,
        has_hardcoded_subs,
        display_title,
        size_gb,
        seeders,
        is_cam,
        is_3d,
        is_dv,
        is_hdr,
        is_cached,
        play_kind,
    }
}

pub fn filter_and_rank_streams(
    streams: &[serde_json::Value],
    settings: &CouchSettings,
    display: &DisplayProfile,
    server_connected: bool,
) -> Vec<RankedStream> {
    let max_p = display.effective_max_p;
    let strict_cap = settings.resolution_policy.eq_ignore_ascii_case("cap");

    let mut ranked: Vec<RankedStream> = streams
        .iter()
        .map(|s| {
            let meta = parse_stream_metadata(s, server_connected);
            let mut reasons = Vec::new();

            if settings.exclude_cam && meta.is_cam {
                reasons.push("CAM/TS excluded".to_string());
            }
            if settings.exclude_3d && meta.is_3d {
                reasons.push("3D excluded".to_string());
            }
            if settings.exclude_dolby_vision && meta.is_dv {
                reasons.push("Dolby Vision excluded".to_string());
            }
            if settings.exclude_hdr && meta.is_hdr {
                reasons.push("HDR excluded".to_string());
            }
            if settings.english_only
                && settings
                    .preferred_language
                    .to_ascii_lowercase()
                    .starts_with("en")
                && meta.is_foreign_only
            {
                reasons.push("Non-English release".to_string());
            }
            if settings.exclude_hardcoded_subs && meta.has_hardcoded_subs {
                reasons.push("Hardcoded subs excluded".to_string());
            }
            if settings.max_size_gb > 0.0
                && let Some(sz) = meta.size_gb
                && sz > settings.max_size_gb
            {
                reasons.push(format!("{sz:.1} GB > {:.1} GB limit", settings.max_size_gb));
            }
            if settings.hide_unplayable_torrents
                && !server_connected
                && meta.play_kind == "torrent_external"
            {
                reasons.push("Torrent requires server".to_string());
            }
            if max_p > 0
                && strict_cap
                && let Some(res) = meta.resolution_p
                && res > max_p
            {
                reasons.push(format!("{res}p > {max_p}p monitor cap"));
            }

            let matched_monitor = match (max_p, meta.resolution_p) {
                (0, _) => true,
                (cap, Some(res)) => res <= cap,
                (_, None) => true,
            };

            let mut score: i32 = 0;

            // Playability in Grid
            match meta.play_kind.as_str() {
                "direct" => score += if settings.prefer_direct_play { 300 } else { 180 },
                "hls" => score += if settings.prefer_direct_play { 220 } else { 140 },
                "torrent_native" | "torrent_server" => score += 240,
                "youtube" => score += 80,
                "torrent_external" => score += 20,
                _ => {}
            }

            // Monitor-aware resolution scoring
            if max_p > 0 {
                if let Some(res) = meta.resolution_p {
                    if res == max_p {
                        score += 280;
                    } else if res < max_p {
                        let gap = (max_p - res) as i32;
                        score += (220 - gap / 8).max(40);
                    } else {
                        // Only reached when policy == "prefer" (or filtered list display)
                        score -= 140;
                    }
                } else {
                    score += 50;
                }
            } else if let Some(res) = meta.resolution_p {
                score += match res {
                    2160 => 280,
                    1440 => 220,
                    1080 => 190,
                    720 => 120,
                    _ => 60,
                };
            }

            // Source & reliability scoring
            score += match meta.source.as_str() {
                "WEB-DL" | "BluRay" => 60,
                "Remux" => 50,
                "WEBRip" => 40,
                "HDTV" => 25,
                "CAM" => -200,
                _ => 0,
            };

            if meta.is_cached {
                score += 90;
            }
            // Language preference scoring: pure English > Multi/Dual > foreign-only
            if !meta.is_foreign_only && !meta.is_multi_audio {
                score += 160;
            } else if !meta.is_foreign_only && meta.is_multi_audio {
                score += 40;
            } else {
                score -= 300;
            }
            // Browser-native audio bonus (AAC/Opus or .mp4 without heavy surround tags)
            let lower_title = meta.display_title.to_ascii_lowercase();
            let raw_url_lower = s
                .get("url")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let has_non_native_audio = contains_token(&lower_title, "ac3")
                || contains_token(&lower_title, "ac-3")
                || contains_token(&lower_title, "eac3")
                || contains_token(&lower_title, "e-ac-3")
                || contains_token(&lower_title, "ddp")
                || contains_token(&lower_title, "dts")
                || contains_token(&lower_title, "truehd");
            let has_native_audio_hint = contains_token(&lower_title, "aac")
                || contains_token(&lower_title, "opus")
                || ((lower_title.ends_with(".mp4") || raw_url_lower.contains(".mp4"))
                    && !has_non_native_audio);
            if has_native_audio_hint {
                score += 45;
            }
            if let Some(sd) = meta.seeders
                && sd > 0
            {
                let bonus = ((sd as f64 + 1.0).log2() * 8.0).round() as i32;
                score += bonus.min(60);
            }

            // Gentle size sweet-spot bonus when preferring direct play
            if settings.prefer_direct_play
                && let Some(sz) = meta.size_gb
            {
                if sz <= 12.0 {
                    score += 15;
                } else if sz >= 35.0 && max_p > 0 && max_p <= 1080 {
                    score -= 40;
                }
            }

            let filtered_out = !reasons.is_empty();
            RankedStream {
                raw: s.clone(),
                meta,
                score,
                matched_monitor,
                filtered_out,
                filter_reasons: reasons,
            }
        })
        .collect();

    let mode = settings.sort_mode.trim().to_ascii_lowercase();
    ranked.sort_by(|a, b| {
        a.filtered_out
            .cmp(&b.filtered_out)
            .then_with(|| match mode.as_str() {
                "resolution" => b
                    .meta
                    .resolution_p
                    .unwrap_or(0)
                    .cmp(&a.meta.resolution_p.unwrap_or(0))
                    .then_with(|| b.score.cmp(&a.score)),
                "size_asc" => {
                    let sa = a.meta.size_gb.unwrap_or(f64::INFINITY);
                    let sb = b.meta.size_gb.unwrap_or(f64::INFINITY);
                    sa.partial_cmp(&sb)
                        .unwrap_or(std::cmp::Ordering::Equal)
                        .then_with(|| b.score.cmp(&a.score))
                }
                "size_desc" => {
                    let sa = a.meta.size_gb.unwrap_or(0.0);
                    let sb = b.meta.size_gb.unwrap_or(0.0);
                    sb.partial_cmp(&sa)
                        .unwrap_or(std::cmp::Ordering::Equal)
                        .then_with(|| b.score.cmp(&a.score))
                }
                "seeders" => b
                    .meta
                    .seeders
                    .unwrap_or(0)
                    .cmp(&a.meta.seeders.unwrap_or(0))
                    .then_with(|| b.score.cmp(&a.score)),
                _ => b.score.cmp(&a.score),
            })
    });

    ranked
}

fn strip_ass_tags(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut depth = 0usize;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '{' && chars.peek() == Some(&'\\') {
            depth += 1;
            continue;
        }
        if depth > 0 {
            if c == '}' {
                depth -= 1;
            }
            continue;
        }
        out.push(c);
    }
    out
}

pub fn srt_to_vtt(input: &str) -> String {
    let stripped = input.strip_prefix('\u{feff}').unwrap_or(input);
    let normalized = stripped.replace("\r\n", "\n").replace('\r', "\n");
    if normalized.trim_start().starts_with("WEBVTT") {
        return normalized;
    }

    let mut out = String::with_capacity(normalized.len() + 16);
    out.push_str("WEBVTT\n\n");
    for line in normalized.lines() {
        if line.contains("-->") {
            let mut fixed = line.replace(',', ".");
            // Drop trailing SRT coordinate attributes only if malformed; keep standard VTT cues.
            if let Some((start, rest)) = fixed.split_once("-->") {
                fixed = format!("{} --> {}", start.trim(), rest.trim());
            }
            out.push_str(&fixed);
        } else {
            out.push_str(&strip_ass_tags(line));
        }
        out.push('\n');
    }
    out
}

fn is_disallowed_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.is_multicast()
        }
        IpAddr::V6(v6) => {
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || v6.to_ipv4_mapped().is_some_and(|m| is_disallowed_ip(IpAddr::V4(m)))
                || (v6.segments()[0] & 0xfe00) == 0xfc00 // unique local fc00::/7
                || (v6.segments()[0] & 0xffc0) == 0xfe80 // link-local fe80::/10
        }
    }
}

pub fn validate_proxy_url(raw_url: &str, allowed_local_origin: Option<&str>) -> Result<url::Url, String> {
    let parsed = url::Url::parse(raw_url.trim())
        .map_err(|e| format!("Invalid URL: {e}"))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("Only http:// and https:// URLs are allowed".to_string());
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| "URL is missing a host".to_string())?;
    let host_lower = host.trim_matches(['[', ']']).to_ascii_lowercase();

    let matches_allowed_local = allowed_local_origin
        .and_then(|o| url::Url::parse(o.trim()).ok())
        .is_some_and(|allowed| allowed.origin() == parsed.origin());

    if !matches_allowed_local {
        if host_lower == "localhost" || host_lower.ends_with(".localhost") || host_lower.ends_with(".local") {
            return Err("Localhost access blocked".to_string());
        }
        if let Ok(ip) = host_lower.parse::<IpAddr>()
            && is_disallowed_ip(ip)
        {
            return Err("Private network access blocked".to_string());
        }
    }
    Ok(parsed)
}

pub fn proxy_fetch_text(url: &str, allowed_local_origin: Option<&str>) -> Result<String, String> {
    let parsed = validate_proxy_url(url, allowed_local_origin)?;
    let target = parsed.to_string();

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        let curl_out = Command::new("curl.exe")
            .args([
                "-fL",
                "-sS",
                "--max-time",
                "15",
                "--max-filesize",
                "10485760",
                "-A",
                concat!("Grid/", env!("CARGO_PKG_VERSION"), " CouchStreamer"),
                &target,
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
        match curl_out {
            Ok(out) if out.status.success() => {
                return String::from_utf8(out.stdout)
                    .map_err(|_| "Response was not valid UTF-8 text".to_string());
            }
            Ok(out) => {
                let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
                return Err(if err.is_empty() {
                    format!("Request failed (exit {:?})", out.status.code())
                } else {
                    err
                });
            }
            Err(_) => {
                let cmd = format!(
                    "(Invoke-WebRequest -Uri '{}' -UseBasicParsing -TimeoutSec 15 -UserAgent '{}').Content",
                    target.replace('\'', "''"),
                    concat!("Grid/", env!("CARGO_PKG_VERSION"), " CouchStreamer")
                );
                let out = Command::new("powershell")
                    .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &cmd])
                    .creation_flags(CREATE_NO_WINDOW)
                    .output()
                    .map_err(|e| format!("Failed to fetch URL: {e}"))?;
                if !out.status.success() {
                    return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
                }
                return Ok(String::from_utf8_lossy(&out.stdout).to_string());
            }
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        let out = Command::new("curl")
            .args([
                "-fL",
                "-sS",
                "--max-time",
                "15",
                "--max-filesize",
                "10485760",
                "-A",
                concat!("Grid/", env!("CARGO_PKG_VERSION"), " CouchStreamer"),
                &target,
            ])
            .output()
            .map_err(|e| format!("Failed to run curl: {e}"))?;
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
            return Err(if err.is_empty() {
                format!("Request failed (exit {:?})", out.status.code())
            } else {
                err
            });
        }
        String::from_utf8(out.stdout)
            .map_err(|_| "Response was not valid UTF-8 text".to_string())
    }
}

pub fn fetch_addon_from_url(raw_url: &str) -> Result<CouchAddon, String> {
    let manifest_url = normalize_addon_url(raw_url)
        .ok_or_else(|| "Enter a valid http://, https://, or stremio:// addon URL".to_string())?;
    let body = proxy_fetch_text(&manifest_url, None)?;
    let manifest: serde_json::Value = serde_json::from_str(body.trim_start_matches('\u{feff}'))
        .map_err(|e| format!("Invalid addon manifest JSON: {e}"))?;
    let id = manifest
        .get("id")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Addon manifest is missing 'id'".to_string())?;
    let name = manifest
        .get("name")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| id.clone());
    let version = manifest
        .get("version")
        .and_then(|v| v.as_str())
        .unwrap_or("1.0.0")
        .to_string();
    let description = manifest
        .get("description")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let logo = manifest
        .get("logo")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let configurable = manifest
        .get("behaviorHints")
        .and_then(|b| b.get("configurable"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let configure_url = derive_configure_url(&manifest_url, configurable);

    Ok(CouchAddon {
        id,
        name,
        manifest_url,
        version,
        description,
        logo,
        configure_url,
        enabled: true,
        manifest_json: Some(manifest),
        builtin: false,
    })
}

fn find_exe_in_path(name: &str) -> Option<String> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return Some(candidate.to_string_lossy().to_string());
        }
    }
    None
}

fn resolve_player_binary(player: &str) -> Option<String> {
    match player.trim().to_ascii_lowercase().as_str() {
        "mpv" => {
            #[cfg(target_os = "windows")]
            {
                if let Some(p) = find_exe_in_path("mpv.exe") {
                    return Some(p);
                }
                for cand in [
                    r"C:\Program Files\mpv\mpv.exe",
                    r"C:\ProgramData\chocolatey\bin\mpv.exe",
                ] {
                    if Path::new(cand).is_file() {
                        return Some(cand.to_string());
                    }
                }
                None
            }
            #[cfg(not(target_os = "windows"))]
            {
                find_exe_in_path("mpv")
            }
        }
        "vlc" => {
            #[cfg(target_os = "windows")]
            {
                if let Some(p) = find_exe_in_path("vlc.exe") {
                    return Some(p);
                }
                for cand in [
                    r"C:\Program Files\VideoLAN\VLC\vlc.exe",
                    r"C:\Program Files (x86)\VideoLAN\VLC\vlc.exe",
                ] {
                    if Path::new(cand).is_file() {
                        return Some(cand.to_string());
                    }
                }
                None
            }
            #[cfg(not(target_os = "windows"))]
            {
                find_exe_in_path("vlc")
            }
        }
        _ => None,
    }
}

pub fn detect_external_players() -> Vec<String> {
    let mut out = Vec::new();
    for p in ["mpv", "vlc"] {
        if resolve_player_binary(p).is_some() {
            out.push(p.to_string());
        }
    }
    out
}

pub fn is_allowed_external_url(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("magnet:")
        || lower.starts_with("stremio://")
}

pub fn launch_external_player(url: &str, player: &str) -> Result<String, String> {
    let clean_url = url.trim();
    if !is_allowed_external_url(clean_url) {
        return Err("Unsupported URL scheme for external playback".to_string());
    }
    let choice = player.trim().to_ascii_lowercase();
    if choice == "mpv" || choice == "vlc" {
        let bin = resolve_player_binary(&choice)
            .ok_or_else(|| format!("{} is not installed or not on PATH", choice.to_uppercase()))?;
        Command::new(&bin)
            .arg(clean_url)
            .spawn()
            .map_err(|e| format!("Failed to launch {choice}: {e}"))?;
        return Ok(format!("Opened in {}", choice.to_uppercase()));
    }

    #[cfg(target_os = "windows")]
    {
        Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", clean_url])
            .spawn()
            .map_err(|e| format!("Failed to open system handler: {e}"))?;
        Ok("Opened with system handler".to_string())
    }
    #[cfg(not(target_os = "windows"))]
    {
        Command::new("xdg-open")
            .arg(clean_url)
            .spawn()
            .map_err(|e| format!("Failed to open system handler: {e}"))?;
        Ok("Opened with system handler".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn test_classify_and_effective_resolution() {
        assert_eq!(classify_resolution_tier(3840, 2160), (2160, "4K UHD"));
        assert_eq!(classify_resolution_tier(2560, 1440), (1440, "1440p QHD"));
        assert_eq!(classify_resolution_tier(1920, 1080), (1080, "1080p Full HD"));
        assert_eq!(classify_resolution_tier(1280, 800), (720, "720p HD"));
        // Vertical monitor uses short side.
        assert_eq!(classify_resolution_tier(1080, 1920), (1080, "1080p Full HD"));

        let mut s = CouchSettings::default();
        assert_eq!(resolve_effective_max_p(1080, &s), 1080);
        assert_eq!(resolve_effective_max_p(1440, &s), 1440);
        s.allow_4k_on_1440p = true;
        assert_eq!(resolve_effective_max_p(1440, &s), 2160);
        s.resolution_mode = "1080p".to_string();
        assert_eq!(resolve_effective_max_p(2160, &s), 1080);
        s.resolution_mode = "any".to_string();
        assert_eq!(resolve_effective_max_p(1080, &s), 0);
    }

    #[test]
    fn test_normalize_addon_url_and_configure() {
        assert!(is_stremio_install_url("stremio://torrentio.strem.fun/manifest.json"));
        assert!(is_stremio_install_url("STREMIO://example.com/manifest.json"));
        assert!(!is_stremio_install_url("https://example.com/manifest.json"));

        assert_eq!(
            normalize_addon_url("stremio://torrentio.strem.fun/sort=quality/manifest.json").as_deref(),
            Some("https://torrentio.strem.fun/sort=quality/manifest.json")
        );
        assert_eq!(
            normalize_addon_url("stremio://127.0.0.1:7000/manifest.json").as_deref(),
            Some("http://127.0.0.1:7000/manifest.json")
        );
        assert_eq!(
            normalize_addon_url("https://comet.elfhosted.com/configure").as_deref(),
            Some("https://comet.elfhosted.com/manifest.json")
        );
        assert_eq!(
            normalize_addon_url("https://example.com/addon/").as_deref(),
            Some("https://example.com/addon/manifest.json")
        );
        assert!(normalize_addon_url("javascript:alert(1)").is_none());
        assert!(normalize_addon_url("file:///etc/passwd").is_none());

        assert_eq!(
            derive_configure_url("https://comet.elfhosted.com/manifest.json", true),
            "https://comet.elfhosted.com/configure"
        );
        assert_eq!(
            derive_configure_url("https://comet.elfhosted.com/manifest.json", false),
            ""
        );
    }

    #[test]
    fn test_stream_metadata_parsing() {
        let s = json!({
            "name": "[RD+] Torrentio 4K",
            "title": "Movie.2025.2160p.BluRay.REMUX.DV.HDR10+.HEVC.TrueHD.Atmos.7.1\n👤 240 💾 18.4 GB",
            "infoHash": "0123456789abcdef0123456789abcdef01234567"
        });
        let m = parse_stream_metadata(&s, false);
        assert_eq!(m.resolution_p, Some(2160));
        assert_eq!(m.resolution_label, "4K");
        assert_eq!(m.source, "Remux");
        assert_eq!(m.codec, "HEVC");
        assert!(m.is_dv);
        assert!(m.is_hdr);
        assert!(m.is_cached);
        assert_eq!(m.size_gb, Some(18.4));
        assert_eq!(m.seeders, Some(240));
        assert_eq!(m.play_kind, "torrent_external");
        assert!(m.audio.contains(&"Atmos".to_string()));
        assert!(m.audio.contains(&"7.1".to_string()));

        let m_native = parse_stream_metadata(&s, true);
        assert_eq!(m_native.play_kind, "torrent_native");

        let cam = json!({
            "name": "Stream",
            "title": "Film.2026.1080p.HDCAM.x264 1500 MB",
            "url": "https://cdn.example.com/v.mp4"
        });
        let cm = parse_stream_metadata(&cam, false);
        assert!(cm.is_cam);
        assert_eq!(cm.play_kind, "direct");
        assert_eq!(cm.codec, "H.264");
        assert!((cm.size_gb.unwrap() - 1.46).abs() < 0.05);
    }

    #[test]
    fn test_filter_and_rank_streams_for_1080p_and_4k() {
        let streams = vec![
            json!({
                "name": "Direct 4K",
                "title": "2160p WEB-DL H.265 14 GB",
                "url": "https://example.com/4k.mp4"
            }),
            json!({
                "name": "Direct 1080p",
                "title": "1080p WEB-DL H.264 3.5 GB",
                "url": "https://example.com/1080p.mp4"
            }),
            json!({
                "name": "Direct 1080p CAM",
                "title": "1080p HDCAM 1.2 GB",
                "url": "https://example.com/cam.mp4"
            }),
        ];
        let settings = CouchSettings::default();
        let disp_1080 = DisplayProfile {
            effective_max_p: 1080,
            recommended_max_p: 1080,
            ..Default::default()
        };
        let ranked_1080 = filter_and_rank_streams(&streams, &settings, &disp_1080, false);
        assert_eq!(ranked_1080[0].meta.resolution_p, Some(1080));
        assert!(!ranked_1080[0].filtered_out);
        assert!(ranked_1080.iter().find(|r| r.meta.resolution_p == Some(2160)).unwrap().filtered_out);
        assert!(ranked_1080.iter().find(|r| r.meta.is_cam).unwrap().filtered_out);

        let disp_4k = DisplayProfile {
            effective_max_p: 2160,
            recommended_max_p: 2160,
            ..Default::default()
        };
        let ranked_4k = filter_and_rank_streams(&streams, &settings, &disp_4k, false);
        assert_eq!(ranked_4k[0].meta.resolution_p, Some(2160));
        assert!(!ranked_4k[0].filtered_out);
    }

    #[test]
    fn test_srt_to_vtt_conversion() {
        let srt = "\u{feff}1\r\n00:01:02,345 --> 00:01:05,678\r\n{\\an8}Hello, world!\r\n";
        let vtt = srt_to_vtt(srt);
        assert!(vtt.starts_with("WEBVTT\n\n"));
        assert!(vtt.contains("00:01:02.345 --> 00:01:05.678"));
        assert!(vtt.contains("Hello, world!"));
        assert!(!vtt.contains("{\\an8}"));

        let existing = "WEBVTT\n\n00:00:01.000 --> 00:00:02.000\nHi\n";
        assert_eq!(srt_to_vtt(existing), existing);
    }

    #[test]
    fn test_validate_proxy_url_blocks_ssrf_except_allowed_server() {
        assert!(validate_proxy_url("https://v3-cinemeta.strem.io/manifest.json", None).is_ok());
        assert!(validate_proxy_url("http://127.0.0.1:11470/settings", None).is_err());
        assert!(
            validate_proxy_url("http://127.0.0.1:11470/settings", Some("http://127.0.0.1:11470"))
                .is_ok()
        );
        assert!(
            validate_proxy_url("http://127.0.0.1:9999/secret", Some("http://127.0.0.1:11470"))
                .is_err()
        );
        assert!(validate_proxy_url("http://192.168.1.1/", None).is_err());
        assert!(validate_proxy_url("file:///etc/hosts", None).is_err());
    }

    #[test]
    fn test_is_allowed_external_url() {
        assert!(is_allowed_external_url("https://cdn.example.com/movie.mp4"));
        assert!(is_allowed_external_url("magnet:?xt=urn:btih:0123456789"));
        assert!(is_allowed_external_url("stremio://torrentio.strem.fun/manifest.json"));
        assert!(!is_allowed_external_url("javascript:alert(1)"));
        assert!(!is_allowed_external_url("cmd.exe /c whoami"));
    }

    #[test]
    fn test_language_hardsub_detection_and_display_title() {
        let ru_release = json!({
            "name": "Torrentio\n1080p",
            "title": "THE.FURTHER.MIS-ADVENTURES.OF.CLIFF.BOOTH.2026.1080p.NF.WEB-DL.H.264-EniaHD.mkv\n👤 15 💾 9.51 GB ⚙️ Rutor",
            "infoHash": "0123456789abcdef0123456789abcdef01234567"
        });
        let m_ru = parse_stream_metadata(&ru_release, true);
        assert_eq!(
            m_ru.display_title,
            "THE.FURTHER.MIS-ADVENTURES.OF.CLIFF.BOOTH.2026.1080p.NF.WEB-DL.H.264-EniaHD.mkv"
        );
        assert!(m_ru.is_foreign_only);
        assert!(m_ru.languages.contains(&"RU".to_string()));

        let ru_emoji = json!({
            "name": "Torrentio\n1080p",
            "title": "Movie.2026.1080p.WEB-DL.mkv\n🇷🇺",
            "infoHash": "1123456789abcdef0123456789abcdef01234567"
        });
        assert!(parse_stream_metadata(&ru_emoji, true).is_foreign_only);

        let vostfr = json!({
            "name": "Torrentio\n1080p",
            "title": "Movie.2026.1080p.VOSTFR.WEB-DL.mkv",
            "infoHash": "2123456789abcdef0123456789abcdef01234567"
        });
        let m_vost = parse_stream_metadata(&vostfr, true);
        assert!(m_vost.is_foreign_only);
        assert!(m_vost.has_hardcoded_subs);
        assert!(m_vost.languages.contains(&"FR".to_string()));

        let ita = json!({
            "name": "Torrentio\n1080p",
            "title": "Movie.2026.1080p.ITA.Sub.ITA.WEB-DL.mkv",
            "infoHash": "3123456789abcdef0123456789abcdef01234567"
        });
        let m_ita = parse_stream_metadata(&ita, true);
        assert!(m_ita.is_foreign_only);
        assert!(m_ita.has_hardcoded_subs);
        assert!(m_ita.languages.contains(&"IT".to_string()));

        for hc_tag in ["HC", "KORSUB", "Hardsub", "Hardcoded"] {
            let hc_stream = json!({
                "name": "Torrentio\n1080p",
                "title": format!("Movie.2026.1080p.{hc_tag}.WEBRip.mp4"),
                "url": "https://example.com/hc.mp4"
            });
            let m_hc = parse_stream_metadata(&hc_stream, true);
            assert!(m_hc.has_hardcoded_subs, "expected hardcoded subs for {hc_tag}");
        }

        // Ranking order: pure EN > MULTI > foreign-only
        let multi = json!({
            "name": "Torrentio\n1080p",
            "title": "Movie.2026.1080p.MULTI.WEB-DL.RU.EN.mkv\n👤 15 💾 4.0 GB",
            "infoHash": "4123456789abcdef0123456789abcdef01234567"
        });
        let en_pure = json!({
            "name": "Torrentio\n1080p",
            "title": "Movie.2026.1080p.NF.WEB-DL.DDP5.1.H.264-GROUP.mkv\n👤 15 💾 4.0 GB",
            "infoHash": "5123456789abcdef0123456789abcdef01234567"
        });
        let settings = CouchSettings::default();
        let disp = DisplayProfile {
            effective_max_p: 1080,
            recommended_max_p: 1080,
            ..Default::default()
        };
        let ranked = filter_and_rank_streams(&[ru_release, multi, en_pure], &settings, &disp, true);
        assert!(!ranked[0].meta.is_multi_audio && !ranked[0].meta.is_foreign_only);
        assert!(!ranked[0].filtered_out);
        assert!(ranked[1].meta.is_multi_audio);
        assert!(!ranked[1].filtered_out);
        assert!(ranked[2].meta.is_foreign_only);
        assert!(ranked[2].filtered_out);
        assert!(ranked[2].filter_reasons.iter().any(|r| r == "Non-English release"));
    }
}
