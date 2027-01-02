package com.grid.app

import org.json.JSONArray
import org.json.JSONObject
import java.io.BufferedReader
import java.io.InputStreamReader
import java.io.OutputStreamWriter
import java.net.HttpURLConnection
import java.net.URL
import java.nio.charset.StandardCharsets
import java.util.Locale
import java.util.concurrent.CompletableFuture
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors
import java.util.zip.GZIPInputStream
import kotlin.math.max

/**
 * Pure-Kotlin native research & synthesis agent mirroring `src/agent.rs`.
 * Works out of the box with zero API keys (multi-query Grid Search + page reading +
 * cited extractive Markdown synthesis) and supports optional BYOK / local LLM providers
 * (Gemini, OpenAI-compatible, Anthropic Claude, Ollama).
 */
object GridAgentEngine {

    private const val STD_UA =
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"
    private const val MAX_FETCH_BYTES = 256 * 1024
    private const val MAX_READABLE_CHARS = 3500

    private val outerExecutor: ExecutorService = Executors.newFixedThreadPool(3) { r ->
        Thread(r, "grid-agent").apply { isDaemon = true }
    }
    private val ioExecutor: ExecutorService = Executors.newCachedThreadPool { r ->
        Thread(r, "grid-agent-io").apply { isDaemon = true }
    }

    data class HistoryTurn(val query: String, val answerSummary: String)
    data class PageContext(val title: String, val url: String)
    data class SourceWithText(val citation: AgentCitation, val bodyText: String)

    data class AgentRequest(
        val reqId: String,
        val query: String,
        val mode: String = "quick",
        val focus: String = "all",
        val history: List<HistoryTurn> = emptyList(),
        val pageContext: PageContext? = null,
        val locationMode: String = "auto",
        val locationLabel: String = "",
        val language: String = "auto",
        val googleApiKey: String = "",
        val googleCx: String = "",
        val searxngUrl: String = "",
        val agentProvider: String = "auto",
        val agentPersonality: String = "balanced",
        val agentApiKey: String = "",
        val agentModel: String = "",
        val agentEndpoint: String = ""
    )

    private val STOP_WORDS = setOf(
        "the", "and", "for", "with", "that", "this", "from", "what", "when", "where", "which",
        "who", "how", "why", "are", "was", "were", "have", "has", "had", "does", "did", "can",
        "could", "would", "should", "about", "into", "over", "after", "before", "between",
        "under", "than", "then", "also", "just", "more", "some", "such", "your", "their",
        "there", "best", "top", "guide", "explain", "tell", "give", "site", "arxiv", "org",
        "in", "of", "to", "on", "at", "by", "as", "is", "it", "be", "or", "an", "if", "so",
        "do", "no", "up", "my", "me", "us", "we", "he", "she"
    )

    private val BOILERPLATE = listOf(
        "cookie policy", "accept cookies", "we use cookies", "privacy policy",
        "terms of service", "all rights reserved", "subscribe to our newsletter",
        "sign up for", "log in to continue", "skip to main content", "enable javascript",
        "javascript is disabled", "manage preferences", "consent preferences", "advertisement"
    )

    private val BINARY_EXTS = listOf(
        ".pdf", ".zip", ".tar", ".gz", ".png", ".jpg", ".jpeg", ".gif", ".webp", ".svg",
        ".mp4", ".mp3", ".webm", ".exe", ".dmg", ".apk", ".iso", ".doc", ".docx", ".xls",
        ".xlsx", ".ppt", ".pptx"
    )

    private fun normalizeMode(raw: String): String = when (raw.trim().lowercase(Locale.US)) {
        "overview" -> "overview"
        "deep" -> "deep"
        else -> "quick"
    }

    private fun normalizeFocus(raw: String): String = when (raw.trim().lowercase(Locale.US)) {
        "academic" -> "academic"
        "code" -> "code"
        "news" -> "news"
        "discussions" -> "discussions"
        "writing" -> "writing"
        else -> "all"
    }

    private fun normalizePersonality(raw: String): String = when (raw.trim().lowercase(Locale.US)) {
        "friendly" -> "friendly"
        "creative" -> "creative"
        "concise" -> "concise"
        "technical" -> "technical"
        else -> "balanced"
    }

    private fun focusToVertical(focus: String): String = when (focus) {
        "code" -> "code"
        "news" -> "news"
        "discussions" -> "discussions"
        else -> "all"
    }

    private fun isSafeUrl(u: String): Boolean =
        u.trim().startsWith("https://") || u.trim().startsWith("http://")

