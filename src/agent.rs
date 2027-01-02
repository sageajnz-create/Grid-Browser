use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use crate::search::{self, SearchRequest, decode_html_entities, domain_from_url, strip_html_tags};
use crate::state::AgentCitation;

const STD_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
const MAX_FETCH_BYTES: usize = 256 * 1024;
const MAX_READABLE_CHARS: usize = 3500;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentHistoryTurn {
    pub query: String,
    pub answer_summary: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentPageContext {
    pub title: String,
    pub url: String,
}

#[derive(Debug, Clone, Default)]
pub struct AgentRequest {
    pub req_id: String,
    pub query: String,
    pub mode: String,  // "overview" | "quick" | "deep"
    pub focus: String, // "all" | "academic" | "code" | "news" | "discussions" | "writing"
    pub history: Vec<AgentHistoryTurn>,
    pub page_context: Option<AgentPageContext>,
    pub location_mode: String,
    pub location_label: String,
    pub language: String,
    pub google_api_key: String,
    pub google_cx: String,
    pub searxng_url: String,
    pub agent_provider: String, // "auto" | "native" | "gemini" | "openai" | "anthropic" | "ollama"
    pub agent_personality: String, // "balanced" | "friendly" | "creative" | "concise" | "technical"
    pub agent_api_key: String,
    pub agent_model: String,
    pub agent_endpoint: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AgentStreamEvent {
    Step {
        step: String,
    },
    Queries {
        queries: Vec<String>,
    },
    Sources {
        sources: Vec<AgentCitation>,
    },
    Delta {
        answer_md: String,
        citations: Vec<AgentCitation>,
    },
    AuthRequired {
        provider: String,
        label: String,
        login_url: String,
        message: String,
    },
    Done {
        answer_md: String,
        citations: Vec<AgentCitation>,
        follow_ups: Vec<String>,
        steps: Vec<String>,
        provider_label: String,
        elapsed_ms: u64,
    },
    Error {
        message: String,
    },
}

#[derive(Debug, Clone)]
pub struct SourceWithText {
    pub citation: AgentCitation,
    pub body_text: String,
}

static AGENT_CLIENT: OnceLock<Client> = OnceLock::new();

fn http_client() -> &'static Client {
    AGENT_CLIENT.get_or_init(|| {
        Client::builder()
            .user_agent(STD_UA)
            .timeout(Duration::from_millis(2800))
            .redirect(reqwest::redirect::Policy::limited(4))
            .build()
            .expect("Failed to build Grid Agent HTTP client")
    })
}

fn llm_client() -> &'static Client {
    static LLM_CLIENT: OnceLock<Client> = OnceLock::new();
    LLM_CLIENT.get_or_init(|| {
        Client::builder()
            .user_agent(STD_UA)
            .timeout(Duration::from_secs(24))
            .redirect(reqwest::redirect::Policy::limited(3))
            .build()
            .expect("Failed to build Grid Agent LLM client")
    })
}

fn is_safe_url(u: &str) -> bool {
    let t = u.trim();
    t.starts_with("https://") || t.starts_with("http://")
}

fn is_binary_url(u: &str) -> bool {
    let p = u.split(['?', '#']).next().unwrap_or("").to_ascii_lowercase();
    [
        ".pdf", ".zip", ".tar", ".gz", ".png", ".jpg", ".jpeg", ".gif", ".webp", ".svg",
        ".mp4", ".mp3", ".webm", ".exe", ".dmg", ".apk", ".iso", ".doc", ".docx", ".xls",
        ".xlsx", ".ppt", ".pptx",
    ]
    .iter()
    .any(|ext| p.ends_with(ext))
}

fn normalize_mode(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "overview" => "overview",
        "deep" => "deep",
        _ => "quick",
    }
}

fn normalize_focus(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "academic" => "academic",
        "code" => "code",
        "news" => "news",
        "discussions" => "discussions",
        "writing" => "writing",
        _ => "all",
    }
}

fn normalize_personality(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "friendly" => "friendly",
        "creative" => "creative",
        "concise" => "concise",
        "technical" => "technical",
        _ => "balanced",
    }
}

fn focus_to_vertical(focus: &str) -> &'static str {
    match focus {
        "code" => "code",
        "news" => "news",
        "discussions" => "discussions",
        _ => "all",
    }
}

fn is_pure_writing_prompt(lower: &str) -> bool {
    [
        "write a ",
        "write an ",
        "draft a ",
        "draft an ",
        "rewrite ",
        "rephrase ",
        "proofread ",
        "polish this",
        "email to ",
        "compose ",
        "translate this",
        "shorten this",
        "make this more",
    ]
    .iter()
    .any(|p| lower.starts_with(p))
}

pub fn is_creative_or_conversational(query: &str) -> bool {
    let low = query.trim().to_ascii_lowercase();
    if low.is_empty() {
        return false;
    }
    let clean = low.trim_matches(|c: char| !c.is_ascii_alphanumeric() && !c.is_whitespace()).trim();
    if matches!(
        clean,
        "hi" | "hello" | "hey" | "yo" | "good morning" | "good afternoon" | "good evening"
            | "who are you" | "what can you do" | "help" | "thanks" | "thank you"
    ) {
        return true;
    }
    [
        "write a poem",
        "write me a",
        "write me ",
        "write a story",
        "write a song",
        "write a script",
        "write an essay",
        "write a letter",
        "write an email",
        "write a speech",
        "write a joke",
        "poem about",
        "in a poem",
        "as a poem",
        "a poem",
        "poewm",
        "short story",
        "lyrics",
        "rap about",
        "rhyme",
        "funny story",
        "make a joke",
        "explain like i'm 5",
        "eli5",
        "haiku",
        "limerick",
        "sonnet",
        "draft a ",
        "draft an ",
        "compose a ",
        "tell me a joke",
        "rewrite ",
        "rephrase ",
        "proofread ",
        "translate this",
        "brainstorm ",
        "come up with ",
    ]
    .iter()
    .any(|p| low.contains(p) || low.starts_with(p))
}

