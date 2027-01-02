use crate::agent::{AgentHistoryTurn, AgentPageContext};
use crate::search::url_encode;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebAiProvider {
    Gemini,
    Perplexity,
    ChatGpt,
    Claude,
    Muse,
}

impl WebAiProvider {
    pub fn from_id(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "web:gemini" => Some(Self::Gemini),
            "web:perplexity" => Some(Self::Perplexity),
            "web:chatgpt" => Some(Self::ChatGpt),
            "web:claude" => Some(Self::Claude),
            "web:muse" => Some(Self::Muse),
            _ => None,
        }
    }

    pub fn id(&self) -> &'static str {
        match self {
            Self::Gemini => "web:gemini",
            Self::Perplexity => "web:perplexity",
            Self::ChatGpt => "web:chatgpt",
            Self::Claude => "web:claude",
            Self::Muse => "web:muse",
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Gemini => "Google Gemini (Web)",
            Self::Perplexity => "Perplexity (Web)",
            Self::ChatGpt => "ChatGPT (Web)",
            Self::Claude => "Claude (Web)",
            Self::Muse => "Muse (Web)",
        }
    }

    pub fn login_url(&self) -> &'static str {
        match self {
            Self::Gemini => "https://gemini.google.com/app",
            Self::Perplexity => "https://www.perplexity.ai/",
            Self::ChatGpt => "https://chatgpt.com/",
            Self::Claude => "https://claude.ai/new",
            Self::Muse => "https://muse.ai/",
        }
    }

    pub fn query_url(&self, prompt: &str) -> String {
        let enc = url_encode(prompt);
        match self {
            Self::Perplexity => format!("https://www.perplexity.ai/search?q={enc}"),
            Self::ChatGpt => format!("https://chatgpt.com/?q={enc}"),
            Self::Claude => format!("https://claude.ai/new?q={enc}"),
            Self::Gemini => "https://gemini.google.com/app".to_string(),
            Self::Muse => "https://muse.ai/".to_string(),
        }
    }

    pub fn is_auth_redirect(url: &str) -> bool {
        let low = url.trim().to_ascii_lowercase();
        [
            "accounts.google.com",
            "auth.openai.com",
            "auth.meta.com",
            "accountscenter.meta.com",
            "facebook.com/login",
            "instagram.com/accounts/login",
            "meta.com/login",
            "auth0.com",
            "challenges.cloudflare.com",
            "/login",
            "/signin",
            "/sign-in",
        ]
        .iter()
        .any(|needle| low.contains(needle))
    }
}

pub fn resolve_web_provider(
    agent_provider: &str,
    agent_api_key: &str,
    connected_accounts: &[String],
) -> Option<WebAiProvider> {
    if let Some(p) = WebAiProvider::from_id(agent_provider) {
        return Some(p);
    }
    if agent_provider.trim().eq_ignore_ascii_case("auto") && agent_api_key.trim().is_empty() {
        for acc in connected_accounts {
            if let Some(p) = WebAiProvider::from_id(acc) {
                return Some(p);
            }
        }
    }
    None
}

pub fn format_muse_action_directive(action: &str) -> Option<&'static str> {
    match action.trim().to_ascii_lowercase().as_str() {
        "side_chat" => Some("[Muse Side Chat: treat this as a focused, branched sub-topic separate from the main chat thread.]"),
        "task" => Some("[Muse Background Goal / Task: turn this into a Goal -> Plan -> Check-in -> Action workflow, execute steps autonomously, and pause for explicit approval before any external or irreversible action.]"),
        "vm" => Some("[Muse Secure VM: use the Muse Secure VM browser/computer environment to browse, inspect, or execute this web task and report progress and results.]"),
        "connector" => Some("[Muse Connectors: use my enabled app/MCP connectors (Email, Calendar, Notion, Dropbox, Instagram, Facebook, Zapier, etc.) as needed and request explicit approval before sending, modifying, or purchasing.]"),
        "memory" => Some("[Muse Memory: inspect, save, update, or forget items in my Muse Memory (MUSE-Mem) as requested.]"),
        "artifact" => Some("[Muse Artifact: produce a clean, structured artifact such as a plan, table, schedule, checklist, or document.]"),
        "feed" => Some("[Muse Feed: summarize proactive updates, ongoing goal progress, and highlights from my Feed.]"),
        "ideas" => Some("[Muse Ideas: surface proactive suggestions, creative proposals, and recommended next actions based on my ongoing goals and context.]"),
        "approvals" => Some("[Muse Approvals & Activity: summarize any pending Sentinel approval requests and recent agent activity logs.]"),
        _ => None,
    }
}