    private fun isBinaryUrl(u: String): Boolean {
        val p = u.substringBefore('?').substringBefore('#').lowercase(Locale.US)
        return BINARY_EXTS.any { p.endsWith(it) }
    }

    private fun isPureWritingPrompt(lower: String): Boolean = listOf(
        "write a ", "write an ", "draft a ", "draft an ", "rewrite ", "rephrase ",
        "proofread ", "polish this", "email to ", "compose ", "translate this",
        "shorten this", "make this more"
    ).any { lower.startsWith(it) }

    fun isCreativeOrConversational(query: String): Boolean {
        val low = query.trim().lowercase(Locale.US)
        if (low.isEmpty()) return false
        val clean = low.replace(Regex("[^a-z0-9\\s]"), "").trim()
        if (clean in setOf(
                "hi", "hello", "hey", "yo", "good morning", "good afternoon", "good evening",
                "who are you", "what can you do", "help", "thanks", "thank you"
            )
        ) return true
        return listOf(
            "write a poem", "write me a", "write me ", "write a story", "write a song", "write a script",
            "write an essay", "write a letter", "write an email", "write a speech", "write a joke",
            "poem about", "in a poem", "as a poem", "a poem", "poewm", "short story", "lyrics",
            "rap about", "rhyme", "funny story", "make a joke", "explain like i'm 5", "eli5",
            "haiku", "limerick", "sonnet", "draft a ", "draft an ", "compose a ",
            "tell me a joke", "rewrite ", "rephrase ", "proofread ", "translate this",
            "brainstorm ", "come up with "
        ).any { low.contains(it) || low.startsWith(it) }
    }

    fun planResearchQueries(
        query: String,
        mode: String,
        focus: String,
        history: List<HistoryTurn>
    ): List<String> {
        val trimmed = query.trim()
        if (trimmed.isEmpty()) return emptyList()
        val lower = trimmed.lowercase(Locale.US)
        val normMode = normalizeMode(mode)
        val normFocus = normalizeFocus(focus)
        if (normFocus == "writing" || isCreativeOrConversational(trimmed) || isPureWritingPrompt(lower)) return emptyList()

        val wordCount = trimmed.split(Regex("\\s+")).count { it.isNotEmpty() }
        val followupPrefixes = listOf(
            "it ", "its ", "they ", "their ", "that ", "this ", "these ",
            "what about", "how about", "compare", "how does", "why ", "and ",
            "more about", "tell me more", "pros and cons", "alternatives"
        )
        val isFollowup = history.isNotEmpty() && (
            wordCount <= 6 || followupPrefixes.any { lower.startsWith(it) || lower == it.trim() }
        )

        val base = if (isFollowup) {
            val prev = history.lastOrNull()?.query?.trim()?.take(80).orEmpty()
            if (prev.isEmpty() || lower.contains(prev.lowercase(Locale.US))) trimmed else "$prev $trimmed"
        } else {
            trimmed
        }

        val focusedBase = if (normFocus == "academic" && !base.lowercase(Locale.US).contains("site:")) {
            "$base site:arxiv.org OR site:wikipedia.org OR site:nature.com OR site:nih.gov"
        } else {
            base
        }

        return if (normMode == "deep") {
            when (normFocus) {
                "code" -> listOf(focusedBase, "$base best practices architecture", "$base examples documentation")
                "news" -> listOf(focusedBase, "$base latest updates timeline", "$base impact reaction analysis")
                "academic" -> listOf(focusedBase, "$base peer reviewed research findings", "$base methodology limitations")
                "discussions" -> listOf(focusedBase, "$base experience recommendations", "$base common issues alternatives")
                else -> listOf(focusedBase, "$base analysis details", "$base comparison pros cons")
            }
        } else {
            listOf(focusedBase)
        }
    }

    fun extractReadableText(html: String): String {
        var s = html.replace(Regex("(?is)<!--.*?-->"), " ")
        for (tag in listOf("script", "style", "nav", "header", "footer", "aside", "noscript", "svg", "form")) {
            s = s.replace(Regex("(?is)<$tag\\b[^>]*>.*?</$tag>"), " ")
        }
        s = s.replace(Regex("(?is)</?(?:p|br|li|h[1-6]|div|tr)\\b[^>]*>"), "\n")
            .replace(Regex("<[^>]+>"), " ")
        s = GridSearchEngine.decodeHtmlEntities(s)
        val sb = StringBuilder()
        for (line in s.lineSequence()) {
            val clean = line.trim().replace(Regex("\\s+"), " ")
            if (clean.length < 30) continue
            val low = clean.lowercase(Locale.US)
            if (BOILERPLATE.any { low.contains(it) }) continue
            if (sb.isNotEmpty()) sb.append(' ')
            sb.append(clean)
            if (sb.length >= MAX_READABLE_CHARS) break
        }
        return sb.toString().take(MAX_READABLE_CHARS)
    }