pub fn plan_research_queries(
    query: &str,
    mode: &str,
    focus: &str,
    history: &[AgentHistoryTurn],
) -> Vec<String> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let lower = trimmed.to_ascii_lowercase();
    let mode = normalize_mode(mode);
    let focus = normalize_focus(focus);

    if focus == "writing" || is_creative_or_conversational(trimmed) || is_pure_writing_prompt(&lower) {
        return Vec::new();
    }

    let word_count = trimmed.split_whitespace().count();
    let is_followup = !history.is_empty()
        && (word_count <= 6
            || [
                "it ",
                "its ",
                "they ",
                "their ",
                "that ",
                "this ",
                "these ",
                "what about",
                "how about",
                "compare",
                "how does",
                "why ",
                "and ",
                "more about",
                "tell me more",
                "pros and cons",
                "alternatives",
            ]
            .iter()
            .any(|p| lower.starts_with(p) || lower == p.trim()));

    let base = if is_followup {
        let prev = history
            .last()
            .map(|h| h.query.trim())
            .unwrap_or("")
            .chars()
            .take(80)
            .collect::<String>();
        if prev.is_empty() || lower.contains(&prev.to_ascii_lowercase()) {
            trimmed.to_string()
        } else {
            format!("{prev} {trimmed}")
        }
    } else {
        trimmed.to_string()
    };

    let focused_base = match focus {
        "academic" => {
            if base.to_ascii_lowercase().contains("site:") {
                base.clone()
            } else {
                format!("{base} site:arxiv.org OR site:wikipedia.org OR site:nature.com OR site:nih.gov")
            }
        }
        _ => base.clone(),
    };

    if mode == "deep" {
        match focus {
            "code" => vec![
                focused_base.clone(),
                format!("{base} best practices architecture"),
                format!("{base} examples documentation"),
            ],
            "news" => vec![
                focused_base.clone(),
                format!("{base} latest updates timeline"),
                format!("{base} impact reaction analysis"),
            ],
            "academic" => vec![
                focused_base.clone(),
                format!("{base} peer reviewed research findings"),
                format!("{base} methodology limitations"),
            ],
            "discussions" => vec![
                focused_base.clone(),
                format!("{base} experience recommendations"),
                format!("{base} common issues alternatives"),
            ],
            _ => vec![
                focused_base.clone(),
                format!("{base} analysis details"),
                format!("{base} comparison pros cons"),
            ],
        }
    } else {
        vec![focused_base]
    }
}

fn strip_tag_block(input: &str, tag: &str) -> String {
    let open_pat = format!("<{tag}");
    let close_pat = format!("</{tag}>");
    let lower = input.to_ascii_lowercase();
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    while i < input.len() {
        let Some(rel) = lower[i..].find(&open_pat) else {
            out.push_str(&input[i..]);
            break;
        };
        let start = i + rel;
        let after = start + open_pat.len();
        let boundary_ok = lower
            .as_bytes()
            .get(after)
            .is_some_and(|b| b.is_ascii_whitespace() || *b == b'>' || *b == b'/');
        if !boundary_ok {
            out.push_str(&input[i..after]);
            i = after;
            continue;
        }
        out.push_str(&input[i..start]);
        let Some(gt_rel) = lower[after..].find('>') else {
            break;
        };
        let gt = after + gt_rel;
        if lower[after..gt].trim_end().ends_with('/') {
            i = gt + 1;
            continue;
        }
        let body_start = gt + 1;
        if let Some(end_rel) = lower[body_start..].find(&close_pat) {
            out.push(' ');
            i = body_start + end_rel + close_pat.len();
        } else {
            break;
        }
    }
    out
}

fn strip_html_comments(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    while i < input.len() {
        if let Some(rel) = input[i..].find("<!--") {
            let start = i + rel;
            out.push_str(&input[i..start]);
            if let Some(end_rel) = input[start + 4..].find("-->") {
                i = start + 4 + end_rel + 3;
            } else {
                break;
            }
        } else {
            out.push_str(&input[i..]);
            break;
        }
    }
    out
}

fn is_boilerplate_line(lower: &str) -> bool {
    [
        "cookie policy",
        "accept cookies",
        "we use cookies",
        "privacy policy",
        "terms of service",
        "all rights reserved",
        "subscribe to our newsletter",
        "sign up for",
        "log in to continue",
        "skip to main content",
        "enable javascript",
        "javascript is disabled",
        "manage preferences",
        "consent preferences",
        "advertisement",
    ]
    .iter()
    .any(|b| lower.contains(b))
}

pub fn extract_readable_text(html: &str) -> String {
    let mut s = strip_html_comments(html);
    for tag in [
        "script", "style", "nav", "header", "footer", "aside", "noscript", "svg", "form",
    ] {
        s = strip_tag_block(&s, tag);
    }
    // Insert sentence breaks for block elements before stripping remaining tags.
    let mut spaced = String::with_capacity(s.len());
    let bytes = s.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'<' {
            let start = i;
            while i < bytes.len() && bytes[i] != b'>' {
                i += 1;
            }
            if i < bytes.len() {
                i += 1;
            }
            let tag = s[start..i].to_ascii_lowercase();
            let is_block = tag.starts_with("<p")
                || tag.starts_with("</p")
                || tag.starts_with("<br")
                || tag.starts_with("<li")
                || tag.starts_with("</li")
                || tag.starts_with("<h1")
                || tag.starts_with("<h2")
                || tag.starts_with("<h3")
                || tag.starts_with("</h")
                || tag.starts_with("<div")
                || tag.starts_with("</div")
                || tag.starts_with("<tr");
            spaced.push(if is_block { '\n' } else { ' ' });
        } else {
            let ch = s[i..].chars().next().unwrap();
            spaced.push(ch);
            i += ch.len_utf8();
        }
    }
    let decoded = decode_html_entities(&spaced);
    let mut kept = Vec::new();
    let mut total_chars = 0usize;
    for raw_line in decoded.lines() {
        let clean = raw_line.split_whitespace().collect::<Vec<_>>().join(" ");
        if clean.len() < 30 {
            continue;
        }
        let lower = clean.to_ascii_lowercase();
        if is_boilerplate_line(&lower) {
            continue;
        }
        kept.push(clean.clone());
        total_chars += clean.len() + 1;
        if total_chars >= MAX_READABLE_CHARS {
            break;
        }
    }
    let joined = kept.join(" ");
    if joined.len() <= MAX_READABLE_CHARS {
        joined
    } else {
        joined.chars().take(MAX_READABLE_CHARS).collect()
    }
}

