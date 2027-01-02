package com.grid.app

import android.annotation.SuppressLint
import android.content.Context
import android.os.Handler
import android.os.Looper
import android.view.View
import android.view.ViewGroup
import android.webkit.CookieManager
import android.webkit.JavascriptInterface
import android.webkit.WebChromeClient
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import org.json.JSONObject
import java.util.Locale

/**
 * Pure-Kotlin helper & hidden worker WebView bridge mirroring `src/agent_web.rs`.
 * Uses the user's authenticated browser session cookies (via shared Android CookieManager)
 * to query Muse, Google Gemini, Perplexity, ChatGPT, or Claude and stream Markdown answers back
 * to `grid://agent`. Never bypasses sign-in or human-verification gates.
 */
class AgentWebBridge(
    private val context: Context,
    private val hostContainer: ViewGroup,
    private val onConnected: (String) -> Unit
) {
    enum class WebAiProvider(
        val id: String,
        val label: String,
        val loginUrl: String
    ) {
        GEMINI("web:gemini", "Google Gemini (Web)", "https://gemini.google.com/app"),
        PERPLEXITY("web:perplexity", "Perplexity (Web)", "https://www.perplexity.ai/"),
        CHATGPT("web:chatgpt", "ChatGPT (Web)", "https://chatgpt.com/"),
        CLAUDE("web:claude", "Claude (Web)", "https://claude.ai/new"),
        MUSE("web:muse", "Muse (Web)", "https://muse.ai/");

        fun queryUrl(prompt: String): String {
            val enc = GridSearchEngine.urlEncode(prompt)
            return when (this) {
                PERPLEXITY -> "https://www.perplexity.ai/search?q=$enc"
                CHATGPT -> "https://chatgpt.com/?q=$enc"
                CLAUDE -> "https://claude.ai/new?q=$enc"
                GEMINI -> "https://gemini.google.com/app"
                MUSE -> "https://muse.ai/"
            }
        }

        companion object {
            fun fromId(raw: String): WebAiProvider? = when (raw.trim().lowercase(Locale.US)) {
                "web:gemini" -> GEMINI
                "web:perplexity" -> PERPLEXITY
                "web:chatgpt" -> CHATGPT
                "web:claude" -> CLAUDE
                "web:muse" -> MUSE
                else -> null
            }

            fun isAuthRedirect(url: String): Boolean {
                val low = url.trim().lowercase(Locale.US)
                return listOf(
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
                    "/sign-in"
                ).any { low.contains(it) }
            }
        }
    }

    private data class ActiveJob(
        val tabId: String,
        val reqId: String,
        val provider: WebAiProvider,
        val prompt: String,
        val mode: String,
        val startedAtMs: Long,
        var lastInjectedUrl: String = "",
        var gotDelta: Boolean = false,
        val onEvent: (JSONObject) -> Unit
    )

    private val mainHandler = Handler(Looper.getMainLooper())
    private var workerWebView: WebView? = null
    private var activeJob: ActiveJob? = null

    @SuppressLint("SetJavaScriptEnabled")
    private fun ensureWorkerWebView(): WebView {
        workerWebView?.let { return it }
        val wv = WebView(context).apply {
            visibility = View.INVISIBLE
            layoutParams = ViewGroup.LayoutParams(1024, 768)
            settings.javaScriptEnabled = true
            settings.domStorageEnabled = true
            settings.loadWithOverviewMode = false
            settings.useWideViewPort = true
            settings.userAgentString = DESKTOP_UA
            settings.mixedContentMode = WebSettings.MIXED_CONTENT_NEVER_ALLOW
            CookieManager.getInstance().setAcceptCookie(true)
            CookieManager.getInstance().setAcceptThirdPartyCookies(this, true)
            webChromeClient = WebChromeClient()
            addJavascriptInterface(BridgeJs(), "__gridAgentBridge")
            webViewClient = object : WebViewClient() {
                override fun onPageFinished(view: WebView?, url: String?) {
                    val u = url.orEmpty()
                    if (u.isEmpty() || u == "about:blank") return
                    val job = activeJob ?: return
                    val timeoutMs = if (job.provider == WebAiProvider.MUSE) 85_000L else 55_000L
                    if (System.currentTimeMillis() - job.startedAtMs > timeoutMs) {
                        activeJob = null
                        job.onEvent(
                            JSONObject()
                                .put("kind", "error")
                                .put("message", "${job.provider.label} timed out. Please try again.")
                        )
                        return
                    }
                    if (WebAiProvider.isAuthRedirect(u)) {
                        activeJob = null
                        job.onEvent(
                            JSONObject()
                                .put("kind", "auth_required")
                                .put("provider", job.provider.id)
                                .put("label", job.provider.label)
                                .put("login_url", job.provider.loginUrl)
                                .put("message", "Please sign in to ${job.provider.label} in Grid Browser to use your account.")
                        )
                        return
                    }
                    if (!job.gotDelta && job.lastInjectedUrl != u) {
                        job.lastInjectedUrl = u
                        val js = buildRunnerScript(job.reqId, job.provider, job.prompt, job.mode)
                        view?.evaluateJavascript(js, null)
                    }
                }
            }
        }
        hostContainer.addView(wv)
        workerWebView = wv
        return wv
    }

    fun execute(
        tabId: String,
        reqId: String,
        provider: WebAiProvider,
        prompt: String,
        mode: String,
        onEvent: (JSONObject) -> Unit
    ) {
        mainHandler.post {
            val wv = ensureWorkerWebView()
            activeJob = ActiveJob(
                tabId = tabId,
                reqId = reqId,
                provider = provider,
                prompt = prompt,
                mode = mode,
                startedAtMs = System.currentTimeMillis(),
                onEvent = onEvent
            )
            onEvent(JSONObject().put("kind", "step").put("step", "Connecting to ${provider.label}..."))
            wv.loadUrl(provider.queryUrl(prompt))
        }
    }

    fun destroy() {
        mainHandler.post {
            activeJob = null
            workerWebView?.let { wv ->
                (wv.parent as? ViewGroup)?.removeView(wv)
                wv.destroy()
            }
            workerWebView = null
        }
    }

    private inner class BridgeJs {
        @JavascriptInterface
        fun postMessage(raw: String) {
            mainHandler.post {
                val obj = try { JSONObject(raw) } catch (_: Exception) { return@post }
                val msgReq = obj.optString("req_id")
                val kind = obj.optString("kind")
                val job = activeJob ?: return@post
                if (msgReq.isEmpty() || kind.isEmpty() || msgReq != job.reqId) return@post
                if (kind == "delta") {
                    job.gotDelta = true
                }
                if (kind == "done" || kind == "error" || kind == "auth_required" || kind == "approval_required") {
                    activeJob = null
                }
                if (kind == "done" || kind == "approval_required") {
                    onConnected(job.provider.id)
                }
                obj.remove("req_id")
                job.onEvent(obj)
            }
        }
    }

    companion object {
        private const val DESKTOP_UA =
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"

        fun resolveWebProvider(
            agentProvider: String,
            agentApiKey: String,
            connectedAccounts: List<String>
        ): WebAiProvider? {
            WebAiProvider.fromId(agentProvider)?.let { return it }
            if (agentProvider.trim().equals("auto", ignoreCase = true) && agentApiKey.isBlank()) {
                for (acc in connectedAccounts) {
                    WebAiProvider.fromId(acc)?.let { return it }
                }
            }
            return null
        }

        fun formatMuseActionDirective(action: String): String? = when (action.trim().lowercase(Locale.US)) {
            "side_chat" -> "[Muse Side Chat: treat this as a focused, branched sub-topic separate from the main chat thread.]"
            "task" -> "[Muse Background Goal / Task: turn this into a Goal -> Plan -> Check-in -> Action workflow, execute steps autonomously, and pause for explicit approval before any external or irreversible action.]"
            "vm" -> "[Muse Secure VM: use the Muse Secure VM browser/computer environment to browse, inspect, or execute this web task and report progress and results.]"
            "connector" -> "[Muse Connectors: use my enabled app/MCP connectors (Email, Calendar, Notion, Dropbox, Instagram, Facebook, Zapier, etc.) as needed and request explicit approval before sending, modifying, or purchasing.]"
            "memory" -> "[Muse Memory: inspect, save, update, or forget items in my Muse Memory (MUSE-Mem) as requested.]"
            "artifact" -> "[Muse Artifact: produce a clean, structured artifact such as a plan, table, schedule, checklist, or document.]"
            "feed" -> "[Muse Feed: summarize proactive updates, ongoing goal progress, and highlights from my Feed.]"
            "ideas" -> "[Muse Ideas: surface proactive suggestions, creative proposals, and recommended next actions based on my ongoing goals and context.]"
            "approvals" -> "[Muse Approvals & Activity: summarize any pending Sentinel approval requests and recent agent activity logs.]"
            else -> null
        }

        fun formatWebPrompt(
            query: String,
            mode: String,
            focus: String,
            history: List<GridAgentEngine.HistoryTurn>,
            pageContext: GridAgentEngine.PageContext?,
            personality: String = "balanced",
            museAction: String = ""
        ): String {
            val q = query.trim()
            val parts = mutableListOf<String>()
            formatMuseActionDirective(museAction)?.let { parts.add(it) }
            val tone = when (personality.trim().lowercase(Locale.US)) {
                "friendly" -> "[Style: warm, friendly, conversational — open naturally, e.g. 'Here's ...']"
                "creative" -> "[Style: vivid, imaginative, expressive]"
                "concise" -> "[Style: ultra-concise and direct]"
                "technical" -> "[Style: precise, analytical, and technical]"
                else -> null
            }
            if (tone != null) parts.add(tone)
            if (focus.equals("writing", ignoreCase = true)) {
                val ql = q.lowercase(Locale.US)
                if (!ql.startsWith("write") && !ql.startsWith("draft") && !ql.startsWith("compose")) {
                    parts.add("[Write the requested piece directly rather than describing or searching for it.]")
                }
            }
            if (pageContext != null && pageContext.url.isNotBlank()) {
                if (pageContext.title.isBlank()) parts.add("Page context: ${pageContext.url.trim()}")
                else parts.add("Page context: ${pageContext.title.trim()} (${pageContext.url.trim()})")
            }
            if (history.isNotEmpty()) {
                val hLines = history.takeLast(2).mapNotNull { h ->
                    val hq = h.query.trim()
                    if (hq.isEmpty()) null
                    else {
                        val ha = h.answerSummary.trim().take(180)
                        if (ha.isEmpty()) "Prev Q: $hq" else "Prev Q: $hq\nPrev A: $ha"
                    }
                }
                if (hLines.isNotEmpty()) parts.add(hLines.joinToString("\n"))
            }
            if (parts.isEmpty()) {
                return if (mode.equals("deep", ignoreCase = true) && !focus.equals("writing", ignoreCase = true)) {
                    "$q\n\n(Please provide a thorough, well-structured answer with sources if available.)"
                } else q
            }
            parts.add(q)
            return parts.joinToString("\n\n")
        }

        fun buildRunnerScript(
            reqId: String,
            provider: WebAiProvider,
            prompt: String,
            mode: String
        ): String {
            val reqJson = JSONObject.quote(reqId)
            val provIdJson = JSONObject.quote(provider.id)
            val provLabelJson = JSONObject.quote(provider.label)
            val loginUrlJson = JSONObject.quote(provider.loginUrl)
            val promptJson = JSONObject.quote(prompt)
            val modeJson = JSONObject.quote(mode)
            return """(function() {
  const REQ_ID = $reqJson;
  const PROV_ID = $provIdJson;
  const PROV_LABEL = $provLabelJson;
  const LOGIN_URL = $loginUrlJson;
  const PROMPT = $promptJson;
  const MODE = $modeJson;
  const START_TS = Date.now();
  const HARD_TIMEOUT_MS = (PROV_ID === 'web:muse') ? 75000 : 45000;
  if (document.documentElement && document.documentElement.dataset.agJob === REQ_ID) return;
  if (document.documentElement) document.documentElement.dataset.agJob = REQ_ID;
  let stopped = false, submitted = false, submitAttempts = 0, lastSubmitTs = 0, baselineCount = 0, baselineLastText = '', lastMd = '', stableTicks = 0;
  let steps = ['Connected to ' + PROV_LABEL];
  let lastStepSent = '';
  function send(payload) {
    try {
      const msg = JSON.stringify(Object.assign({ req_id: REQ_ID }, payload));
      if (window.__gridAgentBridge && typeof window.__gridAgentBridge.postMessage === 'function') {
        window.__gridAgentBridge.postMessage(msg);
      }
    } catch (_) {}
  }
  function emitStep(t) {
    if (!t || t === lastStepSent) return;
    lastStepSent = t; steps.push(t); send({ kind: 'step', step: t });
  }
  function authRequired(reason) {
    if (stopped) return;
    stopped = true;
    send({ kind: 'auth_required', provider: PROV_ID, label: PROV_LABEL, login_url: LOGIN_URL, message: reason || ('Please sign in to ' + PROV_LABEL + '.') });
  }
  function getComposer() {
    if (PROV_ID === 'web:gemini') return document.querySelector('div.ql-editor[contenteditable="true"], rich-textarea [contenteditable="true"], [role="textbox"][contenteditable="true"]');
    if (PROV_ID === 'web:chatgpt') return document.querySelector('#prompt-textarea, div[contenteditable="true"][id*="prompt"], [contenteditable="true"]');
    if (PROV_ID === 'web:claude') return document.querySelector('.ProseMirror[contenteditable="true"], div[contenteditable="true"]');
    if (PROV_ID === 'web:muse') return document.querySelector('[data-testid*="composer"] [contenteditable="true"], [data-testid*="chat-input"] [contenteditable="true"], [data-testid*="composer"] textarea, [data-testid*="chat-input"] textarea, textarea[placeholder*="Muse" i], textarea[placeholder*="Ask" i], textarea[placeholder*="Message" i], textarea[placeholder*="Goal" i], div.ProseMirror[contenteditable="true"], div[data-lexical-editor="true"][contenteditable="true"], [role="textbox"][contenteditable="true"], main textarea, form textarea, main [contenteditable="true"]');
    return document.querySelector('textarea[placeholder], div[contenteditable="true"]');
  }
  function getSendButton() {
    if (PROV_ID === 'web:gemini') return document.querySelector('button[aria-label*="Send"], button.send-button, button[data-test-id="send-button"]');
    if (PROV_ID === 'web:chatgpt') return document.querySelector('button[data-testid="send-button"], button[aria-label*="Send"]');
    if (PROV_ID === 'web:claude') return document.querySelector('button[aria-label*="Send"], button[type="submit"]');
    if (PROV_ID === 'web:muse') {
      const direct = document.querySelector('button[data-testid*="send" i], button[aria-label*="Send" i], button[aria-label*="Submit" i], [data-testid*="composer"] button[type="submit"], form button[type="submit"]');
      if (direct) return direct;
      const comp = getComposer();
      const box = comp && (comp.closest('form') || comp.closest('[data-testid*="composer"]') || comp.parentElement);
      if (box) {
        const btns = Array.from(box.querySelectorAll('button')).filter(b => {
          if (isBtnDisabled(b)) return false;
          const lbl = ((b.getAttribute('aria-label') || '') + ' ' + (b.innerText || '')).trim();
          return !/attach|upload|voice|mic|record|menu|close|cancel|stop/i.test(lbl);
        });
        if (btns.length > 0) return btns[btns.length - 1];
      }
      return null;
    }
    return document.querySelector('button[aria-label*="Submit"], button[aria-label*="Send"], button[type="submit"]');
  }
  function isBtnDisabled(btn) {
    return !btn || !!btn.disabled || btn.getAttribute('aria-disabled') === 'true';
  }
  function getResponseNodes() {
    if (PROV_ID === 'web:gemini') return Array.from(document.querySelectorAll('model-response message-content .markdown, model-response .markdown, message-content .markdown, model-response message-content'));
    if (PROV_ID === 'web:chatgpt') return Array.from(document.querySelectorAll('[data-message-author-role="assistant"] .markdown, [data-message-author-role="assistant"]'));
    if (PROV_ID === 'web:claude') return Array.from(document.querySelectorAll('[data-is-streaming] .font-claude-message, .font-claude-message, .font-claude-response'));
    if (PROV_ID === 'web:muse') {
      const primary = Array.from(document.querySelectorAll('[data-testid*="assistant-message"], [data-testid*="agent-message"], [data-message-author-role="assistant"], [data-role="assistant"], [data-sender="assistant"], [data-sender="muse"]'));
      if (primary.length > 0) return primary;
      const secondary = Array.from(document.querySelectorAll('[data-testid*="message"]:not([data-testid*="user"]) .prose, [data-testid*="message"]:not([data-testid*="user"]) .markdown'));
      if (secondary.length > 0) return secondary;
      const fallback = Array.from(document.querySelectorAll('main article, main [role="article"], main .prose, main .markdown')).filter(el => {
        const role = (el.getAttribute('data-role') || el.getAttribute('data-author') || '').toLowerCase();
        const tid = (el.getAttribute('data-testid') || '').toLowerCase();
        return role !== 'user' && !tid.includes('user');
      });
      return fallback.filter(el => !fallback.some(other => other !== el && other.contains(el)));
    }
    const ansBlocks = Array.from(document.querySelectorAll('main [data-testid*="answer"], [data-testid*="answer"]'));
    if (ansBlocks.length > 0) return ansBlocks;
    const rawProse = Array.from(document.querySelectorAll('main .prose, .prose, [class*="prose"]'));
    return rawProse.filter(el => !rawProse.some(other => other !== el && other.contains(el)));
  }
  function detectMuseApproval() {
    if (PROV_ID !== 'web:muse') return null;
    const boxes = Array.from(document.querySelectorAll('[data-testid*="approval" i], [class*="approval" i], [role="alertdialog"], [role="dialog"]'));
    for (const box of boxes) {
      if (!box || box.offsetParent === null) continue;
      const btns = Array.from(box.querySelectorAll('button'));
      const hasApprove = btns.some(b => /^(approve|allow once|always allow|confirm)$/i.test((b.innerText || b.getAttribute('aria-label') || '').trim()));
      const hasDeny = btns.some(b => /^(deny|reject|decline|cancel)$/i.test((b.innerText || b.getAttribute('aria-label') || '').trim()));
      if (hasApprove && hasDeny) {
        return (box.innerText || '').replace(/\s+/g, ' ').trim().slice(0, 360) || 'Muse paused and requested your approval before continuing.';
      }
    }
    return null;
  }
  function extractMuseStatusStep() {
    if (PROV_ID !== 'web:muse') return '';
    const els = Array.from(document.querySelectorAll('[data-testid*="status" i], [data-testid*="tool" i], [data-testid*="step" i], [aria-live="polite"]'));
    for (let i = els.length - 1; i >= 0; i--) {
      const txt = (els[i].innerText || '').replace(/\s+/g, ' ').trim();
      if (txt.length >= 6 && txt.length <= 110) return txt;
    }
    return '';
  }
  function isStreaming() {
    return !!document.querySelector('.result-streaming, [data-is-streaming="true"], button[aria-label*="Stop"], button[data-testid="stop-button"], mat-icon[fonticon="stop"], mat-progress-bar, [aria-busy="true"]');
  }
  function checkGate() {
    const href = (location.href || '').toLowerCase();
    if (href.includes('accounts.google.com') || href.includes('auth.openai.com') || href.includes('auth.meta.com') || href.includes('accountscenter.meta.com') || href.includes('facebook.com/login') || href.includes('instagram.com/accounts/login') || href.includes('meta.com/login') || href.includes('auth0.com') || href.includes('challenges.cloudflare.com') || href.includes('/login') || href.includes('/signin') || href.includes('/sign-in')) {
      authRequired('Sign-in or verification required on ' + PROV_LABEL + '.'); return true;
    }
    if (document.querySelector('.cf-turnstile, iframe[src*="challenges.cloudflare.com"], iframe[src*="recaptcha"], #challenge-running')) {
      authRequired('Human verification requested by ' + PROV_LABEL + '. Please complete it in a tab.'); return true;
    }
    const bt = ((document.body && document.body.innerText) || '').slice(0, 1200).toLowerCase();
    if (bt.includes('verify you are human') || bt.includes('just a moment...') || (bt.includes('sign in to continue') && !getComposer())) {
      authRequired('Please sign in or verify on ' + PROV_LABEL + ' to continue.'); return true;
    }
    if (PROV_ID === 'web:muse' && (Date.now() - START_TS > 3500) && !getComposer() && ((document.documentElement && document.documentElement.getAttribute('data-hatch-initial-trace-policy') === 'hatch.login') || (bt.includes('log in') && bt.includes('muse') && getResponseNodes().length === 0))) {
      authRequired('Please sign in to Muse (muse.ai) in a Grid tab to use your account.'); return true;
    }
    return false;
  }
  function insertText(el, text) {
    el.focus();
    if (el.tagName === 'TEXTAREA' || el.tagName === 'INPUT') {
      const setter = Object.getOwnPropertyDescriptor(window.HTMLTextAreaElement.prototype, 'value');
      if (setter && setter.set) setter.set.call(el, text); else el.value = text;
      el.dispatchEvent(new Event('input', { bubbles: true })); el.dispatchEvent(new Event('change', { bubbles: true })); return;
    }
    try {
      const sel = window.getSelection(), range = document.createRange();
      range.selectNodeContents(el); sel.removeAllRanges(); sel.addRange(range);
      document.execCommand('insertText', false, text);
    } catch (_) { el.textContent = text; }
    el.dispatchEvent(new InputEvent('input', { bubbles: true, inputType: 'insertText', data: text }));
  }
  function pressEnter(el) {
    const o = { key: 'Enter', code: 'Enter', keyCode: 13, which: 13, bubbles: true, cancelable: true };
    el.dispatchEvent(new KeyboardEvent('keydown', o)); el.dispatchEvent(new KeyboardEvent('keypress', o)); el.dispatchEvent(new KeyboardEvent('keyup', o));
  }
  function domToMd(root) {
    if (!root) return '';
    function walk(node) {
      if (!node) return '';
      if (node.nodeType === 3) return node.nodeValue || '';
      if (node.nodeType !== 1) return '';
      const tag = node.tagName.toLowerCase();
      if (tag === 'script' || tag === 'style' || tag === 'svg' || tag === 'button' || tag === 'noscript') return '';
      const inner = () => Array.from(node.childNodes).map(walk).join('');
      if (tag === 'br') return '\n';
      if (tag === 'hr') return '\n---\n';
      if (/^h[1-4]$/.test(tag)) return '\n\n' + '#'.repeat(Math.min(4, Math.max(2, Number(tag[1])))) + ' ' + inner().trim() + '\n\n';
      if (tag === 'strong' || tag === 'b') { const t = inner(); return t.trim() ? '**' + t.trim() + '**' : ''; }
      if (tag === 'em' || tag === 'i') { const t = inner(); return t.trim() ? '*' + t.trim() + '*' : ''; }
      if (tag === 'pre') {
        const ce = node.querySelector('code');
        const lm = ce && (ce.className || '').match(/language-([a-z0-9_+-]+)/i);
        return '\n\n```' + (lm ? lm[1] : '') + '\n' + ((ce ? ce.textContent : node.textContent) || '').replace(/\n+$/, '') + '\n```\n\n';
      }
      if (tag === 'code') { const t = node.textContent || ''; return t.includes('\n') ? '\n```\n' + t + '\n```\n' : '`' + t + '`'; }
      if (tag === 'a') { const h = node.getAttribute('href') || '', t = inner().trim(); return (/^https?:\/\//i.test(h) && t && !/^\d+$/.test(t)) ? '[' + t + '](' + h + ')' : t; }
      if (tag === 'blockquote') return '\n\n' + inner().trim().split('\n').map(l => '> ' + l).join('\n') + '\n\n';
      if (tag === 'li') return (node.parentElement && node.parentElement.tagName.toLowerCase() === 'ol' ? (Array.from(node.parentElement.children).indexOf(node) + 1) + '. ' : '- ') + inner().trim().replace(/\n+/g, ' ') + '\n';
      if (tag === 'ul' || tag === 'ol') return '\n\n' + inner() + '\n';
      if (tag === 'table') {
        const rows = Array.from(node.querySelectorAll('tr')).map(tr => Array.from(tr.querySelectorAll('th,td')).map(c => walk(c).trim().replace(/\n+/g, ' '))).filter(r => r.length > 0);
        if (!rows.length) return '';
        const lines = ['| ' + rows[0].join(' | ') + ' |', '| ' + rows[0].map(() => '---').join(' | ') + ' |'];
        for (let i = 1; i < rows.length; i++) lines.push('| ' + rows[i].join(' | ') + ' |');
        return '\n\n' + lines.join('\n') + '\n\n';
      }
      if (tag === 'p' || tag === 'div' || tag === 'section' || tag === 'article') { const t = inner(); return t.trim() ? '\n\n' + t.trim() + '\n\n' : ''; }
      return inner();
    }
    return walk(root).replace(/\n{3,}/g, '\n\n').trim();
  }
  function extractCitations(root) {
    const out = [], seen = new Set(), curHost = location.hostname.replace(/^www\./, '').toLowerCase();
    for (const a of Array.from((root || document).querySelectorAll('a[href^="http"]'))) {
      if (out.length >= 10) break;
      try {
        const href = a.href || '', u = new URL(href), dom = u.hostname.replace(/^www\./, '').toLowerCase();
        if (!dom || dom === curHost || dom.includes('google.com/url') || dom.includes('openai.com') || dom.includes('anthropic.com') || dom.includes('perplexity.ai') || dom.includes('muse.ai')) continue;
        if (seen.has(href)) continue; seen.add(href);
        out.push({ idx: out.length + 1, title: (a.innerText || a.getAttribute('title') || dom).trim().slice(0, 120) || dom, url: href, domain: dom, snippet: '' });
      } catch (_) {}
    }
    return out;
  }
  if (checkGate()) return;
  emitStep('Preparing ' + PROV_LABEL + ' session...');
  const timer = setInterval(() => {
    if (stopped) { clearInterval(timer); return; }
    if (Date.now() - START_TS > HARD_TIMEOUT_MS) {
      stopped = true; clearInterval(timer);
      if (lastMd.trim()) send({ kind: 'done', answer_md: lastMd, citations: extractCitations(getResponseNodes().slice(-1)[0]), follow_ups: [], steps, provider_label: PROV_LABEL, elapsed_ms: Date.now() - START_TS });
      else send({ kind: 'error', message: PROV_LABEL + ' timed out before returning a response.' });
      return;
    }
    if (checkGate()) { clearInterval(timer); return; }
    if (!submitted) {
      if (Date.now() - START_TS > 9000 && !getComposer() && getResponseNodes().length === 0) {
        authRequired('Could not find prompt input on ' + PROV_LABEL + '. Please sign in first.'); clearInterval(timer); return;
      }
      const hasQ = (PROV_ID === 'web:perplexity' || PROV_ID === 'web:chatgpt' || PROV_ID === 'web:claude') && location.search.includes('q=');
      if (hasQ) {
        if (getResponseNodes().length > 0 || isStreaming()) { submitted = true; emitStep('Waiting for ' + PROV_LABEL + '...'); return; }
        const c = getComposer();
        if (c && Date.now() - START_TS > 2600) {
          if (!(c.value || c.innerText || '').trim()) insertText(c, PROMPT);
          const b = getSendButton(); if (!isBtnDisabled(b)) b.click(); else pressEnter(c);
          submitted = true; submitAttempts = 1; lastSubmitTs = Date.now(); emitStep('Submitted prompt to ' + PROV_LABEL + '...');
        }
        return;
      }
      const c = getComposer(); if (!c) return;
      const existingNodes = getResponseNodes();
      baselineCount = existingNodes.length;
      baselineLastText = existingNodes.length ? (existingNodes[existingNodes.length - 1].innerText || '').trim() : '';
      insertText(c, PROMPT);
      setTimeout(() => { const b = getSendButton(); if (!isBtnDisabled(b)) b.click(); else pressEnter(c); }, 220);
      submitted = true; submitAttempts = 1; lastSubmitTs = Date.now(); emitStep('Sent prompt to ' + PROV_LABEL + '...');
      return;
    }
    if (PROV_ID === 'web:muse') {
      const approvalSummary = detectMuseApproval();
      if (approvalSummary) {
        stopped = true; clearInterval(timer);
        send({ kind: 'approval_required', provider: PROV_ID, label: PROV_LABEL, url: location.href || LOGIN_URL, summary: approvalSummary, answer_md: lastMd, steps });
        return;
      }
      const museStep = extractMuseStatusStep();
      if (museStep) emitStep('Muse: ' + museStep);
    }
    const nodes = getResponseNodes();
    const streaming = isStreaming();
    const latestText = nodes.length ? (nodes[nodes.length - 1].innerText || '').trim() : '';
    const hasNewResponse = nodes.length > baselineCount || (PROV_ID === 'web:muse' && nodes.length > 0 && latestText !== baselineLastText) || (PROV_ID !== 'web:gemini' && PROV_ID !== 'web:muse' && nodes.length > 0);
    if (!hasNewResponse) {
      if (!streaming && submitAttempts < 3 && (Date.now() - lastSubmitTs) > 1400) {
        const c = getComposer();
        if (c && (c.value || c.innerText || '').trim()) {
          const b = getSendButton(); if (!isBtnDisabled(b)) b.click(); else pressEnter(c);
          submitAttempts += 1; lastSubmitTs = Date.now();
        }
      }
      emitStep('Generating response via ' + PROV_LABEL + '...'); return;
    }
    const latest = nodes[nodes.length - 1];
    const md = PROV_ID === 'web:perplexity' && nodes.length > 1
      ? nodes.map(n => domToMd(n)).filter(Boolean).join('\n\n')
      : domToMd(latest);
    const citsRoot = PROV_ID === 'web:perplexity' ? (document.querySelector('main') || latest) : (latest.closest('article, model-response, [data-message-author-role="assistant"]') || latest);
    const cits = extractCitations(citsRoot);
    if (md && md !== lastMd) {
      lastMd = md; stableTicks = 0;
      emitStep(streaming ? 'Streaming from ' + PROV_LABEL + '...' : 'Reading from ' + PROV_LABEL + '...');
      send({ kind: 'delta', answer_md: md, citations: cits });
    } else if (md && !streaming) {
      stableTicks += 1;
      if (stableTicks >= 4) {
        stopped = true; clearInterval(timer);
        send({ kind: 'done', answer_md: lastMd, citations: cits, follow_ups: [], steps, provider_label: PROV_LABEL, elapsed_ms: Date.now() - START_TS });
      }
    }
  }, 350);
})();"""
        }
    }
}
