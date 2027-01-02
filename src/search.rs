use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD as B64_STD, URL_SAFE_NO_PAD as B64_URL_NOPAD};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use tokio::runtime::{Builder as RtBuilder, Runtime};

const STD_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
const API_UA: &str = concat!(
    "GridBrowser/",
    env!("CARGO_PKG_VERSION"),
    " (+https://github.com/sageajnz-create/Grid-Browser)"
);

const MAX_CACHE_ENTRIES: usize = 128;
const WEB_CACHE_TTL: Duration = Duration::from_secs(600);
const DEGRADED_WEB_CACHE_TTL: Duration = Duration::from_secs(45);
const NEWS_CACHE_TTL: Duration = Duration::from_secs(120);
const FX_CACHE_TTL: Duration = Duration::from_secs(3600);
const HEADLINES_CACHE_TTL: Duration = Duration::from_secs(900);
const CIRCUIT_OPEN_DURATION: Duration = Duration::from_secs(90);
const CIRCUIT_FAIL_THRESHOLD: u32 = 3;

// ---------------------------------------------------------------------------
// Public request & response types
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalItem {
    pub title: String,
    pub url: String,
    #[serde(default)]
    pub kind: String, // "bookmark" | "history" | "grid"
}

#[derive(Debug, Clone, Default)]
pub struct SearchRequest {
    pub query: String,
    pub vertical: String,
    pub timeframe: String,
    pub safesearch: String,
    pub page: u32,
    #[allow(dead_code)]
    pub feeling_lucky: bool,
    pub bookmarks: Vec<LocalItem>,
    pub history: Vec<LocalItem>,
    pub boosted_domains: Vec<String>,
    pub blocked_domains: Vec<String>,
    pub default_weather_city: String,
    pub location_mode: String,
    pub location_label: String,
    pub language: String,
    pub google_api_key: String,
    pub google_cx: String,
    pub searxng_url: String,
}

#[derive(Debug, Clone, Default)]
pub struct SuggestRequest {
    pub query: String,
    pub bookmarks: Vec<LocalItem>,
    pub history: Vec<LocalItem>,
    pub recent_queries: Vec<String>,
    pub language: String,
}

// ---------------------------------------------------------------------------
// Locale detection & language helpers
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserLocale {
    pub tag: String,            // e.g. "en-NZ"
    pub lang: String,           // e.g. "en"
    pub region: Option<String>, // e.g. Some("NZ")
}

impl Default for UserLocale {
    fn default() -> Self {
        Self {
            tag: "en-US".to_string(),
            lang: "en".to_string(),
            region: Some("US".to_string()),
        }
    }
}

pub fn parse_bcp47(raw: &str) -> Option<UserLocale> {
    let stripped = raw
        .trim()
        .split(['.', '@', ';'])
        .next()
        .unwrap_or("")
        .replace('_', "-");
    if stripped.is_empty() || stripped.eq_ignore_ascii_case("C") || stripped.eq_ignore_ascii_case("POSIX") {
        return None;
    }
    let parts: Vec<&str> = stripped.split('-').filter(|p| !p.is_empty()).collect();
    let lang = parts.first()?.to_ascii_lowercase();
    if lang.len() < 2 || lang.len() > 3 || !lang.bytes().all(|b| b.is_ascii_lowercase()) {
        return None;
    }
    let region = parts
        .iter()
        .skip(1)
        .find(|p| p.len() == 2 && p.bytes().all(|b| b.is_ascii_alphabetic()))
        .map(|p| p.to_ascii_uppercase());
    let tag = match &region {
        Some(r) => format!("{lang}-{r}"),
        None => lang.clone(),
    };
    Some(UserLocale { tag, lang, region })
}

pub fn detect_system_locale() -> UserLocale {
    static CACHED: OnceLock<UserLocale> = OnceLock::new();
    CACHED
        .get_or_init(|| {
            #[cfg(target_os = "windows")]
            {
                if let Some(raw) = read_windows_locale_name()
                    && let Some(loc) = parse_bcp47(&raw)
                {
                    return loc;
                }
            }
            for key in ["LC_ALL", "LC_MESSAGES", "LANG"] {
                if let Ok(val) = std::env::var(key)
                    && let Some(loc) = parse_bcp47(&val)
                {
                    return loc;
                }
            }
            UserLocale::default()
        })
        .clone()
}

#[cfg(target_os = "windows")]
fn read_windows_locale_name() -> Option<String> {
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_READ, REG_SZ, RegCloseKey, RegOpenKeyExW, RegQueryValueExW,
    };
    use windows::core::w;
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!("Control Panel\\International"),
            Some(0),
            KEY_READ,
            &mut hkey,
        )
        .is_err()
        {
            return None;
        }
        let mut buf = [0u16; 64];
        let mut bytes_len = (buf.len() * 2) as u32;
        let mut val_type = REG_SZ;
        let ok = RegQueryValueExW(
            hkey,
            w!("LocaleName"),
            None,
            Some(&mut val_type),
            Some(buf.as_mut_ptr() as *mut u8),
            Some(&mut bytes_len),
        )
        .is_ok();
        let _ = RegCloseKey(hkey);
        if !ok || val_type != REG_SZ {
            return None;
        }
        let u16_len = (bytes_len as usize) / 2;
        let slice = &buf[..u16_len.min(buf.len())];
        let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
        let s = String::from_utf16_lossy(&slice[..end]).trim().to_string();
        if s.is_empty() { None } else { Some(s) }
    }
}

pub fn resolve_locale(pref: &str) -> UserLocale {
    let trimmed = pref.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("auto") {
        detect_system_locale()
    } else {
        parse_bcp47(trimmed).unwrap_or_else(detect_system_locale)
    }
}

impl UserLocale {
    pub fn accept_language(&self) -> String {
        if self.region.is_some() {
            format!("{},{};q=0.9", self.tag, self.lang)
        } else {
            format!("{},en;q=0.6", self.lang)
        }
    }

    pub fn bing_mkt_params(&self) -> String {
        if let Some(ref reg) = self.region {
            format!("setlang={}&mkt={}&cc={reg}", url_encode(&self.tag), url_encode(&self.tag))
        } else {
            format!("setlang={}", url_encode(&self.lang))
        }
    }

    pub fn ddg_kl(&self) -> &'static str {
        match self.region.as_deref() {
            Some("NZ") => "nz-en",
            Some("AU") => "au-en",
            Some("GB") => "uk-en",
            Some("US") => "us-en",
            Some("CA") => "ca-en",
            Some("IE") => "ie-en",
            Some("IN") => "in-en",
            Some("SG") => "sg-en",
            Some("ZA") => "za-en",
            Some("JP") => "jp-jp",
            Some("KR") => "kr-kr",
            Some("DE") => "de-de",
            Some("FR") => "fr-fr",
            Some("ES") => "es-es",
            Some("MX") => "mx-es",
            Some("IT") => "it-it",
            Some("PT") => "pt-pt",
            Some("BR") => "br-pt",
            Some("NL") => "nl-nl",
            Some("SE") => "se-sv",
            Some("NO") => "no-no",
            Some("DK") => "dk-da",
            Some("FI") => "fi-fi",
            Some("PL") => "pl-pl",
            Some("RU") => "ru-ru",
            Some("CN") => "cn-zh",
            Some("TW") => "tw-tzh",
            Some("HK") => "hk-tzh",
            _ => "wt-wt",
        }
    }

    pub fn google_news_params(&self) -> String {
        let reg = self.region.as_deref().unwrap_or("US");
        format!("hl={}&gl={reg}&ceid={reg}:{}", url_encode(&self.tag), url_encode(&self.lang))
    }

    pub fn wiki_lang(&self) -> &str {
        match self.lang.as_str() {
            "en" | "ja" | "fr" | "de" | "es" | "it" | "pt" | "nl" | "ko" | "zh" | "ru" | "pl"
            | "sv" | "no" | "da" | "fi" | "ar" | "hi" | "tr" | "vi" | "th" | "id" | "cs" | "uk"
            | "he" => self.lang.as_str(),
            _ => "en",
        }
    }

    pub fn is_latin_script_lang(&self) -> bool {
        !matches!(
            self.lang.as_str(),
            "ja" | "zh" | "ko" | "ru" | "uk" | "bg" | "sr" | "ar" | "fa" | "he" | "hi" | "bn" | "th" | "el"
        )
    }
}

fn is_non_latin_script_char(c: char) -> bool {
    let cp = c as u32;
    (0x0400..=0x04FF).contains(&cp) // Cyrillic
        || (0x0590..=0x05FF).contains(&cp) // Hebrew
        || (0x0600..=0x06FF).contains(&cp) // Arabic
        || (0x0900..=0x097F).contains(&cp) // Devanagari
        || (0x0E00..=0x0E7F).contains(&cp) // Thai
        || (0x3040..=0x30FF).contains(&cp) // Hiragana / Katakana
        || (0x3400..=0x4DBF).contains(&cp) // CJK Ext A
        || (0x4E00..=0x9FFF).contains(&cp) // CJK Unified
        || (0xAC00..=0xD7AF).contains(&cp) // Hangul
}

pub fn is_mismatched_wiki_subdomain(domain: &str, user_lang: &str) -> bool {
    for suffix in [".wikipedia.org", ".wiktionary.org", ".wikibooks.org", ".wikiquote.org"] {
        if let Some(sub) = domain.strip_suffix(suffix) {
            if sub.is_empty() || sub == "www" || sub == "m" || sub == "en.m" {
                continue;
            }
            let sub_lang = sub.split('.').next().unwrap_or(sub);
            if (2..=3).contains(&sub_lang.len())
                && sub_lang.bytes().all(|b| b.is_ascii_lowercase())
                && sub_lang != user_lang
            {
                return true;
            }
        }
    }
    false
}