fn query_tokens(text: &str) -> HashSet<String> {
    const STOP: &[&str] = &[
        "the", "and", "for", "with", "that", "this", "from", "what", "when", "where", "which",
        "who", "how", "why", "are", "was", "were", "have", "has", "had", "does", "did", "can",
        "could", "would", "should", "about", "into", "over", "after", "before", "between",
        "under", "than", "then", "also", "just", "more", "some", "such", "your", "their",
        "there", "best", "top", "guide", "explain", "tell", "give", "site", "arxiv", "org",
        "in", "of", "to", "on", "at", "by", "as", "is", "it", "be", "or", "an", "if", "so",
        "do", "no", "up", "my", "me", "us", "we", "he", "she",
    ];
    text.to_ascii_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| t.len() >= 2 && !STOP.contains(t))
        .map(|t| t.to_string())
        .collect()
}

fn jaccard(a: &HashSet<String>, b: &HashSet<String>) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let inter = a.iter().filter(|t| b.contains(*t)).count() as f64;
    let union = (a.len() + b.len()) as f64 - inter;
    if union <= 0.0 { 0.0 } else { inter / union }
}

fn split_sentences(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let chars: Vec<char> = text.chars().collect();
    for i in 0..chars.len() {
        let c = chars[i];
        cur.push(c);
        let is_end = matches!(c, '.' | '!' | '?');
        let next_space = chars.get(i + 1).is_none_or(|nc| nc.is_whitespace());
        if is_end && next_space {
            let trimmed = cur.split_whitespace().collect::<Vec<_>>().join(" ");
            if (35..=340).contains(&trimmed.len()) && !is_boilerplate_line(&trimmed.to_ascii_lowercase()) {
                out.push(trimmed);
            }
            cur.clear();
        }
    }
    let rem = cur.split_whitespace().collect::<Vec<_>>().join(" ");
    if (35..=340).contains(&rem.len()) && !is_boilerplate_line(&rem.to_ascii_lowercase()) {
        out.push(rem);
    }
    out
}