    private fun queryTokens(text: String): Set<String> =
        text.lowercase(Locale.US)
            .split(Regex("[^a-z0-9]+"))
            .filter { it.length >= 2 && it !in STOP_WORDS }
            .toSet()

    private fun jaccard(a: Set<String>, b: Set<String>): Double {
        if (a.isEmpty() || b.isEmpty()) return 0.0
        val inter = a.count { it in b }.toDouble()
        val union = (a.size + b.size) - inter
        return if (union <= 0.0) 0.0 else inter / union
    }

    private fun splitSentences(text: String): List<String> {
        val out = mutableListOf<String>()
        val cur = StringBuilder()
        for (i in text.indices) {
            val c = text[i]
            cur.append(c)
            val isEnd = c == '.' || c == '!' || c == '?'
            val nextSpace = i + 1 >= text.length || text[i + 1].isWhitespace()
            if (isEnd && nextSpace) {
                val trimmed = cur.toString().trim().replace(Regex("\\s+"), " ")
                if (trimmed.length in 35..340 && BOILERPLATE.none { trimmed.lowercase(Locale.US).contains(it) }) {
                    out.add(trimmed)
                }
                cur.clear()
            }
        }
        val rem = cur.toString().trim().replace(Regex("\\s+"), " ")
        if (rem.length in 35..340 && BOILERPLATE.none { rem.lowercase(Locale.US).contains(it) }) out.add(rem)
        return out
    }