pub fn muse_action_step_label(action: &str) -> &'static str {
    match action.trim().to_ascii_lowercase().as_str() {
        "side_chat" => "Opening Muse Side Chat...",
        "task" => "Delegating background goal to Muse...",
        "vm" => "Running task in Muse Secure VM...",
        "connector" => "Running Muse Connector workflow...",
        "memory" => "Accessing Muse Memory (MUSE-Mem)...",
        "artifact" => "Generating Muse Artifact...",
        "feed" => "Querying Muse Feed...",
        "ideas" => "Gathering Muse Ideas...",
        "approvals" => "Checking Muse Sentinel approvals...",
        _ => "Connecting to Muse (Web)...",
    }
}

#[allow(clippy::too_many_arguments)]
pub fn format_web_prompt_for_provider(
    provider: WebAiProvider,
    query: &str,
    mode: &str,
    focus: &str,
    personality: &str,
    muse_action: &str,
    history: &[AgentHistoryTurn],
    page_context: Option<&AgentPageContext>,
) -> String {
    let q = query.trim();
    let mut parts: Vec<String> = Vec::new();
    if provider == WebAiProvider::Muse
        && let Some(d) = format_muse_action_directive(muse_action)
    {
        parts.push(d.to_string());
    }
    let tone = match personality.trim().to_ascii_lowercase().as_str() {
        "friendly" => Some("[Style: warm, friendly, conversational — open naturally, e.g. 'Here's ...']"),
        "creative" => Some("[Style: vivid, imaginative, expressive]"),
        "concise" => Some("[Style: ultra-concise and direct]"),
        "technical" => Some("[Style: precise, analytical, and technical]"),
        _ => None,
    };
    if let Some(t) = tone {
        parts.push(t.to_string());
    }
    if focus.eq_ignore_ascii_case("writing") {
        let ql = q.to_ascii_lowercase();
        if !ql.starts_with("write") && !ql.starts_with("draft") && !ql.starts_with("compose") {
            parts.push("[Write the requested piece directly rather than describing or searching for it.]".to_string());
        }
    }
    if let Some(ctx) = page_context
        && !ctx.url.trim().is_empty()
    {
        if ctx.title.trim().is_empty() {
            parts.push(format!("Page context: {}", ctx.url.trim()));
        } else {
            parts.push(format!("Page context: {} ({})", ctx.title.trim(), ctx.url.trim()));
        }
    }
    if !history.is_empty() {
        let mut h_lines = Vec::new();
        for h in history.iter().rev().take(2).rev() {
            let hq = h.query.trim();
            if hq.is_empty() {
                continue;
            }
            let ha: String = h.answer_summary.trim().chars().take(180).collect();
            if ha.is_empty() {
                h_lines.push(format!("Prev Q: {hq}"));
            } else {
                h_lines.push(format!("Prev Q: {hq}\nPrev A: {ha}"));
            }
        }
        if !h_lines.is_empty() {
            parts.push(h_lines.join("\n"));
        }
    }
    if parts.is_empty() {
        let mut out = q.to_string();
        if mode.eq_ignore_ascii_case("deep") && !focus.eq_ignore_ascii_case("writing") {
            out.push_str("\n\n(Please provide a thorough, well-structured answer with sources if available.)");
        }
        return out;
    }
    parts.push(q.to_string());
    parts.join("\n\n")
}

pub fn format_web_prompt(
    query: &str,
    mode: &str,
    focus: &str,
    personality: &str,
    history: &[AgentHistoryTurn],
    page_context: Option<&AgentPageContext>,
) -> String {
    format_web_prompt_for_provider(
        WebAiProvider::Gemini,
        query,
        mode,
        focus,
        personality,
        "",
        history,
        page_context,
    )
}