pub fn synthesize_native_answer(
    query: &str,
    mode: &str,
    focus: &str,
    personality: &str,
    sources: &[SourceWithText],
    kp_desc: Option<&str>,
    instant_text: Option<&str>,
) -> String {
    let mode = normalize_mode(mode);
    let focus = normalize_focus(focus);
    let personality = normalize_personality(personality);
    let q_toks = query_tokens(query);

    if sources.is_empty() && kp_desc.is_none() && instant_text.is_none() {
        let low = query.trim().to_ascii_lowercase();
        let clean = low.trim_matches(|c: char| !c.is_ascii_alphanumeric() && !c.is_whitespace()).trim();
        if matches!(
            clean,
            "hi" | "hello" | "hey" | "yo" | "good morning" | "good afternoon" | "good evening"
                | "who are you" | "what can you do" | "help" | "thanks" | "thank you"
        ) {
            return "### Hi — I'm Grid Agent\n\nI can run fast cited web research right out of the box with zero setup. For creative writing (poems, stories, drafting), multi-step agent tasks, and full chat reasoning, connect your existing **Muse**, **Google Gemini**, **Perplexity**, **ChatGPT**, or **Claude** account — or add an API key / Ollama endpoint — in **⚙ Engine**.".to_string();
        }
        if focus == "writing" || is_creative_or_conversational(query) {
            return format!(
                "### Connect an AI Account for Creative Generation\n\nGrid's built-in Native mode is a live web-research synthesizer and cannot compose original creative pieces like poems or stories on its own.\n\nOpen **⚙ Engine** above to sign in to your existing **Muse**, **Google Gemini**, **Perplexity**, **ChatGPT**, or **Claude** account (no API key needed) — or configure a Gemini / OpenAI / Anthropic key or local Ollama endpoint — and try *\"{}\"* again.",
                query.trim()
            );
        }
        return format!(
            "No readable web sources were returned for *\"{}\"*. Try rephrasing the query, disabling strict filters, or switching Focus to **All**.",
            query.trim()
        );
    }

    struct ScoredSentence {
        score: f64,
        source_idx: u32,
        text: String,
        toks: HashSet<String>,
    }

    let mut candidates: Vec<ScoredSentence> = Vec::new();
    for src in sources {
        let combined = if !src.body_text.trim().is_empty() {
            format!("{} {}", src.citation.snippet, src.body_text)
        } else {
            src.citation.snippet.clone()
        };
        let sents = split_sentences(&combined);
        for (pos, sent) in sents.into_iter().take(28).enumerate() {
            let toks = query_tokens(&sent);
            if toks.is_empty() {
                continue;
            }
            let overlap = if q_toks.is_empty() {
                0.35
            } else {
                q_toks.iter().filter(|t| toks.contains(*t)).count() as f64 / q_toks.len() as f64
            };
            let pos_bonus = (1.0 - (pos as f64 / 30.0)).max(0.0) * 0.25;
            let len_bonus = if (70..=230).contains(&sent.len()) { 0.16 } else { 0.04 };
            let src_bonus = (1.0 - (src.citation.idx.saturating_sub(1) as f64 * 0.04)).max(0.0) * 0.20;
            let score = overlap * 2.0 + pos_bonus + len_bonus + src_bonus;
            candidates.push(ScoredSentence {
                score,
                source_idx: src.citation.idx,
                text: sent,
                toks,
            });
        }
    }
    candidates.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal));

    let max_total = match (mode, personality) {
        ("overview", _) => 5,
        ("deep", "concise") => 7,
        ("deep", _) => 11,
        (_, "concise") => 4,
        _ => 7,
    };

    let mut selected: Vec<ScoredSentence> = Vec::new();
    let mut per_source = std::collections::HashMap::<u32, usize>::new();
    let per_src_cap = if mode == "deep" { 3 } else { 2 };

    for cand in candidates {
        if selected.len() >= max_total {
            break;
        }
        let c = per_source.entry(cand.source_idx).or_insert(0);
        if *c >= per_src_cap && selected.len() < sources.len() * per_src_cap {
            continue;
        }
        if selected.iter().any(|s| jaccard(&s.toks, &cand.toks) >= 0.52) {
            continue;
        }
        *c += 1;
        selected.push(cand);
    }

    let mut md = String::new();
    if let Some(inst) = instant_text.map(str::trim).filter(|s| !s.is_empty()) {
        md.push_str(&format!("> **Quick Answer:** {inst}\n\n"));
    }

    let lead_count = match mode {
        "overview" => 2.min(selected.len()),
        "deep" => 2.min(selected.len()),
        _ => 2.min(selected.len()),
    };

    let mut body_idx = 0usize;
    if personality == "friendly" && mode != "overview" {
        md.push_str(&format!("Here's what I found about *{}*:\n\n", query.trim()));
    }
    if mode == "deep" {
        md.push_str("### Executive Summary\n\n");
    }
    let relevant_kp = kp_desc
        .map(str::trim)
        .filter(|s| s.len() >= 40)
        .filter(|s| {
            if q_toks.is_empty() {
                return false;
            }
            let kp_toks = query_tokens(s);
            let shared = q_toks.iter().filter(|t| kp_toks.contains(*t)).count();
            if q_toks.len() == 1 {
                shared >= 1
            } else {
                (shared as f64 / q_toks.len() as f64) >= 0.50
            }
        });
    if let Some(kp) = relevant_kp {
        let kp_short = if kp.len() > 360 {
            let cut: String = kp.chars().take(360).collect();
            format!("{}...", cut.rsplit_once(' ').map(|(a, _)| a).unwrap_or(&cut))
        } else {
            kp.to_string()
        };
        md.push_str(&kp_short);
        if let Some(first_src) = sources.first() {
            md.push_str(&format!(" [{}]", first_src.citation.idx));
        }
        md.push_str("\n\n");
    } else if lead_count > 0 {
        for s in &selected[..lead_count] {
            md.push_str(&format!("{} [{}] ", s.text, s.source_idx));
        }
        md.push_str("\n\n");
        body_idx = lead_count;
    }

    let bullets: Vec<&ScoredSentence> = selected[body_idx..].iter().collect();
    if !bullets.is_empty() {
        match mode {
            "overview" => {
                for b in bullets.iter().take(3) {
                    md.push_str(&format!("- {} [{}]\n", b.text, b.source_idx));
                }
            }
            "deep" => {
                md.push_str("### Key Findings\n\n");
                let split_at = bullets.len().min(5);
                for b in &bullets[..split_at] {
                    md.push_str(&format!("- {} [{}]\n", b.text, b.source_idx));
                }
                if bullets.len() > split_at {
                    md.push_str("\n### Deeper Context & Perspectives\n\n");
                    for b in &bullets[split_at..] {
                        md.push_str(&format!("- {} [{}]\n", b.text, b.source_idx));
                    }
                }
            }
            _ => {
                md.push_str("### Key Takeaways\n\n");
                for b in bullets.iter().take(5) {
                    md.push_str(&format!("- {} [{}]\n", b.text, b.source_idx));
                }
            }
        }
    } else if md.trim().is_empty() && let Some(first) = sources.first() {
        md.push_str(&format!(
            "{} [{}]",
            if first.citation.snippet.is_empty() {
                &first.citation.title
            } else {
                &first.citation.snippet
            },
            first.citation.idx
        ));
    }

    md.trim().to_string()
}

pub fn generate_follow_ups(query: &str, related: &[String], focus: &str) -> Vec<String> {
    let ql = query.trim().to_ascii_lowercase();
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    seen.insert(ql.clone());

    for r in related {
        let clean = r.trim();
        let rl = clean.to_ascii_lowercase();
        if clean.len() >= 4 && seen.insert(rl) {
            out.push(clean.to_string());
            if out.len() >= 4 {
                return out;
            }
        }
    }

    let templates: &[&str] = match normalize_focus(focus) {
        "code" => &[
            "Show a practical code example for {q}",
            "What are common pitfalls or trade-offs with {q}?",
            "Compare alternatives to {q}",
        ],
        "news" => &[
            "What is the latest update on {q}?",
            "How are experts reacting to {q}?",
            "Give a timeline of {q}",
        ],
        "academic" => &[
            "What does peer-reviewed research say about {q}?",
            "What are the main limitations or open questions on {q}?",
            "Summarize the consensus view on {q}",
        ],
        _ => &[
            "Compare the top options for {q}",
            "What are the pros and cons of {q}?",
            "How does {q} work in practice?",
        ],
    };
    let short_q: String = query.trim().chars().take(60).collect();
    if !short_q.is_empty() {
        for tpl in templates {
            if out.len() >= 4 {
                break;
            }
            let s = tpl.replace("{q}", &short_q);
            if seen.insert(s.to_ascii_lowercase()) {
                out.push(s);
            }
        }
    }
    out
}