    fun synthesizeNativeAnswer(
        query: String,
        mode: String,
        focus: String,
        sources: List<SourceWithText>,
        kpDesc: String? = null,
        instantText: String? = null,
        personality: String = "balanced"
    ): String {
        val normMode = normalizeMode(mode)
        val normFocus = normalizeFocus(focus)
        val normPers = normalizePersonality(personality)
        val qToks = queryTokens(query)
        if (sources.isEmpty() && kpDesc.isNullOrBlank() && instantText.isNullOrBlank()) {
            val clean = query.trim().lowercase(Locale.US).replace(Regex("[^a-z0-9\\s]"), "").trim()
            if (clean in setOf(
                    "hi", "hello", "hey", "yo", "good morning", "good afternoon", "good evening",
                    "who are you", "what can you do", "help", "thanks", "thank you"
                )
            ) {
                return "### Hi — I'm Grid Agent\n\nI can run fast cited web research right out of the box with zero setup. For creative writing (poems, stories, drafting), multi-step agent tasks, and full chat reasoning, connect your existing **Muse**, **Google Gemini**, **Perplexity**, **ChatGPT**, or **Claude** account — or add an API key / Ollama endpoint — in **⚙ Engine**."
            }
            return if (normFocus == "writing" || isCreativeOrConversational(query)) {
                "### Connect an AI Account for Creative Generation\n\nGrid's built-in Native mode is a live web-research synthesizer and cannot compose original creative pieces like poems or stories on its own.\n\nOpen **⚙ Engine** above to sign in to your existing **Muse**, **Google Gemini**, **Perplexity**, **ChatGPT**, or **Claude** account (no API key needed) — or configure a Gemini / OpenAI / Anthropic key or local Ollama endpoint — and try *\"${query.trim()}\"* again."
            } else {
                "No readable web sources were returned for *\"${query.trim()}\"*. Try rephrasing the query or switching Focus to **All**."
            }
        }

        data class Scored(val score: Double, val idx: Int, val text: String, val toks: Set<String>)
        val candidates = mutableListOf<Scored>()
        for (src in sources) {
            val combined = if (src.bodyText.isNotBlank()) "${src.citation.snippet} ${src.bodyText}" else src.citation.snippet
            splitSentences(combined).take(28).forEachIndexed { pos, sent ->
                val toks = queryTokens(sent)
                if (toks.isEmpty()) return@forEachIndexed
                val overlap = if (qToks.isEmpty()) 0.35
                else qToks.count { it in toks }.toDouble() / qToks.size
                val posBonus = max(0.0, 1.0 - pos / 30.0) * 0.25
                val lenBonus = if (sent.length in 70..230) 0.16 else 0.04
                val srcBonus = max(0.0, 1.0 - (src.citation.idx - 1) * 0.04) * 0.20
                candidates.add(Scored(overlap * 2.0 + posBonus + lenBonus + srcBonus, src.citation.idx, sent, toks))
            }
        }
        candidates.sortByDescending { it.score }

        val maxTotal = when {
            normMode == "overview" -> 5
            normMode == "deep" && normPers == "concise" -> 7
            normMode == "deep" -> 11
            normPers == "concise" -> 4
            else -> 7
        }
        val perCap = if (normMode == "deep") 3 else 2
        val perSource = mutableMapOf<Int, Int>()
        val selected = mutableListOf<Scored>()
        for (cand in candidates) {
            if (selected.size >= maxTotal) break
            val cnt = perSource[cand.idx] ?: 0
            if (cnt >= perCap && selected.size < sources.size * perCap) continue
            if (selected.any { jaccard(it.toks, cand.toks) >= 0.52 }) continue
            perSource[cand.idx] = cnt + 1
            selected.add(cand)
        }

        val md = StringBuilder()
        if (!instantText.isNullOrBlank()) md.append("> **Quick Answer:** ${instantText.trim()}\n\n")
        if (normPers == "friendly" && normMode != "overview") md.append("Here's what I found about *${query.trim()}*:\n\n")
        if (normMode == "deep") md.append("### Executive Summary\n\n")
        var bodyIdx = 0
        val relevantKp = kpDesc?.trim()?.takeIf { it.length >= 40 }?.takeIf { kp ->
            if (qToks.isEmpty()) false
            else {
                val kpToks = queryTokens(kp)
                val shared = qToks.count { it in kpToks }
                if (qToks.size == 1) shared >= 1 else (shared.toDouble() / qToks.size) >= 0.50
            }
        }
        if (relevantKp != null) {
            val short = if (relevantKp.length > 360) relevantKp.take(360).substringBeforeLast(' ') + "..." else relevantKp
            md.append(short)
            sources.firstOrNull()?.let { md.append(" [${it.citation.idx}]") }
            md.append("\n\n")
        } else if (selected.isNotEmpty()) {
            val leadCount = minOf(2, selected.size)
            for (i in 0 until leadCount) md.append("${selected[i].text} [${selected[i].idx}] ")
            md.append("\n\n")
            bodyIdx = leadCount
        }
        val bullets = if (bodyIdx < selected.size) selected.subList(bodyIdx, selected.size) else emptyList()
        if (bullets.isNotEmpty()) {
            when (normMode) {
                "overview" -> bullets.take(3).forEach { md.append("- ${it.text} [${it.idx}]\n") }
                "deep" -> {
                    md.append("### Key Findings\n\n")
                    val splitAt = minOf(5, bullets.size)
                    bullets.take(splitAt).forEach { md.append("- ${it.text} [${it.idx}]\n") }
                    if (bullets.size > splitAt) {
                        md.append("\n### Deeper Context & Perspectives\n\n")
                        bullets.drop(splitAt).forEach { md.append("- ${it.text} [${it.idx}]\n") }
                    }
                }
                else -> {
                    md.append("### Key Takeaways\n\n")
                    bullets.take(5).forEach { md.append("- ${it.text} [${it.idx}]\n") }
                }
            }
        } else if (md.isBlank()) {
            sources.firstOrNull()?.let { s ->
                val txt = s.citation.snippet.ifBlank { s.citation.title }
                md.append("$txt [${s.citation.idx}]")
            }
        }
        return md.toString().trim()
    }

    fun generateFollowUps(query: String, related: List<String>, focus: String): List<String> {
        val seen = mutableSetOf(query.trim().lowercase(Locale.US))
        val out = mutableListOf<String>()
        for (r in related) {
            val clean = r.trim()
            if (clean.length >= 4 && seen.add(clean.lowercase(Locale.US))) {
                out.add(clean)
                if (out.size >= 4) return out
            }
        }
        val tpls = when (normalizeFocus(focus)) {
            "code" -> listOf(
                "Show a practical code example for {q}",
                "What are common pitfalls or trade-offs with {q}?",
                "Compare alternatives to {q}"
            )
            "news" -> listOf(
                "What is the latest update on {q}?",
                "How are experts reacting to {q}?",
                "Give a timeline of {q}"
            )
            "academic" -> listOf(
                "What does peer-reviewed research say about {q}?",
                "What are the main limitations or open questions on {q}?",
                "Summarize the consensus view on {q}"
            )
            else -> listOf(
                "Compare the top options for {q}",
                "What are the pros and cons of {q}?",
                "How does {q} work in practice?"
            )
        }
        val shortQ = query.trim().take(60)
        if (shortQ.isNotEmpty()) {
            for (t in tpls) {
                if (out.size >= 4) break
                val s = t.replace("{q}", shortQ)
                if (seen.add(s.lowercase(Locale.US))) out.add(s)
            }
        }
        return out
    }