pub fn build_runner_script(
    req_id: &str,
    provider: WebAiProvider,
    prompt: &str,
    mode: &str,
) -> String {
    let req_json = serde_json::to_string(req_id).unwrap_or_else(|_| "\"\"".to_string());
    let prov_id_json = serde_json::to_string(provider.id()).unwrap_or_else(|_| "\"\"".to_string());
    let prov_label_json = serde_json::to_string(provider.label()).unwrap_or_else(|_| "\"\"".to_string());
    let login_url_json = serde_json::to_string(provider.login_url()).unwrap_or_else(|_| "\"\"".to_string());
    let prompt_json = serde_json::to_string(prompt).unwrap_or_else(|_| "\"\"".to_string());
    let mode_json = serde_json::to_string(mode).unwrap_or_else(|_| "\"quick\"".to_string());

    format!(
        r#"(function() {{
  const REQ_ID = {req_json};
  const PROV_ID = {prov_id_json};
  const PROV_LABEL = {prov_label_json};
  const LOGIN_URL = {login_url_json};
  const PROMPT = {prompt_json};
  const MODE = {mode_json};
  const START_TS = Date.now();
  const HARD_TIMEOUT_MS = (PROV_ID === 'web:muse') ? 75000 : 45000;
  if (document.documentElement && document.documentElement.dataset.agJob === REQ_ID) return;
  if (document.documentElement) document.documentElement.dataset.agJob = REQ_ID;
  let stopped = false;
  let submitted = false;
  let submitAttempts = 0;
  let lastSubmitTs = 0;
  let baselineCount = 0;
  let baselineLastText = '';
  let lastMd = '';
  let stableTicks = 0;
  let steps = ['Connected to ' + PROV_LABEL];
  let lastStepSent = '';

  function send(payload) {{
    const msg = JSON.stringify(Object.assign({{ req_id: REQ_ID }}, payload));
    try {{
      if (window.ipc && typeof window.ipc.postMessage === 'function') {{
        window.ipc.postMessage(msg);
      }} else if (window.__gridAgentBridge && typeof window.__gridAgentBridge.postMessage === 'function') {{
        window.__gridAgentBridge.postMessage(msg);
      }}
    }} catch (_) {{}}
  }}

  function emitStep(text) {{
    if (!text || text === lastStepSent) return;
    lastStepSent = text;
    steps.push(text);
    send({{ kind: 'step', step: text }});
  }}

  function authRequired(reason) {{
    if (stopped) return;
    stopped = true;
    send({{
      kind: 'auth_required',
      provider: PROV_ID,
      label: PROV_LABEL,
      login_url: LOGIN_URL,
      message: reason || ('Please sign in to ' + PROV_LABEL + ' to continue.')
    }});
  }}

  function checkGate() {{
    const href = (location.href || '').toLowerCase();
    if (
      href.includes('accounts.google.com') ||
      href.includes('auth.openai.com') ||
      href.includes('auth.meta.com') ||
      href.includes('accountscenter.meta.com') ||
      href.includes('facebook.com/login') ||
      href.includes('instagram.com/accounts/login') ||
      href.includes('meta.com/login') ||
      href.includes('auth0.com') ||
      href.includes('challenges.cloudflare.com') ||
      href.includes('/login') ||
      href.includes('/signin') ||
      href.includes('/sign-in')
    ) {{
      authRequired('Sign-in or verification required on ' + PROV_LABEL + '.');
      return true;
    }}
    if (document.querySelector('.cf-turnstile, iframe[src*="challenges.cloudflare.com"], iframe[src*="recaptcha"], #challenge-running')) {{
      authRequired('Human verification requested by ' + PROV_LABEL + '. Please open and complete it in a tab.');
      return true;
    }}
    const bodyText = ((document.body && document.body.innerText) || '').slice(0, 1200).toLowerCase();
    if (
      bodyText.includes('verify you are human') ||
      bodyText.includes('just a moment...') ||
      (bodyText.includes('sign in to continue') && !getComposer())
    ) {{
      authRequired('Please sign in or verify on ' + PROV_LABEL + ' to use your account.');
      return true;
    }}
    if (
      PROV_ID === 'web:muse' &&
      (Date.now() - START_TS > 3500) &&
      !getComposer() &&
      (
        (document.documentElement && document.documentElement.getAttribute('data-hatch-initial-trace-policy') === 'hatch.login') ||
        (bodyText.includes('log in') && bodyText.includes('muse') && getResponseNodes().length === 0)
      )
    ) {{
      authRequired('Please sign in to Muse (muse.ai) in a Grid tab to use your account.');
      return true;
    }}
    return false;
  }}

  function getComposer() {{
    if (PROV_ID === 'web:gemini') {{
      return document.querySelector('div.ql-editor[contenteditable="true"], rich-textarea [contenteditable="true"], [role="textbox"][contenteditable="true"]');
    }}
    if (PROV_ID === 'web:chatgpt') {{
      return document.querySelector('#prompt-textarea, div[contenteditable="true"][id*="prompt"], [contenteditable="true"]');
    }}
    if (PROV_ID === 'web:claude') {{
      return document.querySelector('.ProseMirror[contenteditable="true"], div[contenteditable="true"]');
    }}
    if (PROV_ID === 'web:muse') {{
      return document.querySelector(
        '[data-testid*="composer"] [contenteditable="true"], [data-testid*="chat-input"] [contenteditable="true"], ' +
        '[data-testid*="composer"] textarea, [data-testid*="chat-input"] textarea, ' +
        'textarea[placeholder*="Muse" i], textarea[placeholder*="Ask" i], textarea[placeholder*="Message" i], textarea[placeholder*="Goal" i], ' +
        'div.ProseMirror[contenteditable="true"], div[data-lexical-editor="true"][contenteditable="true"], ' +
        '[role="textbox"][contenteditable="true"], main textarea, form textarea, main [contenteditable="true"]'
      );
    }}
    return document.querySelector('textarea[placeholder], div[contenteditable="true"]');
  }}

  function getSendButton() {{
    if (PROV_ID === 'web:gemini') {{
      return document.querySelector('button[aria-label*="Send"], button.send-button, button[data-test-id="send-button"]');
    }}
    if (PROV_ID === 'web:chatgpt') {{
      return document.querySelector('button[data-testid="send-button"], button[aria-label*="Send"]');
    }}
    if (PROV_ID === 'web:claude') {{
      return document.querySelector('button[aria-label*="Send"], button[type="submit"]');
    }}
    if (PROV_ID === 'web:muse') {{
      const direct = document.querySelector('button[data-testid*="send" i], button[aria-label*="Send" i], button[aria-label*="Submit" i], [data-testid*="composer"] button[type="submit"], form button[type="submit"]');
      if (direct) return direct;
      const comp = getComposer();
      const box = comp && (comp.closest('form') || comp.closest('[data-testid*="composer"]') || comp.parentElement);
      if (box) {{
        const btns = Array.from(box.querySelectorAll('button')).filter(b => {{
          if (isBtnDisabled(b)) return false;
          const lbl = ((b.getAttribute('aria-label') || '') + ' ' + (b.innerText || '')).trim();
          return !/attach|upload|voice|mic|record|menu|close|cancel|stop/i.test(lbl);
        }});
        if (btns.length > 0) return btns[btns.length - 1];
      }}
      return null;
    }}
    return document.querySelector('button[aria-label*="Submit"], button[aria-label*="Send"], button[type="submit"]');
  }}

  function getResponseNodes() {{
    if (PROV_ID === 'web:gemini') {{
      return Array.from(document.querySelectorAll('model-response message-content .markdown, model-response .markdown, message-content .markdown, model-response message-content'));
    }}
    if (PROV_ID === 'web:chatgpt') {{
      return Array.from(document.querySelectorAll('[data-message-author-role="assistant"] .markdown, [data-message-author-role="assistant"]'));
    }}
    if (PROV_ID === 'web:claude') {{
      return Array.from(document.querySelectorAll('[data-is-streaming] .font-claude-message, .font-claude-message, .font-claude-response'));
    }}
    if (PROV_ID === 'web:muse') {{
      const primary = Array.from(document.querySelectorAll('[data-testid*="assistant-message"], [data-testid*="agent-message"], [data-message-author-role="assistant"], [data-role="assistant"], [data-sender="assistant"], [data-sender="muse"]'));
      if (primary.length > 0) return primary;
      const secondary = Array.from(document.querySelectorAll('[data-testid*="message"]:not([data-testid*="user"]) .prose, [data-testid*="message"]:not([data-testid*="user"]) .markdown'));
      if (secondary.length > 0) return secondary;
      const fallback = Array.from(document.querySelectorAll('main article, main [role="article"], main .prose, main .markdown')).filter(el => {{
        const role = (el.getAttribute('data-role') || el.getAttribute('data-author') || '').toLowerCase();
        const tid = (el.getAttribute('data-testid') || '').toLowerCase();
        return role !== 'user' && !tid.includes('user');
      }});
      return fallback.filter(el => !fallback.some(other => other !== el && other.contains(el)));
    }}
    const ansBlocks = Array.from(document.querySelectorAll('main [data-testid*="answer"], [data-testid*="answer"]'));
    if (ansBlocks.length > 0) return ansBlocks;
    const rawProse = Array.from(document.querySelectorAll('main .prose, .prose, [class*="prose"]'));
    return rawProse.filter(el => !rawProse.some(other => other !== el && other.contains(el)));
  }}

  function detectMuseApproval() {{
    if (PROV_ID !== 'web:muse') return null;
    const boxes = Array.from(document.querySelectorAll('[data-testid*="approval" i], [class*="approval" i], [role="alertdialog"], [role="dialog"]'));
    for (const box of boxes) {{
      if (!box || box.offsetParent === null) continue;
      const btns = Array.from(box.querySelectorAll('button'));
      const hasApprove = btns.some(b => /^(approve|allow once|always allow|confirm)$/i.test((b.innerText || b.getAttribute('aria-label') || '').trim()));
      const hasDeny = btns.some(b => /^(deny|reject|decline|cancel)$/i.test((b.innerText || b.getAttribute('aria-label') || '').trim()));
      if (hasApprove && hasDeny) {{
        const summary = (box.innerText || '').replace(/\s+/g, ' ').trim().slice(0, 360) || 'Muse paused and requested your approval before continuing.';
        return summary;
      }}
    }}
    return null;
  }}

  function extractMuseStatusStep() {{
    if (PROV_ID !== 'web:muse') return '';
    const els = Array.from(document.querySelectorAll('[data-testid*="status" i], [data-testid*="tool" i], [data-testid*="step" i], [aria-live="polite"]'));
    for (let i = els.length - 1; i >= 0; i--) {{
      const txt = (els[i].innerText || '').replace(/\s+/g, ' ').trim();
      if (txt.length >= 6 && txt.length <= 110) return txt;
    }}
    return '';
  }}

  function isStreaming() {{
    return !!document.querySelector('.result-streaming, [data-is-streaming="true"], button[aria-label*="Stop"], button[data-testid="stop-button"], mat-icon[fonticon="stop"], mat-progress-bar, [aria-busy="true"]');
  }}

  function isBtnDisabled(btn) {{
    return !btn || !!btn.disabled || btn.getAttribute('aria-disabled') === 'true';
  }}

  function insertText(el, text) {{
    el.focus();
    if (el.tagName === 'TEXTAREA' || el.tagName === 'INPUT') {{
      const setter = Object.getOwnPropertyDescriptor(window.HTMLTextAreaElement.prototype, 'value');
      if (setter && setter.set) setter.set.call(el, text);
      else el.value = text;
      el.dispatchEvent(new Event('input', {{ bubbles: true }}));
      el.dispatchEvent(new Event('change', {{ bubbles: true }}));
      return;
    }}
    try {{
      const sel = window.getSelection();
      const range = document.createRange();
      range.selectNodeContents(el);
      sel.removeAllRanges();
      sel.addRange(range);
      document.execCommand('insertText', false, text);
    }} catch (_) {{
      el.textContent = text;
    }}
    el.dispatchEvent(new InputEvent('input', {{ bubbles: true, inputType: 'insertText', data: text }}));
  }}

  function pressEnter(el) {{
    const opts = {{ key: 'Enter', code: 'Enter', keyCode: 13, which: 13, bubbles: true, cancelable: true }};
    el.dispatchEvent(new KeyboardEvent('keydown', opts));
    el.dispatchEvent(new KeyboardEvent('keypress', opts));
    el.dispatchEvent(new KeyboardEvent('keyup', opts));
  }}

  function domToMd(root) {{
    if (!root) return '';
    function walk(node) {{
      if (!node) return '';
      if (node.nodeType === 3) return node.nodeValue || '';
      if (node.nodeType !== 1) return '';
      const tag = node.tagName.toLowerCase();
      if (tag === 'script' || tag === 'style' || tag === 'svg' || tag === 'button' || tag === 'noscript') return '';
      const inner = () => Array.from(node.childNodes).map(walk).join('');
      if (tag === 'br') return '\n';
      if (tag === 'hr') return '\n---\n';
      if (tag === 'h1' || tag === 'h2' || tag === 'h3' || tag === 'h4') {{
        const hashes = '#'.repeat(Math.min(4, Math.max(2, Number(tag[1]))));
        return '\n\n' + hashes + ' ' + inner().trim() + '\n\n';
      }}
      if (tag === 'strong' || tag === 'b') {{
        const t = inner();
        return t.trim() ? '**' + t.trim() + '**' : '';
      }}
      if (tag === 'em' || tag === 'i') {{
        const t = inner();
        return t.trim() ? '*' + t.trim() + '*' : '';
      }}
      if (tag === 'pre') {{
        const codeEl = node.querySelector('code');
        const txt = codeEl ? codeEl.textContent : node.textContent;
        const langMatch = codeEl && (codeEl.className || '').match(/language-([a-z0-9_+-]+)/i);
        const lang = langMatch ? langMatch[1] : '';
        return '\n\n```' + lang + '\n' + (txt || '').replace(/\n+$/, '') + '\n```\n\n';
      }}
      if (tag === 'code') {{
        const t = node.textContent || '';
        return t.includes('\n') ? '\n```\n' + t + '\n```\n' : '`' + t + '`';
      }}
      if (tag === 'a') {{
        const href = node.getAttribute('href') || '';
        const t = inner().trim();
        if (/^https?:\/\//i.test(href) && t && !/^\d+$/.test(t)) return '[' + t + '](' + href + ')';
        return t;
      }}
      if (tag === 'blockquote') {{
        return '\n\n' + inner().trim().split('\n').map(l => '> ' + l).join('\n') + '\n\n';
      }}
      if (tag === 'li') {{
        const parent = node.parentElement && node.parentElement.tagName.toLowerCase();
        const prefix = parent === 'ol' ? (Array.from(node.parentElement.children).indexOf(node) + 1) + '. ' : '- ';
        return prefix + inner().trim().replace(/\n+/g, ' ') + '\n';
      }}
      if (tag === 'ul' || tag === 'ol') return '\n\n' + inner() + '\n';
      if (tag === 'table') {{
        const rows = Array.from(node.querySelectorAll('tr')).map(tr =>
          Array.from(tr.querySelectorAll('th,td')).map(c => walk(c).trim().replace(/\n+/g, ' '))
        ).filter(r => r.length > 0);
        if (!rows.length) return '';
        const lines = ['| ' + rows[0].join(' | ') + ' |', '| ' + rows[0].map(() => '---').join(' | ') + ' |'];
        for (let i = 1; i < rows.length; i++) lines.push('| ' + rows[i].join(' | ') + ' |');
        return '\n\n' + lines.join('\n') + '\n\n';
      }}
      if (tag === 'p' || tag === 'div' || tag === 'section' || tag === 'article') {{
        const t = inner();
        return t.trim() ? '\n\n' + t.trim() + '\n\n' : '';
      }}
      return inner();
    }}
    return walk(root).replace(/\n{{3,}}/g, '\n\n').trim();
  }}

  function extractCitations(root) {{
    const out = [];
    const seen = new Set();
    const curHost = location.hostname.replace(/^www\./, '').toLowerCase();
    const anchors = Array.from((root || document).querySelectorAll('a[href^="http"]'));
    for (const a of anchors) {{
      if (out.length >= 10) break;
      const href = a.href || '';
      try {{
        const u = new URL(href);
        const dom = u.hostname.replace(/^www\./, '').toLowerCase();
        if (!dom || dom === curHost || dom.includes('google.com/url') || dom.includes('openai.com') || dom.includes('anthropic.com') || dom.includes('perplexity.ai') || dom.includes('muse.ai')) continue;
        if (seen.has(href)) continue;
        seen.add(href);
        const title = (a.innerText || a.getAttribute('title') || dom).trim().slice(0, 120) || dom;
        out.push({{ idx: out.length + 1, title, url: href, domain: dom, snippet: '' }});
      }} catch (_) {{}}
    }}
    return out;
  }}

  function trySubmitPrompt() {{
    const hasQueryInUrl = (PROV_ID === 'web:perplexity' && location.search.includes('q=')) ||
      (PROV_ID === 'web:chatgpt' && location.search.includes('q=')) ||
      (PROV_ID === 'web:claude' && location.search.includes('q='));
    if (hasQueryInUrl) {{
      const nodes = getResponseNodes();
      if (nodes.length > 0 || isStreaming()) {{
        submitted = true;
        emitStep('Waiting for ' + PROV_LABEL + ' response...');
        return true;
      }}
      const comp = getComposer();
      if (comp && (Date.now() - START_TS > 2600)) {{
        const existing = (comp.value || comp.innerText || '').trim();
        if (!existing) insertText(comp, PROMPT);
        const btn = getSendButton();
        if (!isBtnDisabled(btn)) btn.click();
        else pressEnter(comp);
        submitted = true;
        submitAttempts = 1;
        lastSubmitTs = Date.now();
        emitStep('Submitted prompt to ' + PROV_LABEL + '...');
        return true;
      }}
      return false;
    }}
    const comp = getComposer();
    if (!comp) return false;
    const existingNodes = getResponseNodes();
    baselineCount = existingNodes.length;
    baselineLastText = existingNodes.length ? (existingNodes[existingNodes.length - 1].innerText || '').trim() : '';
    insertText(comp, PROMPT);
    setTimeout(() => {{
      const btn = getSendButton();
      if (!isBtnDisabled(btn)) btn.click();
      else pressEnter(comp);
    }}, 220);
    submitted = true;
    submitAttempts = 1;
    lastSubmitTs = Date.now();
    emitStep('Sent prompt to ' + PROV_LABEL + '...');
    return true;
  }}

  if (checkGate()) return;
  emitStep('Preparing ' + PROV_LABEL + ' session...');

  const timer = setInterval(() => {{
    if (stopped) {{ clearInterval(timer); return; }}
    if (Date.now() - START_TS > HARD_TIMEOUT_MS) {{
      stopped = true;
      clearInterval(timer);
      if (lastMd.trim()) {{
        send({{
          kind: 'done',
          answer_md: lastMd,
          citations: extractCitations(getResponseNodes().slice(-1)[0]),
          follow_ups: [],
          steps,
          provider_label: PROV_LABEL,
          elapsed_ms: Date.now() - START_TS
        }});
      }} else {{
        send({{ kind: 'error', message: PROV_LABEL + ' timed out before returning a response. Please verify you are signed in.' }});
      }}
      return;
    }}
    if (checkGate()) {{ clearInterval(timer); return; }}

    if (!submitted) {{
      if (Date.now() - START_TS > 9000 && !getComposer() && getResponseNodes().length === 0) {{
        authRequired('Could not find prompt input on ' + PROV_LABEL + '. Please sign in first.');
        clearInterval(timer);
        return;
      }}
      trySubmitPrompt();
      return;
    }}

    if (PROV_ID === 'web:muse') {{
      const approvalSummary = detectMuseApproval();
      if (approvalSummary) {{
        stopped = true;
        clearInterval(timer);
        send({{
          kind: 'approval_required',
          provider: PROV_ID,
          label: PROV_LABEL,
          url: location.href || LOGIN_URL,
          summary: approvalSummary,
          answer_md: lastMd,
          steps
        }});
        return;
      }}
      const museStep = extractMuseStatusStep();
      if (museStep) emitStep('Muse: ' + museStep);
    }}

    const nodes = getResponseNodes();
    const streaming = isStreaming();
    const latestText = nodes.length ? (nodes[nodes.length - 1].innerText || '').trim() : '';
    const hasNewResponse = nodes.length > baselineCount ||
      (PROV_ID === 'web:muse' && nodes.length > 0 && latestText !== baselineLastText) ||
      (PROV_ID !== 'web:gemini' && PROV_ID !== 'web:muse' && nodes.length > 0);
    if (!hasNewResponse) {{
      if (!streaming && submitAttempts < 3 && (Date.now() - lastSubmitTs) > 1400) {{
        const comp = getComposer();
        if (comp && (comp.value || comp.innerText || '').trim()) {{
          const btn = getSendButton();
          if (!isBtnDisabled(btn)) btn.click();
          else pressEnter(comp);
          submitAttempts += 1;
          lastSubmitTs = Date.now();
        }}
      }}
      emitStep('Generating response via ' + PROV_LABEL + '...');
      return;
    }}
    const latest = nodes[nodes.length - 1];
    const md = PROV_ID === 'web:perplexity' && nodes.length > 1
      ? nodes.map(n => domToMd(n)).filter(Boolean).join('\n\n')
      : domToMd(latest);
    const citsRoot = PROV_ID === 'web:perplexity' ? (document.querySelector('main') || latest) : (latest.closest('article, model-response, [data-message-author-role="assistant"]') || latest);
    const cits = extractCitations(citsRoot);
    if (md && md !== lastMd) {{
      lastMd = md;
      stableTicks = 0;
      emitStep(streaming ? 'Streaming answer from ' + PROV_LABEL + '...' : 'Reading answer from ' + PROV_LABEL + '...');
      send({{ kind: 'delta', answer_md: md, citations: cits }});
    }} else if (md && !streaming) {{
      stableTicks += 1;
      if (stableTicks >= 4) {{
        stopped = true;
        clearInterval(timer);
        send({{
          kind: 'done',
          answer_md: lastMd,
          citations: cits,
          follow_ups: [],
          steps,
          provider_label: PROV_LABEL,
          elapsed_ms: Date.now() - START_TS
        }});
      }}
    }}
  }}, 350);
}})();"#,
        req_json = req_json,
        prov_id_json = prov_id_json,
        prov_label_json = prov_label_json,
        login_url_json = login_url_json,
        prompt_json = prompt_json,
        mode_json = mode_json,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_resolve_web_provider() {
        assert_eq!(
            resolve_web_provider("web:gemini", "", &[]),
            Some(WebAiProvider::Gemini)
        );
        assert_eq!(
            resolve_web_provider("web:perplexity", "sk-123", &[]),
            Some(WebAiProvider::Perplexity)
        );
        assert_eq!(
            resolve_web_provider("auto", "", &["web:claude".to_string()]),
            Some(WebAiProvider::Claude)
        );
        assert_eq!(
            resolve_web_provider("auto", "AIza-key", &["web:gemini".to_string()]),
            None
        );
        assert_eq!(
            resolve_web_provider("native", "", &["web:gemini".to_string()]),
            None
        );
        assert_eq!(resolve_web_provider("auto", "", &[]), None);
    }

    #[test]
    fn test_query_urls_and_auth_redirect() {
        assert!(WebAiProvider::Perplexity.query_url("rust lang").contains("perplexity.ai/search?q=rust+lang")
            || WebAiProvider::Perplexity.query_url("rust lang").contains("perplexity.ai/search?q=rust%20lang"));
        assert!(WebAiProvider::ChatGpt.query_url("hello world").contains("chatgpt.com/?q="));
        assert!(WebAiProvider::Claude.query_url("hi").contains("claude.ai/new?q="));
        assert_eq!(WebAiProvider::Gemini.query_url("poem"), "https://gemini.google.com/app");

        assert!(WebAiProvider::is_auth_redirect("https://accounts.google.com/v3/signin/identifier"));
        assert!(WebAiProvider::is_auth_redirect("https://auth.openai.com/log-in"));
        assert!(WebAiProvider::is_auth_redirect("https://auth.meta.com/login"));
        assert!(WebAiProvider::is_auth_redirect("https://accountscenter.meta.com/"));
        assert!(WebAiProvider::is_auth_redirect("https://www.facebook.com/login/?next=https://muse.ai"));
        assert!(WebAiProvider::is_auth_redirect("https://www.instagram.com/accounts/login/"));
        assert!(WebAiProvider::is_auth_redirect("https://challenges.cloudflare.com/cdn-cgi/challenge"));
        assert!(WebAiProvider::is_auth_redirect("https://example.com/login"));
        assert!(!WebAiProvider::is_auth_redirect("https://www.perplexity.ai/search?q=rust"));
        assert!(!WebAiProvider::is_auth_redirect("https://muse.ai/"));
    }

    #[test]
    fn test_muse_provider_and_directives() {
        assert_eq!(WebAiProvider::from_id("web:muse"), Some(WebAiProvider::Muse));
        assert_eq!(WebAiProvider::Muse.id(), "web:muse");
        assert_eq!(WebAiProvider::Muse.label(), "Muse (Web)");
        assert_eq!(WebAiProvider::Muse.login_url(), "https://muse.ai/");
        assert_eq!(WebAiProvider::Muse.query_url("plan trip"), "https://muse.ai/");
        assert_eq!(
            resolve_web_provider("web:muse", "", &[]),
            Some(WebAiProvider::Muse)
        );
        assert_eq!(
            resolve_web_provider("auto", "", &["web:muse".to_string()]),
            Some(WebAiProvider::Muse)
        );

        assert!(format_muse_action_directive("chat").is_none());
        assert!(format_muse_action_directive("task").unwrap().contains("Goal -> Plan"));
        assert!(format_muse_action_directive("vm").unwrap().contains("Secure VM"));
        assert!(format_muse_action_directive("connector").unwrap().contains("MCP"));
        assert!(format_muse_action_directive("memory").unwrap().contains("MUSE-Mem"));
        assert!(format_muse_action_directive("feed").unwrap().contains("Feed"));
        assert!(format_muse_action_directive("ideas").unwrap().contains("Ideas"));
        assert!(format_muse_action_directive("approvals").unwrap().contains("Sentinel"));
        assert!(format_muse_action_directive("side_chat").unwrap().contains("Side Chat"));
        assert!(format_muse_action_directive("artifact").unwrap().contains("Artifact"));

        let muse_prompt = format_web_prompt_for_provider(
            WebAiProvider::Muse,
            "Book flights under $600",
            "deep",
            "all",
            "balanced",
            "task",
            &[],
            None,
        );
        assert!(muse_prompt.contains("[Muse Background Goal / Task:"));
        assert!(muse_prompt.contains("Book flights under $600"));
        assert!(muse_action_step_label("vm").contains("Secure VM"));

        let script = build_runner_script("req-muse", WebAiProvider::Muse, "check feed", "quick");
        assert!(script.contains("web:muse"));
        assert!(script.contains("auth.meta.com"));
        assert!(script.contains("approval_required"));
        assert!(script.contains("75000"));
        assert!(script.contains("muse.ai"));
        assert!(script.contains("baselineLastText"));
    }

    #[test]
    fn test_format_web_prompt_and_runner_script() {
        let p = format_web_prompt("write me a poem", "quick", "all", "balanced", &[], None);
        assert_eq!(p, "write me a poem");

        let p_friendly = format_web_prompt("the meaning of life", "quick", "writing", "friendly", &[], None);
        assert!(p_friendly.contains("warm, friendly"));
        assert!(p_friendly.contains("Write the requested piece directly"));

        let p_deep = format_web_prompt("rust vs go", "deep", "all", "balanced", &[], None);
        assert!(p_deep.contains("thorough, well-structured"));

        let hist = vec![AgentHistoryTurn {
            query: "tokio".to_string(),
            answer_summary: "Async runtime for Rust.".to_string(),
        }];
        let ctx = AgentPageContext {
            title: "Docs".to_string(),
            url: "https://tokio.rs".to_string(),
        };
        let p_ctx = format_web_prompt("summarize", "quick", "all", "balanced", &hist, Some(&ctx));
        assert!(p_ctx.contains("Docs (https://tokio.rs)"));
        assert!(p_ctx.contains("Prev Q: tokio"));

        let script = build_runner_script("req-1", WebAiProvider::Gemini, "write a poem", "quick");
        assert!(script.contains("auth_required"));
        assert!(script.contains("cf-turnstile"));
        assert!(script.contains("aria-disabled"));
        assert!(script.contains("dataset.agJob"));
        assert!(script.contains(".result-streaming"));
        assert!(script.contains("window.ipc.postMessage"));
        assert!(script.contains("domToMd"));
        assert!(!script.contains("__gridAgentSecret"));
    }
}