fn parse_llm_follow_ups(raw: &str) -> (String, Vec<String>) {
    let marker = "FOLLOW_UPS:";
    if let Some(pos) = raw.rfind(marker) {
        let answer = raw[..pos].trim().to_string();
        let tail = raw[pos + marker.len()..].trim();
        let fus: Vec<String> = tail
            .lines()
            .map(|l| {
                l.trim()
                    .trim_start_matches(['-', '*', '•', '1', '2', '3', '4', '.', ')'])
                    .trim()
                    .to_string()
            })
            .filter(|l| l.len() >= 6)
            .take(4)
            .collect();
        if !answer.is_empty() {
            return (answer, fus);
        }
    }
    (raw.trim().to_string(), Vec::new())
}

fn build_grounded_prompt(
    query: &str,
    mode: &str,
    focus: &str,
    personality: &str,
    sources: &[SourceWithText],
    history: &[AgentHistoryTurn],
) -> (String, String) {
    let mode_inst = match normalize_mode(mode) {
        "overview" => "Write a crisp Gemini-style AI overview: 2-3 sentence direct answer followed by 3 concise bullet points.",
        "deep" => "Write a comprehensive Perplexity-style Deep Research report using Markdown headings (Executive Summary, Key Findings, Analysis & Trade-offs, Recommendations).",
        _ => "Write a clear, direct answer in Markdown with concise bullet points where helpful.",
    };
    let pers_inst = match normalize_personality(personality) {
        "friendly" => "Tone: warm, friendly, and conversational — open naturally (e.g., \"Here's a poem about...\").",
        "creative" => "Tone: vivid, imaginative, and expressive.",
        "concise" => "Tone: ultra-concise and direct with minimal filler.",
        "technical" => "Tone: precise, analytical, and technical.",
        _ => "Tone: balanced, helpful, and clear.",
    };
    let system = if sources.is_empty() {
        format!(
            "You are Grid Agent, a creative, articulate, and helpful AI assistant built into Grid Browser. Focus: {focus}. {pers_inst} \
Answer the user's request directly and naturally in clean Markdown. Do not invent web citations. \
End your reply with a line `FOLLOW_UPS:` followed by 3 short, relevant follow-up ideas (one per line)."
        )
    } else {
        format!(
            "You are Grid Agent, a fast, accurate, citation-first research assistant built into Grid Browser. Focus: {focus}. {pers_inst} {mode_inst} \
Cite factual claims inline with bracket numbers like [1] or [2] matching the provided sources. Never invent sources or citations. \
End your reply with a line `FOLLOW_UPS:` followed by 3 short, specific follow-up questions (one per line)."
        )
    };
    let mut user = String::new();
    if !history.is_empty() {
        user.push_str("Previous conversation context:\n");
        for h in history.iter().rev().take(3).rev() {
            user.push_str(&format!("User: {}\nAssistant: {}\n", h.query, h.answer_summary));
        }
        user.push('\n');
    }
    user.push_str(&format!("Question: {query}\n\nSources:\n"));
    if sources.is_empty() {
        user.push_str("(No web sources fetched — answer directly.)\n");
    } else {
        for s in sources {
            let excerpt: String = if s.body_text.trim().is_empty() {
                s.citation.snippet.chars().take(600).collect()
            } else {
                s.body_text.chars().take(1200).collect()
            };
            user.push_str(&format!(
                "[{}] {} ({})\n{}\n\n",
                s.citation.idx, s.citation.title, s.citation.url, excerpt
            ));
        }
    }
    (system, user)
}

async fn call_llm_if_configured(
    req: &AgentRequest,
    sources: &[SourceWithText],
) -> Option<(String, Vec<String>, String)> {
    let prov = req.agent_provider.trim().to_ascii_lowercase();
    let key = req.agent_api_key.trim();
    let effective = match prov.as_str() {
        "native" => return None,
        "gemini" | "openai" | "anthropic" | "ollama" => prov.as_str(),
        _ => {
            if key.is_empty() {
                return None;
            } else if key.starts_with("AIza") {
                "gemini"
            } else if key.starts_with("sk-ant-") {
                "anthropic"
            } else {
                "openai"
            }
        }
    };

    if effective != "ollama" && key.is_empty() {
        return None;
    }

    let (system, user) = build_grounded_prompt(&req.query, &req.mode, &req.focus, &req.agent_personality, sources, &req.history);
    let temp = if sources.is_empty() { 0.75 } else { 0.3 };
    let client = llm_client();

    match effective {
        "gemini" => {
            let model = if req.agent_model.trim().is_empty() {
                "gemini-2.5-flash"
            } else {
                req.agent_model.trim()
            };
            let url = format!(
                "https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent?key={}",
                search::url_encode(key)
            );
            let body = serde_json::json!({
                "system_instruction": { "parts": [{ "text": system }] },
                "contents": [{ "role": "user", "parts": [{ "text": user }] }],
                "generationConfig": { "temperature": temp }
            });
            let resp = client.post(&url).json(&body).send().await.ok()?;
            if !resp.status().is_success() {
                return None;
            }
            let val: serde_json::Value = resp.json().await.ok()?;
            let text = val["candidates"][0]["content"]["parts"][0]["text"].as_str()?;
            let (ans, fus) = parse_llm_follow_ups(text);
            Some((ans, fus, format!("Gemini ({model})")))
        }
        "anthropic" => {
            let model = if req.agent_model.trim().is_empty() {
                "claude-3-5-haiku-latest"
            } else {
                req.agent_model.trim()
            };
            let url = if req.agent_endpoint.trim().is_empty() {
                "https://api.anthropic.com/v1/messages".to_string()
            } else {
                req.agent_endpoint.trim().to_string()
            };
            let body = serde_json::json!({
                "model": model,
                "max_tokens": 1400,
                "temperature": temp,
                "system": system,
                "messages": [{ "role": "user", "content": user }]
            });
            let resp = client
                .post(&url)
                .header("x-api-key", key)
                .header("anthropic-version", "2023-06-01")
                .json(&body)
                .send()
                .await
                .ok()?;
            if !resp.status().is_success() {
                return None;
            }
            let val: serde_json::Value = resp.json().await.ok()?;
            let text = val["content"][0]["text"].as_str()?;
            let (ans, fus) = parse_llm_follow_ups(text);
            Some((ans, fus, format!("Claude ({model})")))
        }
        "openai" | "ollama" => {
            let is_ollama = effective == "ollama";
            let model = if req.agent_model.trim().is_empty() {
                if is_ollama { "llama3.2" } else { "gpt-4o-mini" }
            } else {
                req.agent_model.trim()
            };
            let url = if req.agent_endpoint.trim().is_empty() {
                if is_ollama {
                    "http://localhost:11434/v1/chat/completions".to_string()
                } else {
                    "https://api.openai.com/v1/chat/completions".to_string()
                }
            } else {
                let ep = req.agent_endpoint.trim().trim_end_matches('/');
                if ep.ends_with("/chat/completions") {
                    ep.to_string()
                } else {
                    format!("{ep}/v1/chat/completions")
                }
            };
            let body = serde_json::json!({
                "model": model,
                "temperature": temp,
                "messages": [
                    { "role": "system", "content": system },
                    { "role": "user", "content": user }
                ]
            });
            let mut rb = client.post(&url).json(&body);
            if !key.is_empty() {
                rb = rb.bearer_auth(key);
            }
            let resp = rb.send().await.ok()?;
            if !resp.status().is_success() {
                return None;
            }
            let val: serde_json::Value = resp.json().await.ok()?;
            let text = val["choices"][0]["message"]["content"].as_str()?;
            let (ans, fus) = parse_llm_follow_ups(text);
            let label = if is_ollama {
                format!("Ollama ({model})")
            } else {
                format!("LLM ({model})")
            };
            Some((ans, fus, label))
        }
        _ => None,
    }
}