    private fun parseLlmFollowUps(raw: String): Pair<String, List<String>> {
        val idx = raw.lastIndexOf("FOLLOW_UPS:")
        if (idx >= 0) {
            val ans = raw.substring(0, idx).trim()
            val fus = raw.substring(idx + "FOLLOW_UPS:".length).lineSequence()
                .map { it.trim().trimStart('-', '*', '•', '1', '2', '3', '4', '.', ')').trim() }
                .filter { it.length >= 6 }
                .take(4)
                .toList()
            if (ans.isNotEmpty()) return ans to fus
        }
        return raw.trim() to emptyList()
    }

    private fun fetchPageText(url: String): String {
        if (!isSafeUrl(url) || isBinaryUrl(url)) return ""
        var conn: HttpURLConnection? = null
        return try {
            conn = (URL(url).openConnection() as HttpURLConnection).apply {
                instanceFollowRedirects = true
                connectTimeout = 2800
                readTimeout = 2800
                requestMethod = "GET"
                setRequestProperty("User-Agent", STD_UA)
                setRequestProperty("Accept-Encoding", "gzip")
            }
            if (conn.responseCode !in 200..299) return ""
            val ct = conn.contentType?.lowercase(Locale.US).orEmpty()
            if (ct.isNotEmpty() && !ct.contains("text/html") && !ct.contains("text/plain")) return ""
            val rawStream = if (conn.contentEncoding?.equals("gzip", true) == true) GZIPInputStream(conn.inputStream) else conn.inputStream
            val buf = rawStream.readNBytes(MAX_FETCH_BYTES)
            extractReadableText(String(buf, StandardCharsets.UTF_8))
        } catch (_: Exception) {
            ""
        } finally {
            conn?.disconnect()
        }
    }

    private fun httpPostJson(url: String, body: JSONObject, headers: Map<String, String> = emptyMap()): String? {
        var conn: HttpURLConnection? = null
        return try {
            conn = (URL(url).openConnection() as HttpURLConnection).apply {
                connectTimeout = 10_000
                readTimeout = 22_000
                requestMethod = "POST"
                doOutput = true
                setRequestProperty("Content-Type", "application/json")
                setRequestProperty("User-Agent", STD_UA)
                headers.forEach { (k, v) -> setRequestProperty(k, v) }
            }
            OutputStreamWriter(conn.outputStream, StandardCharsets.UTF_8).use { it.write(body.toString()) }
            if (conn.responseCode !in 200..299) return null
            BufferedReader(InputStreamReader(conn.inputStream, StandardCharsets.UTF_8)).use { it.readText() }
        } catch (_: Exception) {
            null
        } finally {
            conn?.disconnect()
        }
    }