pub fn is_foreign_script_title(title: &str, query: &str, locale: &UserLocale) -> bool {
    if !locale.is_latin_script_lang() {
        return false;
    }
    // Never filter foreign scripts if the user explicitly typed non-Latin characters.
    if query.chars().any(is_non_latin_script_char) {
        return false;
    }
    let mut alpha_total = 0usize;
    let mut non_latin = 0usize;
    for c in title.chars() {
        if c.is_alphabetic() {
            alpha_total += 1;
            if is_non_latin_script_char(c) {
                non_latin += 1;
            }
        }
    }
    alpha_total >= 2 && (non_latin * 100 / alpha_total) >= 30
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BangRedirect {
    pub bang: String,
    pub name: String,
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Sitelink {
    pub title: String,
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebResult {
    pub title: String,
    pub url: String,
    pub display_url: String,
    pub site_name: String,
    pub domain: String,
    pub snippet: String,
    pub date: Option<String>,
    pub sources: Vec<String>,
    pub score: f64,
    pub sitelinks: Vec<Sitelink>,
    pub boosted: bool,
    pub filetype: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalResult {
    pub title: String,
    pub url: String,
    pub display_url: String,
    pub kind: String, // "bookmark" | "history" | "grid"
    pub score: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImageResult {
    pub title: String,
    pub image_url: String,
    pub thumb_url: String,
    pub page_url: String,
    pub domain: String,
    pub width: u32,
    pub height: u32,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VideoResult {
    pub title: String,
    pub url: String,
    pub thumb_url: String,
    pub channel: String,
    pub duration: String,
    pub views: String,
    pub published: String,
    pub platform: String,
    pub youtube_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewsResult {
    pub title: String,
    pub url: String,
    pub source: String,
    pub published: String,
    pub snippet: String,
    pub image_url: Option<String>,
    pub domain: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CodeResult {
    pub kind: String, // "github" | "stackoverflow" | "docs"
    pub title: String,
    pub url: String,
    pub description: String,
    pub language: Option<String>,
    pub stars: Option<u64>,
    pub score: Option<i64>,
    pub answers: Option<u64>,
    pub answered: bool,
    pub tags: Vec<String>,
    pub updated: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscussionResult {
    pub kind: String, // "hn" | "forum"
    pub title: String,
    pub url: String,
    pub comments_url: Option<String>,
    pub author: Option<String>,
    pub points: Option<i64>,
    pub comments: Option<u64>,
    pub published: Option<String>,
    pub domain: String,
    pub snippet: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FeaturedSnippet {
    pub title: String,
    pub url: String,
    pub domain: String,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KnowledgePanel {
    pub title: String,
    pub subtitle: String,
    pub description: String,
    pub image_url: Option<String>,
    pub wiki_url: Option<String>,
    pub official_url: Option<String>,
    pub facts: Vec<(String, String)>,
    pub related: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderStatus {
    pub name: String,
    pub ok: bool,
    pub count: usize,
    pub ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ForecastDay {
    pub date: String,
    pub code: i32,
    pub condition: String,
    pub icon: String,
    pub temp_max_c: f64,
    pub temp_min_c: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DictionaryDefinition {
    pub definition: String,
    pub example: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DictionaryMeaning {
    pub part_of_speech: String,
    pub definitions: Vec<DictionaryDefinition>,
    pub synonyms: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaceItem {
    pub name: String,
    pub category: String,
    pub address: String,
    pub distance_km: Option<f64>,
    pub lat: f64,
    pub lon: f64,
    pub osm_url: String,
    pub maps_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GeoLocation {
    pub label: String,
    pub city: String,
    pub lat: Option<f64>,
    pub lon: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum InstantAnswer {
    Calculator {
        expression: String,
        result: String,
        numeric_value: Option<f64>,
        note: String,
    },
    Unit {
        category: String,
        value: f64,
        from_unit: String,
        to_unit: String,
        result: f64,
        result_text: String,
        formula: String,
    },
    Currency {
        amount: f64,
        from_code: String,
        to_code: String,
        rate: f64,
        result: f64,
        date: String,
        rates: HashMap<String, f64>,
    },
    Weather {
        city: String,
        country: String,
        temp_c: f64,
        feels_like_c: f64,
        humidity: f64,
        wind_kmh: f64,
        code: i32,
        condition: String,
        icon: String,
        forecast: Vec<ForecastDay>,
    },
    Dictionary {
        word: String,
        phonetic: String,
        audio_url: Option<String>,
        meanings: Vec<DictionaryMeaning>,
    },
    Color {
        hex: String,
        r: u8,
        g: u8,
        b: u8,
        h: f64,
        s: f64,
        l: f64,
    },
    WorldTime {
        label: String,
        offset_minutes: i32,
        tz_label: String,
    },
    Utility {
        tool: String, // "timer" | "stopwatch" | "coin" | "dice" | "random" | "password" | "uuid" | "base64" | "urlencode"
        title: String,
        value: String,
        detail: String,
        params: serde_json::Value,
    },
    Places {
        query: String,
        location: String,
        items: Vec<PlaceItem>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchResponsePayload {
    pub query: String,
    pub normalized_query: String,
    pub vertical: String,
    pub page: u32,
    pub elapsed_ms: u64,
    pub total_estimated: usize,
    pub did_you_mean: Option<String>,
    pub bang: Option<BangRedirect>,
    pub instant_answer: Option<InstantAnswer>,
    pub featured_snippet: Option<FeaturedSnippet>,
    pub knowledge_panel: Option<KnowledgePanel>,
    pub local_results: Vec<LocalResult>,
    pub web_results: Vec<WebResult>,
    pub image_results: Vec<ImageResult>,
    pub video_results: Vec<VideoResult>,
    pub news_results: Vec<NewsResult>,
    pub code_results: Vec<CodeResult>,
    pub discussion_results: Vec<DiscussionResult>,
    pub related_searches: Vec<String>,
    pub providers: Vec<ProviderStatus>,
    pub has_more: bool,
    pub cached: bool,
    pub location_used: Option<String>,
    pub location_prompt: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SuggestionItem {
    pub kind: String, // "calc" | "unit" | "bang" | "recent" | "bookmark" | "history" | "query" | "url"
    pub text: String,
    pub subtitle: String,
    pub url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SuggestResponsePayload {
    pub query: String,
    pub items: Vec<SuggestionItem>,
}

// ---------------------------------------------------------------------------
// Bangs & Query Parsing
// ---------------------------------------------------------------------------

struct BangDef {
    trigger: &'static str,
    name: &'static str,
    template: &'static str,
    home: &'static str,
}

const BANG_TABLE: &[BangDef] = &[
    BangDef { trigger: "yt", name: "YouTube", template: "https://www.youtube.com/results?search_query={q}", home: "https://www.youtube.com" },
    BangDef { trigger: "w", name: "Wikipedia", template: "https://en.wikipedia.org/wiki/Special:Search?search={q}", home: "https://en.wikipedia.org" },
    BangDef { trigger: "gh", name: "GitHub", template: "https://github.com/search?q={q}", home: "https://github.com" },
    BangDef { trigger: "r", name: "Reddit", template: "https://www.reddit.com/search/?q={q}", home: "https://www.reddit.com" },
    BangDef { trigger: "so", name: "Stack Overflow", template: "https://stackoverflow.com/search?q={q}", home: "https://stackoverflow.com" },
    BangDef { trigger: "mdn", name: "MDN Web Docs", template: "https://developer.mozilla.org/en-US/search?q={q}", home: "https://developer.mozilla.org" },
    BangDef { trigger: "crates", name: "crates.io", template: "https://crates.io/search?q={q}", home: "https://crates.io" },
    BangDef { trigger: "npm", name: "npm", template: "https://www.npmjs.com/search?q={q}", home: "https://www.npmjs.com" },
    BangDef { trigger: "pypi", name: "PyPI", template: "https://pypi.org/search/?q={q}", home: "https://pypi.org" },
    BangDef { trigger: "g", name: "Google", template: "https://www.google.com/search?q={q}", home: "https://www.google.com" },
    BangDef { trigger: "ddg", name: "DuckDuckGo", template: "https://duckduckgo.com/?q={q}", home: "https://duckduckgo.com" },
    BangDef { trigger: "bing", name: "Bing", template: "https://www.bing.com/search?q={q}", home: "https://www.bing.com" },
    BangDef { trigger: "brave", name: "Brave Search", template: "https://search.brave.com/search?q={q}", home: "https://search.brave.com" },
    BangDef { trigger: "maps", name: "Google Maps", template: "https://www.google.com/maps/search/{q}", home: "https://www.google.com/maps" },
    BangDef { trigger: "imdb", name: "IMDb", template: "https://www.imdb.com/find/?q={q}", home: "https://www.imdb.com" },
    BangDef { trigger: "amz", name: "Amazon", template: "https://www.amazon.com/s?k={q}", home: "https://www.amazon.com" },
    BangDef { trigger: "arch", name: "Arch Wiki", template: "https://wiki.archlinux.org/index.php?search={q}", home: "https://wiki.archlinux.org" },
    BangDef { trigger: "hn", name: "Hacker News", template: "https://hn.algolia.com/?q={q}", home: "https://news.ycombinator.com" },
    BangDef { trigger: "steam", name: "Steam", template: "https://store.steampowered.com/search/?term={q}", home: "https://store.steampowered.com" },
    BangDef { trigger: "tw", name: "Twitch", template: "https://www.twitch.tv/search?term={q}", home: "https://www.twitch.tv" },
    BangDef { trigger: "sp", name: "Spotify", template: "https://open.spotify.com/search/{q}", home: "https://open.spotify.com" },
    BangDef { trigger: "tr", name: "Google Translate", template: "https://translate.google.com/?sl=auto&tl=en&text={q}", home: "https://translate.google.com" },
    BangDef { trigger: "def", name: "Merriam-Webster", template: "https://www.merriam-webster.com/dictionary/{q}", home: "https://www.merriam-webster.com" },
    BangDef { trigger: "docs", name: "docs.rs", template: "https://docs.rs/releases/search?query={q}", home: "https://docs.rs" },
    // Grid-native bangs
    BangDef { trigger: "arcade", name: "Grid Arcade", template: "grid://arcade", home: "grid://arcade" },
    BangDef { trigger: "pacman", name: "Pac-Man DX+", template: "grid://arcade?play=1&game=pacman", home: "grid://arcade?play=1&game=pacman" },
    BangDef { trigger: "invaders", name: "Neon Invaders", template: "grid://arcade?play=1&game=invaders", home: "grid://arcade?play=1&game=invaders" },
    BangDef { trigger: "chess", name: "Grid Chess", template: "grid://arcade?play=1&game=chess", home: "grid://arcade?play=1&game=chess" },
    BangDef { trigger: "couch", name: "Couch Streamer", template: "grid://couch", home: "grid://couch" },
    BangDef { trigger: "settings", name: "Grid Settings", template: "grid://settings", home: "grid://settings" },
    BangDef { trigger: "bookmarks", name: "Grid Bookmarks", template: "grid://bookmarks", home: "grid://bookmarks" },
    BangDef { trigger: "history", name: "Grid History", template: "grid://history", home: "grid://history" },
    BangDef { trigger: "downloads", name: "Grid Downloads", template: "grid://downloads", home: "grid://downloads" },
];

fn lookup_bang(trigger: &str) -> Option<&'static BangDef> {
    let key = trigger.trim().trim_start_matches('!').to_ascii_lowercase();
    BANG_TABLE.iter().find(|b| b.trigger == key)
}

#[derive(Debug, Clone, Default)]
pub struct ParsedQuery {
    pub raw: String,
    pub core: String,
    pub bang: Option<BangRedirect>,
    pub exact_phrases: Vec<String>,
    pub exclusions: Vec<String>,
    pub site_filter: Option<String>,
    pub filetype_filter: Option<String>,
    pub intitle_terms: Vec<String>,
}

pub fn parse_query(raw: &str) -> ParsedQuery {
    let trimmed = raw.trim();
    let mut parsed = ParsedQuery {
        raw: trimmed.to_string(),
        ..Default::default()
    };
    if trimmed.is_empty() {
        return parsed;
    }

    // Tokenize while preserving quoted phrases.
    let mut tokens: Vec<String> = Vec::new();
    let mut chars = trimmed.chars().peekable();
    while let Some(&c) = chars.peek() {
        if c.is_whitespace() {
            chars.next();
            continue;
        }
        if c == '"' {
            chars.next();
            let mut phrase = String::new();
            while let Some(pc) = chars.next() {
                if pc == '"' {
                    break;
                }
                phrase.push(pc);
            }
            let p = phrase.trim().to_string();
            if !p.is_empty() {
                parsed.exact_phrases.push(p.clone());
                tokens.push(format!("\"{p}\""));
            }
        } else {
            let mut tok = String::new();
            while let Some(&tc) = chars.peek() {
                if tc.is_whitespace() {
                    break;
                }
                tok.push(tc);
                chars.next();
            }
            tokens.push(tok);
        }
    }

    // Check leading or trailing !bang.
    let mut bang_idx: Option<usize> = None;
    if let Some(first) = tokens.first()
        && first.starts_with('!')
        && first.len() > 1
        && let Some(def) = lookup_bang(first)
    {
        bang_idx = Some(0);
        let rest_tokens: Vec<&str> = tokens[1..].iter().map(|s| s.as_str()).collect();
        let rest = rest_tokens.join(" ").trim().to_string();
        let url = if rest.is_empty() {
            def.home.to_string()
        } else {
            let enc = url_encode(&rest);
            def.template.replace("{q}", &enc)
        };
        parsed.bang = Some(BangRedirect {
            bang: format!("!{}", def.trigger),
            name: def.name.to_string(),
            url,
        });
    } else if tokens.len() >= 2
        && let Some(last) = tokens.last()
        && last.starts_with('!')
        && last.len() > 1
        && let Some(def) = lookup_bang(last)
    {
        let idx = tokens.len() - 1;
        bang_idx = Some(idx);
        let rest_tokens: Vec<&str> = tokens[..idx].iter().map(|s| s.as_str()).collect();
        let rest = rest_tokens.join(" ").trim().to_string();
        let url = if rest.is_empty() {
            def.home.to_string()
        } else {
            let enc = url_encode(&rest);
            def.template.replace("{q}", &enc)
        };
        parsed.bang = Some(BangRedirect {
            bang: format!("!{}", def.trigger),
            name: def.name.to_string(),
            url,
        });
    }

    let mut core_parts: Vec<String> = Vec::new();
    for (i, tok) in tokens.iter().enumerate() {
        if Some(i) == bang_idx {
            continue;
        }
        let lower = tok.to_ascii_lowercase();
        if let Some(site) = lower.strip_prefix("site:") {
            let cleaned = normalize_domain(site);
            if !cleaned.is_empty() {
                parsed.site_filter = Some(cleaned);
                continue;
            }
        } else if let Some(ft) = lower.strip_prefix("filetype:") {
            let cleaned = ft.trim().trim_start_matches('.').to_string();
            if !cleaned.is_empty() {
                parsed.filetype_filter = Some(cleaned);
                continue;
            }
        } else if let Some(it) = lower.strip_prefix("intitle:") {
            let cleaned = it.trim().trim_matches('"').to_string();
            if !cleaned.is_empty() {
                parsed.intitle_terms.push(cleaned);
                continue;
            }
        } else if let Some(ex) = tok.strip_prefix('-')
            && ex.len() >= 2
            && ex.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
        {
            parsed.exclusions.push(ex.to_ascii_lowercase());
            continue;
        }
        let unquoted = tok.trim_matches('"');
        if !unquoted.is_empty() {
            core_parts.push(unquoted.to_string());
        }
    }
    parsed.core = core_parts.join(" ").trim().to_string();
    parsed
}

// ---------------------------------------------------------------------------
// Zero-latency local instant answers
// ---------------------------------------------------------------------------

pub fn try_local_instant_answer(raw_query: &str) -> Option<InstantAnswer> {
    let q = raw_query.trim();
    if q.is_empty() {
        return None;
    }
    if let Some(ans) = eval_utility_tool(q) {
        return Some(ans);
    }
    if let Some(ans) = parse_color_query(q) {
        return Some(ans);
    }
    if let Some(ans) = eval_world_time(q) {
        return Some(ans);
    }
    if let Some(ans) = eval_unit_conversion(q) {
        return Some(ans);
    }
    if let Some(ans) = eval_calculator(q) {
        return Some(ans);
    }
    None
}

// --- Scientific Calculator ---

fn fmt_number(v: f64) -> String {
    if !v.is_finite() {
        return v.to_string();
    }
    let rounded = if v.abs() < 1e-12 { 0.0 } else { v };
    if (rounded.fract().abs()) < 1e-10 && rounded.abs() < 1e15 {
        format!("{:.0}", rounded)
    } else if rounded.abs() >= 1e12 || (rounded != 0.0 && rounded.abs() < 1e-6) {
        format!("{:.6e}", rounded)
    } else {
        let s = format!("{:.10}", rounded);
        let s = s.trim_end_matches('0').trim_end_matches('.');
        s.to_string()
    }
}

#[derive(Debug, Clone, PartialEq)]
enum CalcTok {
    Num(f64),
    Ident(String),
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Caret,
    Bang,
    LParen,
    RParen,
}

fn tokenize_calc(input: &str) -> Option<Vec<CalcTok>> {
    let mut out = Vec::new();
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() || c == ',' {
            i += 1;
            continue;
        }
        if c == '×' || c == '·' {
            out.push(CalcTok::Star);
            i += 1;
            continue;
        }
        if c == '÷' {
            out.push(CalcTok::Slash);
            i += 1;
            continue;
        }
        if c == '−' {
            out.push(CalcTok::Minus);
            i += 1;
            continue;
        }
        if c == 'π' {
            out.push(CalcTok::Ident("pi".to_string()));
            i += 1;
            continue;
        }
        if c.is_ascii_digit() || (c == '.' && i + 1 < chars.len() && chars[i + 1].is_ascii_digit()) {
            let start = i;
            if c == '0' && i + 1 < chars.len() {
                let next = chars[i + 1].to_ascii_lowercase();
                if next == 'x' {
                    i += 2;
                    let hs = i;
                    while i < chars.len() && chars[i].is_ascii_hexdigit() {
                        i += 1;
                    }
                    if i == hs {
                        return None;
                    }
                    let val = i64::from_str_radix(&input[hs..i], 16).ok()? as f64;
                    out.push(CalcTok::Num(val));
                    continue;
                } else if next == 'b' {
                    i += 2;
                    let bs = i;
                    while i < chars.len() && (chars[i] == '0' || chars[i] == '1') {
                        i += 1;
                    }
                    if i == bs {
                        return None;
                    }
                    let val = i64::from_str_radix(&input[bs..i], 2).ok()? as f64;
                    out.push(CalcTok::Num(val));
                    continue;
                }
            }
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                i += 1;
            }
            if i < chars.len() && (chars[i] == 'e' || chars[i] == 'E') {
                let saved = i;
                i += 1;
                if i < chars.len() && (chars[i] == '+' || chars[i] == '-') {
                    i += 1;
                }
                let es = i;
                while i < chars.len() && chars[i].is_ascii_digit() {
                    i += 1;
                }
                if i == es {
                    i = saved;
                }
            }
            let num: f64 = chars[start..i].iter().collect::<String>().parse().ok()?;
            out.push(CalcTok::Num(num));
            continue;
        }
        if c.is_ascii_alphabetic() {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            let ident: String = chars[start..i].iter().collect::<String>().to_ascii_lowercase();
            out.push(CalcTok::Ident(ident));
            continue;
        }
        match c {
            '+' => out.push(CalcTok::Plus),
            '-' => out.push(CalcTok::Minus),
            '*' => out.push(CalcTok::Star),
            '/' => out.push(CalcTok::Slash),
            '%' => out.push(CalcTok::Percent),
            '^' => out.push(CalcTok::Caret),
            '!' => out.push(CalcTok::Bang),
            '(' => out.push(CalcTok::LParen),
            ')' => out.push(CalcTok::RParen),
            _ => return None,
        }
        i += 1;
    }
    Some(out)
}

struct CalcParser<'a> {
    toks: &'a [CalcTok],
    pos: usize,
}

impl<'a> CalcParser<'a> {
    fn peek(&self) -> Option<&CalcTok> {
        self.toks.get(self.pos)
    }
    fn next(&mut self) -> Option<&CalcTok> {
        let t = self.toks.get(self.pos);
        if t.is_some() {
            self.pos += 1;
        }
        t
    }
    fn parse_expr(&mut self) -> Option<f64> {
        let mut lhs = self.parse_term()?;
        loop {
            match self.peek() {
                Some(CalcTok::Plus) => {
                    self.next();
                    // Support `200 + 15%` => 200 + (200 * 0.15)
                    let saved = self.pos;
                    if let Some(CalcTok::Num(p)) = self.toks.get(saved)
                        && matches!(self.toks.get(saved + 1), Some(CalcTok::Percent))
                        && !matches!(
                            self.toks.get(saved + 2),
                            Some(CalcTok::Star | CalcTok::Slash | CalcTok::Caret)
                        )
                    {
                        self.pos += 2;
                        lhs += lhs * (*p / 100.0);
                        continue;
                    }
                    let rhs = self.parse_term()?;
                    lhs += rhs;
                }
                Some(CalcTok::Minus) => {
                    self.next();
                    let saved = self.pos;
                    if let Some(CalcTok::Num(p)) = self.toks.get(saved)
                        && matches!(self.toks.get(saved + 1), Some(CalcTok::Percent))
                        && !matches!(
                            self.toks.get(saved + 2),
                            Some(CalcTok::Star | CalcTok::Slash | CalcTok::Caret)
                        )
                    {
                        self.pos += 2;
                        lhs -= lhs * (*p / 100.0);
                        continue;
                    }
                    let rhs = self.parse_term()?;
                    lhs -= rhs;
                }
                _ => break,
            }
        }
        Some(lhs)
    }
    fn parse_term(&mut self) -> Option<f64> {
        let mut lhs = self.parse_power()?;
        loop {
            match self.peek() {
                Some(CalcTok::Star) => {
                    self.next();
                    lhs *= self.parse_power()?;
                }
                Some(CalcTok::Slash) => {
                    self.next();
                    let rhs = self.parse_power()?;
                    if rhs == 0.0 {
                        return None;
                    }
                    lhs /= rhs;
                }
                Some(CalcTok::Percent) => {
                    // `a % b` modulo when followed by a primary; postfix percent otherwise handled in postfix.
                    if matches!(
                        self.toks.get(self.pos + 1),
                        Some(CalcTok::Num(_) | CalcTok::LParen | CalcTok::Ident(_))
                    ) {
                        self.next();
                        let rhs = self.parse_power()?;
                        if rhs == 0.0 {
                            return None;
                        }
                        lhs %= rhs;
                    } else {
                        break;
                    }
                }
                // Implicit multiplication: `2pi`, `3(4+5)`, `(2)(3)`
                Some(CalcTok::LParen | CalcTok::Ident(_)) => {
                    lhs *= self.parse_power()?;
                }
                _ => break,
            }
        }
        Some(lhs)
    }
    fn parse_power(&mut self) -> Option<f64> {
        let base = self.parse_unary()?;
        if matches!(self.peek(), Some(CalcTok::Caret)) {
            self.next();
            let exp = self.parse_power()?;
            return Some(base.powf(exp));
        }
        Some(base)
    }
    fn parse_unary(&mut self) -> Option<f64> {
        match self.peek() {
            Some(CalcTok::Plus) => {
                self.next();
                self.parse_unary()
            }
            Some(CalcTok::Minus) => {
                self.next();
                Some(-self.parse_unary()?)
            }
            _ => self.parse_postfix(),
        }
    }
    fn parse_postfix(&mut self) -> Option<f64> {
        let mut val = self.parse_primary()?;
        loop {
            match self.peek() {
                Some(CalcTok::Bang) => {
                    self.next();
                    if !(0.0..=170.0).contains(&val) || (val.fract().abs() > 1e-9) {
                        return None;
                    }
                    let n = val.round() as u64;
                    let mut acc = 1.0_f64;
                    for k in 2..=n {
                        acc *= k as f64;
                    }
                    val = acc;
                }
                Some(CalcTok::Percent) => {
                    if !matches!(
                        self.toks.get(self.pos + 1),
                        Some(CalcTok::Num(_) | CalcTok::LParen | CalcTok::Ident(_))
                    ) {
                        self.next();
                        val /= 100.0;
                    } else {
                        break;
                    }
                }
                _ => break,
            }
        }
        Some(val)
    }
    fn parse_primary(&mut self) -> Option<f64> {
        match self.next()?.clone() {
            CalcTok::Num(n) => Some(n),
            CalcTok::LParen => {
                let v = self.parse_expr()?;
                if !matches!(self.next(), Some(CalcTok::RParen)) {
                    return None;
                }
                Some(v)
            }
            CalcTok::Ident(name) => match name.as_str() {
                "pi" => Some(std::f64::consts::PI),
                "tau" => Some(std::f64::consts::TAU),
                "e" => Some(std::f64::consts::E),
                "phi" => Some(1.618_033_988_749_895),
                "ans" => Some(0.0),
                func => {
                    let arg = if matches!(self.peek(), Some(CalcTok::LParen)) {
                        self.next();
                        let v = self.parse_expr()?;
                        if !matches!(self.next(), Some(CalcTok::RParen)) {
                            return None;
                        }
                        v
                    } else {
                        self.parse_unary()?
                    };
                    let res = match func {
                        "sin" => arg.sin(),
                        "cos" => arg.cos(),
                        "tan" => arg.tan(),
                        "asin" => arg.asin(),
                        "acos" => arg.acos(),
                        "atan" => arg.atan(),
                        "sqrt" => arg.sqrt(),
                        "cbrt" => arg.cbrt(),
                        "abs" => arg.abs(),
                        "ln" => arg.ln(),
                        "log" | "log10" => arg.log10(),
                        "log2" => arg.log2(),
                        "exp" => arg.exp(),
                        "floor" => arg.floor(),
                        "ceil" => arg.ceil(),
                        "round" => arg.round(),
                        "deg" => arg.to_degrees(),
                        "rad" => arg.to_radians(),
                        _ => return None,
                    };
                    Some(res)
                }
            },
            _ => None,
        }
    }
}

pub fn eval_calculator(raw: &str) -> Option<InstantAnswer> {
    let trimmed = raw.trim();
    let lower = trimmed.to_ascii_lowercase();

    // Explicit calculator trigger.
    if matches!(lower.as_str(), "calc" | "calculator" | "scientific calculator") {
        return Some(InstantAnswer::Calculator {
            expression: "0".to_string(),
            result: "0".to_string(),
            numeric_value: Some(0.0),
            note: "Scientific Calculator".to_string(),
        });
    }

    // Base conversion: `255 to hex`, `0xff to dec`, `42 in bin`, `0b101010 to dec`.
    for sep in [" to ", " in ", " as "] {
        if let Some((lhs, rhs)) = lower.split_once(sep) {
            let target = rhs.trim();
            if matches!(
                target,
                "hex" | "hexadecimal" | "bin" | "binary" | "oct" | "octal" | "dec" | "decimal"
            ) {
                let ls = lhs.trim();
                let int_val = if let Some(h) = ls.strip_prefix("0x") {
                    i64::from_str_radix(h, 16).ok()
                } else if let Some(b) = ls.strip_prefix("0b") {
                    i64::from_str_radix(b, 2).ok()
                } else if let Some(o) = ls.strip_prefix("0o") {
                    i64::from_str_radix(o, 8).ok()
                } else {
                    ls.replace(',', "").parse::<i64>().ok()
                };
                if let Some(v) = int_val {
                    let (result, note) = match target {
                        "hex" | "hexadecimal" => (format!("0x{:X}", v), "Hexadecimal"),
                        "bin" | "binary" => (format!("0b{:b}", v), "Binary"),
                        "oct" | "octal" => (format!("0o{:o}", v), "Octal"),
                        _ => (v.to_string(), "Decimal"),
                    };
                    return Some(InstantAnswer::Calculator {
                        expression: trimmed.to_string(),
                        result,
                        numeric_value: Some(v as f64),
                        note: note.to_string(),
                    });
                }
            }
        }
    }

    // Strip leading `calc ` / `calculate ` / `what is ` / trailing `=`.
    let mut expr = trimmed;
    for prefix in ["calc ", "calculate ", "eval ", "what is ", "what's "] {
        if lower.starts_with(prefix) {
            expr = trimmed[prefix.len()..].trim();
            break;
        }
    }
    expr = expr.trim_end_matches(['?', '=']).trim();
    if expr.is_empty() {
        return None;
    }

    // Percentage phrase: `15% of 240`.
    let expr_lower = expr.to_ascii_lowercase();
    if let Some((pct_s, base_s)) = expr_lower.split_once("% of ") {
        let pct: f64 = pct_s.trim().replace(',', "").parse().ok()?;
        let base: f64 = base_s.trim().replace(',', "").parse().ok()?;
        let val = base * (pct / 100.0);
        return Some(InstantAnswer::Calculator {
            expression: format!("{pct}% of {base}"),
            result: fmt_number(val),
            numeric_value: Some(val),
            note: format!("({pct} / 100) × {base}"),
        });
    }

    // Normalize `mod` and `**` into parser operators.
    let norm = expr.replace("**", "^").replace(" mod ", " % ");
    let toks = tokenize_calc(&norm)?;
    if toks.is_empty() {
        return None;
    }

    // Strict guard: require at least one operator, function, percent, or factorial
    // so plain words/numbers like "windows 11" or "rust 2024" never trigger calculator.
    let has_op = toks.iter().any(|t| {
        matches!(
            t,
            CalcTok::Plus
                | CalcTok::Minus
                | CalcTok::Star
                | CalcTok::Slash
                | CalcTok::Percent
                | CalcTok::Caret
                | CalcTok::Bang
        )
    });
    let has_func = toks.iter().any(|t| match t {
        CalcTok::Ident(name) => !matches!(name.as_str(), "pi" | "tau" | "e" | "phi"),
        _ => false,
    });
    let has_const_and_num = toks.len() >= 2
        && toks.iter().any(|t| matches!(t, CalcTok::Num(_)))
        && toks
            .iter()
            .any(|t| matches!(t, CalcTok::Ident(n) if matches!(n.as_str(), "pi" | "tau" | "e" | "phi")));
    let explicit_calc = lower.starts_with("calc ") || lower.starts_with("calculate ") || lower.starts_with("eval ");
    if !has_op && !has_func && !has_const_and_num && !explicit_calc {
        return None;
    }
    // Single lone identifier like "e" or "pi" should only trigger with explicit calc prefix.
    if toks.len() == 1 && !explicit_calc {
        return None;
    }
    // Guard against date-like queries `12/25/2026` or `2026-12-25` unless explicitly prefixed.
    let slash_count = toks.iter().filter(|t| matches!(t, CalcTok::Slash)).count();
    if slash_count == 2 && !explicit_calc && toks.len() == 5 {
        return None;
    }

    let mut parser = CalcParser { toks: &toks, pos: 0 };
    let val = parser.parse_expr()?;
    if parser.pos != toks.len() || !val.is_finite() {
        return None;
    }
    Some(InstantAnswer::Calculator {
        expression: expr.to_string(),
        result: fmt_number(val),
        numeric_value: Some(val),
        note: "Calculator".to_string(),
    })
}

// --- Unit Converter (10 categories) ---

#[derive(Clone, Copy)]
struct UnitDef {
    category: &'static str,
    canonical: &'static str,
    aliases: &'static [&'static str],
    to_base: f64, // linear multiplier to category base unit
}

const UNIT_DEFS: &[UnitDef] = &[
    // Length (base: m)
    UnitDef { category: "Length", canonical: "mm", aliases: &["mm", "millimeter", "millimeters", "millimetre", "millimetres"], to_base: 0.001 },
    UnitDef { category: "Length", canonical: "cm", aliases: &["cm", "centimeter", "centimeters", "centimetre", "centimetres"], to_base: 0.01 },
    UnitDef { category: "Length", canonical: "m", aliases: &["m", "meter", "meters", "metre", "metres"], to_base: 1.0 },
    UnitDef { category: "Length", canonical: "km", aliases: &["km", "kilometer", "kilometers", "kilometre", "kilometres"], to_base: 1000.0 },
    UnitDef { category: "Length", canonical: "in", aliases: &["in", "inch", "inches"], to_base: 0.0254 },
    UnitDef { category: "Length", canonical: "ft", aliases: &["ft", "foot", "feet"], to_base: 0.3048 },
    UnitDef { category: "Length", canonical: "yd", aliases: &["yd", "yard", "yards"], to_base: 0.9144 },
    UnitDef { category: "Length", canonical: "mi", aliases: &["mi", "mile", "miles"], to_base: 1609.344 },
    UnitDef { category: "Length", canonical: "nmi", aliases: &["nmi", "nm", "nautical mile", "nautical miles"], to_base: 1852.0 },
    // Mass (base: kg)
    UnitDef { category: "Mass", canonical: "mg", aliases: &["mg", "milligram", "milligrams"], to_base: 1e-6 },
    UnitDef { category: "Mass", canonical: "g", aliases: &["g", "gram", "grams"], to_base: 0.001 },
    UnitDef { category: "Mass", canonical: "kg", aliases: &["kg", "kilogram", "kilograms", "kilo", "kilos"], to_base: 1.0 },
    UnitDef { category: "Mass", canonical: "t", aliases: &["t", "tonne", "tonnes", "metric ton", "metric tons"], to_base: 1000.0 },
    UnitDef { category: "Mass", canonical: "oz", aliases: &["oz", "ounce", "ounces"], to_base: 0.028_349_523_125 },
    UnitDef { category: "Mass", canonical: "lb", aliases: &["lb", "lbs", "pound", "pounds"], to_base: 0.453_592_37 },
    UnitDef { category: "Mass", canonical: "st", aliases: &["st", "stone", "stones"], to_base: 6.350_293_18 },
    // Volume (base: l)
    UnitDef { category: "Volume", canonical: "ml", aliases: &["ml", "milliliter", "milliliters", "millilitre", "millilitres"], to_base: 0.001 },
    UnitDef { category: "Volume", canonical: "l", aliases: &["l", "liter", "liters", "litre", "litres"], to_base: 1.0 },
    UnitDef { category: "Volume", canonical: "tsp", aliases: &["tsp", "teaspoon", "teaspoons"], to_base: 0.004_928_92 },
    UnitDef { category: "Volume", canonical: "tbsp", aliases: &["tbsp", "tablespoon", "tablespoons"], to_base: 0.014_786_8 },
    UnitDef { category: "Volume", canonical: "cup", aliases: &["cup", "cups"], to_base: 0.236_588 },
    UnitDef { category: "Volume", canonical: "floz", aliases: &["floz", "fl oz", "fluid ounce", "fluid ounces"], to_base: 0.029_573_5 },
    UnitDef { category: "Volume", canonical: "pt", aliases: &["pt", "pint", "pints"], to_base: 0.473_176 },
    UnitDef { category: "Volume", canonical: "qt", aliases: &["qt", "quart", "quarts"], to_base: 0.946_353 },
    UnitDef { category: "Volume", canonical: "gal", aliases: &["gal", "gallon", "gallons"], to_base: 3.785_411_784 },
    // Area (base: m2)
    UnitDef { category: "Area", canonical: "m2", aliases: &["m2", "sqm", "sq m", "square meter", "square meters"], to_base: 1.0 },
    UnitDef { category: "Area", canonical: "km2", aliases: &["km2", "sqkm", "sq km", "square kilometer", "square kilometers"], to_base: 1_000_000.0 },
    UnitDef { category: "Area", canonical: "ft2", aliases: &["ft2", "sqft", "sq ft", "square foot", "square feet"], to_base: 0.092_903_04 },
    UnitDef { category: "Area", canonical: "mi2", aliases: &["mi2", "sqmi", "sq mi", "square mile", "square miles"], to_base: 2_589_988.11 },
    UnitDef { category: "Area", canonical: "acre", aliases: &["acre", "acres"], to_base: 4_046.856_422_4 },
    UnitDef { category: "Area", canonical: "ha", aliases: &["ha", "hectare", "hectares"], to_base: 10_000.0 },
    // Speed (base: m/s)
    UnitDef { category: "Speed", canonical: "m/s", aliases: &["m/s", "mps", "meters per second"], to_base: 1.0 },
    UnitDef { category: "Speed", canonical: "km/h", aliases: &["km/h", "kmh", "kph", "kilometers per hour"], to_base: 1.0 / 3.6 },
    UnitDef { category: "Speed", canonical: "mph", aliases: &["mph", "miles per hour"], to_base: 0.447_04 },
    UnitDef { category: "Speed", canonical: "knot", aliases: &["kt", "kts", "knot", "knots"], to_base: 0.514_444 },
    // Time (base: s)
    UnitDef { category: "Time", canonical: "ms", aliases: &["ms", "millisecond", "milliseconds"], to_base: 0.001 },
    UnitDef { category: "Time", canonical: "s", aliases: &["s", "sec", "secs", "second", "seconds"], to_base: 1.0 },
    UnitDef { category: "Time", canonical: "min", aliases: &["min", "mins", "minute", "minutes"], to_base: 60.0 },
    UnitDef { category: "Time", canonical: "h", aliases: &["h", "hr", "hrs", "hour", "hours"], to_base: 3600.0 },
    UnitDef { category: "Time", canonical: "day", aliases: &["d", "day", "days"], to_base: 86_400.0 },
    UnitDef { category: "Time", canonical: "week", aliases: &["wk", "wks", "week", "weeks"], to_base: 604_800.0 },
    UnitDef { category: "Time", canonical: "year", aliases: &["yr", "yrs", "year", "years"], to_base: 31_557_600.0 },
    // Data Storage (base: B)
    UnitDef { category: "Data", canonical: "B", aliases: &["b", "byte", "bytes"], to_base: 1.0 },
    UnitDef { category: "Data", canonical: "KB", aliases: &["kb", "kilobyte", "kilobytes"], to_base: 1e3 },
    UnitDef { category: "Data", canonical: "MB", aliases: &["mb", "megabyte", "megabytes"], to_base: 1e6 },
    UnitDef { category: "Data", canonical: "GB", aliases: &["gb", "gigabyte", "gigabytes"], to_base: 1e9 },
    UnitDef { category: "Data", canonical: "TB", aliases: &["tb", "terabyte", "terabytes"], to_base: 1e12 },
    UnitDef { category: "Data", canonical: "PB", aliases: &["pb", "petabyte", "petabytes"], to_base: 1e15 },
    UnitDef { category: "Data", canonical: "KiB", aliases: &["kib", "kibibyte", "kibibytes"], to_base: 1024.0 },
    UnitDef { category: "Data", canonical: "MiB", aliases: &["mib", "mebibyte", "mebibytes"], to_base: 1_048_576.0 },
    UnitDef { category: "Data", canonical: "GiB", aliases: &["gib", "gibibyte", "gibibytes"], to_base: 1_073_741_824.0 },
    UnitDef { category: "Data", canonical: "TiB", aliases: &["tib", "tebibyte", "tebibytes"], to_base: 1_099_511_627_776.0 },
    // Pressure (base: Pa)
    UnitDef { category: "Pressure", canonical: "Pa", aliases: &["pa", "pascal", "pascals"], to_base: 1.0 },
    UnitDef { category: "Pressure", canonical: "kPa", aliases: &["kpa", "kilopascal", "kilopascals"], to_base: 1000.0 },
    UnitDef { category: "Pressure", canonical: "bar", aliases: &["bar", "bars"], to_base: 100_000.0 },
    UnitDef { category: "Pressure", canonical: "psi", aliases: &["psi"], to_base: 6_894.757 },
    UnitDef { category: "Pressure", canonical: "atm", aliases: &["atm", "atmosphere", "atmospheres"], to_base: 101_325.0 },
    // Energy (base: J)
    UnitDef { category: "Energy", canonical: "J", aliases: &["j", "joule", "joules"], to_base: 1.0 },
    UnitDef { category: "Energy", canonical: "kJ", aliases: &["kj", "kilojoule", "kilojoules"], to_base: 1000.0 },
    UnitDef { category: "Energy", canonical: "cal", aliases: &["cal", "calorie", "calories"], to_base: 4.184 },
    UnitDef { category: "Energy", canonical: "kcal", aliases: &["kcal", "kilocalorie", "kilocalories"], to_base: 4184.0 },
    UnitDef { category: "Energy", canonical: "Wh", aliases: &["wh", "watt hour", "watt hours"], to_base: 3600.0 },
    UnitDef { category: "Energy", canonical: "kWh", aliases: &["kwh", "kilowatt hour", "kilowatt hours"], to_base: 3_600_000.0 },
];

fn lookup_unit(raw: &str) -> Option<&'static UnitDef> {
    let key = raw.trim().to_ascii_lowercase();
    UNIT_DEFS
        .iter()
        .find(|u| u.aliases.iter().any(|a| *a == key))
}

fn temp_unit(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().trim_start_matches('°') {
        "c" | "celsius" | "centigrade" | "degc" => Some("°C"),
        "f" | "fahrenheit" | "degf" => Some("°F"),
        "k" | "kelvin" => Some("K"),
        _ => None,
    }
}

pub fn eval_unit_conversion(raw: &str) -> Option<InstantAnswer> {
    let lower = raw.trim().to_ascii_lowercase();
    let bare_default = match lower.as_str() {
        "unit converter" | "converter" | "metric converter" | "length converter" => {
            Some(("Length", 1.0, "m", "ft", 3.280839895, "1 m = 3.28084 ft"))
        }
        "weight converter" | "mass converter" => {
            Some(("Mass", 1.0, "kg", "lb", 2.2046226218, "1 kg = 2.20462 lb"))
        }
        "temperature converter" | "temp converter" => {
            Some(("Temperature", 0.0, "°C", "°F", 32.0, "(0 × 9/5) + 32"))
        }
        "volume converter" => {
            Some(("Volume", 1.0, "l", "gal", 0.2641720524, "1 l = 0.264172 gal"))
        }
        "area converter" => {
            Some(("Area", 1.0, "m2", "ft2", 10.7639104167, "1 m2 = 10.76391 ft2"))
        }
        "speed converter" => {
            Some(("Speed", 100.0, "km/h", "mph", 62.1371192237, "1 km/h = 0.621371 mph"))
        }
        "time converter" => {
            Some(("Time", 1.0, "h", "min", 60.0, "1 h = 60 min"))
        }
        "data converter" => {
            Some(("Data", 1.0, "GB", "MB", 1000.0, "1 GB = 1000 MB"))
        }
        "pressure converter" => {
            Some(("Pressure", 1.0, "bar", "psi", 14.503773773, "1 bar = 14.503774 psi"))
        }
        "energy converter" => {
            Some(("Energy", 1.0, "kcal", "kJ", 4.184, "1 kcal = 4.184 kJ"))
        }
        _ => None,
    };
    if let Some((cat, val, from_u, to_u, res, formula)) = bare_default {
        return Some(InstantAnswer::Unit {
            category: cat.to_string(),
            value: val,
            from_unit: from_u.to_string(),
            to_unit: to_u.to_string(),
            result: res,
            result_text: fmt_number(res),
            formula: formula.to_string(),
        });
    }
    let (lhs, rhs) = lower
        .split_once(" to ")
        .or_else(|| lower.split_once(" in "))
        .or_else(|| lower.split_once(" as "))?;
    let lhs = lhs.trim();
    let rhs = rhs.trim();

    // Split leading numeric value from unit label (supports `100km`, `100 km`, `-40 c`).
    let mut split = 0;
    for (idx, c) in lhs.char_indices() {
        if c.is_ascii_digit() || c == '.' || c == ',' || (idx == 0 && (c == '-' || c == '+')) {
            split = idx + c.len_utf8();
        } else {
            break;
        }
    }
    if split == 0 {
        return None;
    }
    let val: f64 = lhs[..split].replace(',', "").parse().ok()?;
    let from_raw = lhs[split..].trim();
    if from_raw.is_empty() || rhs.is_empty() {
        return None;
    }

    // Temperature special case.
    if let (Some(fu), Some(tu)) = (temp_unit(from_raw), temp_unit(rhs)) {
        let c_val = match fu {
            "°C" => val,
            "°F" => (val - 32.0) * 5.0 / 9.0,
            _ => val - 273.15,
        };
        let res = match tu {
            "°C" => c_val,
            "°F" => c_val * 9.0 / 5.0 + 32.0,
            _ => c_val + 273.15,
        };
        let formula = match (fu, tu) {
            ("°C", "°F") => format!("({val} × 9/5) + 32"),
            ("°F", "°C") => format!("({val} − 32) × 5/9"),
            ("°C", "K") => format!("{val} + 273.15"),
            ("K", "°C") => format!("{val} − 273.15"),
            _ => format!("{fu} → {tu}"),
        };
        return Some(InstantAnswer::Unit {
            category: "Temperature".to_string(),
            value: val,
            from_unit: fu.to_string(),
            to_unit: tu.to_string(),
            result: res,
            result_text: fmt_number(res),
            formula,
        });
    }

    let from_def = lookup_unit(from_raw)?;
    let to_def = lookup_unit(rhs)?;
    if from_def.category != to_def.category {
        return None;
    }
    let base = val * from_def.to_base;
    let res = base / to_def.to_base;
    let ratio = from_def.to_base / to_def.to_base;
    Some(InstantAnswer::Unit {
        category: from_def.category.to_string(),
        value: val,
        from_unit: from_def.canonical.to_string(),
        to_unit: to_def.canonical.to_string(),
        result: res,
        result_text: fmt_number(res),
        formula: format!("1 {} = {} {}", from_def.canonical, fmt_number(ratio), to_def.canonical),
    })
}

// --- Color Inspector ---

fn rgb_to_hsl(r: u8, g: u8, b: u8) -> (f64, f64, f64) {
    let rf = r as f64 / 255.0;
    let gf = g as f64 / 255.0;
    let bf = b as f64 / 255.0;
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let delta = max - min;
    let l = (max + min) / 2.0;
    if delta == 0.0 {
        return (0.0, 0.0, (l * 1000.0).round() / 10.0);
    }
    let s = if l > 0.5 {
        delta / (2.0 - max - min)
    } else {
        delta / (max + min)
    };
    let h = if (max - rf).abs() < 1e-9 {
        ((gf - bf) / delta) + if gf < bf { 6.0 } else { 0.0 }
    } else if (max - gf).abs() < 1e-9 {
        ((bf - rf) / delta) + 2.0
    } else {
        ((rf - gf) / delta) + 4.0
    };
    (
        ((h * 60.0) * 10.0).round() / 10.0,
        (s * 1000.0).round() / 10.0,
        (l * 1000.0).round() / 10.0,
    )
}

fn hsl_to_rgb(h: f64, s: f64, l: f64) -> (u8, u8, u8) {
    let h = ((h % 360.0) + 360.0) % 360.0;
    let s = (s / 100.0).clamp(0.0, 1.0);
    let l = (l / 100.0).clamp(0.0, 1.0);
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = l - c / 2.0;
    let (r, g, b) = match (h as i32) / 60 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    (
        ((r + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((g + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((b + m) * 255.0).round().clamp(0.0, 255.0) as u8,
    )
}

pub fn parse_color_query(raw: &str) -> Option<InstantAnswer> {
    let trimmed = raw.trim();
    let lower = trimmed.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "color picker"
            | "colour picker"
            | "hex color"
            | "rgb picker"
            | "color converter"
            | "colour converter"
            | "hex to rgb"
            | "rgb to hex"
    ) {
        let (r, g, b) = (223u8, 125u8, 68u8); // Grid Arcade amber
        let (h, s, l) = rgb_to_hsl(r, g, b);
        return Some(InstantAnswer::Color {
            hex: "#DF7D44".to_string(),
            r, g, b, h, s, l,
        });
    }
    if let Some(hex_raw) = trimmed.strip_prefix('#') {
        let bytes = if hex_raw.len() == 3 && hex_raw.bytes().all(|b| b.is_ascii_hexdigit()) {
            let mut cs = hex_raw.chars();
            let r = u8::from_str_radix(&format!("{0}{0}", cs.next()?), 16).ok()?;
            let g = u8::from_str_radix(&format!("{0}{0}", cs.next()?), 16).ok()?;
            let b = u8::from_str_radix(&format!("{0}{0}", cs.next()?), 16).ok()?;
            (r, g, b)
        } else if hex_raw.len() == 6 && hex_raw.bytes().all(|b| b.is_ascii_hexdigit()) {
            let r = u8::from_str_radix(&hex_raw[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex_raw[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex_raw[4..6], 16).ok()?;
            (r, g, b)
        } else {
            return None;
        };
        let (r, g, b) = bytes;
        let (h, s, l) = rgb_to_hsl(r, g, b);
        return Some(InstantAnswer::Color {
            hex: format!("#{r:02X}{g:02X}{b:02X}"),
            r, g, b, h, s, l,
        });
    }
    if let Some(inner) = lower.strip_prefix("rgb(").and_then(|s| s.strip_suffix(')')) {
        let parts: Vec<&str> = inner.split(',').map(|s| s.trim()).collect();
        if parts.len() == 3 {
            let r: u8 = parts[0].parse().ok()?;
            let g: u8 = parts[1].parse().ok()?;
            let b: u8 = parts[2].parse().ok()?;
            let (h, s, l) = rgb_to_hsl(r, g, b);
            return Some(InstantAnswer::Color {
                hex: format!("#{r:02X}{g:02X}{b:02X}"),
                r, g, b, h, s, l,
            });
        }
    }
    if let Some(inner) = lower.strip_prefix("hsl(").and_then(|s| s.strip_suffix(')')) {
        let parts: Vec<&str> = inner.split(',').map(|s| s.trim().trim_end_matches('%')).collect();
        if parts.len() == 3 {
            let h: f64 = parts[0].parse().ok()?;
            let s: f64 = parts[1].parse().ok()?;
            let l: f64 = parts[2].parse().ok()?;
            let (r, g, b) = hsl_to_rgb(h, s, l);
            return Some(InstantAnswer::Color {
                hex: format!("#{r:02X}{g:02X}{b:02X}"),
                r, g, b, h, s, l,
            });
        }
    }
    None
}

// --- World Clock (80+ cities/timezones) ---

const WORLD_CITIES: &[(&str, &str, i32, &str)] = &[
    ("utc", "UTC", 0, "UTC+0"),
    ("gmt", "GMT (London)", 0, "UTC+0"),
    ("london", "London, UK", 0, "GMT / UTC+0"),
    ("dublin", "Dublin, Ireland", 0, "GMT / UTC+0"),
    ("lisbon", "Lisbon, Portugal", 0, "WET / UTC+0"),
    ("reykjavik", "Reykjavik, Iceland", 0, "GMT / UTC+0"),
    ("casablanca", "Casablanca, Morocco", 60, "UTC+1"),
    ("paris", "Paris, France", 60, "CET / UTC+1"),
    ("berlin", "Berlin, Germany", 60, "CET / UTC+1"),
    ("amsterdam", "Amsterdam, Netherlands", 60, "CET / UTC+1"),
    ("brussels", "Brussels, Belgium", 60, "CET / UTC+1"),
    ("madrid", "Madrid, Spain", 60, "CET / UTC+1"),
    ("barcelona", "Barcelona, Spain", 60, "CET / UTC+1"),
    ("rome", "Rome, Italy", 60, "CET / UTC+1"),
    ("milan", "Milan, Italy", 60, "CET / UTC+1"),
    ("zurich", "Zurich, Switzerland", 60, "CET / UTC+1"),
    ("vienna", "Vienna, Austria", 60, "CET / UTC+1"),
    ("prague", "Prague, Czechia", 60, "CET / UTC+1"),
    ("warsaw", "Warsaw, Poland", 60, "CET / UTC+1"),
    ("stockholm", "Stockholm, Sweden", 60, "CET / UTC+1"),
    ("oslo", "Oslo, Norway", 60, "CET / UTC+1"),
    ("copenhagen", "Copenhagen, Denmark", 60, "CET / UTC+1"),
    ("budapest", "Budapest, Hungary", 60, "CET / UTC+1"),
    ("lagos", "Lagos, Nigeria", 60, "WAT / UTC+1"),
    ("athens", "Athens, Greece", 120, "EET / UTC+2"),
    ("helsinki", "Helsinki, Finland", 120, "EET / UTC+2"),
    ("cairo", "Cairo, Egypt", 120, "EET / UTC+2"),
    ("johannesburg", "Johannesburg, South Africa", 120, "SAST / UTC+2"),
    ("cape town", "Cape Town, South Africa", 120, "SAST / UTC+2"),
    ("jerusalem", "Jerusalem", 120, "IST / UTC+2"),
    ("kyiv", "Kyiv, Ukraine", 120, "EET / UTC+2"),
    ("bucharest", "Bucharest, Romania", 120, "EET / UTC+2"),
    ("istanbul", "Istanbul, Turkey", 180, "TRT / UTC+3"),
    ("moscow", "Moscow, Russia", 180, "MSK / UTC+3"),
    ("riyadh", "Riyadh, Saudi Arabia", 180, "AST / UTC+3"),
    ("nairobi", "Nairobi, Kenya", 180, "EAT / UTC+3"),
    ("doha", "Doha, Qatar", 180, "AST / UTC+3"),
    ("dubai", "Dubai, UAE", 240, "GST / UTC+4"),
    ("abu dhabi", "Abu Dhabi, UAE", 240, "GST / UTC+4"),
    ("karachi", "Karachi, Pakistan", 300, "PKT / UTC+5"),
    ("mumbai", "Mumbai, India", 330, "IST / UTC+5:30"),
    ("delhi", "New Delhi, India", 330, "IST / UTC+5:30"),
    ("new delhi", "New Delhi, India", 330, "IST / UTC+5:30"),
    ("bangalore", "Bengaluru, India", 330, "IST / UTC+5:30"),
    ("bengaluru", "Bengaluru, India", 330, "IST / UTC+5:30"),
    ("kolkata", "Kolkata, India", 330, "IST / UTC+5:30"),
    ("dhaka", "Dhaka, Bangladesh", 360, "BST / UTC+6"),
    ("bangkok", "Bangkok, Thailand", 420, "ICT / UTC+7"),
    ("jakarta", "Jakarta, Indonesia", 420, "WIB / UTC+7"),
    ("hanoi", "Hanoi, Vietnam", 420, "ICT / UTC+7"),
    ("singapore", "Singapore", 480, "SGT / UTC+8"),
    ("hong kong", "Hong Kong", 480, "HKT / UTC+8"),
    ("beijing", "Beijing, China", 480, "CST / UTC+8"),
    ("shanghai", "Shanghai, China", 480, "CST / UTC+8"),
    ("taipei", "Taipei, Taiwan", 480, "CST / UTC+8"),
    ("manila", "Manila, Philippines", 480, "PHT / UTC+8"),
    ("kuala lumpur", "Kuala Lumpur, Malaysia", 480, "MYT / UTC+8"),
    ("perth", "Perth, Australia", 480, "AWST / UTC+8"),
    ("tokyo", "Tokyo, Japan", 540, "JST / UTC+9"),
    ("osaka", "Osaka, Japan", 540, "JST / UTC+9"),
    ("seoul", "Seoul, South Korea", 540, "KST / UTC+9"),
    ("adelaide", "Adelaide, Australia", 570, "ACST / UTC+9:30"),
    ("sydney", "Sydney, Australia", 660, "AEDT / UTC+11"),
    ("melbourne", "Melbourne, Australia", 660, "AEDT / UTC+11"),
    ("brisbane", "Brisbane, Australia", 600, "AEST / UTC+10"),
    ("auckland", "Auckland, New Zealand", 780, "NZDT / UTC+13"),
    ("wellington", "Wellington, New Zealand", 780, "NZDT / UTC+13"),
    ("christchurch", "Christchurch, New Zealand", 780, "NZDT / UTC+13"),
    ("new zealand", "New Zealand (Auckland)", 780, "NZDT / UTC+13"),
    ("fiji", "Suva, Fiji", 720, "FJT / UTC+12"),
    ("honolulu", "Honolulu, USA", -600, "HST / UTC-10"),
    ("hawaii", "Hawaii, USA", -600, "HST / UTC-10"),
    ("anchorage", "Anchorage, USA", -540, "AKST / UTC-9"),
    ("los angeles", "Los Angeles, USA", -480, "PST / UTC-8"),
    ("san francisco", "San Francisco, USA", -480, "PST / UTC-8"),
    ("seattle", "Seattle, USA", -480, "PST / UTC-8"),
    ("vancouver", "Vancouver, Canada", -480, "PST / UTC-8"),
    ("las vegas", "Las Vegas, USA", -480, "PST / UTC-8"),
    ("denver", "Denver, USA", -420, "MST / UTC-7"),
    ("phoenix", "Phoenix, USA", -420, "MST / UTC-7"),
    ("chicago", "Chicago, USA", -360, "CST / UTC-6"),
    ("dallas", "Dallas, USA", -360, "CST / UTC-6"),
    ("houston", "Houston, USA", -360, "CST / UTC-6"),
    ("austin", "Austin, USA", -360, "CST / UTC-6"),
    ("mexico city", "Mexico City, Mexico", -360, "CST / UTC-6"),
    ("new york", "New York, USA", -300, "EST / UTC-5"),
    ("nyc", "New York, USA", -300, "EST / UTC-5"),
    ("boston", "Boston, USA", -300, "EST / UTC-5"),
    ("miami", "Miami, USA", -300, "EST / UTC-5"),
    ("toronto", "Toronto, Canada", -300, "EST / UTC-5"),
    ("montreal", "Montreal, Canada", -300, "EST / UTC-5"),
    ("washington", "Washington, D.C., USA", -300, "EST / UTC-5"),
    ("atlanta", "Atlanta, USA", -300, "EST / UTC-5"),
    ("bogota", "Bogota, Colombia", -300, "COT / UTC-5"),
    ("lima", "Lima, Peru", -300, "PET / UTC-5"),
    ("santiago", "Santiago, Chile", -180, "CLST / UTC-3"),
    ("sao paulo", "São Paulo, Brazil", -180, "BRT / UTC-3"),
    ("rio", "Rio de Janeiro, Brazil", -180, "BRT / UTC-3"),
    ("buenos aires", "Buenos Aires, Argentina", -180, "ART / UTC-3"),
];

pub fn eval_world_time(raw: &str) -> Option<InstantAnswer> {
    let lower = raw
        .trim()
        .to_ascii_lowercase()
        .trim_end_matches('?')
        .trim()
        .to_string();
    if lower == "time" || lower == "current time" || lower == "what time is it" {
        let now = chrono::Local::now();
        let offset_min = now.offset().local_minus_utc() / 60;
        return Some(InstantAnswer::WorldTime {
            label: "Local Time".to_string(),
            offset_minutes: offset_min,
            tz_label: format!("UTC{}{}", if offset_min >= 0 { "+" } else { "" }, offset_min as f64 / 60.0),
        });
    }
    if lower == "utc time" || lower == "time utc" || lower == "what time is it in utc" {
        return Some(InstantAnswer::WorldTime {
            label: "UTC".to_string(),
            offset_minutes: 0,
            tz_label: "UTC+0".to_string(),
        });
    }
    let city = lower
        .strip_prefix("what time is it in ")
        .or_else(|| lower.strip_prefix("current time in "))
        .or_else(|| lower.strip_prefix("time in "))
        .or_else(|| lower.strip_prefix("current time "))
        .or_else(|| lower.strip_suffix(" time"))
        .map(str::trim)?;
    if city.is_empty() {
        return None;
    }
    let &(.., label, offset_minutes, tz_label) = WORLD_CITIES.iter().find(|(k, ..)| *k == city)?;
    Some(InstantAnswer::WorldTime {
        label: label.to_string(),
        offset_minutes,
        tz_label: tz_label.to_string(),
    })
}

// --- Utility Tools ---

fn pseudo_random_u64() -> u64 {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let mut h = DefaultHasher::new();
    chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0).hash(&mut h);
    std::process::id().hash(&mut h);
    n.hash(&mut h);
    h.finish()
}

pub fn eval_utility_tool(raw: &str) -> Option<InstantAnswer> {
    let trimmed = raw.trim();
    let lower = trimmed.to_ascii_lowercase();

    // Tip & Split Calculator
    if matches!(
        lower.as_str(),
        "tip calculator" | "split bill" | "bill splitter" | "tip calc"
    ) {
        return Some(InstantAnswer::Utility {
            tool: "tip".to_string(),
            title: "Tip & Split Calculator".to_string(),
            value: "$0.00".to_string(),
            detail: "Interactive tip & bill splitter".to_string(),
            params: serde_json::json!({ "bill": 60.0, "tip_pct": 18.0, "people": 2 }),
        });
    }

    // Percentage Calculator
    if matches!(
        lower.as_str(),
        "percentage calculator" | "percent calculator" | "percent calc"
    ) {
        return Some(InstantAnswer::Utility {
            tool: "percent".to_string(),
            title: "Percentage Calculator".to_string(),
            value: "0".to_string(),
            detail: "Instant percentage solver".to_string(),
            params: serde_json::json!({}),
        });
    }

    // Word & Character Counter
    if matches!(
        lower.as_str(),
        "word counter" | "character counter" | "letter counter" | "word count"
    ) {
        return Some(InstantAnswer::Utility {
            tool: "wordcount".to_string(),
            title: "Word & Character Counter".to_string(),
            value: "0 words".to_string(),
            detail: "Type or paste text below".to_string(),
            params: serde_json::json!({}),
        });
    }

    // Stopwatch
    if matches!(lower.as_str(), "stopwatch" | "online stopwatch") {
        return Some(InstantAnswer::Utility {
            tool: "stopwatch".to_string(),
            title: "Stopwatch".to_string(),
            value: "00:00.0".to_string(),
            detail: "Live precision stopwatch".to_string(),
            params: serde_json::json!({}),
        });
    }

    // Timer
    if lower == "timer" || lower.starts_with("timer ") || lower.starts_with("set a timer for ") || lower.starts_with("set timer for ") {
        let spec = lower
            .strip_prefix("set a timer for ")
            .or_else(|| lower.strip_prefix("set timer for "))
            .or_else(|| lower.strip_prefix("timer "))
            .unwrap_or("5m")
            .trim();
        let mut total_secs: u64 = 0;
        let parts: Vec<&str> = spec.split_whitespace().collect();
        let mut i = 0;
        while i < parts.len() {
            let p = parts[i];
            let num_end = p
                .find(|c: char| !c.is_ascii_digit() && c != '.')
                .unwrap_or(p.len());
            if let Ok(n) = p[..num_end].parse::<u64>() {
                let unit = if num_end < p.len() {
                    &p[num_end..]
                } else if i + 1 < parts.len() {
                    i += 1;
                    parts[i]
                } else {
                    "m"
                };
                let mult = match unit.trim_end_matches('s') {
                    "h" | "hr" | "hour" => 3600,
                    "m" | "min" | "minute" => 60,
                    _ => 1,
                };
                total_secs += n.saturating_mul(mult);
            }
            i += 1;
        }
        if total_secs == 0 {
            total_secs = 300;
        }
        total_secs = total_secs.min(86_400);
        let h = total_secs / 3600;
        let m = (total_secs % 3600) / 60;
        let s = total_secs % 60;
        let label = if h > 0 {
            format!("{h:02}:{m:02}:{s:02}")
        } else {
            format!("{m:02}:{s:02}")
        };
        return Some(InstantAnswer::Utility {
            tool: "timer".to_string(),
            title: "Countdown Timer".to_string(),
            value: label,
            detail: format!("{total_secs} seconds"),
            params: serde_json::json!({ "seconds": total_secs }),
        });
    }

    // Coin flip
    if matches!(lower.as_str(), "coin flip" | "flip a coin" | "flip coin" | "heads or tails") {
        let heads = (pseudo_random_u64() & 1) == 0;
        return Some(InstantAnswer::Utility {
            tool: "coin".to_string(),
            title: "Coin Flip".to_string(),
            value: if heads { "HEADS" } else { "TAILS" }.to_string(),
            detail: "50 / 50 fair toss".to_string(),
            params: serde_json::json!({}),
        });
    }

    // Dice roll: `roll d20`, `roll 2d6`, `roll dice`
    if lower == "roll dice" || lower == "roll a die" || lower == "dice roller" || lower.starts_with("roll ") {
        let spec = lower.strip_prefix("roll ").unwrap_or("1d6").trim();
        let (count, sides) = if spec == "dice" || spec == "a die" || spec == "die" {
            (1u32, 6u32)
        } else if let Some((c_s, s_s)) = spec.split_once('d') {
            let c = if c_s.trim().is_empty() {
                1
            } else {
                c_s.trim().parse::<u32>().ok()?
            };
            let s = s_s.trim().parse::<u32>().ok()?;
            (c.clamp(1, 20), s.clamp(2, 1000))
        } else {
            return None;
        };
        let mut rolls = Vec::with_capacity(count as usize);
        let mut sum = 0u64;
        for _ in 0..count {
            let r = (pseudo_random_u64() % sides as u64) + 1;
            sum += r;
            rolls.push(r);
        }
        let detail = if count > 1 {
            format!(
                "{count}d{sides} → [{}]",
                rolls.iter().map(|r| r.to_string()).collect::<Vec<_>>().join(", ")
            )
        } else {
            format!("d{sides} roll")
        };
        return Some(InstantAnswer::Utility {
            tool: "dice".to_string(),
            title: format!("Dice ({count}d{sides})"),
            value: sum.to_string(),
            detail,
            params: serde_json::json!({ "count": count, "sides": sides }),
        });
    }

    // Random number generator
    if lower.starts_with("random ") || lower == "rng" || lower == "random number" {
        let rest = lower
            .strip_prefix("random number between ")
            .or_else(|| lower.strip_prefix("random number "))
            .or_else(|| lower.strip_prefix("random "))
            .unwrap_or("1 100");
        let nums: Vec<i64> = rest
            .split([' ', '-', ',', 't', 'o', 'a', 'n', 'd'])
            .filter_map(|p| p.trim().parse::<i64>().ok())
            .collect();
        let (min_v, max_v) = if nums.len() >= 2 {
            (nums[0].min(nums[1]), nums[0].max(nums[1]))
        } else if nums.len() == 1 {
            (1, nums[0].max(1))
        } else {
            (1, 100)
        };
        let span = (max_v as i128 - min_v as i128 + 1).max(1) as u64;
        let val = min_v + (pseudo_random_u64() % span) as i64;
        return Some(InstantAnswer::Utility {
            tool: "random".to_string(),
            title: "Random Number".to_string(),
            value: val.to_string(),
            detail: format!("Range {min_v}–{max_v}"),
            params: serde_json::json!({ "min": min_v, "max": max_v }),
        });
    }

    // Password generator
    if matches!(
        lower.as_str(),
        "password generator" | "generate password" | "random password" | "strong password"
    ) {
        const CHARSET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789!@#$%&*-_";
        let pw: String = (0..18)
            .map(|_| CHARSET[(pseudo_random_u64() as usize) % CHARSET.len()] as char)
            .collect();
        return Some(InstantAnswer::Utility {
            tool: "password".to_string(),
            title: "Password Generator".to_string(),
            value: pw,
            detail: "18 characters · generated locally".to_string(),
            params: serde_json::json!({ "length": 18 }),
        });
    }

    // UUID v4 generator
    if matches!(lower.as_str(), "uuid" | "generate uuid" | "uuid v4" | "random uuid" | "guid") {
        let mut bytes = [0u8; 16];
        for chunk in bytes.chunks_mut(8) {
            chunk.copy_from_slice(&pseudo_random_u64().to_le_bytes());
        }
        bytes[6] = (bytes[6] & 0x0f) | 0x40;
        bytes[8] = (bytes[8] & 0x3f) | 0x80;
        let hex = bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
        let uuid = format!(
            "{}-{}-{}-{}-{}",
            &hex[0..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..32]
        );
        return Some(InstantAnswer::Utility {
            tool: "uuid".to_string(),
            title: "UUID v4 Generator".to_string(),
            value: uuid,
            detail: "Generated locally — click to copy or regenerate".to_string(),
            params: serde_json::json!({}),
        });
    }

    // Base64 encode / decode
    if let Some(payload) = trimmed.strip_prefix("base64 encode ").or_else(|| trimmed.strip_prefix("b64 encode ")) {
        return Some(InstantAnswer::Utility {
            tool: "base64".to_string(),
            title: "Base64 Encoded".to_string(),
            value: B64_STD.encode(payload.as_bytes()),
            detail: format!("Input: {payload}"),
            params: serde_json::json!({ "mode": "encode", "input": payload }),
        });
    }
    if let Some(payload) = trimmed.strip_prefix("base64 decode ").or_else(|| trimmed.strip_prefix("b64 decode ")) {
        let decoded = B64_STD
            .decode(payload.trim().as_bytes())
            .ok()
            .and_then(|b| String::from_utf8(b).ok())?;
        return Some(InstantAnswer::Utility {
            tool: "base64".to_string(),
            title: "Base64 Decoded".to_string(),
            value: decoded,
            detail: format!("Input: {}", payload.trim()),
            params: serde_json::json!({ "mode": "decode", "input": payload.trim() }),
        });
    }

    // URL encode
    if let Some(payload) = trimmed.strip_prefix("url encode ") {
        return Some(InstantAnswer::Utility {
            tool: "urlencode".to_string(),
            title: "URL Encoded".to_string(),
            value: url_encode(payload),
            detail: format!("Input: {payload}"),
            params: serde_json::json!({ "input": payload }),
        });
    }

    None
}

// ---------------------------------------------------------------------------
// Intent detectors for live instant answers & inline verticals
// ---------------------------------------------------------------------------

fn is_bare_weather_query(raw: &str) -> bool {
    let lower = raw
        .trim()
        .to_ascii_lowercase()
        .trim_end_matches('?')
        .trim()
        .to_string();
    matches!(lower.as_str(), "weather" | "forecast" | "local weather" | "weather today")
}

pub fn detect_local_intent(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_end_matches(['?', '.', '!']).trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    let mut core: Option<String> = None;

    for phrase in [
        "closest to me",
        "close to me",
        "around here",
        "in my area",
        "around me",
        "near here",
        "near me",
        "nearby",
    ] {
        if let Some(pos) = lower.find(phrase) {
            let before_ok = pos == 0 || !lower.as_bytes()[pos - 1].is_ascii_alphanumeric();
            let after_idx = pos + phrase.len();
            let after_ok =
                after_idx == lower.len() || !lower.as_bytes()[after_idx].is_ascii_alphanumeric();
            if before_ok && after_ok {
                let left = trimmed[..pos].trim();
                let right = trimmed[after_idx..].trim();
                let combined = format!("{left} {right}");
                core = Some(combined.split_whitespace().collect::<Vec<_>>().join(" "));
                break;
            }
        }
    }

    if core.is_none() {
        for prefix in ["nearest ", "local "] {
            if let Some(rest) = lower.strip_prefix(prefix) {
                let idx = prefix.len();
                if !rest.trim().is_empty() {
                    core = Some(trimmed[idx..].trim().to_string());
                    break;
                }
            }
        }
    }

    let mut clean = core?;
    loop {
        let low = clean.to_ascii_lowercase();
        let mut stripped = false;
        for suf in [" in", " at", " for"] {
            if low.ends_with(suf) {
                clean.truncate(clean.len() - suf.len());
                clean = clean.trim().to_string();
                stripped = true;
                break;
            }
        }
        if !stripped {
            break;
        }
    }
    if clean.is_empty() {
        None
    } else {
        Some(clean)
    }
}

pub fn haversine_km(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    let r = 6371.0_f64;
    let dlat = (lat2 - lat1).to_radians();
    let dlon = (lon2 - lon1).to_radians();
    let a = (dlat / 2.0).sin().powi(2)
        + lat1.to_radians().cos() * lat2.to_radians().cos() * (dlon / 2.0).sin().powi(2);
    let c = 2.0 * a.sqrt().atan2((1.0 - a).max(0.0).sqrt());
    r * c
}

pub fn parse_nominatim_places_json(
    json_str: &str,
    user_lat: Option<f64>,
    user_lon: Option<f64>,
) -> Vec<PlaceItem> {
    let Ok(val) = serde_json::from_str::<serde_json::Value>(json_str) else {
        return Vec::new();
    };
    let Some(arr) = val.as_array() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for it in arr {
        let lat = it
            .get("lat")
            .and_then(|v| v.as_str().and_then(|s| s.parse::<f64>().ok()).or_else(|| v.as_f64()));
        let lon = it
            .get("lon")
            .and_then(|v| v.as_str().and_then(|s| s.parse::<f64>().ok()).or_else(|| v.as_f64()));
        let (Some(lat), Some(lon)) = (lat, lon) else {
            continue;
        };
        let display = it
            .get("display_name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim();
        let name = it
            .get("name")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| display.split(',').next().map(str::trim).filter(|s| !s.is_empty()))
            .unwrap_or("")
            .to_string();
        if name.is_empty() {
            continue;
        }
        let raw_cat = it
            .get("type")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty() && *s != "yes")
            .or_else(|| it.get("category").and_then(|v| v.as_str()))
            .unwrap_or("place");
        let category = raw_cat.replace('_', " ");

        let address = if let Some(addr) = it.get("address").and_then(|v| v.as_object()) {
            let mut parts: Vec<String> = Vec::new();
            let street = match (
                addr.get("house_number").and_then(|v| v.as_str()),
                addr.get("road").and_then(|v| v.as_str()),
            ) {
                (Some(num), Some(rd)) => Some(format!("{num} {rd}")),
                (None, Some(rd)) => Some(rd.to_string()),
                _ => None,
            };
            if let Some(st) = street {
                parts.push(st);
            }
            for k in ["suburb", "neighbourhood", "city_district", "city", "town", "village"] {
                if let Some(v) = addr.get(k).and_then(|x| x.as_str()).map(str::trim).filter(|s| !s.is_empty())
                    && !parts.iter().any(|p| p.eq_ignore_ascii_case(v))
                {
                    parts.push(v.to_string());
                    if parts.len() >= 3 {
                        break;
                    }
                }
            }
            if parts.is_empty() {
                display.split(',').take(3).map(str::trim).collect::<Vec<_>>().join(", ")
            } else {
                parts.join(", ")
            }
        } else {
            display.split(',').take(3).map(str::trim).collect::<Vec<_>>().join(", ")
        };

        let distance_km = match (user_lat, user_lon) {
            (Some(ulat), Some(ulon)) => {
                let d = haversine_km(ulat, ulon, lat, lon);
                Some((d * 10.0).round() / 10.0)
            }
            _ => None,
        };
        let osm_url = format!("https://www.openstreetmap.org/?mlat={lat:.6}&mlon={lon:.6}#map=16/{lat:.6}/{lon:.6}");
        let maps_q = if address.is_empty() {
            name.clone()
        } else {
            format!("{name}, {address}")
        };
        let maps_url = format!("https://www.google.com/maps/search/?api=1&query={}", url_encode(&maps_q));
        out.push(PlaceItem {
            name,
            category,
            address,
            distance_km,
            lat,
            lon,
            osm_url,
            maps_url,
        });
    }
    if user_lat.is_some() && user_lon.is_some() {
        out.sort_by(|a, b| {
            a.distance_km
                .unwrap_or(f64::MAX)
                .partial_cmp(&b.distance_km.unwrap_or(f64::MAX))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
    }
    out.truncate(5);
    out
}

fn detect_weather_city(raw: &str, default_city: &str) -> Option<String> {
    let lower = raw
        .trim()
        .to_ascii_lowercase()
        .trim_end_matches('?')
        .trim()
        .to_string();
    if matches!(lower.as_str(), "weather" | "forecast" | "local weather" | "weather today") {
        let city = default_city.trim();
        return if city.is_empty() {
            Some("Auckland".to_string())
        } else {
            Some(city.to_string())
        };
    }
    for prefix in ["weather in ", "weather for ", "forecast in ", "forecast for ", "temperature in ", "temp in "] {
        if let Some(c) = lower.strip_prefix(prefix) {
            let city = c.trim();
            if !city.is_empty() && city.len() <= 60 {
                return Some(city.to_string());
            }
        }
    }
    if let Some(c) = lower.strip_suffix(" weather").or_else(|| lower.strip_suffix(" forecast")) {
        let city = c.trim();
        if !city.is_empty() && city.split_whitespace().count() <= 3 && !city.contains("how") {
            return Some(city.to_string());
        }
    }
    None
}

const CURRENCY_CODES: &[&str] = &[
    "USD", "EUR", "GBP", "NZD", "AUD", "CAD", "JPY", "CNY", "CHF", "SEK", "NOK", "DKK",
    "HKD", "SGD", "KRW", "INR", "BRL", "MXN", "ZAR", "TRY", "PLN", "THB", "MYR", "IDR",
    "PHP", "CZK", "HUF", "ILS", "RON", "ISK", "BGN",
];

fn normalize_currency(raw: &str) -> Option<&'static str> {
    let key = raw.trim().to_ascii_uppercase();
    match key.as_str() {
        "$" | "DOLLAR" | "DOLLARS" => return Some("USD"),
        "€" | "EURO" | "EUROS" => return Some("EUR"),
        "£" | "POUND" | "POUNDS" => return Some("GBP"),
        "¥" | "YEN" => return Some("JPY"),
        _ => {}
    }
    CURRENCY_CODES.iter().copied().find(|c| *c == key)
}

fn default_region_currency(locale: &UserLocale) -> &'static str {
    match locale.region.as_deref() {
        Some("NZ") => "NZD",
        Some("AU") => "AUD",
        Some("GB") => "GBP",
        Some("CA") => "CAD",
        Some("JP") => "JPY",
        Some("DE") | Some("FR") | Some("ES") | Some("IT") | Some("NL") | Some("IE") | Some("PT") => "EUR",
        _ => "USD",
    }
}

fn detect_currency_query(raw: &str, locale: &UserLocale) -> Option<(f64, &'static str, &'static str)> {
    let lower = raw.trim().to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "currency converter"
            | "currency"
            | "exchange rate"
            | "exchange rates"
            | "forex"
            | "forex converter"
            | "money converter"
            | "convert currency"
    ) {
        let local_code = default_region_currency(locale);
        let target = if local_code == "USD" { "EUR" } else { "USD" };
        return Some((1.0, local_code, target));
    }
    let (lhs, rhs) = lower
        .split_once(" to ")
        .or_else(|| lower.split_once(" in "))?;
    let lhs = lhs.trim();
    let rhs = rhs.trim();
    let mut split = 0;
    for (idx, c) in lhs.char_indices() {
        if c.is_ascii_digit() || c == '.' || c == ',' {
            split = idx + c.len_utf8();
        } else {
            break;
        }
    }
    let (amt, from_raw) = if split > 0 {
        let a = lhs[..split].replace(',', "").parse::<f64>().ok()?;
        (a, lhs[split..].trim())
    } else {
        (1.0, lhs)
    };
    let from_c = normalize_currency(from_raw)?;
    let to_c = normalize_currency(rhs)?;
    if from_c == to_c || !amt.is_finite() || amt < 0.0 {
        return None;
    }
    Some((amt, from_c, to_c))
}

fn detect_dictionary_word(raw: &str) -> Option<String> {
    let lower = raw
        .trim()
        .to_ascii_lowercase()
        .trim_end_matches('?')
        .trim()
        .to_string();
    let candidate = lower
        .strip_prefix("define ")
        .or_else(|| lower.strip_prefix("definition of "))
        .or_else(|| lower.strip_prefix("meaning of "))
        .or_else(|| lower.strip_suffix(" definition"))
        .or_else(|| lower.strip_suffix(" meaning"))
        .map(str::trim)?;
    if candidate.is_empty()
        || candidate.contains(' ')
        || candidate.len() > 40
        || !candidate.chars().all(|c| c.is_ascii_alphabetic() || c == '-')
    {
        return None;
    }
    Some(candidate.to_string())
}

fn has_news_intent(q: &str) -> bool {
    let l = q.to_ascii_lowercase();
    ["news", "latest", "today", "breaking", "update", "announcement", "headline", "2026", "2027"]
        .iter()
        .any(|k| l.contains(k))
}

fn has_video_intent(q: &str) -> bool {
    let l = q.to_ascii_lowercase();
    ["tutorial", "video", "youtube", "review", "trailer", "gameplay", "how to", "walkthrough", "song", "music", "podcast", "guide"]
        .iter()
        .any(|k| l.contains(k))
}

fn has_image_intent(q: &str) -> bool {
    let l = q.to_ascii_lowercase();
    ["wallpaper", "photo", "image", "picture", "logo", "icon", "diagram", "map", "art", "drawing", "meme", "aesthetic"]
        .iter()
        .any(|k| l.contains(k))
}

fn has_code_intent(q: &str) -> bool {
    let l = q.to_ascii_lowercase();
    [
        "rust", "python", "javascript", "typescript", "golang", "c++", "java", "kotlin",
        "cargo", "npm", "pip", "github", "api", "error", "exception", "regex", "sql",
        "docker", "kubernetes", "git ", "async", "linux", "bash", "powershell", "css", "html",
        "react", "vue", "serde", "tokio", "axum",
    ]
    .iter()
    .any(|k| l.contains(k))
}

fn is_question_query(q: &str) -> bool {
    let l = q.trim().to_ascii_lowercase();
    ["what is", "what are", "who is", "who was", "how to", "how does", "why is", "why do", "when was", "when did", "where is"]
        .iter()
        .any(|p| l.starts_with(p))
}

// ---------------------------------------------------------------------------
// HTML / XML / URL helpers
// ---------------------------------------------------------------------------

pub fn url_encode(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

pub fn normalize_domain(raw: &str) -> String {
    let t = raw.trim().to_ascii_lowercase();
    let without = t
        .strip_prefix("https://")
        .or_else(|| t.strip_prefix("http://"))
        .unwrap_or(&t);
    let host = without
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .split(':')
        .next()
        .unwrap_or("")
        .trim_end_matches('.');
    host.strip_prefix("www.").unwrap_or(host).to_string()
}

pub fn domain_from_url(raw: &str) -> String {
    url::Url::parse(raw)
        .ok()
        .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
        .map(|h| h.strip_prefix("www.").unwrap_or(&h).to_string())
        .unwrap_or_default()
}

pub fn display_breadcrumb(raw: &str) -> String {
    let Ok(u) = url::Url::parse(raw) else {
        return raw.to_string();
    };
    let host = u.host_str().unwrap_or("").trim_start_matches("www.");
    let segs: Vec<&str> = u
        .path()
        .split('/')
        .filter(|s| !s.is_empty())
        .take(3)
        .collect();
    if segs.is_empty() {
        host.to_string()
    } else {
        format!("{host} › {}", segs.join(" › "))
    }
}

pub fn strip_tracking_params(raw: &str) -> String {
    let Ok(mut u) = url::Url::parse(raw) else {
        return raw.to_string();
    };
    if !matches!(u.scheme(), "http" | "https") {
        return raw.to_string();
    }
    let pairs: Vec<(String, String)> = u
        .query_pairs()
        .filter(|(k, _)| {
            let kl = k.to_ascii_lowercase();
            !(kl.starts_with("utm_")
                || matches!(
                    kl.as_str(),
                    "fbclid" | "gclid" | "dclid" | "msclkid" | "mc_cid" | "mc_eid" | "ref_src" | "igshid" | "si"
                ))
        })
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    if pairs.is_empty() {
        u.set_query(None);
    } else {
        let mut ser = url::form_urlencoded::Serializer::new(String::new());
        for (k, v) in pairs {
            ser.append_pair(&k, &v);
        }
        u.set_query(Some(&ser.finish()));
    }
    u.to_string()
}

pub fn canonical_dedup_key(raw: &str) -> String {
    let cleaned = strip_tracking_params(raw);
    let Ok(u) = url::Url::parse(&cleaned) else {
        return cleaned.to_ascii_lowercase();
    };
    let host = u
        .host_str()
        .unwrap_or("")
        .to_ascii_lowercase()
        .strip_prefix("www.")
        .unwrap_or_else(|| u.host_str().unwrap_or(""))
        .to_string();
    let path = u.path().trim_end_matches('/').to_ascii_lowercase();
    match u.query() {
        Some(q) if !q.is_empty() => format!("{host}{path}?{q}"),
        _ => format!("{host}{path}"),
    }
}

fn is_safe_http_url(u: &str) -> bool {
    let t = u.trim();
    t.starts_with("https://") || t.starts_with("http://")
}

pub fn unwrap_bing_url(href: &str) -> Option<String> {
    let decoded = decode_html_entities(href);
    let abs = if decoded.starts_with("//") {
        format!("https:{decoded}")
    } else {
        decoded
    };
    if let Ok(u) = url::Url::parse(&abs) {
        if u.host_str().is_some_and(|h| h.ends_with("bing.com"))
            && u.path().starts_with("/ck/a")
        {
            for (k, v) in u.query_pairs() {
                if k == "u" {
                    let raw_b64 = v.strip_prefix("a1").unwrap_or(&v);
                    let trimmed = raw_b64.trim_end_matches('=');
                    if let Ok(bytes) = B64_URL_NOPAD.decode(trimmed.as_bytes())
                        && let Ok(target) = String::from_utf8(bytes)
                        && is_safe_http_url(&target)
                    {
                        return Some(strip_tracking_params(&target));
                    }
                }
            }
            return None;
        }
        if is_safe_http_url(&abs) {
            return Some(strip_tracking_params(&abs));
        }
    }
    None
}

pub fn unwrap_ddg_url(href: &str) -> Option<String> {
    let decoded = decode_html_entities(href);
    let abs = if decoded.starts_with("//") {
        format!("https:{decoded}")
    } else {
        decoded
    };
    if let Ok(u) = url::Url::parse(&abs) {
        if u.host_str().is_some_and(|h| h.ends_with("duckduckgo.com")) {
            if u.path().starts_with("/y.js") || u.query().is_some_and(|q| q.contains("ad_domain=")) {
                return None;
            }
            for (k, v) in u.query_pairs() {
                if k == "uddg" && is_safe_http_url(&v) {
                    return Some(strip_tracking_params(&v));
                }
            }
            return None;
        }
        if is_safe_http_url(&abs) {
            return Some(strip_tracking_params(&abs));
        }
    }
    None
}

pub fn unwrap_bing_news_url(href: &str) -> String {
    let decoded = decode_html_entities(href);
    if let Ok(u) = url::Url::parse(&decoded)
        && u.host_str().is_some_and(|h| h.ends_with("bing.com"))
    {
        for (k, v) in u.query_pairs() {
            if k == "url" && is_safe_http_url(&v) {
                return strip_tracking_params(&v);
            }
        }
    }
    strip_tracking_params(&decoded)
}

pub fn decode_html_entities(input: &str) -> String {
    if !input.contains('&') {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        rest = &rest[amp..];
        let Some(semi) = rest[1..].find(';').map(|i| i + 1) else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        if semi > 12 {
            out.push('&');
            rest = &rest[1..];
            continue;
        }
        let ent = &rest[1..semi];
        let decoded = match ent {
            "amp" => Some("&".to_string()),
            "lt" => Some("<".to_string()),
            "gt" => Some(">".to_string()),
            "quot" => Some("\"".to_string()),
            "apos" => Some("'".to_string()),
            "nbsp" => Some(" ".to_string()),
            "mdash" => Some("—".to_string()),
            "ndash" => Some("–".to_string()),
            "hellip" => Some("…".to_string()),
            "rsaquo" => Some("›".to_string()),
            "lsaquo" => Some("‹".to_string()),
            "middot" => Some("·".to_string()),
            "bull" => Some("•".to_string()),
            "copy" => Some("©".to_string()),
            "reg" => Some("®".to_string()),
            "rsquo" => Some("’".to_string()),
            "lsquo" => Some("‘".to_string()),
            "rdquo" => Some("”".to_string()),
            "ldquo" => Some("“".to_string()),
            _ if ent.starts_with("#x") || ent.starts_with("#X") => u32::from_str_radix(&ent[2..], 16)
                .ok()
                .and_then(char::from_u32)
                .map(|c| c.to_string()),
            _ if ent.starts_with('#') => ent[1..]
                .parse::<u32>()
                .ok()
                .and_then(char::from_u32)
                .map(|c| c.to_string()),
            _ => None,
        };
        if let Some(ch) = decoded {
            out.push_str(&ch);
            rest = &rest[semi + 1..];
        } else {
            out.push('&');
            rest = &rest[1..];
        }
    }
    out.push_str(rest);
    out
}

pub fn strip_html_tags(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_tag = false;
    let mut skip_script_style = false;
    let mut i = 0;
    let bytes = input.as_bytes();
    while i < bytes.len() {
        if bytes[i] == b'<' {
            let tail = &input[i..];
            let tl = tail.get(..10).unwrap_or(tail).to_ascii_lowercase();
            if tl.starts_with("<script") || tl.starts_with("<style") {
                skip_script_style = true;
            } else if tl.starts_with("</script") || tl.starts_with("</style") {
                skip_script_style = false;
            }
            in_tag = true;
            i += 1;
            continue;
        }
        if in_tag {
            if bytes[i] == b'>' {
                in_tag = false;
                if !out.ends_with(' ') && !out.is_empty() {
                    out.push(' ');
                }
            }
            i += 1;
            continue;
        }
        if skip_script_style {
            i += 1;
            continue;
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    decode_html_entities(&out)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn extract_attr<'a>(tag: &'a str, attr: &str) -> Option<&'a str> {
    let needle = format!("{attr}=\"");
    if let Some(idx) = tag.find(&needle) {
        let rest = &tag[idx + needle.len()..];
        let end = rest.find('"')?;
        return Some(&rest[..end]);
    }
    let needle_sq = format!("{attr}='");
    if let Some(idx) = tag.find(&needle_sq) {
        let rest = &tag[idx + needle_sq.len()..];
        let end = rest.find('\'')?;
        return Some(&rest[..end]);
    }
    None
}

fn extract_xml_tag(block: &str, tag: &str) -> Option<String> {
    let open_prefix = format!("<{tag}");
    let start_idx = block.find(&open_prefix)?;
    let after_open = &block[start_idx..];
    let gt = after_open.find('>')?;
    let content_start = &after_open[gt + 1..];
    let close = format!("</{tag}>");
    let end = content_start.find(&close)?;
    let inner = content_start[..end].trim();
    let cleaned = inner
        .strip_prefix("<![CDATA[")
        .and_then(|s| s.strip_suffix("]]>"))
        .unwrap_or(inner);
    Some(decode_html_entities(cleaned))
}

// ---------------------------------------------------------------------------
// HTML / XML / JSON Provider Parsers (also unit-tested offline)
// ---------------------------------------------------------------------------

pub fn parse_bing_web_html(html: &str) -> (Vec<WebResult>, Option<String>, Vec<String>) {
    let mut results = Vec::new();
    let mut cursor = html;
    while let Some(pos) = cursor.find("<li class=\"b_algo\"") {
        let block_start = &cursor[pos..];
        let block_end = block_start[1..]
            .find("<li class=\"b_algo\"")
            .map(|i| i + 1)
            .or_else(|| block_start.find("</ol>"))
            .unwrap_or(block_start.len().min(6000));
        let block = &block_start[..block_end.min(8000)];
        cursor = &block_start[block_end.min(block_start.len()).max(1)..];

        let Some(h2_pos) = block.find("<h2") else {
            continue;
        };
        let h2_open = &block[h2_pos..];
        let Some(h2_gt) = h2_open.find('>') else {
            continue;
        };
        let h2_tail = &h2_open[h2_gt + 1..];
        let Some(h2_end) = h2_tail.find("</h2>") else {
            continue;
        };
        let h2 = &h2_tail[..h2_end];
        let Some(a_pos) = h2.find("<a ") else {
            continue;
        };
        let a_tail = &h2[a_pos..];
        let Some(a_gt) = a_tail.find('>') else {
            continue;
        };
        let a_tag = &a_tail[..a_gt];
        let Some(raw_href) = extract_attr(a_tag, "href") else {
            continue;
        };
        let Some(url) = unwrap_bing_url(raw_href) else {
            continue;
        };
        let title_inner = a_tail[a_gt + 1..].split("</a>").next().unwrap_or("");
        let title = strip_html_tags(title_inner);
        if title.is_empty() {
            continue;
        }

        let domain = domain_from_url(&url);
        let site_name = block
            .find("class=\"tptt\"")
            .and_then(|i| {
                let s = &block[i..];
                let gt = s.find('>')?;
                let end = s[gt + 1..].find("</div>")?;
                let name = strip_html_tags(&s[gt + 1..gt + 1 + end]);
                if name.is_empty() { None } else { Some(name) }
            })
            .unwrap_or_else(|| domain.clone());

        let mut snippet = String::new();
        for marker in ["<p class=\"b_lineclamp", "class=\"b_caption\"", "class=\"b_paractl\""] {
            if let Some(mpos) = block.find(marker) {
                let seg = &block[mpos..];
                if let Some(p_start) = seg.find('>') {
                    let body = &seg[p_start + 1..];
                    let end = body
                        .find("</p>")
                        .or_else(|| body.find("</div>"))
                        .unwrap_or(body.len().min(600));
                    let s = strip_html_tags(&body[..end]);
                    if s.len() > snippet.len() {
                        snippet = s;
                    }
                }
            }
        }

        let date = block.find("class=\"news_dt\"").and_then(|i| {
            let seg = &block[i..];
            let gt = seg.find('>')?;
            let end = seg[gt + 1..].find("</span>")?;
            let d = strip_html_tags(&seg[gt + 1..gt + 1 + end]);
            if d.is_empty() { None } else { Some(d) }
        });

        // Parse deep sitelinks if present.
        let mut sitelinks = Vec::new();
        if let Some(sl_pos) = block.find("class=\"b_deeplinks_block_container\"").or_else(|| block.find("class=\"b_vlist2col b_deep\"")) {
            let mut sl_cur = &block[sl_pos..];
            while let Some(ap) = sl_cur.find("<a ") {
                if sitelinks.len() >= 4 {
                    break;
                }
                let at = &sl_cur[ap..];
                let Some(gt) = at.find('>') else { break };
                let end = at[gt + 1..].find("</a>").unwrap_or(0);
                if let Some(shref) = extract_attr(&at[..gt], "href")
                    && let Some(surl) = unwrap_bing_url(shref)
                {
                    let stitle = strip_html_tags(&at[gt + 1..gt + 1 + end]);
                    if !stitle.is_empty() && stitle.len() <= 36 {
                        sitelinks.push(Sitelink { title: stitle, url: surl });
                    }
                }
                sl_cur = &at[(gt + 1 + end).min(at.len())..];
            }
        }

        let filetype = url
            .split(['?', '#'])
            .next()
            .and_then(|p| p.rsplit('.').next())
            .filter(|ext| matches!(ext.to_ascii_lowercase().as_str(), "pdf" | "doc" | "docx" | "ppt" | "pptx" | "xls" | "xlsx"))
            .map(|e| e.to_ascii_uppercase());

        results.push(WebResult {
            title,
            display_url: display_breadcrumb(&url),
            site_name,
            domain,
            url,
            snippet,
            date,
            sources: vec!["Bing".to_string()],
            score: 0.0,
            sitelinks,
            boosted: false,
            filetype,
        });
    }

    // Spelling suggestion ("Did you mean...").
    let did_you_mean = html.find("id=\"sp_requery\"").and_then(|i| {
        let seg = &html[i..];
        let a_pos = seg.find("<a ")?;
        let gt = seg[a_pos..].find('>')?;
        let end = seg[a_pos + gt + 1..].find("</a>")?;
        let sug = strip_html_tags(&seg[a_pos + gt + 1..a_pos + gt + 1 + end]);
        if sug.is_empty() { None } else { Some(sug) }
    });

    // Related searches (`b_rs`).
    let mut related = Vec::new();
    if let Some(rs_pos) = html.find("class=\"b_rs\"") {
        let seg = &html[rs_pos..html.len().min(rs_pos + 12_000)];
        let end_ul = seg.find("</ul>").unwrap_or(seg.len());
        let mut rcur = &seg[..end_ul];
        while let Some(ap) = rcur.find("<a ") {
            if related.len() >= 8 {
                break;
            }
            let at = &rcur[ap..];
            let Some(gt) = at.find('>') else { break };
            let Some(end) = at[gt + 1..].find("</a>") else { break };
            let text = strip_html_tags(&at[gt + 1..gt + 1 + end]);
            if text.len() >= 2 && text.len() <= 70 && !related.iter().any(|r| r == &text) {
                related.push(text);
            }
            rcur = &at[gt + 1 + end + 4..];
        }
    }

    (results, did_you_mean, related)
}

pub fn parse_ddg_html(html: &str) -> Vec<WebResult> {
    let mut results = Vec::new();
    let mut cursor = html;
    while let Some(pos) = cursor.find("class=\"result results_links") {
        let block_start = &cursor[pos..];
        let header = &block_start[..block_start.len().min(120)];
        let next_pos = block_start[20..]
            .find("class=\"result results_links")
            .map(|i| i + 20)
            .unwrap_or(block_start.len().min(4500));
        let block = &block_start[..next_pos];
        cursor = &block_start[next_pos..];

        // Strictly skip sponsored ad blocks.
        if header.contains("result--ad") || block.contains("badge--ad") {
            continue;
        }
        let Some(a_pos) = block.find("class=\"result__a\"") else {
            continue;
        };
        let tag_start = block[..a_pos].rfind('<').unwrap_or(a_pos);
        let at = &block[tag_start..];
        let Some(gt) = at.find('>') else {
            continue;
        };
        let Some(href) = extract_attr(&at[..gt], "href") else {
            continue;
        };
        let Some(url) = unwrap_ddg_url(href) else {
            continue;
        };
        let title_end = at[gt + 1..].find("</a>").unwrap_or(0);
        let title = strip_html_tags(&at[gt + 1..gt + 1 + title_end]);
        if title.is_empty() {
            continue;
        }

        let snippet = block
            .find("class=\"result__snippet\"")
            .and_then(|sp| {
                let sseg = &block[sp..];
                let sgt = sseg.find('>')?;
                let send = sseg[sgt + 1..]
                    .find("</a>")
                    .or_else(|| sseg[sgt + 1..].find("</div>"))?;
                Some(strip_html_tags(&sseg[sgt + 1..sgt + 1 + send]))
            })
            .unwrap_or_default();

        let domain = domain_from_url(&url);
        let filetype = url
            .split(['?', '#'])
            .next()
            .and_then(|p| p.rsplit('.').next())
            .filter(|ext| matches!(ext.to_ascii_lowercase().as_str(), "pdf" | "doc" | "docx" | "ppt" | "pptx" | "xls" | "xlsx"))
            .map(|e| e.to_ascii_uppercase());

        results.push(WebResult {
            title,
            display_url: display_breadcrumb(&url),
            site_name: domain.clone(),
            domain,
            url,
            snippet,
            date: None,
            sources: vec!["DuckDuckGo".to_string()],
            score: 0.0,
            sitelinks: Vec::new(),
            boosted: false,
            filetype,
        });
    }
    results
}

pub fn parse_ddg_lite_html(html: &str) -> Vec<WebResult> {
    let find_cls = |s: &str, single: &str, dbl: &str| -> Option<usize> {
        match (s.find(single), s.find(dbl)) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    };
    let mut results = Vec::new();
    let mut cursor = html;
    while let Some(pos) = find_cls(cursor, "class='result-link'", "class=\"result-link\"") {
        let tag_start = cursor[..pos].rfind('<').unwrap_or(pos);
        let at = &cursor[tag_start..];
        let Some(gt) = at.find('>') else {
            cursor = &cursor[pos + 18..];
            continue;
        };
        let a_tag = &at[..gt];
        let Some(end_a) = at[gt + 1..].find("</a>") else {
            cursor = &at[gt + 1..];
            continue;
        };
        let after_a = &at[gt + 1 + end_a + 4..];
        let next_link_opt = find_cls(after_a, "class='result-link'", "class=\"result-link\"");
        let next_boundary = next_link_opt
            .map(|p| after_a[..p].rfind('<').unwrap_or(p))
            .unwrap_or(after_a.len().min(2000));
        let tail_seg = &after_a[..next_boundary];
        cursor = match next_link_opt {
            Some(_) => &after_a[next_boundary..],
            None => "",
        };

        let Some(href) = extract_attr(a_tag, "href") else {
            continue;
        };
        let Some(url) = unwrap_ddg_url(href) else {
            continue;
        };
        let title = strip_html_tags(&at[gt + 1..gt + 1 + end_a]);
        if title.is_empty() {
            continue;
        }
        let snippet = find_cls(tail_seg, "class='result-snippet'", "class=\"result-snippet\"")
            .and_then(|sp| {
                let sseg = &tail_seg[sp..];
                let sgt = sseg.find('>')?;
                let send = sseg[sgt + 1..].find("</td>")?;
                Some(strip_html_tags(&sseg[sgt + 1..sgt + 1 + send]))
            })
            .unwrap_or_default();

        let domain = domain_from_url(&url);
        let filetype = url
            .split(['?', '#'])
            .next()
            .and_then(|p| p.rsplit('.').next())
            .filter(|ext| matches!(ext.to_ascii_lowercase().as_str(), "pdf" | "doc" | "docx" | "ppt" | "pptx" | "xls" | "xlsx"))
            .map(|e| e.to_ascii_uppercase());

        results.push(WebResult {
            title,
            display_url: display_breadcrumb(&url),
            site_name: domain.clone(),
            domain,
            url,
            snippet,
            date: None,
            sources: vec!["DuckDuckGo".to_string()],
            score: 0.0,
            sitelinks: Vec::new(),
            boosted: false,
            filetype,
        });
    }
    results
}

pub fn parse_google_suggest_json(txt: &str) -> Vec<String> {
    let Ok(arr) = serde_json::from_str::<serde_json::Value>(txt) else {
        return Vec::new();
    };
    let Some(suggs) = arr.get(1).and_then(|x| x.as_array()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for s in suggs {
        if out.len() >= 10 {
            break;
        }
        if let Some(st) = s.as_str() {
            let trimmed = st.trim();
            if !trimmed.is_empty() && !out.iter().any(|e: &String| e.eq_ignore_ascii_case(trimmed)) {
                out.push(trimmed.to_string());
            }
        }
    }
    out
}

pub fn parse_google_cse_web_json(txt: &str) -> Vec<WebResult> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(txt) else {
        return Vec::new();
    };
    let Some(items) = v.get("items").and_then(|x| x.as_array()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for it in items {
        let Some(raw_link) = it.get("link").and_then(|x| x.as_str()) else {
            continue;
        };
        if !is_safe_http_url(raw_link) {
            continue;
        }
        let url = strip_tracking_params(raw_link);
        let title = it
            .get("title")
            .and_then(|x| x.as_str())
            .map(strip_html_tags)
            .unwrap_or_default();
        if title.is_empty() {
            continue;
        }
        let snippet = it
            .get("snippet")
            .and_then(|x| x.as_str())
            .map(strip_html_tags)
            .unwrap_or_default();
        let display_link = it
            .get("displayLink")
            .and_then(|x| x.as_str())
            .map(|s| s.trim_start_matches("www.").to_string())
            .filter(|s| !s.is_empty());
        let domain = domain_from_url(&url);
        let site_name = display_link.unwrap_or_else(|| domain.clone());
        let filetype = it
            .get("fileFormat")
            .and_then(|x| x.as_str())
            .and_then(|ff| ff.split('/').next())
            .map(|s| s.trim().to_ascii_uppercase())
            .filter(|s| !s.is_empty())
            .or_else(|| {
                url.split(['?', '#'])
                    .next()
                    .and_then(|p| p.rsplit('.').next())
                    .filter(|ext| matches!(ext.to_ascii_lowercase().as_str(), "pdf" | "doc" | "docx" | "ppt" | "pptx" | "xls" | "xlsx"))
                    .map(|e| e.to_ascii_uppercase())
            });

        out.push(WebResult {
            title,
            display_url: display_breadcrumb(&url),
            site_name,
            domain,
            url,
            snippet,
            date: None,
            sources: vec!["Google".to_string()],
            score: 0.0,
            sitelinks: Vec::new(),
            boosted: false,
            filetype,
        });
    }
    out
}

pub fn parse_google_cse_images_json(txt: &str) -> Vec<ImageResult> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(txt) else {
        return Vec::new();
    };
    let Some(items) = v.get("items").and_then(|x| x.as_array()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for it in items {
        let img = it.get("link").and_then(|x| x.as_str()).unwrap_or("");
        if !is_safe_http_url(img) {
            continue;
        }
        let thumb = it
            .pointer("/image/thumbnailLink")
            .and_then(|x| x.as_str())
            .filter(|s| is_safe_http_url(s))
            .unwrap_or(img);
        let page_url = it
            .pointer("/image/contextLink")
            .and_then(|x| x.as_str())
            .filter(|s| is_safe_http_url(s))
            .unwrap_or(img);
        let title = it
            .get("title")
            .and_then(|x| x.as_str())
            .map(strip_html_tags)
            .unwrap_or_default();
        let width = it.pointer("/image/width").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
        let height = it.pointer("/image/height").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
        out.push(ImageResult {
            title,
            image_url: img.to_string(),
            thumb_url: thumb.to_string(),
            page_url: page_url.to_string(),
            domain: domain_from_url(page_url),
            width,
            height,
            source: "Google".to_string(),
        });
    }
    out
}

pub fn parse_searxng_web_json(txt: &str) -> Vec<WebResult> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(txt) else {
        return Vec::new();
    };
    let Some(results) = v.get("results").and_then(|x| x.as_array()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for it in results {
        let Some(raw_url) = it.get("url").and_then(|x| x.as_str()) else {
            continue;
        };
        if !is_safe_http_url(raw_url) {
            continue;
        }
        let url = strip_tracking_params(raw_url);
        let title = it
            .get("title")
            .and_then(|x| x.as_str())
            .map(strip_html_tags)
            .unwrap_or_default();
        if title.is_empty() {
            continue;
        }
        let snippet = it
            .get("content")
            .and_then(|x| x.as_str())
            .map(strip_html_tags)
            .unwrap_or_default();
        let date = it
            .get("publishedDate")
            .and_then(|x| x.as_str())
            .map(|s| s.trim().chars().take(10).collect::<String>())
            .filter(|s| !s.is_empty());
        let domain = domain_from_url(&url);
        let filetype = url
            .split(['?', '#'])
            .next()
            .and_then(|p| p.rsplit('.').next())
            .filter(|ext| matches!(ext.to_ascii_lowercase().as_str(), "pdf" | "doc" | "docx" | "ppt" | "pptx" | "xls" | "xlsx"))
            .map(|e| e.to_ascii_uppercase());

        out.push(WebResult {
            title,
            display_url: display_breadcrumb(&url),
            site_name: domain.clone(),
            domain,
            url,
            snippet,
            date,
            sources: vec!["SearXNG".to_string()],
            score: 0.0,
            sitelinks: Vec::new(),
            boosted: false,
            filetype,
        });
    }
    out
}

pub fn parse_bing_images_html(html: &str) -> Vec<ImageResult> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut cursor = html;
    while let Some(pos) = cursor.find("class=\"iusc\"") {
        let seg = &cursor[pos..cursor.len().min(pos + 3500)];
        let gt = seg.find('>').unwrap_or(seg.len());
        let tag = &seg[..gt];
        cursor = &cursor[pos + gt.max(10)..];

        let Some(raw_m) = extract_attr(tag, "m") else {
            continue;
        };
        let json_str = decode_html_entities(raw_m);
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&json_str) else {
            continue;
        };
        let murl = v.get("murl").and_then(|x| x.as_str()).unwrap_or("");
        let turl = v.get("turl").and_then(|x| x.as_str()).unwrap_or(murl);
        let purl = v.get("purl").and_then(|x| x.as_str()).unwrap_or(murl);
        if !is_safe_http_url(murl) || !seen.insert(murl.to_string()) {
            continue;
        }
        let title = v
            .get("t")
            .or_else(|| v.get("desc"))
            .and_then(|x| x.as_str())
            .map(strip_html_tags)
            .unwrap_or_default();
        out.push(ImageResult {
            title,
            image_url: murl.to_string(),
            thumb_url: if is_safe_http_url(turl) { turl.to_string() } else { murl.to_string() },
            page_url: if is_safe_http_url(purl) { purl.to_string() } else { murl.to_string() },
            domain: domain_from_url(purl),
            width: 0,
            height: 0,
            source: "Bing".to_string(),
        });
        if out.len() >= 36 {
            break;
        }
    }
    out
}

pub fn parse_youtube_videos_html(html: &str) -> Vec<VideoResult> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut cursor = html;
    let needle = "\"videoRenderer\":{";
    while let Some(pos) = cursor.find(needle) {
        let obj_start = pos + "\"videoRenderer\":".len();
        let slice = &cursor[obj_start..];
        let Some(end_brace) = find_matching_brace(&slice[..slice.len().min(120_000)]) else {
            cursor = &cursor[obj_start + 1..];
            continue;
        };
        let json_slice = &slice[..=end_brace];
        cursor = &slice[end_brace + 1..];

        let Ok(v) = serde_json::from_str::<serde_json::Value>(json_slice) else {
            continue;
        };
        let Some(vid) = v.get("videoId").and_then(|x| x.as_str()) else {
            continue;
        };
        if vid.len() != 11 || !seen.insert(vid.to_string()) {
            continue;
        }
        let title = v
            .pointer("/title/runs/0/text")
            .or_else(|| v.pointer("/title/simpleText"))
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string();
        if title.is_empty() {
            continue;
        }
        let channel = v
            .pointer("/longBylineText/runs/0/text")
            .or_else(|| v.pointer("/ownerText/runs/0/text"))
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string();
        let duration = v
            .pointer("/lengthText/simpleText")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string();
        let views = v
            .pointer("/shortViewCountText/simpleText")
            .or_else(|| v.pointer("/viewCountText/simpleText"))
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string();
        let published = v
            .pointer("/publishedTimeText/simpleText")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string();
        let thumb_url = format!("https://i.ytimg.com/vi/{vid}/hqdefault.jpg");

        out.push(VideoResult {
            title,
            url: format!("https://www.youtube.com/watch?v={vid}"),
            thumb_url,
            channel,
            duration,
            views,
            published,
            platform: "YouTube".to_string(),
            youtube_id: Some(vid.to_string()),
        });
        if out.len() >= 20 {
            break;
        }
    }
    out
}

fn find_matching_brace(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    if bytes.first() != Some(&b'{') {
        return None;
    }
    let mut depth = 0i32;
    let mut in_str = false;
    let mut esc = false;
    for (i, &b) in bytes.iter().enumerate() {
        if in_str {
            if esc {
                esc = false;
            } else if b == b'\\' {
                esc = true;
            } else if b == b'"' {
                in_str = false;
            }
            continue;
        }
        match b {
            b'"' => in_str = true,
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

pub fn parse_bing_videos_html(html: &str) -> Vec<VideoResult> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut cursor = html;
    // Prefer rich `vrhm` metadata (has exact title `vt`, duration `du`, thumbnail, channel).
    while let Some(pos) = cursor.find("vrhm=\"") {
        let after = &cursor[pos + 6..];
        let Some(end_q) = after.find('"') else { break };
        let raw_json = decode_html_entities(&after[..end_q]);
        cursor = &after[end_q + 1..];
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw_json) else {
            continue;
        };
        let url = v
            .get("pgurl")
            .or_else(|| v.get("murl"))
            .and_then(|x| x.as_str())
            .unwrap_or("");
        if !is_safe_http_url(url) || !seen.insert(url.to_string()) {
            continue;
        }
        let youtube_id = extract_youtube_id(url);
        let thumb_url = youtube_id
            .as_deref()
            .map(|id| format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg"))
            .or_else(|| v.get("smturl").and_then(|x| x.as_str()).filter(|s| is_safe_http_url(s)).map(str::to_string))
            .unwrap_or_default();
        let domain = domain_from_url(url);
        let platform = if youtube_id.is_some() {
            "YouTube".to_string()
        } else {
            domain.clone()
        };
        let title = v
            .get("vt")
            .and_then(|x| x.as_str())
            .map(strip_html_tags)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| domain.clone());
        let duration = v
            .get("du")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string();
        let channel = v
            .pointer("/capt/crtnamemore")
            .and_then(|x| x.as_str())
            .map(|s| s.strip_prefix("More ").unwrap_or(s).strip_suffix(" videos").unwrap_or(s).trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| domain.clone());
        out.push(VideoResult {
            title,
            url: url.to_string(),
            thumb_url,
            channel,
            duration,
            views: String::new(),
            published: String::new(),
            platform,
            youtube_id,
        });
        if out.len() >= 18 {
            break;
        }
    }
    if !out.is_empty() {
        return out;
    }
    // Fallback to `mmeta` if `vrhm` markup changes.
    cursor = html;
    while let Some(pos) = cursor.find("mmeta=\"") {
        let after = &cursor[pos + 7..];
        let Some(end_q) = after.find('"') else { break };
        let raw_json = decode_html_entities(&after[..end_q]);
        cursor = &after[end_q + 1..];
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw_json) else {
            continue;
        };
        let url = v
            .get("pgurl")
            .or_else(|| v.get("murl"))
            .and_then(|x| x.as_str())
            .unwrap_or("");
        if !is_safe_http_url(url) || !seen.insert(url.to_string()) {
            continue;
        }
        let thumb_url = v
            .get("turl")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string();
        let youtube_id = extract_youtube_id(url);
        let domain = domain_from_url(url);
        let platform = if youtube_id.is_some() {
            "YouTube".to_string()
        } else {
            domain.clone()
        };
        out.push(VideoResult {
            title: domain.clone(),
            url: url.to_string(),
            thumb_url,
            channel: domain,
            duration: String::new(),
            views: String::new(),
            published: String::new(),
            platform,
            youtube_id,
        });
        if out.len() >= 12 {
            break;
        }
    }
    out
}

fn extract_youtube_id(u: &str) -> Option<String> {
    let parsed = url::Url::parse(u).ok()?;
    let host = parsed.host_str()?.to_ascii_lowercase();
    if host.contains("youtube.com") {
        for (k, v) in parsed.query_pairs() {
            if k == "v" && v.len() == 11 {
                return Some(v.into_owned());
            }
        }
    } else if host == "youtu.be" {
        let seg = parsed.path().trim_matches('/');
        if seg.len() == 11 {
            return Some(seg.to_string());
        }
    }
    None
}

pub fn parse_news_rss(xml: &str, is_bing: bool) -> Vec<NewsResult> {
    let mut out = Vec::new();
    let mut cursor = xml;
    while let Some(pos) = cursor.find("<item>") {
        let seg = &cursor[pos + 6..];
        let Some(end) = seg.find("</item>") else { break };
        let item = &seg[..end];
        cursor = &seg[end + 7..];

        let Some(raw_title) = extract_xml_tag(item, "title") else {
            continue;
        };
        let title = strip_html_tags(&raw_title);
        if title.is_empty() {
            continue;
        }
        let Some(raw_link) = extract_xml_tag(item, "link") else {
            continue;
        };
        let url = if is_bing {
            unwrap_bing_news_url(&raw_link)
        } else {
            strip_tracking_params(&raw_link)
        };
        if !is_safe_http_url(&url) {
            continue;
        }
        let source = extract_xml_tag(item, "News:Source")
            .or_else(|| extract_xml_tag(item, "source"))
            .map(|s| strip_html_tags(&s))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| domain_from_url(&url));
        let snippet = extract_xml_tag(item, "description")
            .map(|s| strip_html_tags(&s))
            .unwrap_or_default();
        let published = extract_xml_tag(item, "pubDate").unwrap_or_default();
        let image_url = extract_xml_tag(item, "News:Image").and_then(|u| {
            let clean = u.replace("http://www.bing.com/th?", "https://www.bing.com/th?");
            if is_safe_http_url(&clean) {
                Some(clean)
            } else {
                None
            }
        });
        let domain = domain_from_url(&url);

        out.push(NewsResult {
            title,
            url,
            source,
            published,
            snippet,
            image_url,
            domain,
        });
        if out.len() >= 20 {
            break;
        }
    }
    out
}

fn title_tokens(s: &str) -> HashSet<String> {
    s.to_ascii_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| w.len() >= 3)
        .map(|w| w.to_string())
        .collect()
}

fn jaccard_similarity(a: &HashSet<String>, b: &HashSet<String>) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let inter = a.intersection(b).count() as f64;
    let union = a.union(b).count() as f64;
    if union == 0.0 { 0.0 } else { inter / union }
}

pub fn dedupe_news(items: Vec<NewsResult>) -> Vec<NewsResult> {
    let mut kept: Vec<(NewsResult, HashSet<String>)> = Vec::new();
    for item in items {
        let toks = title_tokens(&item.title);
        let dup = kept
            .iter()
            .any(|(existing, etoks)| {
                canonical_dedup_key(&existing.url) == canonical_dedup_key(&item.url)
                    || jaccard_similarity(etoks, &toks) >= 0.60
            });
        if !dup {
            kept.push((item, toks));
        }
    }
    kept.into_iter().map(|(item, _)| item).collect()
}

// ---------------------------------------------------------------------------
// Local Grid matcher (bookmarks, history, internal pages)
// ---------------------------------------------------------------------------

const GRID_PAGES: &[(&str, &str)] = &[
    ("Grid Arcade — Pac-Man, Invaders & Chess", "grid://arcade"),
    ("Play Pac-Man Championship Edition DX+", "grid://arcade?play=1&game=pacman"),
    ("Play Neon Invaders", "grid://arcade?play=1&game=invaders"),
    ("Play Grid Chess", "grid://arcade?play=1&game=chess"),
    ("Couch Streamer Mode", "grid://couch"),
    ("Grid Settings & AdBlock", "grid://settings"),
    ("Grid Bookmarks", "grid://bookmarks"),
    ("Grid History", "grid://history"),
    ("Grid Downloads", "grid://downloads"),
];

pub fn search_local_grid(
    query: &str,
    bookmarks: &[LocalItem],
    history: &[LocalItem],
) -> Vec<LocalResult> {
    let ql = query.trim().to_ascii_lowercase();
    if ql.len() < 2 {
        return Vec::new();
    }
    let tokens: Vec<&str> = ql.split_whitespace().filter(|t| t.len() >= 2).collect();
    let mut scored: Vec<LocalResult> = Vec::new();
    let mut seen = HashSet::new();

    let eval = |title: &str, url: &str, kind: &str, base: f64| -> Option<LocalResult> {
        let tl = title.to_ascii_lowercase();
        let ul = url.to_ascii_lowercase();
        let mut s = 0.0;
        if tl.contains(&ql) || ul.contains(&ql) {
            s += base + 2.0;
        } else if !tokens.is_empty() && tokens.iter().all(|t| tl.contains(t) || ul.contains(t)) {
            s += base + 1.0;
        } else {
            return None;
        }
        if tl.starts_with(&ql) {
            s += 0.8;
        }
        Some(LocalResult {
            title: title.to_string(),
            url: url.to_string(),
            display_url: display_breadcrumb(url),
            kind: kind.to_string(),
            score: s,
        })
    };

    for &(title, url) in GRID_PAGES {
        if let Some(hit) = eval(title, url, "grid", 1.2)
            && seen.insert(canonical_dedup_key(&hit.url))
        {
            scored.push(hit);
        }
    }
    for b in bookmarks {
        if let Some(hit) = eval(&b.title, &b.url, "bookmark", 1.5)
            && seen.insert(canonical_dedup_key(&hit.url))
        {
            scored.push(hit);
        }
    }
    for h in history.iter().take(150) {
        if h.url.starts_with("grid://") {
            continue;
        }
        if let Some(hit) = eval(&h.title, &h.url, "history", 0.8)
            && seen.insert(canonical_dedup_key(&hit.url))
        {
            scored.push(hit);
        }
    }

    scored.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal));
    scored.truncate(6);
    scored
}

// ---------------------------------------------------------------------------
// RRF Fusion, Consensus Reranking, Filtering & Anti-Spam
// ---------------------------------------------------------------------------

const AUTHORITATIVE_DOMAINS: &[&str] = &[
    "rust-lang.org", "docs.rs", "crates.io", "developer.mozilla.org", "github.com",
    "stackoverflow.com", "en.wikipedia.org", "wikipedia.org", "docs.python.org",
    "docs.microsoft.com", "learn.microsoft.com", "wiki.archlinux.org", "pkg.go.dev",
    "nodejs.org", "react.dev", "vuejs.org", "kubernetes.io", "ietf.org", "w3.org",
    "reuters.com", "apnews.com", "bbc.com", "bbc.co.uk", "nature.com", "arxiv.org",
];

const SPAM_FARM_DOMAINS: &[&str] = &[
    "pinterest.com", "w3schools.com", "geeksforgeeks.org",
];

pub fn fuse_and_rank_web(
    lists: Vec<(&str, f64, Vec<WebResult>)>,
    parsed: &ParsedQuery,
    boosted_domains: &[String],
    blocked_domains: &[String],
    locale: &UserLocale,
    wiki_views: &HashMap<String, u64>,
) -> Vec<WebResult> {
    let ql = parsed.core.to_ascii_lowercase();
    let is_short_acronym = !ql.is_empty() && !ql.contains(' ') && ql.chars().count() <= 4;
    let query_has_non_latin = parsed.core.chars().any(is_non_latin_script_char);
    let q_tokens: Vec<&str> = ql
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| t.len() >= 2)
        .collect();
    let compact_q: String = ql.chars().filter(|c| c.is_ascii_alphanumeric()).collect();

    let boosted_set: HashSet<String> = boosted_domains.iter().map(|d| normalize_domain(d)).collect();
    let blocked_set: HashSet<String> = blocked_domains.iter().map(|d| normalize_domain(d)).collect();

    let mut merged: HashMap<String, WebResult> = HashMap::new();

    for (provider, weight, items) in lists {
        for (rank, item) in items.into_iter().enumerate() {
            let key = canonical_dedup_key(&item.url);
            let denom = if provider == "Wikipedia" { 10.0 } else { 8.0 };
            let rrf = weight / (denom + rank as f64);
            merged
                .entry(key)
                .and_modify(|existing| {
                    existing.score += rrf;
                    if !existing.sources.iter().any(|s| s == provider) {
                        existing.sources.push(provider.to_string());
                    }
                    if item.snippet.len() > existing.snippet.len() {
                        existing.snippet = item.snippet.clone();
                    }
                    if existing.sitelinks.is_empty() && !item.sitelinks.is_empty() {
                        existing.sitelinks = item.sitelinks.clone();
                    }
                    if existing.date.is_none() && item.date.is_some() {
                        existing.date = item.date.clone();
                    }
                })
                .or_insert_with(|| {
                    let mut it = item;
                    it.score = rrf;
                    if !it.sources.iter().any(|s| s == provider) {
                        it.sources.push(provider.to_string());
                    }
                    it
                });
        }
    }

    let is_local_query = detect_local_intent(&parsed.raw).is_some();
    let explicit_wiki_query = ql.contains("wiki")
        || parsed
            .site_filter
            .as_deref()
            .is_some_and(|s| s.contains("wikipedia"));
    const LOCAL_DEMOTE_DOMAINS: &[&str] = &[
        "wikipedia.org",
        "wiktionary.org",
        "britannica.com",
        "merriam-webster.com",
        "dictionary.com",
    ];
    const LOCAL_BOOST_DOMAINS: &[&str] = &[
        "yelp.com",
        "tripadvisor.com",
        "yellow.co.nz",
        "zomato.com",
        "opentable.com",
        "ubereats.com",
        "doordash.com",
        "google.com",
    ];
    let region_cctld = match locale.region.as_deref() {
        Some("NZ") => Some(".nz"),
        Some("AU") => Some(".au"),
        Some("GB") => Some(".uk"),
        Some("CA") => Some(".ca"),
        Some("IE") => Some(".ie"),
        Some("DE") => Some(".de"),
        Some("FR") => Some(".fr"),
        Some("JP") => Some(".jp"),
        _ => None,
    };
    let mainstream_count = merged
        .values()
        .filter(|item| {
            !item.domain.ends_with("wikipedia.org") && item.sources.iter().any(|s| s != "Wikipedia")
        })
        .count();
    let has_mainstream_web = mainstream_count >= 3;

    let mut out: Vec<WebResult> = merged
        .into_values()
        .filter(|item| {
            let dom = &item.domain;
            if blocked_set.iter().any(|b| !b.is_empty() && (dom == b || dom.ends_with(&format!(".{b}")))) {
                return false;
            }
            if let Some(ref site) = parsed.site_filter {
                if !(dom == site || dom.ends_with(&format!(".{site}"))) {
                    return false;
                }
            } else if !query_has_non_latin && is_mismatched_wiki_subdomain(dom, locale.wiki_lang()) {
                return false;
            }
            if let Some(ref ft) = parsed.filetype_filter {
                let path_lower = item.url.split(['?', '#']).next().unwrap_or("").to_ascii_lowercase();
                if !path_lower.ends_with(&format!(".{ft}")) {
                    return false;
                }
            }
            let hay = format!("{} {} {}", item.title, item.snippet, item.url).to_ascii_lowercase();
            for ex in &parsed.exclusions {
                if hay.contains(ex) {
                    return false;
                }
            }
            for it in &parsed.intitle_terms {
                if !item.title.to_ascii_lowercase().contains(it) {
                    return false;
                }
            }
            if has_mainstream_web && !explicit_wiki_query {
                let is_wiki_only = dom.ends_with("wikipedia.org")
                    && item.sources.len() == 1
                    && item.sources[0] == "Wikipedia";
                if is_wiki_only {
                    let tl = item.title.to_ascii_lowercase();
                    let clean_t = tl
                        .strip_suffix(" - wikipedia")
                        .or_else(|| tl.strip_suffix(" | wikipedia"))
                        .or_else(|| tl.strip_suffix(" — wikipedia"))
                        .unwrap_or(&tl)
                        .trim();
                    let views = wiki_views
                        .get(&canonical_dedup_key(&item.url))
                        .copied()
                        .unwrap_or(0);
                    if clean_t != ql && views < 50_000 {
                        return false;
                    }
                }
            }
            true
        })
        .collect();

    for item in &mut out {
        // Multi-engine consensus bonus (count independent web engines only; exclude Wikipedia API).
        let web_sources = item.sources.iter().filter(|s| s.as_str() != "Wikipedia").count();
        if web_sources >= 2 {
            item.score += 0.35 * (web_sources - 1) as f64;
        }
        let tl = item.title.to_ascii_lowercase();
        let sl = item.snippet.to_ascii_lowercase();
        let dom = &item.domain;
        let foreign_script = is_foreign_script_title(&item.title, &parsed.core, locale);

        // Exact phrase boost.
        for phrase in &parsed.exact_phrases {
            let pl = phrase.to_ascii_lowercase();
            if tl.contains(&pl) {
                item.score += 0.40;
            } else if sl.contains(&pl) {
                item.score += 0.20;
            }
        }
        let clean_title = tl
            .strip_suffix(" - wikipedia")
            .or_else(|| tl.strip_suffix(" | wikipedia"))
            .or_else(|| tl.strip_suffix(" — wikipedia"))
            .unwrap_or(&tl)
            .trim();
        if !ql.is_empty() {
            if clean_title == ql {
                // Exact primary entity match (e.g. "Gold - Wikipedia" for "gold") beats
                // tangential matches ("Andrew Gold") even for short 1-4 char queries.
                item.score += 0.26;
            } else if tl.contains(&ql) {
                // Short acronyms like "dbz" should not let niche parenthetical titles (e.g. "dBZ (meteorology)")
                // artificially leapfrog the far more popular primary entity ("Dragon Ball Z").
                item.score += if is_short_acronym { 0.08 } else { 0.32 };
            } else if sl.contains(&ql) {
                item.score += 0.12;
            }
        }

        // Token coverage score.
        if !q_tokens.is_empty() {
            let matched = q_tokens
                .iter()
                .filter(|t| tl.contains(**t) || sl.contains(**t) || dom.contains(**t))
                .count();
            item.score += (matched as f64 / q_tokens.len() as f64) * 0.25;
        }

        // Real-world entity popularity boost from 14-day Wikipedia traffic.
        let key = canonical_dedup_key(&item.url);
        let wiki_pv = wiki_views.get(&key).copied().unwrap_or(0);
        if wiki_pv > 0 {
            item.score += (((wiki_pv as f64 + 1.0).log10() - 3.0).max(0.0) * 0.09).min(0.22);
        }

        // Navigational exact domain boost.
        let dom_label = dom.split('.').next().unwrap_or("");
        if !compact_q.is_empty()
            && compact_q.len() >= 3
            && (dom_label == compact_q || dom.replace('.', "") == compact_q)
        {
            item.score += 0.65;
        }

        // Authoritative docs bonus (skip for foreign-script results and uncorroborated
        // tangential Wikipedia-only hits like "Andrew Gold" for "gold") & soft spam-farm demotion.
        let is_wiki_only = dom.ends_with("wikipedia.org")
            && item.sources.len() == 1
            && item.sources[0] == "Wikipedia";
        if has_mainstream_web && !explicit_wiki_query && is_wiki_only {
            item.score -= 0.22;
        }
        let allow_auth = !foreign_script
            && !(has_mainstream_web && !explicit_wiki_query && is_wiki_only)
            && (!is_wiki_only || clean_title == ql || wiki_pv >= 25_000);
        if allow_auth
            && AUTHORITATIVE_DOMAINS
                .iter()
                .any(|a| dom == *a || dom.ends_with(&format!(".{a}")))
        {
            item.score += 0.14;
        }
        if is_local_query {
            if LOCAL_DEMOTE_DOMAINS
                .iter()
                .any(|d| dom == *d || dom.ends_with(&format!(".{d}")))
            {
                item.score -= 1.50;
            }
            if let Some(tld) = region_cctld
                && dom.ends_with(tld)
            {
                item.score += 0.20;
            }
            if LOCAL_BOOST_DOMAINS
                .iter()
                .any(|d| dom == *d || dom.ends_with(&format!(".{d}")))
            {
                item.score += 0.15;
            }
        }
        if SPAM_FARM_DOMAINS.iter().any(|s| dom == *s) {
            item.score -= 0.18;
        }
        if foreign_script {
            item.score -= 1.50;
        }

        // User domain boost.
        if boosted_set
            .iter()
            .any(|b| !b.is_empty() && (dom == b || dom.ends_with(&format!(".{b}"))))
        {
            item.score += 0.55;
            item.boosted = true;
        }
    }

    out.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal));

    // Domain diversity cap (max 2 results per domain, 1 for Wikipedia when mainstream results exist, unless site:).
    if parsed.site_filter.is_none() {
        let mut counts: HashMap<String, usize> = HashMap::new();
        let mut primary = Vec::new();
        let mut overflow = Vec::new();
        for item in out {
            let cap = if has_mainstream_web && !explicit_wiki_query && item.domain.ends_with("wikipedia.org") {
                1
            } else {
                2
            };
            let c = counts.entry(item.domain.clone()).or_insert(0);
            if *c < cap {
                *c += 1;
                primary.push(item);
            } else {
                overflow.push(item);
            }
        }
        primary.extend(overflow);
        primary.truncate(18);
        primary
    } else {
        out.truncate(18);
        out
    }
}

// ---------------------------------------------------------------------------
// Circuit Breaker & In-Memory Cache
// ---------------------------------------------------------------------------

struct CircuitState {
    failures: u32,
    open_until: Option<Instant>,
}

#[derive(Default)]
struct HealthRegistry {
    map: Mutex<HashMap<String, CircuitState>>,
}

impl HealthRegistry {
    fn is_available(&self, provider: &str) -> bool {
        let Ok(mut m) = self.map.lock() else {
            return true;
        };
        if let Some(st) = m.get_mut(provider) {
            if let Some(until) = st.open_until {
                if Instant::now() < until {
                    return false;
                }
                st.open_until = None;
                st.failures = CIRCUIT_FAIL_THRESHOLD.saturating_sub(1);
            }
        }
        true
    }
    fn record_ok(&self, provider: &str) {
        if let Ok(mut m) = self.map.lock() {
            m.insert(
                provider.to_string(),
                CircuitState {
                    failures: 0,
                    open_until: None,
                },
            );
        }
    }
    fn record_fail(&self, provider: &str) {
        if let Ok(mut m) = self.map.lock() {
            let st = m.entry(provider.to_string()).or_insert(CircuitState {
                failures: 0,
                open_until: None,
            });
            st.failures += 1;
            if st.failures >= CIRCUIT_FAIL_THRESHOLD {
                st.open_until = Some(Instant::now() + CIRCUIT_OPEN_DURATION);
            }
        }
    }
    fn record_cooldown(&self, provider: &str, dur: Duration) {
        if let Ok(mut m) = self.map.lock() {
            m.insert(
                provider.to_string(),
                CircuitState {
                    failures: CIRCUIT_FAIL_THRESHOLD,
                    open_until: Some(Instant::now() + dur),
                },
            );
        }
    }
}

struct CacheEntry {
    inserted: Instant,
    ttl: Duration,
    payload: SearchResponsePayload,
}

#[derive(Default)]
struct TtlCache {
    map: Mutex<HashMap<String, CacheEntry>>,
    fx: Mutex<HashMap<String, (Instant, String, HashMap<String, f64>)>>,
    headlines: Mutex<HashMap<String, (Instant, Vec<NewsResult>)>>,
}

impl TtlCache {
    fn get(&self, key: &str) -> Option<SearchResponsePayload> {
        let mut m = self.map.lock().ok()?;
        if let Some(entry) = m.get(key) {
            if entry.inserted.elapsed() < entry.ttl {
                let mut cloned = entry.payload.clone();
                cloned.cached = true;
                return Some(cloned);
            }
            m.remove(key);
        }
        None
    }
    fn put(&self, key: String, ttl: Duration, payload: SearchResponsePayload) {
        let Ok(mut m) = self.map.lock() else { return };
        if m.len() >= MAX_CACHE_ENTRIES {
            let oldest = m
                .iter()
                .min_by_key(|(_, e)| e.inserted)
                .map(|(k, _)| k.clone());
            if let Some(k) = oldest {
                m.remove(&k);
            }
        }
        m.insert(
            key,
            CacheEntry {
                inserted: Instant::now(),
                ttl,
                payload,
            },
        );
    }
}

// ---------------------------------------------------------------------------
// Search Engine Singleton
// ---------------------------------------------------------------------------

pub struct SearchEngine {
    rt: Runtime,
    client: Client,
    api_client: Client,
    health: HealthRegistry,
    cache: TtlCache,
    geo_cache: Mutex<HashMap<String, (Instant, GeoLocation)>>,
}

static ENGINE: OnceLock<SearchEngine> = OnceLock::new();

pub fn engine() -> &'static SearchEngine {
    ENGINE.get_or_init(|| {
        let rt = RtBuilder::new_multi_thread()
            .worker_threads(4)
            .thread_name("grid-search")
            .enable_all()
            .build()
            .expect("Failed to start Grid Search runtime");
        let client = Client::builder()
            .user_agent(STD_UA)
            .timeout(Duration::from_millis(5000))
            .redirect(reqwest::redirect::Policy::limited(5))
            .build()
            .expect("Failed to build Grid Search HTTP client");
        let api_client = Client::builder()
            .user_agent(API_UA)
            .timeout(Duration::from_millis(3200))
            .redirect(reqwest::redirect::Policy::limited(5))
            .build()
            .expect("Failed to build Grid Search API client");
        SearchEngine {
            rt,
            client,
            api_client,
            health: HealthRegistry::default(),
            cache: TtlCache::default(),
            geo_cache: Mutex::new(HashMap::new()),
        }
    })
}

const GEO_CACHE_TTL: Duration = Duration::from_secs(1800);

pub fn map_local_osm_category(core: &str) -> Option<&'static str> {
    match core.trim().to_ascii_lowercase().as_str() {
        "coffee" | "coffee shop" | "coffee shops" | "espresso" | "latte" => Some("cafe"),
        "food" | "dinner" | "lunch" | "eat" | "restaurants" | "restaurant near" => Some("restaurant"),
        "takeaway" | "takeaways" | "takeout" => Some("fast food"),
        "gas" | "gas station" | "petrol" | "petrol station" | "service station" => Some("fuel"),
        "groceries" | "grocery" | "grocery store" | "supermarkets" => Some("supermarket"),
        "chemist" | "drugstore" | "pharmacies" => Some("pharmacy"),
        "barber" | "haircut" | "salon" | "hair salon" => Some("hairdresser"),
        "doctor" | "gp" | "clinic" | "medical center" | "medical centre" => Some("doctors"),
        "vet" | "animal hospital" => Some("veterinary"),
        "movies" | "movie theater" | "movie theatre" | "theater" | "theatre" => Some("cinema"),
        "liquor" | "liquor store" | "bottle shop" => Some("alcohol"),
        _ => None,
    }
}

impl SearchEngine {
    async fn resolve_optional_location(&self, mode: &str, label: &str) -> Option<GeoLocation> {
        let m = mode.trim().to_ascii_lowercase();
        if m == "off" || m.is_empty() {
            return None;
        }
        let cache_key = if m == "manual" {
            let clean = label.trim();
            if clean.is_empty() {
                return None;
            }
            format!("manual:{}", clean.to_ascii_lowercase())
        } else {
            "auto".to_string()
        };
        if let Ok(mut g) = self.geo_cache.lock() {
            if let Some((ins, loc)) = g.get(&cache_key) {
                if ins.elapsed() < GEO_CACHE_TTL {
                    return Some(loc.clone());
                }
                g.remove(&cache_key);
            }
        }
        let resolved = if m == "auto" {
            let resp = self
                .api_client
                .get("https://get.geojs.io/v1/ip/geo.json")
                .timeout(Duration::from_millis(2200))
                .send()
                .await
                .ok()?;
            if !resp.status().is_success() {
                return None;
            }
            let v: serde_json::Value = resp.json().await.ok()?;
            let city = v.get("city").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
            let region = v.get("region").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
            let country = v.get("country").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
            let lat = v
                .get("latitude")
                .and_then(|x| x.as_str().and_then(|s| s.parse::<f64>().ok()).or_else(|| x.as_f64()));
            let lon = v
                .get("longitude")
                .and_then(|x| x.as_str().and_then(|s| s.parse::<f64>().ok()).or_else(|| x.as_f64()));
            let loc_label = match (!city.is_empty(), !country.is_empty(), !region.is_empty()) {
                (true, true, _) => format!("{city}, {country}"),
                (true, false, true) => format!("{city}, {region}"),
                (true, false, false) => city.clone(),
                (false, true, _) => country.clone(),
                _ => return None,
            };
            GeoLocation {
                label: loc_label,
                city: if city.is_empty() { country } else { city },
                lat,
                lon,
            }
        } else {
            let clean = label.trim().to_string();
            let city_part = clean.split(',').next().unwrap_or(&clean).trim().to_string();
            let mut coords: Option<(f64, f64)> = None;
            for q_try in [&clean, &city_part] {
                let url = format!(
                    "https://geocoding-api.open-meteo.com/v1/search?name={}&count=1&format=json",
                    url_encode(q_try)
                );
                if let Ok(resp) = self
                    .api_client
                    .get(&url)
                    .timeout(Duration::from_millis(2200))
                    .send()
                    .await
                    && resp.status().is_success()
                    && let Ok(v) = resp.json::<serde_json::Value>().await
                    && let Some(place) = v.pointer("/results/0")
                    && let (Some(lat), Some(lon)) = (
                        place.get("latitude").and_then(|x| x.as_f64()),
                        place.get("longitude").and_then(|x| x.as_f64()),
                    )
                {
                    coords = Some((lat, lon));
                    break;
                }
                if q_try == &city_part {
                    break;
                }
            }
            GeoLocation {
                label: clean,
                city: city_part,
                lat: coords.map(|c| c.0),
                lon: coords.map(|c| c.1),
            }
        };
        if let Ok(mut g) = self.geo_cache.lock() {
            g.insert(cache_key, (Instant::now(), resolved.clone()));
        }
        Some(resolved)
    }

    async fn fetch_nearby_places(&self, core: &str, geo: &GeoLocation) -> Option<InstantAnswer> {
        let mapped = map_local_osm_category(core);
        let primary_term = mapped.unwrap_or(core);
        let mut items = Vec::new();
        if let (Some(lat), Some(lon)) = (geo.lat, geo.lon) {
            let d = 0.15_f64;
            let url = format!(
                "https://nominatim.openstreetmap.org/search?q={}&format=jsonv2&limit=5&addressdetails=1&viewbox={:.5},{:.5},{:.5},{:.5}&bounded=1",
                url_encode(primary_term),
                lon - d,
                lat + d,
                lon + d,
                lat - d
            );
            if let Ok(resp) = self
                .api_client
                .get(&url)
                .timeout(Duration::from_millis(2800))
                .send()
                .await
                && resp.status().is_success()
                && let Ok(txt) = resp.text().await
            {
                items = parse_nominatim_places_json(&txt, Some(lat), Some(lon));
            }
        }
        if items.is_empty() && !geo.city.is_empty() {
            let fallback_q = format!("{core} {}", geo.city);
            let url = format!(
                "https://nominatim.openstreetmap.org/search?q={}&format=jsonv2&limit=5&addressdetails=1",
                url_encode(&fallback_q)
            );
            if let Ok(resp) = self
                .api_client
                .get(&url)
                .timeout(Duration::from_millis(2800))
                .send()
                .await
                && resp.status().is_success()
                && let Ok(txt) = resp.text().await
            {
                items = parse_nominatim_places_json(&txt, geo.lat, geo.lon);
            }
        }
        if items.is_empty()
            && let Some(m) = mapped
            && !m.eq_ignore_ascii_case(core)
            && !geo.city.is_empty()
        {
            let fallback_q = format!("{m} {}", geo.city);
            let url = format!(
                "https://nominatim.openstreetmap.org/search?q={}&format=jsonv2&limit=5&addressdetails=1",
                url_encode(&fallback_q)
            );
            if let Ok(resp) = self
                .api_client
                .get(&url)
                .timeout(Duration::from_millis(2800))
                .send()
                .await
                && resp.status().is_success()
                && let Ok(txt) = resp.text().await
            {
                items = parse_nominatim_places_json(&txt, geo.lat, geo.lon);
            }
        }
        if items.is_empty() {
            None
        } else {
            Some(InstantAnswer::Places {
                query: core.to_string(),
                location: geo.label.clone(),
                items,
            })
        }
    }
    pub fn spawn_search<F>(&self, req: SearchRequest, on_done: F)
    where
        F: FnOnce(SearchResponsePayload) + Send + 'static,
    {
        self.rt.spawn(async move {
            let res = engine().execute(req).await;
            on_done(res);
        });
    }

    pub fn spawn_suggest<F>(&self, req: SuggestRequest, on_done: F)
    where
        F: FnOnce(SuggestResponsePayload) + Send + 'static,
    {
        self.rt.spawn(async move {
            let res = engine().suggest(req).await;
            on_done(res);
        });
    }

    pub fn spawn_headlines<F>(&self, language: String, on_done: F)
    where
        F: FnOnce(Vec<NewsResult>) + Send + 'static,
    {
        self.rt.spawn(async move {
            let locale = resolve_locale(&language);
            let res = engine().fetch_headlines(&locale).await;
            on_done(res);
        });
    }

    pub async fn execute(&self, req: SearchRequest) -> SearchResponsePayload {
        let start = Instant::now();
        let locale = resolve_locale(&req.language);
        let vertical = match req.vertical.trim().to_ascii_lowercase().as_str() {
            "images" | "videos" | "news" | "code" | "discussions" => {
                req.vertical.trim().to_ascii_lowercase()
            }
            _ => "all".to_string(),
        };
        let page = req.page.clamp(1, 5);
        let parsed = parse_query(&req.query);

        let mut payload = SearchResponsePayload {
            query: req.query.trim().to_string(),
            normalized_query: parsed.core.clone(),
            vertical: vertical.clone(),
            page,
            elapsed_ms: 0,
            total_estimated: 0,
            did_you_mean: None,
            bang: parsed.bang.clone(),
            instant_answer: None,
            featured_snippet: None,
            knowledge_panel: None,
            local_results: Vec::new(),
            web_results: Vec::new(),
            image_results: Vec::new(),
            video_results: Vec::new(),
            news_results: Vec::new(),
            code_results: Vec::new(),
            discussion_results: Vec::new(),
            related_searches: Vec::new(),
            providers: Vec::new(),
            has_more: false,
            cached: false,
            location_used: None,
            location_prompt: false,
        };

        // Bangs redirect immediately without hitting upstream search providers.
        if payload.bang.is_some() {
            payload.elapsed_ms = start.elapsed().as_millis() as u64;
            return payload;
        }

        // Empty query on News tab serves top headlines; otherwise return empty.
        if parsed.raw.is_empty() {
            if vertical == "news" {
                payload.news_results = self.fetch_headlines(&locale).await;
                payload.total_estimated = payload.news_results.len();
            }
            payload.elapsed_ms = start.elapsed().as_millis() as u64;
            return payload;
        }

        let search_q = if parsed.core.is_empty() {
            parsed.raw.clone()
        } else {
            parsed.core.clone()
        };

        // Local Grid matches always run instantly.
        payload.local_results = search_local_grid(&search_q, &req.bookmarks, &req.history);

        // Zero-latency local instant answer.
        if page == 1 && vertical == "all" {
            payload.instant_answer = try_local_instant_answer(&parsed.raw);
        }

        let google_api_key = req.google_api_key.trim().to_string();
        let google_cx = req.google_cx.trim().to_string();
        let has_google = !google_api_key.is_empty() && !google_cx.is_empty();
        let searxng_url = req.searxng_url.trim().to_string();
        let has_searxng = is_safe_http_url(&searxng_url);
        let searxng_host = if has_searxng {
            domain_from_url(&searxng_url)
        } else {
            String::new()
        };

        let loc_mode = match req.location_mode.trim().to_ascii_lowercase().as_str() {
            "auto" => "auto",
            "manual" => "manual",
            _ => "off",
        };
        let local_core = if vertical == "all" {
            detect_local_intent(&parsed.raw)
        } else {
            None
        };
        let resolved_geo = if local_core.is_some()
            || (is_bare_weather_query(&parsed.raw) && req.default_weather_city.trim().is_empty())
        {
            self.resolve_optional_location(loc_mode, &req.location_label).await
        } else {
            None
        };
        let location_prompt = local_core.is_some()
            && (loc_mode == "off" || (loc_mode == "manual" && req.location_label.trim().is_empty()));
        let location_used = if local_core.is_some() {
            resolved_geo.as_ref().map(|g| g.label.clone())
        } else {
            None
        };
        let loc_cache_key = if let Some(ref lbl) = location_used {
            format!("loc:{loc_mode}:{}", lbl.to_ascii_lowercase())
        } else {
            "loc:off".to_string()
        };
        payload.location_prompt = location_prompt;
        payload.location_used = location_used.clone();

        // Check in-memory cache (key excludes personal bookmarks/history and raw API keys).
        let cache_key = format!(
            "{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}",
            locale.tag,
            vertical,
            parsed.raw.to_ascii_lowercase(),
            req.timeframe,
            req.safesearch,
            page,
            req.boosted_domains.join(","),
            req.blocked_domains.join(","),
            if has_google { "g1" } else { "g0" },
            searxng_host,
            loc_cache_key,
        );
        if let Some(mut cached) = self.cache.get(&cache_key) {
            cached.local_results = payload.local_results;
            if payload.instant_answer.is_some() {
                cached.instant_answer = payload.instant_answer;
            }
            cached.elapsed_ms = start.elapsed().as_millis() as u64;
            return cached;
        }

        // Upstream query string preserving site:/filetype:/quoted phrases.
        let mut upstream_q = match (&local_core, &resolved_geo) {
            (Some(core), Some(geo)) if !geo.city.is_empty() => format!("{core} near {}", geo.city),
            (Some(core), _) => format!("{core} near me"),
            _ => search_q.clone(),
        };
        if let Some(ref site) = parsed.site_filter {
            upstream_q = format!("{upstream_q} site:{site}");
        }
        if let Some(ref ft) = parsed.filetype_filter {
            upstream_q = format!("{upstream_q} filetype:{ft}");
        }

        match vertical.as_str() {
            "images" => {
                let (google_res, bing_res, ov_res) = tokio::join!(
                    async {
                        if has_google {
                            Some(
                                self.fetch_google_cse_images(
                                    &upstream_q,
                                    &google_api_key,
                                    &google_cx,
                                    &req.safesearch,
                                    page,
                                    &locale,
                                )
                                .await,
                            )
                        } else {
                            None
                        }
                    },
                    self.fetch_bing_images(&upstream_q, &req.safesearch, page, &locale),
                    self.fetch_openverse_images(&search_q, page),
                );
                let mut imgs = Vec::new();
                let mut seen = HashSet::new();
                if let Some((ref g_imgs, _)) = google_res {
                    for it in g_imgs {
                        if seen.insert(it.image_url.clone()) {
                            imgs.push(it.clone());
                        }
                    }
                }
                for list in [&bing_res.0, &ov_res.0] {
                    for it in list {
                        if seen.insert(it.image_url.clone()) {
                            imgs.push(it.clone());
                        }
                    }
                }
                payload.image_results = imgs;
                payload.total_estimated = payload.image_results.len();
                payload.has_more = payload.image_results.len() >= 10;
                let mut provs = Vec::new();
                if let Some((_, g_status)) = google_res {
                    provs.push(g_status);
                }
                provs.push(bing_res.1);
                provs.push(ov_res.1);
                payload.providers = provs;
            }
            "videos" => {
                let (yt_res, bv_res) = tokio::join!(
                    self.fetch_youtube_videos(&upstream_q, &locale),
                    self.fetch_bing_videos(&upstream_q, &req.safesearch, &locale),
                );
                let mut vids = Vec::new();
                let mut seen = HashSet::new();
                for list in [&yt_res.0, &bv_res.0] {
                    for it in list {
                        let key = it.youtube_id.clone().unwrap_or_else(|| canonical_dedup_key(&it.url));
                        if seen.insert(key) {
                            vids.push(it.clone());
                        }
                    }
                }
                payload.video_results = vids;
                payload.total_estimated = payload.video_results.len();
                payload.has_more = false;
                payload.providers = vec![yt_res.1, bv_res.1];
            }
            "news" => {
                let (bn_res, gn_res) = tokio::join!(
                    self.fetch_bing_news(&search_q, &locale),
                    self.fetch_google_news(&search_q, &locale),
                );
                let mut combined = bn_res.0;
                combined.extend(gn_res.0);
                payload.news_results = dedupe_news(combined);
                payload.total_estimated = payload.news_results.len();
                payload.providers = vec![bn_res.1, gn_res.1];
            }
            "code" => {
                let docs_q = format!("{upstream_q} documentation OR tutorial OR reference");
                let (gh_res, so_res, docs_res) = tokio::join!(
                    self.fetch_github_repos(&search_q),
                    self.fetch_stackoverflow(&search_q),
                    self.fetch_bing_web(&docs_q, &req.timeframe, &req.safesearch, page, &locale),
                );
                let mut code = Vec::new();
                code.extend(gh_res.0);
                code.extend(so_res.0);
                for w in docs_res.0.into_iter().take(6) {
                    code.push(CodeResult {
                        kind: "docs".to_string(),
                        title: w.title,
                        url: w.url,
                        description: w.snippet,
                        language: None,
                        stars: None,
                        score: None,
                        answers: None,
                        answered: false,
                        tags: vec![w.domain],
                        updated: w.date,
                    });
                }
                payload.code_results = code;
                payload.total_estimated = payload.code_results.len();
                payload.providers = vec![gh_res.1, so_res.1, docs_res.3];
            }
            "discussions" => {
                let forum_q = format!("{search_q} (site:reddit.com OR site:lobste.rs OR site:news.ycombinator.com OR site:lemmy.world)");
                let (hn_res, web_res) = tokio::join!(
                    self.fetch_hn_stories(&search_q),
                    self.fetch_bing_web(&forum_q, &req.timeframe, &req.safesearch, page, &locale),
                );
                let mut disc = hn_res.0;
                for w in web_res.0.into_iter().take(10) {
                    disc.push(DiscussionResult {
                        kind: "forum".to_string(),
                        title: w.title,
                        url: w.url,
                        comments_url: None,
                        author: None,
                        points: None,
                        comments: None,
                        published: w.date,
                        domain: w.domain,
                        snippet: w.snippet,
                    });
                }
                payload.discussion_results = disc;
                payload.total_estimated = payload.discussion_results.len();
                payload.has_more = payload.discussion_results.len() >= 10;
                payload.providers = vec![hn_res.1, web_res.3];
            }
            _ => {
                // Live instant answers only run on page 1 when no local answer already matched.
                let weather_city = if page == 1 && payload.instant_answer.is_none() {
                    if is_bare_weather_query(&parsed.raw) && req.default_weather_city.trim().is_empty() {
                        resolved_geo
                            .as_ref()
                            .map(|g| g.city.clone())
                            .or_else(|| detect_weather_city(&parsed.raw, &req.default_weather_city))
                    } else {
                        detect_weather_city(&parsed.raw, &req.default_weather_city)
                    }
                } else {
                    None
                };
                let places_task_input = if page == 1 && payload.instant_answer.is_none() {
                    match (&local_core, &resolved_geo) {
                        (Some(core), Some(geo)) => Some((core.clone(), geo.clone())),
                        _ => None,
                    }
                } else {
                    None
                };
                let currency_req = if page == 1 && payload.instant_answer.is_none() {
                    detect_currency_query(&parsed.raw, &locale)
                } else {
                    None
                };
                let dict_word = if page == 1 && payload.instant_answer.is_none() {
                    detect_dictionary_word(&parsed.raw)
                } else {
                    None
                };

                let want_inline_news = page == 1 && has_news_intent(&search_q);
                let want_inline_videos = page == 1 && has_video_intent(&search_q);
                let want_inline_images = page == 1 && has_image_intent(&search_q);
                let want_inline_code = page == 1 && has_code_intent(&search_q);

                let (
                    bing_res,
                    ddg_res,
                    wiki_res,
                    google_res,
                    searxng_res,
                    g_suggest_rel,
                    ddg_ia_opt,
                    live_ia,
                    inline_news,
                    inline_videos,
                    inline_images,
                    inline_code,
                ) = tokio::join!(
                    self.fetch_bing_web(&upstream_q, &req.timeframe, &req.safesearch, page, &locale),
                    async {
                        if page == 1 {
                            self.fetch_ddg_web(&upstream_q, &req.timeframe, &req.safesearch, &locale).await
                        } else {
                            (Vec::new(), ProviderStatus { name: "DuckDuckGo".to_string(), ok: true, count: 0, ms: 0 })
                        }
                    },
                    async {
                        if page == 1 && local_core.is_none() {
                            self.fetch_wikipedia_search(&search_q, &locale).await
                        } else {
                            (Vec::new(), None, HashMap::new(), ProviderStatus { name: "Wikipedia".to_string(), ok: true, count: 0, ms: 0 })
                        }
                    },
                    async {
                        if has_google {
                            Some(
                                self.fetch_google_cse_web(
                                    &upstream_q,
                                    &google_api_key,
                                    &google_cx,
                                    &req.timeframe,
                                    &req.safesearch,
                                    page,
                                    &locale,
                                )
                                .await,
                            )
                        } else {
                            None
                        }
                    },
                    async {
                        if has_searxng {
                            Some(
                                self.fetch_searxng_web(
                                    &searxng_url,
                                    &upstream_q,
                                    &req.timeframe,
                                    &req.safesearch,
                                    page,
                                    &locale,
                                )
                                .await,
                            )
                        } else {
                            None
                        }
                    },
                    async {
                        if page == 1 {
                            self.fetch_google_suggest(&search_q, &locale, Duration::from_millis(2800)).await
                        } else {
                            Vec::new()
                        }
                    },
                    async {
                        if page == 1 && local_core.is_none() {
                            self.fetch_ddg_instant_answer(&search_q).await
                        } else {
                            None
                        }
                    },
                    async {
                        if let Some(city) = weather_city {
                            self.fetch_weather(&city).await
                        } else if let Some((amt, from_c, to_c)) = currency_req {
                            self.fetch_currency(amt, from_c, to_c).await
                        } else if let Some(word) = dict_word {
                            self.fetch_dictionary(&word).await
                        } else if let Some((core, geo)) = places_task_input {
                            self.fetch_nearby_places(&core, &geo).await
                        } else {
                            None
                        }
                    },
                    async {
                        if want_inline_news {
                            let (bn, gn) = tokio::join!(
                                self.fetch_bing_news(&search_q, &locale),
                                self.fetch_google_news(&search_q, &locale),
                            );
                            let mut combined = bn.0;
                            combined.extend(gn.0);
                            dedupe_news(combined).into_iter().take(4).collect::<Vec<_>>()
                        } else {
                            Vec::new()
                        }
                    },
                    async {
                        if want_inline_videos {
                            let (v, _) = self.fetch_youtube_videos(&search_q, &locale).await;
                            v.into_iter().take(4).collect::<Vec<_>>()
                        } else {
                            Vec::new()
                        }
                    },
                    async {
                        if want_inline_images {
                            let (im, _) = self.fetch_bing_images(&search_q, &req.safesearch, 1, &locale).await;
                            im.into_iter().take(6).collect::<Vec<_>>()
                        } else {
                            Vec::new()
                        }
                    },
                    async {
                        if want_inline_code {
                            let (gh, so) = tokio::join!(
                                self.fetch_github_repos(&search_q),
                                self.fetch_stackoverflow(&search_q),
                            );
                            let mut c = Vec::new();
                            c.extend(gh.0.into_iter().take(2));
                            c.extend(so.0.into_iter().take(2));
                            c
                        } else {
                            Vec::new()
                        }
                    },
                );

                let (bing_items, bing_dym, mut bing_related, bing_status) = bing_res;
                let (ddg_items, ddg_status) = ddg_res;
                let (wiki_items, wiki_dym, wiki_views, wiki_status) = wiki_res;

                if payload.instant_answer.is_none() {
                    payload.instant_answer = live_ia;
                }

                // `wiki_items` is already filtered of disambiguations and ordered by relevance + 14-day pageviews!
                let top_wiki_views = wiki_items
                    .first()
                    .and_then(|w| wiki_views.get(&canonical_dedup_key(&w.url)).copied())
                    .unwrap_or(0);
                let wiki_summary = if page == 1 && local_core.is_none() && !wiki_items.is_empty() {
                    let ql = search_q.to_ascii_lowercase();
                    let top = &wiki_items[0];
                    let tl = top.title.to_ascii_lowercase();
                    let title_clean = tl.split(" (").next().unwrap_or(&tl);
                    let tokens = title_tokens(&search_q);
                    let t_tokens = title_tokens(title_clean);
                    let sim = jaccard_similarity(&tokens, &t_tokens);
                    let strong_match = title_clean == ql
                        || sim >= 0.55
                        || top_wiki_views >= 10_000
                        || (title_clean.contains(&ql) && ql.len() >= 4 && top_wiki_views >= 5_000);
                    if strong_match {
                        match self.fetch_wikipedia_summary(&top.title, &locale).await {
                            Some(kp) => Some(kp),
                            None if wiki_items.len() > 1 => {
                                self.fetch_wikipedia_summary(&wiki_items[1].title, &locale).await
                            }
                            None => None,
                        }
                    } else {
                        None
                    }
                } else {
                    None
                };

                let ddg_views = ddg_ia_opt
                    .as_ref()
                    .and_then(|d| d.wiki_url.as_deref())
                    .and_then(|u| wiki_views.get(&canonical_dedup_key(u)).copied())
                    .unwrap_or(0);
                payload.knowledge_panel = if local_core.is_none() {
                    merge_knowledge_panel(ddg_ia_opt, wiki_summary, top_wiki_views, ddg_views)
                } else {
                    None
                };
                if bing_related.len() < 6 {
                    for s in &g_suggest_rel {
                        if bing_related.len() >= 8 {
                            break;
                        }
                        if !s.eq_ignore_ascii_case(&search_q)
                            && !bing_related.iter().any(|r| r.eq_ignore_ascii_case(s))
                        {
                            bing_related.push(s.clone());
                        }
                    }
                }
                payload.related_searches = bing_related;

                let mut lists = vec![
                    ("Bing", 2.40, bing_items),
                    ("DuckDuckGo", 2.00, ddg_items),
                    ("Wikipedia", 0.45, wiki_items.clone()),
                ];
                let mut provs = vec![bing_status, ddg_status, wiki_status];
                if let Some((g_items, g_status)) = google_res {
                    lists.push(("Google", 2.80, g_items));
                    provs.push(g_status);
                }
                if let Some((sx_items, sx_status)) = searxng_res {
                    lists.push(("SearXNG", 2.20, sx_items));
                    provs.push(sx_status);
                }
                payload.web_results = fuse_and_rank_web(
                    lists,
                    &parsed,
                    &req.boosted_domains,
                    &req.blocked_domains,
                    &locale,
                    &wiki_views,
                );

                // Precision-guarded spelling suggestion: suppress false positives on valid acronyms/queries (e.g. "dbz" -> "dbs").
                payload.did_you_mean = select_did_you_mean(
                    &search_q,
                    bing_dym.as_deref(),
                    wiki_dym.as_deref(),
                    &g_suggest_rel,
                    &payload.web_results,
                    &wiki_items,
                );

                // Featured snippet for question queries.
                if page == 1 && is_question_query(&search_q) {
                    if let Some(ref kp) = payload.knowledge_panel
                        && !kp.description.is_empty()
                    {
                        payload.featured_snippet = Some(FeaturedSnippet {
                            title: kp.title.clone(),
                            url: kp.wiki_url.clone().or_else(|| kp.official_url.clone()).unwrap_or_default(),
                            domain: "wikipedia.org".to_string(),
                            text: kp.description.clone(),
                        });
                    } else if let Some(first) = payload.web_results.first()
                        && first.snippet.len() >= 80
                    {
                        payload.featured_snippet = Some(FeaturedSnippet {
                            title: first.title.clone(),
                            url: first.url.clone(),
                            domain: first.domain.clone(),
                            text: first.snippet.clone(),
                        });
                    }
                }

                payload.news_results = inline_news;
                payload.video_results = inline_videos;
                payload.image_results = inline_images;
                payload.code_results = inline_code;
                payload.total_estimated = payload.web_results.len();
                payload.has_more = payload.web_results.len() >= 8 && page < 5;
                payload.providers = provs;
            }
        }

        payload.elapsed_ms = start.elapsed().as_millis() as u64;
        let ttl = if vertical == "news" {
            NEWS_CACHE_TTL
        } else if payload.providers.iter().any(|p| !p.ok) {
            DEGRADED_WEB_CACHE_TTL
        } else {
            WEB_CACHE_TTL
        };
        if !payload.providers.iter().all(|p| !p.ok) {
            self.cache.put(cache_key, ttl, payload.clone());
        }
        payload
    }

    // -----------------------------------------------------------------------
    // Upstream fetchers
    // -----------------------------------------------------------------------

    async fn fetch_bing_web(
        &self,
        q: &str,
        timeframe: &str,
        safesearch: &str,
        page: u32,
        locale: &UserLocale,
    ) -> (Vec<WebResult>, Option<String>, Vec<String>, ProviderStatus) {
        let name = "Bing";
        if !self.health.is_available(name) {
            return (
                Vec::new(),
                None,
                Vec::new(),
                ProviderStatus { name: name.to_string(), ok: false, count: 0, ms: 0 },
            );
        }
        let t0 = Instant::now();
        let first = (page.saturating_sub(1) * 10) + 1;
        let adlt = match safesearch.to_ascii_lowercase().as_str() {
            "strict" => "strict",
            "off" => "off",
            _ => "moderate",
        };
        let mut url = format!(
            "https://www.bing.com/search?q={}&{}&first={first}&adlt={adlt}",
            url_encode(q),
            locale.bing_mkt_params(),
        );
        match timeframe {
            "day" => url.push_str("&filters=ex1%3a%22ez1%22"),
            "week" => url.push_str("&filters=ex1%3a%22ez2%22"),
            "month" => url.push_str("&filters=ex1%3a%22ez3%22"),
            _ => {}
        }
        let res = self
            .client
            .get(&url)
            .header("Accept", "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8")
            .header("Accept-Language", locale.accept_language())
            .timeout(Duration::from_millis(5000))
            .send()
            .await;
        let ms = t0.elapsed().as_millis() as u64;
        match res {
            Ok(resp) if resp.status().is_success() => match resp.text().await {
                Ok(html) => {
                    let (items, dym, related) = parse_bing_web_html(&html);
                    let ok = !items.is_empty();
                    if ok {
                        self.health.record_ok(name);
                    } else {
                        self.health.record_fail(name);
                    }
                    let count = items.len();
                    (
                        items,
                        dym,
                        related,
                        ProviderStatus { name: name.to_string(), ok, count, ms },
                    )
                }
                Err(_) => {
                    self.health.record_fail(name);
                    (Vec::new(), None, Vec::new(), ProviderStatus { name: name.to_string(), ok: false, count: 0, ms })
                }
            },
            _ => {
                self.health.record_fail(name);
                (Vec::new(), None, Vec::new(), ProviderStatus { name: name.to_string(), ok: false, count: 0, ms })
            }
        }
    }

    async fn fetch_ddg_web(
        &self,
        q: &str,
        timeframe: &str,
        safesearch: &str,
        locale: &UserLocale,
    ) -> (Vec<WebResult>, ProviderStatus) {
        let name = "DuckDuckGo";
        if !self.health.is_available(name) {
            return (Vec::new(), ProviderStatus { name: name.to_string(), ok: false, count: 0, ms: 0 });
        }
        let t0 = Instant::now();
        let kp = match safesearch.to_ascii_lowercase().as_str() {
            "strict" => "1",
            "off" => "-2",
            _ => "-1",
        };
        let mut url = format!(
            "https://html.duckduckgo.com/html/?q={}&kp={kp}&kl={}",
            url_encode(q),
            locale.ddg_kl(),
        );
        match timeframe {
            "day" => url.push_str("&df=d"),
            "week" => url.push_str("&df=w"),
            "month" => url.push_str("&df=m"),
            "year" => url.push_str("&df=y"),
            _ => {}
        }
        let res = self
            .client
            .get(&url)
            .header("Accept", "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8")
            .header("Accept-Language", locale.accept_language())
            .header("Referer", "https://html.duckduckgo.com/")
            .send()
            .await;
        let mut items = match res {
            Ok(resp) => {
                let status = resp.status();
                if status == reqwest::StatusCode::ACCEPTED
                    || status == reqwest::StatusCode::TOO_MANY_REQUESTS
                {
                    let ms = t0.elapsed().as_millis() as u64;
                    self.health.record_cooldown(name, CIRCUIT_OPEN_DURATION);
                    return (Vec::new(), ProviderStatus { name: name.to_string(), ok: false, count: 0, ms });
                }
                if status != reqwest::StatusCode::OK {
                    let ms = t0.elapsed().as_millis() as u64;
                    self.health.record_fail(name);
                    return (Vec::new(), ProviderStatus { name: name.to_string(), ok: false, count: 0, ms });
                }
                match resp.text().await {
                    Ok(html) => {
                        if html.contains("anomaly-modal") || html.contains("challenge-form") {
                            let ms = t0.elapsed().as_millis() as u64;
                            self.health.record_cooldown(name, CIRCUIT_OPEN_DURATION);
                            return (Vec::new(), ProviderStatus { name: name.to_string(), ok: false, count: 0, ms });
                        }
                        parse_ddg_html(&html)
                    }
                    Err(_) => {
                        let ms = t0.elapsed().as_millis() as u64;
                        self.health.record_fail(name);
                        return (Vec::new(), ProviderStatus { name: name.to_string(), ok: false, count: 0, ms });
                    }
                }
            }
            Err(_) => {
                let ms = t0.elapsed().as_millis() as u64;
                self.health.record_fail(name);
                return (Vec::new(), ProviderStatus { name: name.to_string(), ok: false, count: 0, ms });
            }
        };

        // Markup-drift fallback: only runs when html.duckduckgo.com returned a genuine non-bot 200 OK with 0 parsed rows.
        if items.is_empty() {
            let lite_url = format!("https://lite.duckduckgo.com/lite/?q={}", url_encode(q));
            if let Ok(resp) = self
                .client
                .get(&lite_url)
                .header("Accept", "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8")
                .header("Accept-Language", "en-US,en;q=0.9")
                .header("Referer", "https://lite.duckduckgo.com/")
                .send()
                .await
            {
                let status = resp.status();
                if status == reqwest::StatusCode::ACCEPTED
                    || status == reqwest::StatusCode::TOO_MANY_REQUESTS
                {
                    let ms = t0.elapsed().as_millis() as u64;
                    self.health.record_cooldown(name, CIRCUIT_OPEN_DURATION);
                    return (Vec::new(), ProviderStatus { name: name.to_string(), ok: false, count: 0, ms });
                }
                if status == reqwest::StatusCode::OK
                    && let Ok(lite_html) = resp.text().await
                {
                    if lite_html.contains("anomaly-modal") || lite_html.contains("challenge-form") {
                        let ms = t0.elapsed().as_millis() as u64;
                        self.health.record_cooldown(name, CIRCUIT_OPEN_DURATION);
                        return (Vec::new(), ProviderStatus { name: name.to_string(), ok: false, count: 0, ms });
                    }
                    items = parse_ddg_lite_html(&lite_html);
                }
            }
        }

        let ms = t0.elapsed().as_millis() as u64;
        let ok = !items.is_empty();
        if ok {
            self.health.record_ok(name);
        } else {
            self.health.record_fail(name);
        }
        let count = items.len();
        (items, ProviderStatus { name: name.to_string(), ok, count, ms })
    }

    async fn fetch_google_suggest(&self, q: &str, locale: &UserLocale, timeout: Duration) -> Vec<String> {
        let url = format!(
            "https://suggestqueries.google.com/complete/search?client=firefox&hl={}&q={}",
            url_encode(&locale.lang),
            url_encode(q)
        );
        if let Ok(resp) = self
            .api_client
            .get(&url)
            .timeout(timeout)
            .send()
            .await
            && resp.status() == reqwest::StatusCode::OK
            && let Ok(txt) = resp.text().await
        {
            return parse_google_suggest_json(&txt);
        }
        Vec::new()
    }

    async fn fetch_google_cse_web(
        &self,
        q: &str,
        api_key: &str,
        cx: &str,
        timeframe: &str,
        safesearch: &str,
        page: u32,
        locale: &UserLocale,
    ) -> (Vec<WebResult>, ProviderStatus) {
        let name = "Google";
        if api_key.is_empty() || cx.is_empty() || !self.health.is_available(name) {
            return (Vec::new(), ProviderStatus { name: name.to_string(), ok: false, count: 0, ms: 0 });
        }
        let t0 = Instant::now();
        let start = (page.saturating_sub(1) * 10) + 1;
        let mut url = format!(
            "https://www.googleapis.com/customsearch/v1?key={}&cx={}&q={}&hl={}&num=10&start={start}",
            url_encode(api_key),
            url_encode(cx),
            url_encode(q),
            url_encode(&locale.lang),
        );
        if let Some(ref reg) = locale.region {
            url.push_str("&gl=");
            url.push_str(&reg.to_ascii_lowercase());
        }
        match safesearch.to_ascii_lowercase().as_str() {
            "strict" => url.push_str("&safe=active"),
            "off" => url.push_str("&safe=off"),
            _ => {}
        }
        match timeframe {
            "day" => url.push_str("&dateRestrict=d1"),
            "week" => url.push_str("&dateRestrict=w1"),
            "month" => url.push_str("&dateRestrict=m1"),
            "year" => url.push_str("&dateRestrict=y1"),
            _ => {}
        }
        let res = self.api_client.get(&url).send().await;
        let ms = t0.elapsed().as_millis() as u64;
        match res {
            Ok(resp) if resp.status() == reqwest::StatusCode::OK => match resp.text().await {
                Ok(txt) => {
                    let items = parse_google_cse_web_json(&txt);
                    let ok = !items.is_empty();
                    if ok {
                        self.health.record_ok(name);
                    } else {
                        self.health.record_fail(name);
                    }
                    let count = items.len();
                    (items, ProviderStatus { name: name.to_string(), ok, count, ms })
                }
                Err(_) => {
                    self.health.record_fail(name);
                    (Vec::new(), ProviderStatus { name: name.to_string(), ok: false, count: 0, ms })
                }
            },
            Ok(resp) if resp.status() == reqwest::StatusCode::TOO_MANY_REQUESTS => {
                self.health.record_cooldown(name, CIRCUIT_OPEN_DURATION);
                (Vec::new(), ProviderStatus { name: name.to_string(), ok: false, count: 0, ms })
            }
            _ => {
                self.health.record_fail(name);
                (Vec::new(), ProviderStatus { name: name.to_string(), ok: false, count: 0, ms })
            }
        }
    }

    async fn fetch_google_cse_images(
        &self,
        q: &str,
        api_key: &str,
        cx: &str,
        safesearch: &str,
        page: u32,
        locale: &UserLocale,
    ) -> (Vec<ImageResult>, ProviderStatus) {
        let name = "Google Images";
        if api_key.is_empty() || cx.is_empty() || !self.health.is_available("Google") {
            return (Vec::new(), ProviderStatus { name: name.to_string(), ok: false, count: 0, ms: 0 });
        }
        let t0 = Instant::now();
        let start = (page.saturating_sub(1) * 10) + 1;
        let mut url = format!(
            "https://www.googleapis.com/customsearch/v1?key={}&cx={}&q={}&hl={}&searchType=image&num=10&start={start}",
            url_encode(api_key),
            url_encode(cx),
            url_encode(q),
            url_encode(&locale.lang),
        );
        match safesearch.to_ascii_lowercase().as_str() {
            "strict" => url.push_str("&safe=active"),
            "off" => url.push_str("&safe=off"),
            _ => {}
        }
        let res = self.api_client.get(&url).send().await;
        let ms = t0.elapsed().as_millis() as u64;
        match res {
            Ok(resp) if resp.status() == reqwest::StatusCode::OK => match resp.text().await {
                Ok(txt) => {
                    let items = parse_google_cse_images_json(&txt);
                    let count = items.len();
                    (items, ProviderStatus { name: name.to_string(), ok: count > 0, count, ms })
                }
                Err(_) => (Vec::new(), ProviderStatus { name: name.to_string(), ok: false, count: 0, ms }),
            },
            _ => (Vec::new(), ProviderStatus { name: name.to_string(), ok: false, count: 0, ms }),
        }
    }

    async fn fetch_searxng_web(
        &self,
        base_url: &str,
        q: &str,
        timeframe: &str,
        safesearch: &str,
        page: u32,
        locale: &UserLocale,
    ) -> (Vec<WebResult>, ProviderStatus) {
        let name = "SearXNG";
        if !is_safe_http_url(base_url) || !self.health.is_available(name) {
            return (Vec::new(), ProviderStatus { name: name.to_string(), ok: false, count: 0, ms: 0 });
        }
        let t0 = Instant::now();
        let base = base_url.trim().trim_end_matches('/');
        let ss = match safesearch.to_ascii_lowercase().as_str() {
            "strict" => "2",
            "off" => "0",
            _ => "1",
        };
        let mut url = format!(
            "{base}/search?q={}&format=json&pageno={page}&safesearch={ss}&language={}",
            url_encode(q),
            url_encode(&locale.tag),
        );
        if matches!(timeframe, "day" | "week" | "month" | "year") {
            url.push_str("&time_range=");
            url.push_str(timeframe);
        }
        let res = self.api_client.get(&url).send().await;
        let ms = t0.elapsed().as_millis() as u64;
        match res {
            Ok(resp) if resp.status() == reqwest::StatusCode::OK => match resp.text().await {
                Ok(txt) => {
                    let items = parse_searxng_web_json(&txt);
                    let ok = !items.is_empty();
                    if ok {
                        self.health.record_ok(name);
                    } else {
                        self.health.record_fail(name);
                    }
                    let count = items.len();
                    (items, ProviderStatus { name: name.to_string(), ok, count, ms })
                }
                Err(_) => {
                    self.health.record_fail(name);
                    (Vec::new(), ProviderStatus { name: name.to_string(), ok: false, count: 0, ms })
                }
            },
            Ok(resp) if resp.status() == reqwest::StatusCode::TOO_MANY_REQUESTS => {
                self.health.record_cooldown(name, CIRCUIT_OPEN_DURATION);
                (Vec::new(), ProviderStatus { name: name.to_string(), ok: false, count: 0, ms })
            }
            _ => {
                self.health.record_fail(name);
                (Vec::new(), ProviderStatus { name: name.to_string(), ok: false, count: 0, ms })
            }
        }
    }

    async fn fetch_wikipedia_search(
        &self,
        q: &str,
        locale: &UserLocale,
    ) -> (Vec<WebResult>, Option<String>, HashMap<String, u64>, ProviderStatus) {
        let name = "Wikipedia";
        if !self.health.is_available(name) {
            return (
                Vec::new(),
                None,
                HashMap::new(),
                ProviderStatus { name: name.to_string(), ok: false, count: 0, ms: 0 },
            );
        }
        let t0 = Instant::now();
        let wiki_lang = locale.wiki_lang();
        let url = format!(
            "https://{wiki_lang}.wikipedia.org/w/api.php?action=query&list=search&srsearch={}&format=json&srlimit=6",
            url_encode(q)
        );
        let res = self.api_client.get(&url).send().await;
        match res {
            Ok(resp) if resp.status().is_success() => match resp.text().await {
                Ok(text) => {
                    let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else {
                        let ms = t0.elapsed().as_millis() as u64;
                        self.health.record_fail(name);
                        return (Vec::new(), None, HashMap::new(), ProviderStatus { name: name.to_string(), ok: false, count: 0, ms });
                    };
                    self.health.record_ok(name);
                    let dym = v
                        .pointer("/query/searchinfo/suggestion")
                        .and_then(|x| x.as_str())
                        .map(str::to_string);
                    let mut raw_items: Vec<(usize, WebResult)> = Vec::new();
                    let mut titles: Vec<String> = Vec::new();
                    if let Some(arr) = v.pointer("/query/search").and_then(|x| x.as_array()) {
                        for (idx, entry) in arr.iter().enumerate() {
                            let title = entry.get("title").and_then(|x| x.as_str()).unwrap_or("");
                            if title.is_empty() {
                                continue;
                            }
                            let snippet = entry
                                .get("snippet")
                                .and_then(|x| x.as_str())
                                .map(strip_html_tags)
                                .unwrap_or_default();
                            let slug = url_encode(&title.replace(' ', "_"));
                            let domain = format!("{wiki_lang}.wikipedia.org");
                            let wiki_url = format!("https://{domain}/wiki/{slug}");
                            titles.push(title.to_string());
                            raw_items.push((
                                idx,
                                WebResult {
                                    title: title.to_string(),
                                    display_url: display_breadcrumb(&wiki_url),
                                    site_name: "Wikipedia".to_string(),
                                    domain,
                                    url: wiki_url,
                                    snippet,
                                    date: None,
                                    sources: vec!["Wikipedia".to_string()],
                                    score: 0.0,
                                    sitelinks: Vec::new(),
                                    boosted: false,
                                    filetype: None,
                                },
                            ));
                        }
                    }

                    // Single lightweight follow-up call fetches 14-day traffic & disambiguation flags
                    // so popular primary entities (e.g. "Dragon Ball Z") naturally beat niche acronyms ("dBZ (meteorology)").
                    let mut views_by_title: HashMap<String, u64> = HashMap::new();
                    let mut disambigs: HashSet<String> = HashSet::new();
                    if !titles.is_empty() {
                        let pv_url = format!(
                            "https://{wiki_lang}.wikipedia.org/w/api.php?action=query&titles={}&prop=pageviews|pageprops&pvipdays=14&format=json",
                            url_encode(&titles.join("|"))
                        );
                        if let Ok(pv_resp) = self.api_client.get(&pv_url).timeout(Duration::from_millis(1400)).send().await
                            && pv_resp.status().is_success()
                            && let Ok(pv_txt) = pv_resp.text().await
                            && let Ok(pv_v) = serde_json::from_str::<serde_json::Value>(&pv_txt)
                            && let Some(pages) = pv_v.pointer("/query/pages").and_then(|x| x.as_object())
                        {
                            for pg in pages.values() {
                                let t = pg.get("title").and_then(|x| x.as_str()).unwrap_or("");
                                if t.is_empty() {
                                    continue;
                                }
                                // Key on exact MediaWiki title so all-caps disambiguation pages (e.g. "GOLD")
                                // never drop or overwrite the real primary article ("Gold").
                                if pg.pointer("/pageprops/disambiguation").is_some() {
                                    disambigs.insert(t.to_string());
                                    continue;
                                }
                                let sum: u64 = pg
                                    .get("pageviews")
                                    .and_then(|x| x.as_object())
                                    .map(|m| m.values().filter_map(|v| v.as_u64()).sum())
                                    .unwrap_or(0);
                                views_by_title.insert(t.to_string(), sum);
                            }
                        }
                    }

                    let mut views_by_url: HashMap<String, u64> = HashMap::new();
                    let mut ranked: Vec<(f64, WebResult)> = Vec::new();
                    for (idx, item) in raw_items {
                        if disambigs.contains(&item.title) {
                            continue;
                        }
                        let views = views_by_title.get(&item.title).copied().unwrap_or(0);
                        views_by_url.insert(canonical_dedup_key(&item.url), views);
                        let rank_score = (1.0 / (1.0 + idx as f64 * 0.25)) + (views as f64 + 10.0).log10() * 0.85;
                        ranked.push((rank_score, item));
                    }
                    ranked.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
                    let items: Vec<WebResult> = ranked.into_iter().map(|(_, it)| it).take(4).collect();
                    let ms = t0.elapsed().as_millis() as u64;
                    let count = items.len();
                    (items, dym, views_by_url, ProviderStatus { name: name.to_string(), ok: true, count, ms })
                }
                Err(_) => {
                    let ms = t0.elapsed().as_millis() as u64;
                    self.health.record_fail(name);
                    (Vec::new(), None, HashMap::new(), ProviderStatus { name: name.to_string(), ok: false, count: 0, ms })
                }
            },
            _ => {
                let ms = t0.elapsed().as_millis() as u64;
                self.health.record_fail(name);
                (Vec::new(), None, HashMap::new(), ProviderStatus { name: name.to_string(), ok: false, count: 0, ms })
            }
        }
    }

    async fn fetch_ddg_instant_answer(&self, q: &str) -> Option<KnowledgePanel> {
        let url = format!(
            "https://api.duckduckgo.com/?q={}&format=json&no_html=1&skip_disambig=1",
            url_encode(q)
        );
        let text = self.api_client.get(&url).send().await.ok()?.text().await.ok()?;
        let v: serde_json::Value = serde_json::from_str(&text).ok()?;
        let heading = v.get("Heading").and_then(|x| x.as_str()).unwrap_or("").trim();
        let abs = v.get("AbstractText").and_then(|x| x.as_str()).unwrap_or("").trim();
        if heading.is_empty() || abs.is_empty() {
            return None;
        }
        let img = v
            .get("Image")
            .and_then(|x| x.as_str())
            .filter(|s| !s.is_empty())
            .map(|s| {
                if s.starts_with('/') {
                    format!("https://duckduckgo.com{s}")
                } else {
                    s.to_string()
                }
            })
            .filter(|s| is_safe_http_url(s));
        let wiki_url = v
            .get("AbstractURL")
            .and_then(|x| x.as_str())
            .filter(|s| is_safe_http_url(s))
            .map(str::to_string);
        let mut official_url = None;
        let mut facts = Vec::new();
        if let Some(content) = v.pointer("/Infobox/content").and_then(|x| x.as_array()) {
            for row in content {
                let label = row.get("label").and_then(|x| x.as_str()).unwrap_or("").trim();
                let val_str = row.get("value").and_then(|x| x.as_str()).unwrap_or("").trim();
                if label.is_empty() || val_str.is_empty() {
                    continue;
                }
                if label.eq_ignore_ascii_case("Website") && official_url.is_none() {
                    let cand = if val_str.starts_with("http") {
                        val_str.to_string()
                    } else {
                        format!("https://{val_str}")
                    };
                    if is_safe_http_url(&cand) {
                        official_url = Some(cand);
                    }
                }
                if facts.len() < 7 {
                    facts.push((label.to_string(), val_str.to_string()));
                }
            }
        }
        let mut related = Vec::new();
        if let Some(arr) = v.get("RelatedTopics").and_then(|x| x.as_array()) {
            for rt in arr {
                if related.len() >= 6 {
                    break;
                }
                if let Some(txt) = rt.get("Text").and_then(|x| x.as_str()) {
                    let short = txt.split(" - ").next().unwrap_or(txt).trim();
                    if short.len() >= 2 && short.len() <= 45 {
                        related.push(short.to_string());
                    }
                }
            }
        }
        Some(KnowledgePanel {
            title: heading.to_string(),
            subtitle: v
                .get("AbstractSource")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string(),
            description: abs.to_string(),
            image_url: img,
            wiki_url,
            official_url,
            facts,
            related,
        })
    }

    async fn fetch_wikipedia_summary(&self, title: &str, locale: &UserLocale) -> Option<KnowledgePanel> {
        let wiki_lang = locale.wiki_lang();
        let slug = url_encode(&title.replace(' ', "_"));
        let url = format!("https://{wiki_lang}.wikipedia.org/api/rest_v1/page/summary/{slug}");
        let text = self.api_client.get(&url).send().await.ok()?.text().await.ok()?;
        let v: serde_json::Value = serde_json::from_str(&text).ok()?;
        if v.get("type").and_then(|x| x.as_str()) == Some("disambiguation") {
            return None;
        }
        let extract = v.get("extract").and_then(|x| x.as_str()).unwrap_or("").trim();
        if extract.is_empty() {
            return None;
        }
        let img = v
            .pointer("/thumbnail/source")
            .and_then(|x| x.as_str())
            .filter(|s| is_safe_http_url(s))
            .map(str::to_string);
        let wiki_url = v
            .pointer("/content_urls/desktop/page")
            .and_then(|x| x.as_str())
            .filter(|s| is_safe_http_url(s))
            .map(str::to_string);
        Some(KnowledgePanel {
            title: v.get("title").and_then(|x| x.as_str()).unwrap_or(title).to_string(),
            subtitle: v.get("description").and_then(|x| x.as_str()).unwrap_or("Wikipedia").to_string(),
            description: extract.to_string(),
            image_url: img,
            wiki_url,
            official_url: None,
            facts: Vec::new(),
            related: Vec::new(),
        })
    }

    async fn fetch_weather(&self, city: &str) -> Option<InstantAnswer> {
        let geo_url = format!(
            "https://geocoding-api.open-meteo.com/v1/search?name={}&count=1&format=json",
            url_encode(city)
        );
        let geo_txt = self.api_client.get(&geo_url).send().await.ok()?.text().await.ok()?;
        let geo: serde_json::Value = serde_json::from_str(&geo_txt).ok()?;
        let place = geo.pointer("/results/0")?;
        let lat = place.get("latitude")?.as_f64()?;
        let lon = place.get("longitude")?.as_f64()?;
        let name = place.get("name").and_then(|x| x.as_str()).unwrap_or(city).to_string();
        let country = place.get("country").and_then(|x| x.as_str()).unwrap_or("").to_string();

        let fc_url = format!(
            "https://api.open-meteo.com/v1/forecast?latitude={lat}&longitude={lon}&current=temperature_2m,relative_humidity_2m,apparent_temperature,weather_code,wind_speed_10m&daily=weather_code,temperature_2m_max,temperature_2m_min&timezone=auto&forecast_days=5"
        );
        let fc_txt = self.api_client.get(&fc_url).send().await.ok()?.text().await.ok()?;
        let fc: serde_json::Value = serde_json::from_str(&fc_txt).ok()?;
        let cur = fc.get("current")?;
        let code = cur.get("weather_code").and_then(|x| x.as_i64()).unwrap_or(0) as i32;
        let (condition, icon) = wmo_weather_desc(code);

        let mut forecast = Vec::new();
        if let (Some(dates), Some(codes), Some(maxs), Some(mins)) = (
            fc.pointer("/daily/time").and_then(|x| x.as_array()),
            fc.pointer("/daily/weather_code").and_then(|x| x.as_array()),
            fc.pointer("/daily/temperature_2m_max").and_then(|x| x.as_array()),
            fc.pointer("/daily/temperature_2m_min").and_then(|x| x.as_array()),
        ) {
            for i in 0..dates.len().min(5) {
                let dcode = codes.get(i).and_then(|x| x.as_i64()).unwrap_or(0) as i32;
                let (dcond, dicon) = wmo_weather_desc(dcode);
                forecast.push(ForecastDay {
                    date: dates[i].as_str().unwrap_or("").to_string(),
                    code: dcode,
                    condition: dcond.to_string(),
                    icon: dicon.to_string(),
                    temp_max_c: maxs.get(i).and_then(|x| x.as_f64()).unwrap_or(0.0),
                    temp_min_c: mins.get(i).and_then(|x| x.as_f64()).unwrap_or(0.0),
                });
            }
        }

        Some(InstantAnswer::Weather {
            city: name,
            country,
            temp_c: cur.get("temperature_2m").and_then(|x| x.as_f64()).unwrap_or(0.0),
            feels_like_c: cur.get("apparent_temperature").and_then(|x| x.as_f64()).unwrap_or(0.0),
            humidity: cur.get("relative_humidity_2m").and_then(|x| x.as_f64()).unwrap_or(0.0),
            wind_kmh: cur.get("wind_speed_10m").and_then(|x| x.as_f64()).unwrap_or(0.0),
            code,
            condition: condition.to_string(),
            icon: icon.to_string(),
            forecast,
        })
    }

    async fn fetch_currency(
        &self,
        amount: f64,
        from_code: &str,
        to_code: &str,
    ) -> Option<InstantAnswer> {
        let cached = self.cache.fx.lock().ok().and_then(|m| {
            m.get(from_code)
                .filter(|(ts, _, _)| ts.elapsed() < FX_CACHE_TTL)
                .map(|(_, d, r)| (d.clone(), r.clone()))
        });
        let (date, mut rates) = if let Some(pair) = cached {
            pair
        } else {
            let url = format!("https://api.frankfurter.app/latest?from={from_code}");
            let txt = self.api_client.get(&url).send().await.ok()?.text().await.ok()?;
            let v: serde_json::Value = serde_json::from_str(&txt).ok()?;
            let date = v.get("date").and_then(|x| x.as_str()).unwrap_or("").to_string();
            let mut map = HashMap::new();
            map.insert(from_code.to_string(), 1.0);
            if let Some(obj) = v.get("rates").and_then(|x| x.as_object()) {
                for (k, val) in obj {
                    if let Some(f) = val.as_f64() {
                        map.insert(k.clone(), f);
                    }
                }
            }
            if let Ok(mut fx) = self.cache.fx.lock() {
                fx.insert(from_code.to_string(), (Instant::now(), date.clone(), map.clone()));
            }
            (date, map)
        };
        let rate = *rates.get(to_code)?;
        rates.entry(from_code.to_string()).or_insert(1.0);
        Some(InstantAnswer::Currency {
            amount,
            from_code: from_code.to_string(),
            to_code: to_code.to_string(),
            rate,
            result: amount * rate,
            date,
            rates,
        })
    }

    async fn fetch_dictionary(&self, word: &str) -> Option<InstantAnswer> {
        let url = format!(
            "https://api.dictionaryapi.dev/api/v2/entries/en/{}",
            url_encode(word)
        );
        let txt = self.api_client.get(&url).send().await.ok()?.text().await.ok()?;
        let arr: serde_json::Value = serde_json::from_str(&txt).ok()?;
        let entry = arr.get(0)?;
        let display_word = entry.get("word").and_then(|x| x.as_str()).unwrap_or(word).to_string();
        let mut phonetic = entry
            .get("phonetic")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string();
        let mut audio_url = None;
        if let Some(phs) = entry.get("phonetics").and_then(|x| x.as_array()) {
            for p in phs {
                if phonetic.is_empty()
                    && let Some(t) = p.get("text").and_then(|x| x.as_str())
                    && !t.is_empty()
                {
                    phonetic = t.to_string();
                }
                if audio_url.is_none()
                    && let Some(a) = p.get("audio").and_then(|x| x.as_str())
                    && is_safe_http_url(a)
                {
                    audio_url = Some(a.to_string());
                }
            }
        }
        let mut meanings = Vec::new();
        if let Some(ms) = entry.get("meanings").and_then(|x| x.as_array()) {
            for m in ms.iter().take(3) {
                let pos = m.get("partOfSpeech").and_then(|x| x.as_str()).unwrap_or("").to_string();
                let mut defs = Vec::new();
                if let Some(ds) = m.get("definitions").and_then(|x| x.as_array()) {
                    for d in ds.iter().take(3) {
                        if let Some(txt) = d.get("definition").and_then(|x| x.as_str()) {
                            defs.push(DictionaryDefinition {
                                definition: txt.to_string(),
                                example: d.get("example").and_then(|x| x.as_str()).map(str::to_string),
                            });
                        }
                    }
                }
                let synonyms: Vec<String> = m
                    .get("synonyms")
                    .and_then(|x| x.as_array())
                    .map(|a| {
                        a.iter()
                            .filter_map(|x| x.as_str().map(str::to_string))
                            .take(6)
                            .collect()
                    })
                    .unwrap_or_default();
                if !defs.is_empty() {
                    meanings.push(DictionaryMeaning {
                        part_of_speech: pos,
                        definitions: defs,
                        synonyms,
                    });
                }
            }
        }
        if meanings.is_empty() {
            return None;
        }
        Some(InstantAnswer::Dictionary {
            word: display_word,
            phonetic,
            audio_url,
            meanings,
        })
    }

    async fn fetch_bing_images(
        &self,
        q: &str,
        safesearch: &str,
        page: u32,
        locale: &UserLocale,
    ) -> (Vec<ImageResult>, ProviderStatus) {
        let name = "Bing Images";
        let t0 = Instant::now();
        let first = (page.saturating_sub(1) * 28) + 1;
        let adlt = match safesearch.to_ascii_lowercase().as_str() {
            "strict" => "strict",
            "off" => "off",
            _ => "moderate",
        };
        let url = format!(
            "https://www.bing.com/images/search?q={}&{}&first={first}&adlt={adlt}&form=HDRSC3",
            url_encode(q),
            locale.bing_mkt_params(),
        );
        let res = self
            .client
            .get(&url)
            .header("Accept-Language", locale.accept_language())
            .send()
            .await;
        let ms = t0.elapsed().as_millis() as u64;
        match res {
            Ok(resp) if resp.status().is_success() => match resp.text().await {
                Ok(html) => {
                    let items = parse_bing_images_html(&html);
                    let count = items.len();
                    (items, ProviderStatus { name: name.to_string(), ok: count > 0, count, ms })
                }
                Err(_) => (Vec::new(), ProviderStatus { name: name.to_string(), ok: false, count: 0, ms }),
            },
            _ => (Vec::new(), ProviderStatus { name: name.to_string(), ok: false, count: 0, ms }),
        }
    }

    async fn fetch_openverse_images(&self, q: &str, page: u32) -> (Vec<ImageResult>, ProviderStatus) {
        let name = "Openverse";
        let t0 = Instant::now();
        let url = format!(
            "https://api.openverse.org/v1/images/?q={}&page={page}&page_size=18",
            url_encode(q)
        );
        let res = self.api_client.get(&url).send().await;
        let ms = t0.elapsed().as_millis() as u64;
        match res {
            Ok(resp) if resp.status().is_success() => match resp.text().await {
                Ok(txt) => {
                    let Ok(v) = serde_json::from_str::<serde_json::Value>(&txt) else {
                        return (Vec::new(), ProviderStatus { name: name.to_string(), ok: false, count: 0, ms });
                    };
                    let mut out = Vec::new();
                    if let Some(arr) = v.get("results").and_then(|x| x.as_array()) {
                        for it in arr {
                            let img = it.get("url").and_then(|x| x.as_str()).unwrap_or("");
                            if !is_safe_http_url(img) {
                                continue;
                            }
                            let thumb = it.get("thumbnail").and_then(|x| x.as_str()).unwrap_or(img);
                            let page_url = it.get("foreign_landing_url").and_then(|x| x.as_str()).unwrap_or(img);
                            out.push(ImageResult {
                                title: it.get("title").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                                image_url: img.to_string(),
                                thumb_url: if is_safe_http_url(thumb) { thumb.to_string() } else { img.to_string() },
                                page_url: if is_safe_http_url(page_url) { page_url.to_string() } else { img.to_string() },
                                domain: domain_from_url(page_url),
                                width: it.get("width").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
                                height: it.get("height").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
                                source: "Openverse".to_string(),
                            });
                        }
                    }
                    let count = out.len();
                    (out, ProviderStatus { name: name.to_string(), ok: count > 0, count, ms })
                }
                Err(_) => (Vec::new(), ProviderStatus { name: name.to_string(), ok: false, count: 0, ms }),
            },
            _ => (Vec::new(), ProviderStatus { name: name.to_string(), ok: false, count: 0, ms }),
        }
    }

    async fn fetch_youtube_videos(&self, q: &str, locale: &UserLocale) -> (Vec<VideoResult>, ProviderStatus) {
        let name = "YouTube";
        let t0 = Instant::now();
        let url = format!(
            "https://www.youtube.com/results?search_query={}",
            url_encode(q)
        );
        let res = self
            .client
            .get(&url)
            .header("Accept-Language", locale.accept_language())
            .send()
            .await;
        let ms = t0.elapsed().as_millis() as u64;
        match res {
            Ok(resp) if resp.status().is_success() => match resp.text().await {
                Ok(html) => {
                    let items = parse_youtube_videos_html(&html);
                    let count = items.len();
                    (items, ProviderStatus { name: name.to_string(), ok: count > 0, count, ms })
                }
                Err(_) => (Vec::new(), ProviderStatus { name: name.to_string(), ok: false, count: 0, ms }),
            },
            _ => (Vec::new(), ProviderStatus { name: name.to_string(), ok: false, count: 0, ms }),
        }
    }

    async fn fetch_bing_videos(&self, q: &str, safesearch: &str, locale: &UserLocale) -> (Vec<VideoResult>, ProviderStatus) {
        let name = "Bing Videos";
        let t0 = Instant::now();
        let adlt = match safesearch.to_ascii_lowercase().as_str() {
            "strict" => "strict",
            "off" => "off",
            _ => "moderate",
        };
        let url = format!(
            "https://www.bing.com/videos/search?q={}&{}&adlt={adlt}&form=HDRSC4",
            url_encode(q),
            locale.bing_mkt_params(),
        );
        let res = self
            .client
            .get(&url)
            .header("Accept-Language", locale.accept_language())
            .send()
            .await;
        let ms = t0.elapsed().as_millis() as u64;
        match res {
            Ok(resp) if resp.status().is_success() => match resp.text().await {
                Ok(html) => {
                    let items = parse_bing_videos_html(&html);
                    let count = items.len();
                    (items, ProviderStatus { name: name.to_string(), ok: count > 0, count, ms })
                }
                Err(_) => (Vec::new(), ProviderStatus { name: name.to_string(), ok: false, count: 0, ms }),
            },
            _ => (Vec::new(), ProviderStatus { name: name.to_string(), ok: false, count: 0, ms }),
        }
    }

    async fn fetch_bing_news(&self, q: &str, locale: &UserLocale) -> (Vec<NewsResult>, ProviderStatus) {
        let name = "Bing News";
        let t0 = Instant::now();
        let url = if q.trim().is_empty() {
            format!("https://www.bing.com/news/search?q=top+stories&{}&format=rss", locale.bing_mkt_params())
        } else {
            format!("https://www.bing.com/news/search?q={}&{}&format=rss", url_encode(q), locale.bing_mkt_params())
        };
        let res = self
            .client
            .get(&url)
            .header("Accept-Language", locale.accept_language())
            .send()
            .await;
        let ms = t0.elapsed().as_millis() as u64;
        match res {
            Ok(resp) if resp.status().is_success() => match resp.text().await {
                Ok(xml) => {
                    let items = parse_news_rss(&xml, true);
                    let count = items.len();
                    (items, ProviderStatus { name: name.to_string(), ok: count > 0, count, ms })
                }
                Err(_) => (Vec::new(), ProviderStatus { name: name.to_string(), ok: false, count: 0, ms }),
            },
            _ => (Vec::new(), ProviderStatus { name: name.to_string(), ok: false, count: 0, ms }),
        }
    }

    async fn fetch_google_news(&self, q: &str, locale: &UserLocale) -> (Vec<NewsResult>, ProviderStatus) {
        let name = "Google News";
        let t0 = Instant::now();
        let gn_params = locale.google_news_params();
        let url = if q.trim().is_empty() {
            format!("https://news.google.com/rss?{gn_params}")
        } else {
            format!(
                "https://news.google.com/rss/search?q={}&{gn_params}",
                url_encode(q)
            )
        };
        let res = self.api_client.get(&url).send().await;
        let ms = t0.elapsed().as_millis() as u64;
        match res {
            Ok(resp) if resp.status().is_success() => match resp.text().await {
                Ok(xml) => {
                    let items = parse_news_rss(&xml, false);
                    let count = items.len();
                    (items, ProviderStatus { name: name.to_string(), ok: count > 0, count, ms })
                }
                Err(_) => (Vec::new(), ProviderStatus { name: name.to_string(), ok: false, count: 0, ms }),
            },
            _ => (Vec::new(), ProviderStatus { name: name.to_string(), ok: false, count: 0, ms }),
        }
    }

    async fn fetch_github_repos(&self, q: &str) -> (Vec<CodeResult>, ProviderStatus) {
        let name = "GitHub";
        let t0 = Instant::now();
        let url = format!(
            "https://api.github.com/search/repositories?q={}&per_page=8",
            url_encode(q)
        );
        let res = self
            .api_client
            .get(&url)
            .header("Accept", "application/vnd.github+json")
            .send()
            .await;
        let ms = t0.elapsed().as_millis() as u64;
        match res {
            Ok(resp) if resp.status().is_success() => match resp.text().await {
                Ok(txt) => {
                    let Ok(v) = serde_json::from_str::<serde_json::Value>(&txt) else {
                        return (Vec::new(), ProviderStatus { name: name.to_string(), ok: false, count: 0, ms });
                    };
                    let mut out = Vec::new();
                    if let Some(arr) = v.get("items").and_then(|x| x.as_array()) {
                        for it in arr {
                            let Some(html_url) = it.get("html_url").and_then(|x| x.as_str()) else {
                                continue;
                            };
                            let tags = it
                                .get("topics")
                                .and_then(|x| x.as_array())
                                .map(|a| a.iter().filter_map(|t| t.as_str().map(str::to_string)).take(4).collect())
                                .unwrap_or_default();
                            out.push(CodeResult {
                                kind: "github".to_string(),
                                title: it.get("full_name").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                                url: html_url.to_string(),
                                description: it.get("description").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                                language: it.get("language").and_then(|x| x.as_str()).map(str::to_string),
                                stars: it.get("stargazers_count").and_then(|x| x.as_u64()),
                                score: None,
                                answers: None,
                                answered: false,
                                tags,
                                updated: it.get("pushed_at").and_then(|x| x.as_str()).map(|s| s.chars().take(10).collect()),
                            });
                        }
                    }
                    let count = out.len();
                    (out, ProviderStatus { name: name.to_string(), ok: count > 0, count, ms })
                }
                Err(_) => (Vec::new(), ProviderStatus { name: name.to_string(), ok: false, count: 0, ms }),
            },
            _ => (Vec::new(), ProviderStatus { name: name.to_string(), ok: false, count: 0, ms }),
        }
    }

    async fn fetch_stackoverflow(&self, q: &str) -> (Vec<CodeResult>, ProviderStatus) {
        let name = "Stack Overflow";
        let t0 = Instant::now();
        let url = format!(
            "https://api.stackexchange.com/2.3/search/advanced?order=desc&sort=relevance&q={}&site=stackoverflow&pagesize=8",
            url_encode(q)
        );
        let res = self.api_client.get(&url).send().await;
        let ms = t0.elapsed().as_millis() as u64;
        match res {
            Ok(resp) if resp.status().is_success() => match resp.text().await {
                Ok(txt) => {
                    let Ok(v) = serde_json::from_str::<serde_json::Value>(&txt) else {
                        return (Vec::new(), ProviderStatus { name: name.to_string(), ok: false, count: 0, ms });
                    };
                    let mut out = Vec::new();
                    if let Some(arr) = v.get("items").and_then(|x| x.as_array()) {
                        for it in arr {
                            let Some(link) = it.get("link").and_then(|x| x.as_str()) else {
                                continue;
                            };
                            let tags = it
                                .get("tags")
                                .and_then(|x| x.as_array())
                                .map(|a| a.iter().filter_map(|t| t.as_str().map(str::to_string)).take(4).collect())
                                .unwrap_or_default();
                            out.push(CodeResult {
                                kind: "stackoverflow".to_string(),
                                title: decode_html_entities(it.get("title").and_then(|x| x.as_str()).unwrap_or("")),
                                url: link.to_string(),
                                description: String::new(),
                                language: None,
                                stars: None,
                                score: it.get("score").and_then(|x| x.as_i64()),
                                answers: it.get("answer_count").and_then(|x| x.as_u64()),
                                answered: it.get("is_answered").and_then(|x| x.as_bool()).unwrap_or(false),
                                tags,
                                updated: None,
                            });
                        }
                    }
                    let count = out.len();
                    (out, ProviderStatus { name: name.to_string(), ok: count > 0, count, ms })
                }
                Err(_) => (Vec::new(), ProviderStatus { name: name.to_string(), ok: false, count: 0, ms }),
            },
            _ => (Vec::new(), ProviderStatus { name: name.to_string(), ok: false, count: 0, ms }),
        }
    }

    async fn fetch_hn_stories(&self, q: &str) -> (Vec<DiscussionResult>, ProviderStatus) {
        let name = "Hacker News";
        let t0 = Instant::now();
        let url = format!(
            "https://hn.algolia.com/api/v1/search?query={}&hitsPerPage=10",
            url_encode(q)
        );
        let res = self.api_client.get(&url).send().await;
        let ms = t0.elapsed().as_millis() as u64;
        match res {
            Ok(resp) if resp.status().is_success() => match resp.text().await {
                Ok(txt) => {
                    let Ok(v) = serde_json::from_str::<serde_json::Value>(&txt) else {
                        return (Vec::new(), ProviderStatus { name: name.to_string(), ok: false, count: 0, ms });
                    };
                    let mut out = Vec::new();
                    if let Some(arr) = v.get("hits").and_then(|x| x.as_array()) {
                        for it in arr {
                            let oid = it.get("objectID").and_then(|x| x.as_str()).unwrap_or("");
                            let title = it
                                .get("title")
                                .or_else(|| it.get("story_title"))
                                .and_then(|x| x.as_str())
                                .unwrap_or("");
                            if title.is_empty() {
                                continue;
                            }
                            let hn_url = format!("https://news.ycombinator.com/item?id={oid}");
                            let ext_url = it
                                .get("url")
                                .and_then(|x| x.as_str())
                                .filter(|s| is_safe_http_url(s))
                                .unwrap_or(&hn_url);
                            out.push(DiscussionResult {
                                kind: "hn".to_string(),
                                title: title.to_string(),
                                domain: domain_from_url(ext_url),
                                url: ext_url.to_string(),
                                comments_url: if oid.is_empty() { None } else { Some(hn_url) },
                                author: it.get("author").and_then(|x| x.as_str()).map(str::to_string),
                                points: it.get("points").and_then(|x| x.as_i64()),
                                comments: it.get("num_comments").and_then(|x| x.as_u64()),
                                published: it.get("created_at").and_then(|x| x.as_str()).map(|s| s.chars().take(10).collect()),
                                snippet: String::new(),
                            });
                        }
                    }
                    let count = out.len();
                    (out, ProviderStatus { name: name.to_string(), ok: count > 0, count, ms })
                }
                Err(_) => (Vec::new(), ProviderStatus { name: name.to_string(), ok: false, count: 0, ms }),
            },
            _ => (Vec::new(), ProviderStatus { name: name.to_string(), ok: false, count: 0, ms }),
        }
    }

    pub async fn fetch_headlines(&self, locale: &UserLocale) -> Vec<NewsResult> {
        if let Ok(g) = self.cache.headlines.lock()
            && let Some((ts, items)) = g.get(&locale.tag)
            && ts.elapsed() < HEADLINES_CACHE_TTL
        {
            return items.clone();
        }
        let (bn, _) = self.fetch_bing_news("", locale).await;
        let items = if !bn.is_empty() {
            bn
        } else {
            let (gn, _) = self.fetch_google_news("", locale).await;
            gn
        };
        let top: Vec<NewsResult> = dedupe_news(items).into_iter().take(6).collect();
        if !top.is_empty()
            && let Ok(mut g) = self.cache.headlines.lock()
        {
            g.insert(locale.tag.clone(), (Instant::now(), top.clone()));
        }
        top
    }

    pub async fn suggest(&self, req: SuggestRequest) -> SuggestResponsePayload {
        let locale = resolve_locale(&req.language);
        let q = req.query.trim().to_string();
        let ql = q.to_ascii_lowercase();
        let mut items: Vec<SuggestionItem> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();

        if q.is_empty() {
            for rq in req.recent_queries.iter().take(6) {
                items.push(SuggestionItem {
                    kind: "recent".to_string(),
                    text: rq.clone(),
                    subtitle: "Recent search".to_string(),
                    url: None,
                });
            }
            return SuggestResponsePayload { query: q, items };
        }

        // Instant calculator / unit preview right in autocomplete.
        match try_local_instant_answer(&q) {
            Some(InstantAnswer::Calculator { result, note, .. }) => {
                items.push(SuggestionItem {
                    kind: "calc".to_string(),
                    text: format!("= {result}"),
                    subtitle: note,
                    url: None,
                });
            }
            Some(InstantAnswer::Unit {
                result_text,
                to_unit,
                category,
                ..
            }) => {
                items.push(SuggestionItem {
                    kind: "unit".to_string(),
                    text: format!("= {result_text} {to_unit}"),
                    subtitle: category,
                    url: None,
                });
            }
            Some(InstantAnswer::Color { hex, r, g, b, .. }) => {
                items.push(SuggestionItem {
                    kind: "calc".to_string(),
                    text: format!("{hex}  ·  rgb({r}, {g}, {b})"),
                    subtitle: "Color".to_string(),
                    url: None,
                });
            }
            _ => {}
        }

        // Bang completions when typing `!`.
        if let Some(prefix) = ql.strip_prefix('!') {
            let bp = prefix.split_whitespace().next().unwrap_or("");
            for b in BANG_TABLE {
                if bp.is_empty() || b.trigger.starts_with(bp) || b.name.to_ascii_lowercase().starts_with(bp) {
                    items.push(SuggestionItem {
                        kind: "bang".to_string(),
                        text: format!("!{} ", b.trigger),
                        subtitle: b.name.to_string(),
                        url: Some(b.home.to_string()),
                    });
                    if items.len() >= 8 {
                        break;
                    }
                }
            }
            return SuggestResponsePayload { query: q, items };
        }

        // Matching recent queries (prefix / word-boundary preference, capped at 3 so Google Suggest stays prominent).
        let mut recent_added = 0usize;
        for rq in &req.recent_queries {
            if recent_added >= 3 || items.len() >= 8 {
                break;
            }
            let rql = rq.to_ascii_lowercase();
            let matches_recent = rql.starts_with(&ql)
                || rql.contains(&format!(" {ql}"))
                || (ql.len() >= 3 && rql.contains(&ql));
            if matches_recent && seen.insert(format!("q:{rql}")) {
                items.push(SuggestionItem {
                    kind: "recent".to_string(),
                    text: rq.clone(),
                    subtitle: "Recent".to_string(),
                    url: None,
                });
                recent_added += 1;
            }
        }

        // Local bookmarks & history matches.
        for b in &req.bookmarks {
            if items.len() >= 9 {
                break;
            }
            if b.title.to_ascii_lowercase().contains(&ql) || b.url.to_ascii_lowercase().contains(&ql) {
                let k = canonical_dedup_key(&b.url);
                if seen.insert(k) {
                    items.push(SuggestionItem {
                        kind: "bookmark".to_string(),
                        text: if b.title.is_empty() { b.url.clone() } else { b.title.clone() },
                        subtitle: display_breadcrumb(&b.url),
                        url: Some(b.url.clone()),
                    });
                }
            }
        }
        for h in req.history.iter().take(100) {
            if items.len() >= 9 {
                break;
            }
            if !h.url.starts_with("grid://")
                && (h.title.to_ascii_lowercase().contains(&ql) || h.url.to_ascii_lowercase().contains(&ql))
            {
                let k = canonical_dedup_key(&h.url);
                if seen.insert(k) {
                    items.push(SuggestionItem {
                        kind: "history".to_string(),
                        text: if h.title.is_empty() { h.url.clone() } else { h.title.clone() },
                        subtitle: display_breadcrumb(&h.url),
                        url: Some(h.url.clone()),
                    });
                }
            }
        }

        // Remote autocomplete: Google Suggest primary (avoids bursting DDG on keystrokes); DDG fallback if empty.
        if !q.starts_with("http://") && !q.starts_with("https://") && !q.starts_with("grid://") {
            let mut remote = self.fetch_google_suggest(&q, &locale, Duration::from_millis(1600)).await;
            if remote.is_empty() {
                let ac_url = format!(
                    "https://duckduckgo.com/ac/?q={}&type=list",
                    url_encode(&q)
                );
                if let Ok(resp) = self.api_client.get(&ac_url).timeout(Duration::from_millis(1200)).send().await
                    && resp.status() == reqwest::StatusCode::OK
                    && let Ok(txt) = resp.text().await
                {
                    remote = parse_google_suggest_json(&txt);
                }
            }
            for st in remote {
                if items.len() >= 10 {
                    break;
                }
                let key = format!("q:{}", st.to_ascii_lowercase());
                if !st.eq_ignore_ascii_case(&q) && seen.insert(key) {
                    items.push(SuggestionItem {
                        kind: "query".to_string(),
                        text: st,
                        subtitle: String::new(),
                        url: None,
                    });
                }
            }
        }

        SuggestResponsePayload { query: q, items }
    }
}

fn damerau_levenshtein(a: &str, b: &str) -> usize {
    let ac: Vec<char> = a.chars().collect();
    let bc: Vec<char> = b.chars().collect();
    let n = ac.len();
    let m = bc.len();
    if n == 0 {
        return m;
    }
    if m == 0 {
        return n;
    }
    let mut dp = vec![vec![0usize; m + 1]; n + 1];
    for (i, row) in dp.iter_mut().enumerate().take(n + 1) {
        row[0] = i;
    }
    for j in 0..=m {
        dp[0][j] = j;
    }
    for i in 1..=n {
        for j in 1..=m {
            let cost = usize::from(ac[i - 1] != bc[j - 1]);
            let mut best = (dp[i - 1][j] + 1)
                .min(dp[i][j - 1] + 1)
                .min(dp[i - 1][j - 1] + cost);
            if i > 1 && j > 1 && ac[i - 1] == bc[j - 2] && ac[i - 2] == bc[j - 1] {
                best = best.min(dp[i - 2][j - 2] + cost);
            }
            dp[i][j] = best;
        }
    }
    dp[n][m]
}

fn is_short_acronym_swap(a: &str, b: &str) -> bool {
    !a.contains(' ') && !b.contains(' ') && a.chars().count() <= 4 && b.chars().count() <= 4
}

pub fn select_did_you_mean(
    query: &str,
    bing_dym: Option<&str>,
    wiki_dym: Option<&str>,
    google_suggest: &[String],
    web_results: &[WebResult],
    wiki_items: &[WebResult],
) -> Option<String> {
    let q_trim = query.trim();
    let ql = q_trim.to_ascii_lowercase();
    if ql.is_empty() {
        return None;
    }
    let q_tokens: Vec<&str> = ql
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| !t.is_empty())
        .collect();
    if q_tokens.is_empty() {
        return None;
    }

    // 1. Intentional-query suppression: never nag users who typed a valid query/acronym.
    let q_prefix = format!("{ql} ");
    let gs_exact = google_suggest.iter().any(|s| s.trim().eq_ignore_ascii_case(&ql));
    let gs_prefix_count = google_suggest
        .iter()
        .filter(|s| s.trim().to_ascii_lowercase().starts_with(&q_prefix))
        .count();
    if gs_exact || gs_prefix_count >= 2 {
        return None;
    }

    let wiki_exact = wiki_items.iter().take(3).any(|w| {
        let base = w.title.split(" (").next().unwrap_or(&w.title).trim();
        base.eq_ignore_ascii_case(&ql)
    });
    if wiki_exact {
        return None;
    }

    let matched_web = web_results
        .iter()
        .take(6)
        .filter(|r| {
            let hay = format!("{} {} {}", r.title, r.domain, r.snippet).to_ascii_lowercase();
            let words: HashSet<&str> = hay
                .split(|c: char| !c.is_ascii_alphanumeric())
                .filter(|w| !w.is_empty())
                .collect();
            q_tokens.iter().all(|qt| words.contains(qt))
        })
        .count();
    if bing_dym.is_none() && matched_web >= 3 {
        return None;
    }

    // 2. Bing spelling correction (high precision).
    if let Some(b_raw) = bing_dym {
        let b = b_raw.trim();
        let bl = b.to_ascii_lowercase();
        if !b.is_empty()
            && !b.eq_ignore_ascii_case(q_trim)
            && !(is_short_acronym_swap(&ql, &bl) && matched_web >= 2)
        {
            return Some(b.to_string());
        }
    }

    // 3. Google Suggest auto-correction for genuine typos (e.g. "dragn ball z" -> "dragon ball z").
    if !gs_exact && gs_prefix_count == 0
        && let Some(first) = google_suggest.first()
    {
        let cand = first.trim();
        let cl = cand.to_ascii_lowercase();
        let q_words = q_tokens.len();
        let c_words = cl
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|t| !t.is_empty())
            .count();
        let dist = damerau_levenshtein(&ql, &cl);
        let q_len = ql.chars().count();
        let max_dist = if q_len <= 4 {
            1
        } else {
            (q_len / 3).clamp(1, 4)
        };
        if !cand.is_empty()
            && cl != ql
            && !cl.starts_with(&ql)
            && !is_short_acronym_swap(&ql, &cl)
            && c_words.abs_diff(q_words) <= 1
            && dist >= 1
            && dist <= max_dist
        {
            return Some(cand.to_string());
        }
    }

    // 4. Wikipedia spelling fallback (strictly guarded to avoid acronym/split false positives).
    if let Some(w_raw) = wiki_dym {
        let cand = w_raw.trim();
        let cl = cand.to_ascii_lowercase();
        let q_len = ql.chars().count();
        if !cand.is_empty()
            && cl != ql
            && q_len >= 5
            && matched_web < 2
            && !is_short_acronym_swap(&ql, &cl)
            && (cl.replace(' ', "") != ql.replace(' ', "") || matched_web == 0)
        {
            let gs_agrees = google_suggest.iter().any(|g| g.trim().eq_ignore_ascii_case(cand));
            let close_zero_hit = damerau_levenshtein(&ql, &cl) <= 2 && matched_web == 0;
            if gs_agrees || close_zero_hit {
                return Some(cand.to_string());
            }
        }
    }

    None
}

fn merge_knowledge_panel(
    ddg: Option<KnowledgePanel>,
    wiki: Option<KnowledgePanel>,
    top_wiki_views: u64,
    ddg_views: u64,
) -> Option<KnowledgePanel> {
    match (ddg, wiki) {
        (Some(mut d), Some(w)) => {
            let same_entity = d.title.eq_ignore_ascii_case(&w.title)
                || d.wiki_url.as_deref().is_some_and(|du| {
                    w.wiki_url
                        .as_deref()
                        .is_some_and(|wu| canonical_dedup_key(du) == canonical_dedup_key(wu))
                });
            // Never let a niche/disambiguated DDG Instant Answer (e.g. "dBZ (meteorology)")
            // override a far more popular primary Wikipedia entity (e.g. "Dragon Ball Z").
            if !same_entity && top_wiki_views > ddg_views.saturating_mul(2) {
                return Some(w);
            }
            if d.description.len() < w.description.len() && w.description.len() >= 60 {
                d.description = w.description;
            }
            if d.image_url.is_none() {
                d.image_url = w.image_url;
            }
            if d.wiki_url.is_none() {
                d.wiki_url = w.wiki_url;
            }
            if d.subtitle.is_empty() || d.subtitle == "Wikipedia" {
                d.subtitle = w.subtitle;
            }
            Some(d)
        }
        (Some(d), None) => Some(d),
        (None, Some(w)) => Some(w),
        (None, None) => None,
    }
}

fn wmo_weather_desc(code: i32) -> (&'static str, &'static str) {
    match code {
        0 => ("Clear sky", "sun"),
        1 => ("Mainly clear", "sun"),
        2 => ("Partly cloudy", "partly"),
        3 => ("Overcast", "cloud"),
        45 | 48 => ("Fog", "fog"),
        51 | 53 | 55 => ("Drizzle", "rain"),
        56 | 57 => ("Freezing drizzle", "sleet"),
        61 | 63 | 65 => ("Rain", "rain"),
        66 | 67 => ("Freezing rain", "sleet"),
        71 | 73 | 75 => ("Snow", "snow"),
        77 => ("Snow grains", "snow"),
        80 | 81 | 82 => ("Rain showers", "rain"),
        85 | 86 => ("Snow showers", "snow"),
        95 => ("Thunderstorm", "storm"),
        96 | 99 => ("Thunderstorm w/ hail", "storm"),
        _ => ("Fair", "cloud"),
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_query_and_bangs() {
        let p = parse_query("!yt rust async");
        assert_eq!(p.bang.as_ref().unwrap().bang, "!yt");
        assert_eq!(
            p.bang.as_ref().unwrap().url,
            "https://www.youtube.com/results?search_query=rust+async"
        );

        let p2 = parse_query("grid browser !gh");
        assert_eq!(p2.bang.as_ref().unwrap().bang, "!gh");
        assert!(p2.bang.as_ref().unwrap().url.contains("github.com/search?q=grid+browser"));

        let p3 = parse_query("!pacman");
        assert_eq!(p3.bang.as_ref().unwrap().url, "grid://arcade?play=1&game=pacman");

        let p4 = parse_query("\"memory safety\" site:rust-lang.org filetype:pdf -java intitle:book async");
        assert_eq!(p4.exact_phrases, vec!["memory safety"]);
        assert_eq!(p4.site_filter.as_deref(), Some("rust-lang.org"));
        assert_eq!(p4.filetype_filter.as_deref(), Some("pdf"));
        assert_eq!(p4.exclusions, vec!["java"]);
        assert_eq!(p4.intitle_terms, vec!["book"]);
        assert_eq!(p4.core, "memory safety async");
    }

    #[test]
    fn test_calculator_accuracy_and_guards() {
        match eval_calculator("2 + 3 * 4") {
            Some(InstantAnswer::Calculator { result, .. }) => assert_eq!(result, "14"),
            other => panic!("expected 14, got {other:?}"),
        }
        match eval_calculator("sqrt(144) + 2^5") {
            Some(InstantAnswer::Calculator { result, .. }) => assert_eq!(result, "44"),
            other => panic!("expected 44, got {other:?}"),
        }
        match eval_calculator("15% of 240") {
            Some(InstantAnswer::Calculator { result, .. }) => assert_eq!(result, "36"),
            other => panic!("expected 36, got {other:?}"),
        }
        match eval_calculator("200 + 15%") {
            Some(InstantAnswer::Calculator { result, .. }) => assert_eq!(result, "230"),
            other => panic!("expected 230, got {other:?}"),
        }
        match eval_calculator("5!") {
            Some(InstantAnswer::Calculator { result, .. }) => assert_eq!(result, "120"),
            other => panic!("expected 120, got {other:?}"),
        }
        match eval_calculator("0xff to dec") {
            Some(InstantAnswer::Calculator { result, .. }) => assert_eq!(result, "255"),
            other => panic!("expected 255, got {other:?}"),
        }
        match eval_calculator("42 to bin") {
            Some(InstantAnswer::Calculator { result, .. }) => assert_eq!(result, "0b101010"),
            other => panic!("expected 0b101010, got {other:?}"),
        }

        // Plain queries containing numbers must NEVER trigger calculator.
        for q in ["windows 11", "rust 2024", "iphone 16 pro", "2026 movies", "e", "12/25/2026"] {
            assert!(eval_calculator(q).is_none(), "{q} must not trigger calculator");
        }
    }

    #[test]
    fn test_units_color_time_and_utilities() {
        match eval_unit_conversion("100 km to miles") {
            Some(InstantAnswer::Unit { result, to_unit, .. }) => {
                assert_eq!(to_unit, "mi");
                assert!((result - 62.1371).abs() < 0.01);
            }
            other => panic!("expected miles, got {other:?}"),
        }
        match eval_unit_conversion("32 f to c") {
            Some(InstantAnswer::Unit { result, .. }) => assert!(result.abs() < 1e-6),
            other => panic!("expected 0°C, got {other:?}"),
        }
        match eval_unit_conversion("2 GiB to MiB") {
            Some(InstantAnswer::Unit { result, .. }) => assert!((result - 2048.0).abs() < 1e-6),
            other => panic!("expected 2048 MiB, got {other:?}"),
        }
        match parse_color_query("#df7d44") {
            Some(InstantAnswer::Color { hex, r, g, b, .. }) => {
                assert_eq!(hex, "#DF7D44");
                assert_eq!((r, g, b), (223, 125, 68));
            }
            other => panic!("expected color, got {other:?}"),
        }
        match eval_world_time("time in tokyo") {
            Some(InstantAnswer::WorldTime { label, offset_minutes, .. }) => {
                assert!(label.contains("Tokyo"));
                assert_eq!(offset_minutes, 540);
            }
            other => panic!("expected Tokyo time, got {other:?}"),
        }
        assert!(matches!(eval_utility_tool("flip a coin"), Some(InstantAnswer::Utility { tool, .. }) if tool == "coin"));
        assert!(matches!(eval_utility_tool("roll 2d6"), Some(InstantAnswer::Utility { tool, .. }) if tool == "dice"));
        assert!(matches!(eval_utility_tool("uuid"), Some(InstantAnswer::Utility { tool, .. }) if tool == "uuid"));
        match eval_utility_tool("base64 encode hello") {
            Some(InstantAnswer::Utility { value, .. }) => assert_eq!(value, "aGVsbG8="),
            other => panic!("expected base64, got {other:?}"),
        }
    }

    #[test]
    fn test_url_unwrapping_and_tracking_strip() {
        let bing_u = B64_URL_NOPAD.encode(b"https://rust-lang.org/learn?utm_source=bing&page=1");
        let bing_href = format!("https://www.bing.com/ck/a?!&amp;&amp;u=a1{bing_u}&amp;ntb=1");
        assert_eq!(
            unwrap_bing_url(&bing_href).as_deref(),
            Some("https://rust-lang.org/learn?page=1")
        );

        let ddg_href = "//duckduckgo.com/l/?uddg=https%3A%2F%2Fexample.com%2Fdoc%3Ffbclid%3Dabc%26id%3D42&amp;rut=123";
        assert_eq!(
            unwrap_ddg_url(ddg_href).as_deref(),
            Some("https://example.com/doc?id=42")
        );

        let news_href = "http://www.bing.com/news/apiclick.aspx?ref=FexRss&amp;url=https%3a%2f%2fbbc.com%2fnews%2f1%3futm_medium%3drss";
        assert_eq!(unwrap_bing_news_url(news_href), "https://bbc.com/news/1");
    }

    #[test]
    fn test_parsers_bing_ddg_images_youtube_rss() {
        let b_u = B64_URL_NOPAD.encode(b"https://rust-lang.org/");
        let bing_html = format!(
            r#"<ol><li class="b_algo"><div class="tptt">rust-lang.org</div><h2><a href="https://www.bing.com/ck/a?!&amp;u=a1{b_u}"><strong>Rust</strong> Language</a></h2><div class="b_caption"><p class="b_lineclamp2">A fast systems language.</p></div></li></ol><div class="b_rs"><ul><li><a href="/search?q=rust+book">rust book</a></li></ul></div>"#
        );
        let (items, _, rel) = parse_bing_web_html(&bing_html);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].url, "https://rust-lang.org/");
        assert_eq!(items[0].title, "Rust Language");
        assert_eq!(rel, vec!["rust book"]);

        let ddg_html = r#"
          <div class="result results_links result--ad"><a class="result__a" href="//duckduckgo.com/y.js?ad_domain=spam">Ad</a></div>
          <div class="result results_links"><h2 class="result__title"><a class="result__a" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Frust-lang.org%2F">Rust Lang</a></h2><a class="result__snippet">Empowering everyone.</a></div>
        "#;
        let ddg_items = parse_ddg_html(ddg_html);
        assert_eq!(ddg_items.len(), 1);
        assert_eq!(ddg_items[0].url, "https://rust-lang.org/");

        let img_html = r#"<a class="iusc" m="{&quot;murl&quot;:&quot;https://img.example.com/a.jpg&quot;,&quot;turl&quot;:&quot;https://th.example.com/t.jpg&quot;,&quot;purl&quot;:&quot;https://example.com/page&quot;,&quot;t&quot;:&quot;Sunset&quot;}"></a>"#;
        let imgs = parse_bing_images_html(img_html);
        assert_eq!(imgs.len(), 1);
        assert_eq!(imgs[0].image_url, "https://img.example.com/a.jpg");

        let yt_html = r#"{"videoRenderer":{"videoId":"BpPEoZW5IiY","title":{"runs":[{"text":"Learn Rust"}]},"longBylineText":{"runs":[{"text":"freeCodeCamp"}]},"lengthText":{"simpleText":"13:59:10"},"shortViewCountText":{"simpleText":"1.4M views"},"publishedTimeText":{"simpleText":"3y ago"}}}"#;
        let vids = parse_youtube_videos_html(yt_html);
        assert_eq!(vids.len(), 1);
        assert_eq!(vids[0].youtube_id.as_deref(), Some("BpPEoZW5IiY"));
        assert_eq!(vids[0].channel, "freeCodeCamp");

        let rss = r#"<rss><channel><item><title>Rust 2.0 Released</title><link>http://www.bing.com/news/apiclick.aspx?url=https%3A%2F%2Fnews.example.com%2Frust</link><description>Big release.</description><News:Source>Example News</News:Source></item><item><title>Rust 2.0 Released today</title><link>https://other.example.com/rust2</link><description>Duplicate headline.</description><source>Other</source></item></channel></rss>"#;
        let news = dedupe_news(parse_news_rss(rss, true));
        assert_eq!(news.len(), 1);
        assert_eq!(news[0].url, "https://news.example.com/rust");
    }

    #[test]
    fn test_fusion_consensus_and_domain_rules() {
        let mk = |url: &str, title: &str| WebResult {
            title: title.to_string(),
            url: url.to_string(),
            display_url: display_breadcrumb(url),
            site_name: domain_from_url(url),
            domain: domain_from_url(url),
            snippet: "rust programming language".to_string(),
            date: None,
            sources: Vec::new(),
            score: 0.0,
            sitelinks: Vec::new(),
            boosted: false,
            filetype: None,
        };
        let parsed = parse_query("rust");
        let bing = vec![
            mk("https://spam.example.com/", "Spam"),
            mk("https://rust-lang.org/", "Rust Programming Language"),
        ];
        let ddg = vec![
            mk("https://rust-lang.org/", "Rust Programming Language"),
            mk("https://blocked.example.com/", "Blocked"),
        ];
        let fused = fuse_and_rank_web(
            vec![("Bing", 1.1, bing), ("DuckDuckGo", 1.0, ddg)],
            &parsed,
            &["docs.example.com".to_string()],
            &["blocked.example.com".to_string()],
            &UserLocale::default(),
            &HashMap::new(),
        );
        assert_eq!(fused[0].domain, "rust-lang.org");
        assert_eq!(fused[0].sources.len(), 2);
        assert!(!fused.iter().any(|r| r.domain == "blocked.example.com"));
    }

    #[test]
    fn test_ddg_lite_google_cse_suggest_searxng_parsers() {
        let lite_html = r#"
          <tr><td><a rel="nofollow" href="//duckduckgo.com/y.js?ad_domain=spam" class='result-link'>Sponsored Ad</a></td></tr>
          <tr><td><a rel="nofollow" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Frust-lang.org%2F&amp;rut=1" class='result-link'>Rust <b>Programming</b></a></td></tr>
          <tr><td class='result-snippet'>Fast and reliable systems language.</td></tr>
          <tr><td><a href="https://docs.rs/" class="result-link">Docs.rs</a></td></tr>
          <tr><td class="result-snippet">Rust crate documentation.</td></tr>
        "#;
        let lite = parse_ddg_lite_html(lite_html);
        assert_eq!(lite.len(), 2);
        assert_eq!(lite[0].url, "https://rust-lang.org/");
        assert_eq!(lite[0].title, "Rust Programming");
        assert_eq!(lite[0].snippet, "Fast and reliable systems language.");
        assert_eq!(lite[1].url, "https://docs.rs/");

        let g_sugg = r#"["rust prog",["rust programming","rust programming language","rust programming"," "]]"#;
        assert_eq!(
            parse_google_suggest_json(g_sugg),
            vec!["rust programming", "rust programming language"]
        );

        let g_cse = r#"{"items":[{"title":"Rust Book","link":"https://doc.rust-lang.org/book/?utm_source=g","snippet":"Learn Rust.","displayLink":"doc.rust-lang.org","fileFormat":"PDF/Adobe Acrobat"}]}"#;
        let gw = parse_google_cse_web_json(g_cse);
        assert_eq!(gw.len(), 1);
        assert_eq!(gw[0].url, "https://doc.rust-lang.org/book/");
        assert_eq!(gw[0].filetype.as_deref(), Some("PDF"));
        assert_eq!(gw[0].sources, vec!["Google"]);

        let g_img = r#"{"items":[{"title":"Ferris","link":"https://example.com/ferris.png","image":{"thumbnailLink":"https://example.com/t.png","contextLink":"https://rust-lang.org/","width":800,"height":600}}]}"#;
        let gi = parse_google_cse_images_json(g_img);
        assert_eq!(gi.len(), 1);
        assert_eq!(gi[0].image_url, "https://example.com/ferris.png");
        assert_eq!(gi[0].source, "Google");
        assert_eq!((gi[0].width, gi[0].height), (800, 600));

        let sx_json = r#"{"results":[{"title":"Tokio","url":"https://tokio.rs/?fbclid=123","content":"Async runtime","publishedDate":"2026-12-01T10:00:00Z"}]}"#;
        let sx = parse_searxng_web_json(sx_json);
        assert_eq!(sx.len(), 1);
        assert_eq!(sx[0].url, "https://tokio.rs/");
        assert_eq!(sx[0].date.as_deref(), Some("2026-12-01"));
        assert_eq!(sx[0].sources, vec!["SearXNG"]);

        let health = HealthRegistry::default();
        assert!(health.is_available("DuckDuckGo"));
        health.record_cooldown("DuckDuckGo", Duration::from_secs(30));
        assert!(!health.is_available("DuckDuckGo"));
    }

    #[test]
    fn test_select_did_you_mean_precision() {
        let mk_web = |title: &str, domain: &str, snippet: &str| WebResult {
            title: title.to_string(),
            url: format!("https://{domain}/"),
            display_url: domain.to_string(),
            site_name: domain.to_string(),
            domain: domain.to_string(),
            snippet: snippet.to_string(),
            date: None,
            sources: Vec::new(),
            score: 0.0,
            sitelinks: Vec::new(),
            boosted: false,
            filetype: None,
        };
        let gs = |xs: &[&str]| xs.iter().map(|s| s.to_string()).collect::<Vec<_>>();

        // Valid acronyms and exact queries must NEVER trigger false "Did you mean" prompts.
        assert_eq!(
            select_did_you_mean(
                "dbz",
                None,
                Some("dbs"),
                &gs(&["dbz", "dbz characters"]),
                &[],
                &[mk_web("DBZ", "en.wikipedia.org", ""), mk_web("Dragon Ball Z", "en.wikipedia.org", "")],
            ),
            None
        );
        assert_eq!(
            select_did_you_mean("ps5", None, Some("ps"), &gs(&["ps5", "ps5 pro"]), &[], &[]),
            None
        );
        assert_eq!(
            select_did_you_mean("gta", None, None, &gs(&["gta 6", "gta 6 release date"]), &[], &[]),
            None
        );
        assert_eq!(
            select_did_you_mean("minecraft", None, Some("mine craft"), &gs(&["minecraft", "minecraft movie"]), &[], &[]),
            None
        );
        // Never suggest a prefix/suffix extension like "rust" -> "rusty".
        assert_eq!(
            select_did_you_mean("rust", None, None, &gs(&["rusty", "rust programming"]), &[], &[]),
            None
        );

        // Genuine typos should return clean corrections via Google Suggest.
        assert_eq!(
            select_did_you_mean("dragn ball z", None, Some("dragon ball z"), &gs(&["dragon ball z", "dragon ball z characters"]), &[], &[]),
            Some("dragon ball z".to_string())
        );
        assert_eq!(
            select_did_you_mean("minecrft", None, Some("minecraft"), &gs(&["minecraft", "minecraft movie"]), &[], &[]),
            Some("minecraft".to_string())
        );
        assert_eq!(
            select_did_you_mean("gogle", None, Some("google"), &gs(&["google", "google maps"]), &[], &[]),
            Some("google".to_string())
        );
    }

    #[test]
    fn test_locale_detection_and_wiki_popularity_ranking() {
        let nz = parse_bcp47("en_NZ.UTF-8").unwrap();
        assert_eq!(nz.tag, "en-NZ");
        assert_eq!(nz.lang, "en");
        assert_eq!(nz.region.as_deref(), Some("NZ"));
        assert_eq!(nz.ddg_kl(), "nz-en");
        assert!(nz.bing_mkt_params().contains("mkt=en-NZ&cc=NZ"));
        assert_eq!(nz.google_news_params(), "hl=en-NZ&gl=NZ&ceid=NZ:en");

        let jp = parse_bcp47("ja-JP").unwrap();
        assert_eq!(jp.wiki_lang(), "ja");
        assert_eq!(jp.ddg_kl(), "jp-jp");
        assert!(!jp.is_latin_script_lang());

        // Mismatched Wikipedia subdomains and foreign-script titles.
        assert!(is_mismatched_wiki_subdomain("ja.wikipedia.org", "en"));
        assert!(!is_mismatched_wiki_subdomain("en.wikipedia.org", "en"));
        assert!(!is_mismatched_wiki_subdomain("ja.wikipedia.org", "ja"));
        assert!(is_foreign_script_title("ドラゴンボールZ - Wikipedia", "dbz", &nz));
        assert!(!is_foreign_script_title("ドラゴンボールZ - Wikipedia", "ドラゴンボール", &nz));
        assert!(!is_foreign_script_title("ドラゴンボールZ - Wikipedia", "dbz", &jp));

        // Ambiguous acronym ranking: Dragon Ball Z (14,054 views) must beat dBZ (meteorology) (752 views),
        // and ja.wikipedia.org must be filtered out for English locale.
        let mk = |url: &str, title: &str, snip: &str| WebResult {
            title: title.to_string(),
            url: url.to_string(),
            display_url: display_breadcrumb(url),
            site_name: domain_from_url(url),
            domain: domain_from_url(url),
            snippet: snip.to_string(),
            date: None,
            sources: Vec::new(),
            score: 0.0,
            sitelinks: Vec::new(),
            boosted: false,
            filetype: None,
        };
        let parsed = parse_query("dbz");
        let bing = vec![
            mk("https://en.wikipedia.org/wiki/Dragon_Ball_Z", "Dragon Ball Z - Wikipedia", "DBZ anime series"),
            mk("https://en.wikipedia.org/wiki/DBZ_%28meteorology%29", "dBZ (meteorology) - Wikipedia", "dBZ radar unit"),
            mk("https://ja.wikipedia.org/wiki/%E3%83%89%E3%83%A9%E3%82%B4%E3%83%B3%E3%83%9C%E3%83%BC%E3%83%ABZ", "ドラゴンボールZ - Wikipedia", "DBZ"),
        ];
        let wiki = vec![
            mk("https://en.wikipedia.org/wiki/Dragon_Ball_Z", "Dragon Ball Z", "DBZ anime"),
            mk("https://en.wikipedia.org/wiki/DBZ_(meteorology)", "DBZ (meteorology)", "dBZ unit"),
        ];
        let mut views = HashMap::new();
        views.insert(canonical_dedup_key("https://en.wikipedia.org/wiki/Dragon_Ball_Z"), 14054);
        views.insert(canonical_dedup_key("https://en.wikipedia.org/wiki/DBZ_(meteorology)"), 752);

        let fused = fuse_and_rank_web(
            vec![("Bing", 1.15, bing), ("Wikipedia", 0.90, wiki)],
            &parsed,
            &[],
            &[],
            &nz,
            &views,
        );
        assert!(fused[0].title.contains("Dragon Ball Z"), "expected Dragon Ball Z #1, got {:?}", fused[0].title);
        assert!(!fused.iter().any(|r| r.domain == "ja.wikipedia.org"));

        // Knowledge panel merge must prefer high-traffic primary entity over niche DDG IA.
        let ddg_niche = KnowledgePanel {
            title: "DBZ (meteorology)".to_string(),
            subtitle: "Wikipedia".to_string(),
            description: "Weather radar unit".to_string(),
            image_url: None,
            wiki_url: Some("https://en.wikipedia.org/wiki/DBZ_(meteorology)".to_string()),
            official_url: None,
            facts: Vec::new(),
            related: Vec::new(),
        };
        let wiki_pop = KnowledgePanel {
            title: "Dragon Ball Z".to_string(),
            subtitle: "Anime series".to_string(),
            description: "Japanese anime television series".to_string(),
            image_url: None,
            wiki_url: Some("https://en.wikipedia.org/wiki/Dragon_Ball_Z".to_string()),
            official_url: None,
            facts: Vec::new(),
            related: Vec::new(),
        };
        let merged = merge_knowledge_panel(Some(ddg_niche), Some(wiki_pop), 14054, 752).unwrap();
        assert_eq!(merged.title, "Dragon Ball Z");
    }

    #[test]
    fn test_gold_ranking_beats_tangential_wiki_only_hit() {
        let nz = UserLocale {
            tag: "en-NZ".to_string(),
            lang: "en".to_string(),
            region: Some("NZ".to_string()),
        };
        let mk = |url: &str, title: &str, snip: &str| WebResult {
            title: title.to_string(),
            url: url.to_string(),
            display_url: display_breadcrumb(url),
            site_name: domain_from_url(url),
            domain: domain_from_url(url),
            snippet: snip.to_string(),
            date: None,
            sources: Vec::new(),
            score: 0.0,
            sitelinks: Vec::new(),
            boosted: false,
            filetype: None,
        };
        let parsed = parse_query("gold");
        let bing = vec![
            mk("https://goldprice.org/", "Gold Price Charts & Historical Data - GoldPrice.org", "Live gold spot price."),
            mk("https://www.kitco.com/charts/gold", "Price of Gold Per Ounce - KITCO", "Gold spot chart."),
            mk("https://en.wikipedia.org/wiki/Gold", "Gold - Wikipedia", "Gold is a chemical element."),
        ];
        let wiki = vec![
            mk("https://en.wikipedia.org/wiki/Andrew_Gold", "Andrew Gold", "American singer and musician."),
            mk("https://en.wikipedia.org/wiki/Gold", "Gold", "Chemical element with symbol Au."),
        ];
        let mut views = HashMap::new();
        views.insert(canonical_dedup_key("https://en.wikipedia.org/wiki/Gold"), 21757);
        views.insert(canonical_dedup_key("https://en.wikipedia.org/wiki/Andrew_Gold"), 6571);

        let fused = fuse_and_rank_web(
            vec![("Bing", 2.40, bing), ("Wikipedia", 0.75, wiki)],
            &parsed,
            &[],
            &[],
            &nz,
            &views,
        );
        assert!(
            fused[0].title.contains("Gold") && !fused[0].title.contains("Andrew"),
            "expected primary Gold result #1, got {:?}",
            fused[0].title
        );
        let andrew_pos = fused.iter().position(|r| r.title.contains("Andrew Gold")).unwrap();
        let gold_wiki_pos = fused.iter().position(|r| r.url.ends_with("/wiki/Gold")).unwrap();
        assert!(gold_wiki_pos < andrew_pos, "Gold - Wikipedia must outrank Andrew Gold");
    }

    #[test]
    fn test_local_grid_search() {
        let bms = vec![LocalItem {
            title: "Rust Docs".to_string(),
            url: "https://doc.rust-lang.org".to_string(),
            kind: "bookmark".to_string(),
        }];
        let hits = search_local_grid("pacman", &bms, &[]);
        assert!(hits.iter().any(|h| h.url.contains("pacman")));
        let bm_hits = search_local_grid("rust", &bms, &[]);
        assert_eq!(bm_hits[0].kind, "bookmark");
    }

    #[test]
    fn test_local_intent_and_nominatim_places() {
        assert_eq!(detect_local_intent("coffee near me").as_deref(), Some("coffee"));
        assert_eq!(detect_local_intent("nearest pharmacy").as_deref(), Some("pharmacy"));
        assert_eq!(detect_local_intent("best pizza around here?").as_deref(), Some("best pizza"));
        assert_eq!(detect_local_intent("ramen nearby").as_deref(), Some("ramen"));
        assert_eq!(detect_local_intent("hardware store in my area").as_deref(), Some("hardware store"));
        assert_eq!(detect_local_intent("local bakery").as_deref(), Some("bakery"));
        assert_eq!(detect_local_intent("near me"), None);
        assert_eq!(detect_local_intent("gold"), None);
        assert_eq!(detect_local_intent("dbz"), None);
        assert_eq!(detect_local_intent("rust tutorial"), None);

        let d = haversine_km(-36.8485, 174.7633, -36.8585, 174.7633);
        assert!(d > 1.0 && d < 1.25, "expected ~1.11km, got {d}");

        let sample = r#"[
            {
                "name": "Far Cafe",
                "type": "cafe",
                "lat": "-36.8685",
                "lon": "174.7633",
                "display_name": "Far Cafe, Auckland",
                "address": {"house_number": "99", "road": "Queen St", "city": "Auckland"}
            },
            {
                "name": "Close Cafe",
                "type": "coffee_shop",
                "lat": "-36.8495",
                "lon": "174.7633",
                "display_name": "Close Cafe, Auckland",
                "address": {"house_number": "1", "road": "Shortland St", "suburb": "CBD", "city": "Auckland"}
            }
        ]"#;
        let places = parse_nominatim_places_json(sample, Some(-36.8485), Some(174.7633));
        assert_eq!(places.len(), 2);
        assert_eq!(places[0].name, "Close Cafe");
        assert_eq!(places[0].category, "coffee shop");
        assert_eq!(places[0].address, "1 Shortland St, CBD, Auckland");
        assert!(places[0].osm_url.contains("openstreetmap.org"));
        assert!(places[0].maps_url.contains("google.com/maps/search"));
        assert!(places[0].distance_km.unwrap() < places[1].distance_km.unwrap());
    }

    #[test]
    fn test_bing_h2_osm_mapping_and_ranking_fixes() {
        let bing_attr_h2 = r#"
            <li class="b_algo"><h2 class="b_topTitle"><a href="https://example.co.nz/coffee">Best Coffee NZ</a></h2><div class="b_caption"><p>Top cafes across NZ.</p></div></li>
        "#;
        let (b_items, _, _) = parse_bing_web_html(bing_attr_h2);
        assert_eq!(b_items.len(), 1);
        assert_eq!(b_items[0].title, "Best Coffee NZ");

        assert_eq!(map_local_osm_category("coffee"), Some("cafe"));
        assert_eq!(map_local_osm_category("gas station"), Some("fuel"));
        assert_eq!(map_local_osm_category("petrol"), Some("fuel"));
        assert_eq!(map_local_osm_category("groceries"), Some("supermarket"));
        assert_eq!(map_local_osm_category("pharmacy"), None);

        let nz = UserLocale {
            tag: "en-NZ".to_string(),
            lang: "en".to_string(),
            region: Some("NZ".to_string()),
        };
        let mk = |url: &str, title: &str, snip: &str| WebResult {
            title: title.to_string(),
            url: url.to_string(),
            display_url: display_breadcrumb(url),
            site_name: domain_from_url(url),
            domain: domain_from_url(url),
            snippet: snip.to_string(),
            date: None,
            sources: Vec::new(),
            score: 0.0,
            sitelinks: Vec::new(),
            boosted: false,
            filetype: None,
        };
        let parsed = parse_query("coffee maker");
        let bing = vec![
            mk("https://www.wirecutter.com/coffee", "Best Coffee Makers", "Reviews."),
            mk("https://www.consumerreports.org/coffee", "Coffee Maker Ratings", "Lab tests."),
            mk("https://www.breville.com/coffee", "Breville Espresso", "Machines."),
            mk("https://en.wikipedia.org/wiki/Coffeemaker", "Coffeemaker - Wikipedia", "Appliance."),
        ];
        let wiki = vec![
            mk("https://en.wikipedia.org/wiki/Coffeemaker", "Coffeemaker", "Wiki appliance."),
            mk("https://en.wikipedia.org/wiki/Espresso_machine", "Espresso machine", "Low view wiki."),
            mk("https://en.wikipedia.org/wiki/Coffee", "Coffee", "Popular beverage."),
        ];
        let mut views = HashMap::new();
        views.insert(canonical_dedup_key("https://en.wikipedia.org/wiki/Coffeemaker"), 12_000);
        views.insert(canonical_dedup_key("https://en.wikipedia.org/wiki/Espresso_machine"), 5_000);
        views.insert(canonical_dedup_key("https://en.wikipedia.org/wiki/Coffee"), 60_000);

        let ranked = fuse_and_rank_web(
            vec![("Bing", 2.40, bing), ("Wikipedia", 0.45, wiki)],
            &parsed,
            &[],
            &[],
            &nz,
            &views,
        );
        assert!(!ranked[0].domain.ends_with("wikipedia.org"), "mainstream result must be #1, got {:?}", ranked[0]);
        assert!(!ranked.iter().any(|r| r.url.ends_with("/Espresso_machine")));
        assert!(ranked.iter().take(4).filter(|r| r.domain.ends_with("wikipedia.org")).count() <= 1);

        let local_parsed = parse_query("coffee near me");
        let local_ranked = fuse_and_rank_web(
            vec![
                (
                    "Bing",
                    2.40,
                    vec![
                        mk("https://en.wikipedia.org/wiki/Coffee", "Coffee - Wikipedia", "Drink."),
                        mk("https://www.mojo.coffee/locations", "Mojo Coffee", "Cafes."),
                        mk("https://www.yelp.com/coffee", "Yelp Coffee", "Top coffee shops."),
                        mk("https://www.localcafe.co.nz/", "Local Cafe NZ", "Best coffee near you."),
                    ],
                ),
            ],
            &local_parsed,
            &[],
            &[],
            &nz,
            &HashMap::new(),
        );
        assert_eq!(local_ranked[0].domain, "localcafe.co.nz");
        assert!(local_ranked.last().unwrap().domain.ends_with("wikipedia.org"));
    }

    #[test]
    fn test_bare_converter_and_utility_modules() {
        let nz = UserLocale {
            tag: "en-NZ".to_string(),
            lang: "en".to_string(),
            region: Some("NZ".to_string()),
        };
        let us = UserLocale {
            tag: "en-US".to_string(),
            lang: "en".to_string(),
            region: Some("US".to_string()),
        };
        assert_eq!(detect_currency_query("currency converter", &nz), Some((1.0, "NZD", "USD")));
        assert_eq!(detect_currency_query("exchange rates", &us), Some((1.0, "USD", "EUR")));
        assert!(matches!(
            eval_unit_conversion("unit converter"),
            Some(InstantAnswer::Unit { category, .. }) if category == "Length"
        ));
        assert!(matches!(
            eval_unit_conversion("temperature converter"),
            Some(InstantAnswer::Unit { category, .. }) if category == "Temperature"
        ));
        assert!(matches!(
            parse_color_query("color converter"),
            Some(InstantAnswer::Color { .. })
        ));
        assert!(matches!(
            eval_utility_tool("tip calculator"),
            Some(InstantAnswer::Utility { tool, .. }) if tool == "tip"
        ));
        assert!(matches!(
            eval_utility_tool("percentage calculator"),
            Some(InstantAnswer::Utility { tool, .. }) if tool == "percent"
        ));
        assert!(matches!(
            eval_utility_tool("word counter"),
            Some(InstantAnswer::Utility { tool, .. }) if tool == "wordcount"
        ));
    }

    #[test]
    #[ignore]
    fn live_search_engine_smoke() {
        let eng = engine();
        let web = eng.rt.block_on(eng.execute(SearchRequest {
            query: "rust programming language".to_string(),
            vertical: "all".to_string(),
            page: 1,
            ..Default::default()
        }));
        println!("WEB: results={} kp={} related={} providers={:?} ms={}", web.web_results.len(), web.knowledge_panel.is_some(), web.related_searches.len(), web.providers, web.elapsed_ms);
        assert!(!web.web_results.is_empty(), "web search must return live results");
        assert!(!web.related_searches.is_empty(), "related searches must populate via Bing or Google Suggest");

        let weather = eng.rt.block_on(eng.execute(SearchRequest {
            query: "weather in auckland".to_string(),
            vertical: "all".to_string(),
            page: 1,
            ..Default::default()
        }));
        println!("WEATHER: {:?}", weather.instant_answer);
        assert!(matches!(weather.instant_answer, Some(InstantAnswer::Weather { .. })));

        let fx = eng.rt.block_on(eng.execute(SearchRequest {
            query: "100 usd to nzd".to_string(),
            vertical: "all".to_string(),
            page: 1,
            ..Default::default()
        }));
        println!("FX: {:?}", fx.instant_answer);
        assert!(matches!(fx.instant_answer, Some(InstantAnswer::Currency { .. })));

        let dict = eng.rt.block_on(eng.execute(SearchRequest {
            query: "define ephemeral".to_string(),
            vertical: "all".to_string(),
            page: 1,
            ..Default::default()
        }));
        println!("DICT: {:?}", dict.instant_answer.is_some());
        assert!(matches!(dict.instant_answer, Some(InstantAnswer::Dictionary { .. })));

        let imgs = eng.rt.block_on(eng.execute(SearchRequest {
            query: "mountain sunset".to_string(),
            vertical: "images".to_string(),
            page: 1,
            ..Default::default()
        }));
        println!("IMAGES: {} providers={:?}", imgs.image_results.len(), imgs.providers);
        assert!(!imgs.image_results.is_empty());

        let vids = eng.rt.block_on(eng.execute(SearchRequest {
            query: "rust tutorial".to_string(),
            vertical: "videos".to_string(),
            page: 1,
            ..Default::default()
        }));
        println!("VIDEOS: {} providers={:?}", vids.video_results.len(), vids.providers);
        assert!(vids.video_results.len() >= 10, "expected >=10 live videos, got {}", vids.video_results.len());

        let news = eng.rt.block_on(eng.execute(SearchRequest {
            query: "rust programming".to_string(),
            vertical: "news".to_string(),
            page: 1,
            ..Default::default()
        }));
        println!("NEWS: {} providers={:?}", news.news_results.len(), news.providers);
        assert!(!news.news_results.is_empty());

        let code = eng.rt.block_on(eng.execute(SearchRequest {
            query: "rust async".to_string(),
            vertical: "code".to_string(),
            page: 1,
            ..Default::default()
        }));
        println!("CODE: {} providers={:?}", code.code_results.len(), code.providers);
        assert!(!code.code_results.is_empty());

        let disc = eng.rt.block_on(eng.execute(SearchRequest {
            query: "rust browser".to_string(),
            vertical: "discussions".to_string(),
            page: 1,
            ..Default::default()
        }));
        println!("DISC: {} providers={:?}", disc.discussion_results.len(), disc.providers);
        assert!(!disc.discussion_results.is_empty());

        let sugg = eng.rt.block_on(eng.suggest(SuggestRequest {
            query: "rust prog".to_string(),
            ..Default::default()
        }));
        println!("SUGGEST: {} items", sugg.items.len());
        assert!(!sugg.items.is_empty());

        let dbz = eng.rt.block_on(eng.execute(SearchRequest {
            query: "dbz".to_string(),
            vertical: "all".to_string(),
            page: 1,
            language: "en-NZ".to_string(),
            ..Default::default()
        }));
        println!(
            "DBZ: results={} top={:?} dym={:?} kp={:?} ja_present={}",
            dbz.web_results.len(),
            dbz.web_results.first().map(|r| r.title.as_str()),
            dbz.did_you_mean,
            dbz.knowledge_panel.as_ref().map(|k| k.title.as_str()),
            dbz.web_results.iter().any(|r| r.domain == "ja.wikipedia.org"),
        );
        assert!(dbz.did_you_mean.is_none(), "dbz must not show false Did you mean: {:?}", dbz.did_you_mean);
        assert!(!dbz.web_results.is_empty(), "dbz must return live web results");
        assert!(
            dbz.web_results[0].title.to_ascii_lowercase().contains("dragon ball z"),
            "dbz #1 must be Dragon Ball Z, got {:?}",
            dbz.web_results[0].title
        );
        assert!(
            !dbz.web_results.iter().any(|r| r.domain == "ja.wikipedia.org"),
            "ja.wikipedia.org must be filtered out for en-NZ locale"
        );
        assert!(
            dbz.knowledge_panel
                .as_ref()
                .is_some_and(|k| k.title.to_ascii_lowercase().contains("dragon ball z")),
            "dbz Knowledge Panel must be Dragon Ball Z, got {:?}",
            dbz.knowledge_panel.as_ref().map(|k| k.title.as_str())
        );

        let typo = eng.rt.block_on(eng.execute(SearchRequest {
            query: "dragn ball z".to_string(),
            vertical: "all".to_string(),
            page: 1,
            ..Default::default()
        }));
        println!("TYPO: dym={:?}", typo.did_you_mean);
        assert_eq!(
            typo.did_you_mean.as_deref().map(|s| s.to_ascii_lowercase()).as_deref(),
            Some("dragon ball z")
        );
    }
}