async fn fetch_page_text(url: &str) -> String {
    if !is_safe_url(url) || is_binary_url(url) {
        return String::new();
    }
    let Ok(resp) = http_client().get(url).send().await else {
        return String::new();
    };
    if !resp.status().is_success() {
        return String::new();
    }
    let ctype = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    if !ctype.is_empty() && !ctype.contains("text/html") && !ctype.contains("text/plain") {
        return String::new();
    }
    let Ok(bytes) = resp.bytes().await else {
        return String::new();
    };
    let slice = &bytes[..bytes.len().min(MAX_FETCH_BYTES)];
    let html = String::from_utf8_lossy(slice);
    extract_readable_text(&html)
}

fn format_instant_summary(ia: &search::InstantAnswer) -> Option<String> {
    match ia {
        search::InstantAnswer::Calculator { expression, result, .. } => {
            Some(format!("{expression} = **{result}**"))
        }
        search::InstantAnswer::Unit { value, from_unit, result_text, to_unit, .. } => {
            Some(format!("{value} {from_unit} = **{result_text} {to_unit}**"))
        }
        search::InstantAnswer::Currency { amount, from_code, result, to_code, .. } => {
            Some(format!("{amount} {from_code} = **{result:.2} {to_code}**"))
        }
        search::InstantAnswer::Weather { city, temp_c, condition, .. } => {
            Some(format!("{city}: **{temp_c:.0}°C**, {condition}"))
        }
        search::InstantAnswer::Places { query, location, items } => {
            let names: Vec<String> = items.iter().take(4).map(|p| p.name.clone()).collect();
            if names.is_empty() {
                None
            } else {
                Some(format!("Nearby {query} in {location}: {}", names.join(", ")))
            }
        }
        _ => None,
    }
}

pub fn spawn_agent<F>(req: AgentRequest, mut on_event: F)
where
    F: FnMut(AgentStreamEvent) + Send + 'static,
{
    std::thread::Builder::new()
        .name("grid-agent".to_string())
        .spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("Failed to build Grid Agent runtime");
            rt.block_on(async move {
                run_agent(req, &mut on_event).await;
            });
        })
        .ok();
}