    private fun callLlmIfConfigured(req: AgentRequest, sources: List<SourceWithText>): Triple<String, List<String>, String>? {
        val prov = req.agentProvider.trim().lowercase(Locale.US)
        val key = req.agentApiKey.trim()
        val effective = when (prov) {
            "native" -> return null
            "gemini", "openai", "anthropic", "ollama" -> prov
            else -> when {
                key.isEmpty() -> return null
                key.startsWith("AIza") -> "gemini"
                key.startsWith("sk-ant-") -> "anthropic"
                else -> "openai"
            }
        }
        if (effective != "ollama" && key.isEmpty()) return null

        val modeInst = when (normalizeMode(req.mode)) {
            "overview" -> "Write a crisp Gemini-style AI overview: 2-3 sentence direct answer followed by 3 concise bullet points."
            "deep" -> "Write a comprehensive Perplexity-style Deep Research report using Markdown headings (Executive Summary, Key Findings, Analysis & Trade-offs, Recommendations)."
            else -> "Write a clear, direct answer in Markdown with concise bullet points where helpful."
        }
        val persInst = when (normalizePersonality(req.agentPersonality)) {
            "friendly" -> "Tone: warm, friendly, and conversational — open naturally (e.g., \"Here's a poem about...\")."
            "creative" -> "Tone: vivid, imaginative, and expressive."
            "concise" -> "Tone: ultra-concise and direct with minimal filler."
            "technical" -> "Tone: precise, analytical, and technical."
            else -> "Tone: balanced, helpful, and clear."
        }
        val system = if (sources.isEmpty()) {
            "You are Grid Agent, a creative, articulate, and helpful AI assistant built into Grid Browser. Focus: ${req.focus}. $persInst Answer directly and naturally in clean Markdown. Do not invent web citations. End with `FOLLOW_UPS:` followed by 3 short follow-up ideas (one per line)."
        } else {
            "You are Grid Agent, a fast, accurate, citation-first research assistant built into Grid Browser. Focus: ${req.focus}. $persInst $modeInst Cite factual claims inline with bracket numbers like [1] or [2] matching the provided sources. Never invent sources. End with `FOLLOW_UPS:` followed by 3 short follow-up questions (one per line)."
        }
        val temp = if (sources.isEmpty()) 0.75 else 0.3
        val userSb = StringBuilder()
        if (req.history.isNotEmpty()) {
            userSb.append("Previous conversation context:\n")
            req.history.takeLast(3).forEach { userSb.append("User: ${it.query}\nAssistant: ${it.answerSummary}\n") }
            userSb.append('\n')
        }
        userSb.append("Question: ${req.query}\n\nSources:\n")
        if (sources.isEmpty()) userSb.append("(No web sources fetched — answer directly.)\n")
        else sources.forEach { s ->
            val ex = if (s.bodyText.isNotBlank()) s.bodyText.take(1200) else s.citation.snippet.take(600)
            userSb.append("[${s.citation.idx}] ${s.citation.title} (${s.citation.url})\n$ex\n\n")
        }
        val user = userSb.toString()

        return try {
            when (effective) {
                "gemini" -> {
                    val model = req.agentModel.trim().ifEmpty { "gemini-2.5-flash" }
                    val url = "https://generativelanguage.googleapis.com/v1beta/models/$model:generateContent?key=${GridSearchEngine.urlEncode(key)}"
                    val body = JSONObject()
                        .put("system_instruction", JSONObject().put("parts", JSONArray().put(JSONObject().put("text", system))))
                        .put("contents", JSONArray().put(JSONObject().put("role", "user").put("parts", JSONArray().put(JSONObject().put("text", user)))))
                        .put("generationConfig", JSONObject().put("temperature", temp))
                    val raw = httpPostJson(url, body) ?: return null
                    val text = JSONObject(raw).optJSONArray("candidates")?.optJSONObject(0)
                        ?.optJSONObject("content")?.optJSONArray("parts")?.optJSONObject(0)?.optString("text")
                        ?.takeIf { it.isNotBlank() } ?: return null
                    val (ans, fus) = parseLlmFollowUps(text)
                    Triple(ans, fus, "Gemini ($model)")
                }
                "anthropic" -> {
                    val model = req.agentModel.trim().ifEmpty { "claude-3-5-haiku-latest" }
                    val url = req.agentEndpoint.trim().ifEmpty { "https://api.anthropic.com/v1/messages" }
                    val body = JSONObject().put("model", model).put("max_tokens", 1400).put("temperature", temp).put("system", system)
                        .put("messages", JSONArray().put(JSONObject().put("role", "user").put("content", user)))
                    val raw = httpPostJson(url, body, mapOf("x-api-key" to key, "anthropic-version" to "2023-06-01")) ?: return null
                    val text = JSONObject(raw).optJSONArray("content")?.optJSONObject(0)?.optString("text")
                        ?.takeIf { it.isNotBlank() } ?: return null
                    val (ans, fus) = parseLlmFollowUps(text)
                    Triple(ans, fus, "Claude ($model)")
                }
                else -> {
                    val isOllama = effective == "ollama"
                    val model = req.agentModel.trim().ifEmpty { if (isOllama) "llama3.2" else "gpt-4o-mini" }
                    val ep = req.agentEndpoint.trim().trimEnd('/')
                    val url = when {
                        ep.isEmpty() && isOllama -> "http://localhost:11434/v1/chat/completions"
                        ep.isEmpty() -> "https://api.openai.com/v1/chat/completions"
                        ep.endsWith("/chat/completions") -> ep
                        else -> "$ep/v1/chat/completions"
                    }
                    val body = JSONObject().put("model", model).put("temperature", temp)
                        .put("messages", JSONArray()
                            .put(JSONObject().put("role", "system").put("content", system))
                            .put(JSONObject().put("role", "user").put("content", user)))
                    val hdrs = if (key.isNotEmpty()) mapOf("Authorization" to "Bearer $key") else emptyMap()
                    val raw = httpPostJson(url, body, hdrs) ?: return null
                    val text = JSONObject(raw).optJSONArray("choices")?.optJSONObject(0)
                        ?.optJSONObject("message")?.optString("content")?.takeIf { it.isNotBlank() } ?: return null
                    val (ans, fus) = parseLlmFollowUps(text)
                    Triple(ans, fus, if (isOllama) "Ollama ($model)" else "LLM ($model)")
                }
            }
        } catch (_: Exception) {
            null
        }
    }