async fn run_agent<F>(req: AgentRequest, on_event: &mut F)
where
    F: FnMut(AgentStreamEvent),
{
    let start = Instant::now();
    let mode = normalize_mode(&req.mode);
    let focus = normalize_focus(&req.focus);
    let mut steps = Vec::new();

    if req.query.trim().is_empty() {
        on_event(AgentStreamEvent::Error {
            message: "Please enter a question for Grid Agent.".to_string(),
        });
        return;
    }

    let step1 = "Planning research strategy...".to_string();
    steps.push(step1.clone());
    on_event(AgentStreamEvent::Step { step: step1 });

    let planned = plan_research_queries(&req.query, mode, focus, &req.history);
    if !planned.is_empty() {
        on_event(AgentStreamEvent::Queries {
            queries: planned.clone(),
        });
    }

    let max_sources = if mode == "deep" { 10 } else { 6 };
    let mut citations: Vec<AgentCitation> = Vec::new();
    let mut seen_urls: HashSet<String> = HashSet::new();
    let mut kp_desc: Option<String> = None;
    let mut instant_text: Option<String> = None;
    let mut related: Vec<String> = Vec::new();
    let mut page_body_override: Option<(String, String)> = None;

    if let Some(ref ctx) = req.page_context
        && is_safe_url(&ctx.url)
    {
        let step_ctx = format!("Reading current page: {}...", domain_from_url(&ctx.url));
        steps.push(step_ctx.clone());
        on_event(AgentStreamEvent::Step { step: step_ctx });
        let body = fetch_page_text(&ctx.url).await;
        if seen_urls.insert(search::canonical_dedup_key(&ctx.url)) {
            citations.push(AgentCitation {
                idx: 1,
                title: if ctx.title.trim().is_empty() {
                    domain_from_url(&ctx.url)
                } else {
                    ctx.title.trim().to_string()
                },
                url: ctx.url.trim().to_string(),
                domain: domain_from_url(&ctx.url),
                snippet: body.chars().take(240).collect(),
            });
            page_body_override = Some((ctx.url.trim().to_string(), body));
        }
    }

    if !planned.is_empty() {
        let step_q = format!(
            "Searching {} {}...",
            planned.len(),
            if planned.len() == 1 { "query" } else { "queries" }
        );
        steps.push(step_q.clone());
        on_event(AgentStreamEvent::Step { step: step_q });

        let vertical = focus_to_vertical(focus);
        let mut futs = Vec::new();
        for q in &planned {
            let sr = SearchRequest {
                query: q.clone(),
                vertical: vertical.to_string(),
                timeframe: String::new(),
                safesearch: "moderate".to_string(),
                page: 1,
                feeling_lucky: false,
                bookmarks: Vec::new(),
                history: Vec::new(),
                boosted_domains: Vec::new(),
                blocked_domains: Vec::new(),
                default_weather_city: String::new(),
                location_mode: req.location_mode.clone(),
                location_label: req.location_label.clone(),
                language: req.language.clone(),
                google_api_key: req.google_api_key.clone(),
                google_cx: req.google_cx.clone(),
                searxng_url: req.searxng_url.clone(),
            };
            futs.push(async move {
                let (tx, rx) = tokio::sync::oneshot::channel();
                search::engine().spawn_search(sr, move |res| {
                    let _ = tx.send(res);
                });
                rx.await.ok()
            });
        }
        let responses = futures_join_all(futs).await;
        for resp in responses.into_iter().flatten() {
            if kp_desc.is_none()
                && let Some(ref kp) = resp.knowledge_panel
                && !kp.description.trim().is_empty()
            {
                kp_desc = Some(kp.description.clone());
            }
            if instant_text.is_none()
                && let Some(ref ia) = resp.instant_answer
            {
                instant_text = format_instant_summary(ia);
            }
            for r in resp.related_searches {
                if !related.iter().any(|x| x.eq_ignore_ascii_case(&r)) {
                    related.push(r);
                }
            }
            let add_cit = |title: String, url: String, domain: String, snippet: String, citations: &mut Vec<AgentCitation>, seen: &mut HashSet<String>| {
                if citations.len() >= max_sources || !is_safe_url(&url) {
                    return;
                }
                if seen.insert(search::canonical_dedup_key(&url)) {
                    let idx = (citations.len() as u32) + 1;
                    citations.push(AgentCitation {
                        idx,
                        title: strip_html_tags(&title),
                        url,
                        domain,
                        snippet: strip_html_tags(&snippet),
                    });
                }
            };
            for w in resp.web_results {
                add_cit(w.title, w.url, w.domain, w.snippet, &mut citations, &mut seen_urls);
            }
            if vertical == "code" {
                for c in resp.code_results {
                    let dom = domain_from_url(&c.url);
                    add_cit(c.title, c.url, dom, c.description, &mut citations, &mut seen_urls);
                }
            } else if vertical == "news" {
                for n in resp.news_results {
                    add_cit(n.title, n.url, n.domain, n.snippet, &mut citations, &mut seen_urls);
                }
            } else if vertical == "discussions" {
                for d in resp.discussion_results {
                    add_cit(d.title, d.url, d.domain, d.snippet, &mut citations, &mut seen_urls);
                }
            }
        }
    }

    on_event(AgentStreamEvent::Sources {
        sources: citations.clone(),
    });

    let fetch_cap = if mode == "deep" { 5 } else { 3 };
    let mut sources_with_text: Vec<SourceWithText> = Vec::with_capacity(citations.len());
    if !citations.is_empty() {
        let to_read = fetch_cap.min(citations.len());
        let step_read = format!(
            "Reading top {} {}...",
            to_read,
            if to_read == 1 { "source" } else { "sources" }
        );
        steps.push(step_read.clone());
        on_event(AgentStreamEvent::Step { step: step_read });

        let mut fetch_futs = Vec::new();
        for cit in citations.iter().take(to_read) {
            let u = cit.url.clone();
            let override_text = page_body_override
                .as_ref()
                .filter(|(pu, _)| pu == &u)
                .map(|(_, b)| b.clone());
            fetch_futs.push(async move {
                match override_text {
                    Some(b) => b,
                    None => fetch_page_text(&u).await,
                }
            });
        }
        let bodies = futures_join_all(fetch_futs).await;
        for (i, cit) in citations.iter().enumerate() {
            let body = bodies.get(i).cloned().unwrap_or_default();
            sources_with_text.push(SourceWithText {
                citation: cit.clone(),
                body_text: body,
            });
        }
    }

    let step_syn = "Synthesizing cited answer...".to_string();
    steps.push(step_syn.clone());
    on_event(AgentStreamEvent::Step { step: step_syn });

    let (answer_md, llm_follow_ups, provider_label) =
        if let Some((ans, fus, label)) = call_llm_if_configured(&req, &sources_with_text).await {
            (ans, fus, label)
        } else {
            let tried_llm = matches!(
                req.agent_provider.trim().to_ascii_lowercase().as_str(),
                "gemini" | "openai" | "anthropic" | "ollama"
            ) || (!req.agent_api_key.trim().is_empty()
                && !req.agent_provider.eq_ignore_ascii_case("native"));
            let ans = synthesize_native_answer(
                &req.query,
                mode,
                focus,
                &req.agent_personality,
                &sources_with_text,
                kp_desc.as_deref(),
                instant_text.as_deref(),
            );
            let lbl = if tried_llm {
                "Grid Native Agent (fallback)"
            } else {
                "Grid Native Agent"
            };
            (ans, Vec::new(), lbl.to_string())
        };

    let follow_ups = if !llm_follow_ups.is_empty() {
        llm_follow_ups
    } else {
        generate_follow_ups(&req.query, &related, focus)
    };

    on_event(AgentStreamEvent::Done {
        answer_md,
        citations,
        follow_ups,
        steps,
        provider_label,
        elapsed_ms: start.elapsed().as_millis() as u64,
    });
}

async fn futures_join_all<F, T>(futs: Vec<F>) -> Vec<T>
where
    F: std::future::Future<Output = T> + Send + 'static,
    T: Send + 'static,
{
    let mut handles = Vec::with_capacity(futs.len());
    for f in futs {
        handles.push(tokio::spawn(f));
    }
    let mut out = Vec::with_capacity(handles.len());
    for h in handles {
        if let Ok(v) = h.await {
            out.push(v);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_plan_research_queries() {
        let q1 = plan_research_queries("rust async runtime", "quick", "all", &[]);
        assert_eq!(q1, vec!["rust async runtime"]);

        let q_deep = plan_research_queries("electric cars", "deep", "all", &[]);
        assert_eq!(q_deep.len(), 3);
        assert!(q_deep[1].contains("analysis"));

        let q_acad = plan_research_queries("transformer attention", "quick", "academic", &[]);
        assert!(q_acad[0].contains("site:arxiv.org"));

        let q_write = plan_research_queries("Write a short email to my team", "quick", "writing", &[]);
        assert!(q_write.is_empty());

        let hist = vec![AgentHistoryTurn {
            query: "tokio runtime".to_string(),
            answer_summary: "Async Rust runtime".to_string(),
        }];
        let q_fu = plan_research_queries("how does it compare?", "quick", "all", &hist);
        assert!(q_fu[0].contains("tokio runtime"));
    }

    #[test]
    fn test_extract_readable_text_strips_noise() {
        let html = r#"
            <html><head><script>alert(1)</script><style>.a{color:red}</style></head>
            <body>
                <nav><a href="/">Home Menu Links Navigation</a></nav>
                <main>
                    <p>We use cookies to improve your experience. Accept cookies now.</p>
                    <p>Rust guarantees memory safety without a garbage collector through its ownership and borrowing model.</p>
                    <p>Tokio provides an asynchronous runtime for writing reliable network applications in Rust at scale.</p>
                </main>
                <footer>All rights reserved 2027 Example Corp.</footer>
            </body></html>
        "#;
        let text = extract_readable_text(html);
        assert!(!text.contains("alert(1)"));
        assert!(!text.contains("Accept cookies"));
        assert!(!text.contains("All rights reserved"));
        assert!(text.contains("ownership and borrowing model"));
        assert!(text.contains("asynchronous runtime"));
    }

    #[test]
    fn test_synthesize_native_answer_and_follow_ups() {
        let sources = vec![
            SourceWithText {
                citation: AgentCitation {
                    idx: 1,
                    title: "Rust Lang".to_string(),
                    url: "https://rust-lang.org".to_string(),
                    domain: "rust-lang.org".to_string(),
                    snippet: "Rust is blazingly fast and memory-efficient with no runtime or garbage collector.".to_string(),
                },
                body_text: "Rust empowers everyone to build reliable and efficient software across platforms. Its rich type system and ownership model guarantee memory safety and thread safety at compile time.".to_string(),
            },
            SourceWithText {
                citation: AgentCitation {
                    idx: 2,
                    title: "Tokio Docs".to_string(),
                    url: "https://tokio.rs".to_string(),
                    domain: "tokio.rs".to_string(),
                    snippet: "Tokio is an event-driven, non-blocking I/O platform for writing asynchronous applications with Rust.".to_string(),
                },
                body_text: "Tokio scales seamlessly on modern multicore hardware using a work-stealing scheduler.".to_string(),
            },
        ];
        let ans = synthesize_native_answer("rust memory safety", "deep", "code", "balanced", &sources, None, None);
        assert!(ans.contains("### Executive Summary"));
        assert!(ans.contains("[1]"));
        assert!(ans.contains("[2]"));

        // Unrelated Knowledge Panel (e.g. Taylor Swift album for "meaning of life") must be ignored.
        let filtered = synthesize_native_answer(
            "the meaning of life in a poem",
            "quick",
            "all",
            "balanced",
            &sources,
            Some("The Life of a Showgirl is the twelfth studio album by the American singer-songwriter Taylor Swift released in October 2025."),
            None,
        );
        assert!(!filtered.contains("Taylor Swift"));

        let fus = generate_follow_ups("rust memory safety", &["rust memory safety".to_string(), "rust borrow checker".to_string()], "code");
        assert!(fus.contains(&"rust borrow checker".to_string()));
        assert!(!fus.iter().any(|f| f.eq_ignore_ascii_case("rust memory safety")));
        assert!(fus.len() >= 3);
    }

    #[test]
    fn test_creative_and_conversational_intent() {
        assert!(is_creative_or_conversational("write me a poem about the ocean"));
        assert!(is_creative_or_conversational("the meaning of life in a poem"));
        assert!(is_creative_or_conversational("can you writew a poewm"));
        assert!(is_creative_or_conversational("hello"));
        assert!(!is_creative_or_conversational("rust async runtime benchmark"));

        assert!(plan_research_queries("write me a poem about the ocean", "quick", "all", &[]).is_empty());
        assert!(plan_research_queries("the meaning of life in a poem", "quick", "all", &[]).is_empty());
        assert!(plan_research_queries("anything at all", "quick", "writing", &[]).is_empty());
        assert!(plan_research_queries("hi", "quick", "all", &[]).is_empty());

        let poem_ans = synthesize_native_answer("write me a poem about the ocean", "quick", "all", "friendly", &[], None, None);
        assert!(poem_ans.contains("Muse"));
        assert!(poem_ans.contains("Google Gemini"));
        assert!(poem_ans.contains("Perplexity"));

        let hi_ans = synthesize_native_answer("hello", "quick", "all", "balanced", &[], None, None);
        assert!(hi_ans.contains("Grid Agent"));
    }
}