    private fun formatInstantSummary(ia: JSONObject): String? = when (ia.optString("kind")) {
        "calculator" -> "${ia.optString("expression")} = **${ia.optString("result")}**"
        "unit" -> "${ia.optDouble("value")} ${ia.optString("from_unit")} = **${ia.optString("result_text")} ${ia.optString("to_unit")}**"
        "currency" -> "${ia.optDouble("amount")} ${ia.optString("from_code")} = **${String.format(Locale.US, "%.2f", ia.optDouble("result"))} ${ia.optString("to_code")}**"
        "weather" -> "${ia.optString("city")}: **${Math.round(ia.optDouble("temp_c"))}°C**, ${ia.optString("condition")}"
        "places" -> {
            val arr = ia.optJSONArray("items")
            val names = mutableListOf<String>()
            if (arr != null) for (i in 0 until minOf(4, arr.length())) arr.optJSONObject(i)?.optString("name")?.takeIf { it.isNotEmpty() }?.let { names.add(it) }
            if (names.isEmpty()) null else "Nearby ${ia.optString("query")} in ${ia.optString("location")}: ${names.joinToString(", ")}"
        }
        else -> null
    }

    fun executeAsync(req: AgentRequest, onEvent: (JSONObject) -> Unit) {
        outerExecutor.execute {
            val start = System.currentTimeMillis()
            val mode = normalizeMode(req.mode)
            val focus = normalizeFocus(req.focus)
            val steps = mutableListOf<String>()
            if (req.query.trim().isEmpty()) {
                onEvent(JSONObject().put("kind", "error").put("message", "Please enter a question for Grid Agent."))
                return@execute
            }

            fun emitStep(s: String) {
                steps.add(s)
                onEvent(JSONObject().put("kind", "step").put("step", s))
            }

            emitStep("Planning research strategy...")
            val planned = planResearchQueries(req.query, mode, focus, req.history)
            if (planned.isNotEmpty()) {
                onEvent(JSONObject().put("kind", "queries").put("queries", JSONArray(planned)))
            }

            val maxSources = if (mode == "deep") 10 else 6
            val citations = mutableListOf<AgentCitation>()
            val seenUrls = mutableSetOf<String>()
            var kpDesc: String? = null
            var instantText: String? = null
            val related = mutableListOf<String>()
            var pageBodyOverride: Pair<String, String>? = null

            val ctx = req.pageContext
            if (ctx != null && isSafeUrl(ctx.url)) {
                emitStep("Reading current page: ${GridSearchEngine.domainFromUrl(ctx.url)}...")
                val body = fetchPageText(ctx.url)
                if (seenUrls.add(GridSearchEngine.canonicalDedupKey(ctx.url))) {
                    val dom = GridSearchEngine.domainFromUrl(ctx.url)
                    citations.add(AgentCitation(1, ctx.title.trim().ifEmpty { dom }, ctx.url.trim(), dom, body.take(240)))
                    pageBodyOverride = ctx.url.trim() to body
                }
            }

            if (planned.isNotEmpty()) {
                emitStep("Searching ${planned.size} ${if (planned.size == 1) "query" else "queries"}...")
                val vertical = focusToVertical(focus)
                val futs = planned.map { q ->
                    CompletableFuture.supplyAsync({
                        GridSearchEngine.execute(
                            GridSearchEngine.SearchRequest(
                                query = q,
                                vertical = vertical,
                                page = 1,
                                locationMode = req.locationMode,
                                locationLabel = req.locationLabel,
                                language = req.language,
                                googleApiKey = req.googleApiKey,
                                googleCx = req.googleCx,
                                searxngUrl = req.searxngUrl
                            )
                        )
                    }, ioExecutor)
                }
                for (fut in futs) {
                    val resp = try { fut.get() } catch (_: Exception) { continue }
                    if (kpDesc == null) {
                        kpDesc = resp.optJSONObject("knowledge_panel")?.optString("description")?.takeIf { it.isNotBlank() }
                    }
                    if (instantText == null) {
                        resp.optJSONObject("instant_answer")?.let { instantText = formatInstantSummary(it) }
                    }
                    resp.optJSONArray("related_searches")?.let { arr ->
                        for (i in 0 until arr.length()) {
                            val r = arr.optString(i).trim()
                            if (r.isNotEmpty() && related.none { it.equals(r, true) }) related.add(r)
                        }
                    }
                    fun addCit(title: String, url: String, dom: String, snip: String) {
                        if (citations.size >= maxSources || !isSafeUrl(url)) return
                        if (seenUrls.add(GridSearchEngine.canonicalDedupKey(url))) {
                            citations.add(AgentCitation(citations.size + 1, GridSearchEngine.stripHtmlTags(title), url, dom, GridSearchEngine.stripHtmlTags(snip)))
                        }
                    }
                    resp.optJSONArray("web_results")?.let { arr ->
                        for (i in 0 until arr.length()) {
                            val o = arr.optJSONObject(i) ?: continue
                            addCit(o.optString("title"), o.optString("url"), o.optString("domain"), o.optString("snippet"))
                        }
                    }
                    if (vertical == "code") {
                        resp.optJSONArray("code_results")?.let { arr ->
                            for (i in 0 until arr.length()) {
                                val o = arr.optJSONObject(i) ?: continue
                                val u = o.optString("url")
                                addCit(o.optString("title"), u, GridSearchEngine.domainFromUrl(u), o.optString("description"))
                            }
                        }
                    } else if (vertical == "news") {
                        resp.optJSONArray("news_results")?.let { arr ->
                            for (i in 0 until arr.length()) {
                                val o = arr.optJSONObject(i) ?: continue
                                addCit(o.optString("title"), o.optString("url"), o.optString("domain"), o.optString("snippet"))
                            }
                        }
                    } else if (vertical == "discussions") {
                        resp.optJSONArray("discussion_results")?.let { arr ->
                            for (i in 0 until arr.length()) {
                                val o = arr.optJSONObject(i) ?: continue
                                addCit(o.optString("title"), o.optString("url"), o.optString("domain"), o.optString("snippet"))
                            }
                        }
                    }
                }
            }

            onEvent(JSONObject().put("kind", "sources").put("sources", JSONArray().apply { citations.forEach { put(it.toJson()) } }))

            val sourcesWithText = mutableListOf<SourceWithText>()
            if (citations.isNotEmpty()) {
                val toRead = minOf(if (mode == "deep") 5 else 3, citations.size)
                emitStep("Reading top $toRead ${if (toRead == 1) "source" else "sources"}...")
                val futs = citations.take(toRead).map { cit ->
                    CompletableFuture.supplyAsync({
                        if (pageBodyOverride != null && pageBodyOverride.first == cit.url) pageBodyOverride.second
                        else fetchPageText(cit.url)
                    }, ioExecutor)
                }
                val bodies = futs.map { try { it.get() } catch (_: Exception) { "" } }
                citations.forEachIndexed { idx, cit ->
                    sourcesWithText.add(SourceWithText(cit, bodies.getOrElse(idx) { "" }))
                }
            }

            emitStep("Synthesizing cited answer...")
            val llm = callLlmIfConfigured(req, sourcesWithText)
            val answerMd: String
            val llmFus: List<String>
            val providerLabel: String
            if (llm != null) {
                answerMd = llm.first
                llmFus = llm.second
                providerLabel = llm.third
            } else {
                val triedLlm = req.agentProvider.lowercase(Locale.US) in setOf("gemini", "openai", "anthropic", "ollama") ||
                    (req.agentApiKey.isNotBlank() && !req.agentProvider.equals("native", true))
                answerMd = synthesizeNativeAnswer(req.query, mode, focus, sourcesWithText, kpDesc, instantText, req.agentPersonality)
                llmFus = emptyList()
                providerLabel = if (triedLlm) "Grid Native Agent (fallback)" else "Grid Native Agent"
            }

            val followUps = if (llmFus.isNotEmpty()) llmFus else generateFollowUps(req.query, related, focus)
            onEvent(
                JSONObject()
                    .put("kind", "done")
                    .put("answer_md", answerMd)
                    .put("citations", JSONArray().apply { citations.forEach { put(it.toJson()) } })
                    .put("follow_ups", JSONArray(followUps))
                    .put("steps", JSONArray(steps))
                    .put("provider_label", providerLabel)
                    .put("elapsed_ms", System.currentTimeMillis() - start)
            )
        }
    }
}
