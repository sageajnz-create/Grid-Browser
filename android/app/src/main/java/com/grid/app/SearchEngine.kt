package com.grid.app

import org.json.JSONArray
import org.json.JSONObject
import java.io.BufferedReader
import java.io.InputStreamReader
import java.net.HttpURLConnection
import java.net.URI
import java.net.URL
import java.net.URLDecoder
import java.net.URLEncoder
import java.nio.charset.StandardCharsets
import java.security.SecureRandom
import java.util.Base64
import java.util.Locale
import java.util.UUID
import java.util.concurrent.CompletableFuture
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors
import java.util.zip.GZIPInputStream
import kotlin.math.abs
import kotlin.math.acos
import kotlin.math.asin
import kotlin.math.atan
import kotlin.math.cbrt
import kotlin.math.ceil
import kotlin.math.cos
import kotlin.math.exp
import kotlin.math.floor
import kotlin.math.ln
import kotlin.math.log10
import kotlin.math.max
import kotlin.math.min
import kotlin.math.pow
import kotlin.math.round
import kotlin.math.roundToInt
import kotlin.math.roundToLong
import kotlin.math.sin
import kotlin.math.sqrt
import kotlin.math.tan

/**
 * Pure-Kotlin native federated search engine mirroring `src/search.rs` so Android gets
 * full Grid Search parity (0ms instant answers, live weather/FX/dictionary, federated
 * Bing + DuckDuckGo + Wikipedia w/ 14-day pageviews + optional Google CSE/SearXNG,
 * Google Suggest, verticals, precision spelling suggestions, locale detection, caching,
 * and circuit breakers) with zero extra Gradle dependencies.
 */
object GridSearchEngine {

    private const val STD_UA =
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"
    private const val API_UA = "GridBrowser/0.10.1 (+https://github.com/sageajnz-create/Grid-Browser)"

    private const val MAX_CACHE_ENTRIES = 128
    private const val WEB_CACHE_TTL_MS = 600_000L
    private const val DEGRADED_WEB_CACHE_TTL_MS = 45_000L
    private const val NEWS_CACHE_TTL_MS = 120_000L
    private const val FX_CACHE_TTL_MS = 3_600_000L
    private const val HEADLINES_CACHE_TTL_MS = 900_000L
    private const val CIRCUIT_OPEN_MS = 90_000L
    private const val CIRCUIT_FAIL_THRESHOLD = 3

    private val outerExecutor: ExecutorService = Executors.newFixedThreadPool(4) { r ->
        Thread(r, "grid-search").apply { isDaemon = true }
    }
    private val ioExecutor: ExecutorService = Executors.newCachedThreadPool { r ->
        Thread(r, "grid-search-io").apply { isDaemon = true }
    }
    private val rng = SecureRandom()

    // -----------------------------------------------------------------------
    // Data models
    // -----------------------------------------------------------------------

    data class LocalItem(val title: String, val url: String, val kind: String = "")

    data class SearchRequest(
        val query: String,
        val vertical: String = "all",
        val timeframe: String = "",
        val safesearch: String = "moderate",
        val page: Int = 1,
        val feelingLucky: Boolean = false,
        val bookmarks: List<LocalItem> = emptyList(),
        val history: List<LocalItem> = emptyList(),
        val boostedDomains: List<String> = emptyList(),
        val blockedDomains: List<String> = emptyList(),
        val defaultWeatherCity: String = "",
        val locationMode: String = "auto",
        val locationLabel: String = "",
        val language: String = "auto",
        val googleApiKey: String = "",
        val googleCx: String = "",
        val searxngUrl: String = ""
    )

    data class SuggestRequest(
        val query: String,
        val bookmarks: List<LocalItem> = emptyList(),
        val history: List<LocalItem> = emptyList(),
        val recentQueries: List<String> = emptyList(),
        val language: String = "auto"
    )

    data class UserLocale(val tag: String, val lang: String, val region: String?) {
        fun acceptLanguage(): String =
            if (region != null) "$tag,$lang;q=0.9" else "$lang,en;q=0.6"

        fun bingMktParams(): String =
            if (region != null) "setlang=${urlEncode(tag)}&mkt=${urlEncode(tag)}&cc=$region"
            else "setlang=${urlEncode(lang)}"

        fun ddgKl(): String = when (region) {
            "NZ" -> "nz-en"; "AU" -> "au-en"; "GB" -> "uk-en"; "US" -> "us-en"
            "CA" -> "ca-en"; "IE" -> "ie-en"; "IN" -> "in-en"; "SG" -> "sg-en"
            "ZA" -> "za-en"; "JP" -> "jp-jp"; "KR" -> "kr-kr"; "DE" -> "de-de"
            "FR" -> "fr-fr"; "ES" -> "es-es"; "MX" -> "mx-es"; "IT" -> "it-it"
            "PT" -> "pt-pt"; "BR" -> "br-pt"; "NL" -> "nl-nl"; "SE" -> "se-sv"
            "NO" -> "no-no"; "DK" -> "dk-da"; "FI" -> "fi-fi"; "PL" -> "pl-pl"
            "RU" -> "ru-ru"; "CN" -> "cn-zh"; "TW" -> "tw-tzh"; "HK" -> "hk-tzh"
            else -> "wt-wt"
        }

        fun googleNewsParams(): String {
            val reg = region ?: "US"
            return "hl=${urlEncode(tag)}&gl=$reg&ceid=$reg:${urlEncode(lang)}"
        }

        fun wikiLang(): String = when (lang) {
            "en", "ja", "fr", "de", "es", "it", "pt", "nl", "ko", "zh", "ru", "pl",
            "sv", "no", "da", "fi", "ar", "hi", "tr", "vi", "th", "id", "cs", "uk", "he" -> lang
            else -> "en"
        }

        fun isLatinScriptLang(): Boolean = lang !in setOf(
            "ja", "zh", "ko", "ru", "uk", "bg", "sr", "ar", "fa", "he", "hi", "bn", "th", "el"
        )
    }

    data class BangDef(val trigger: String, val name: String, val template: String, val home: String)
    data class BangRedirect(val bang: String, val name: String, val url: String) {
        fun toJson(): JSONObject = JSONObject().put("bang", bang).put("name", name).put("url", url)
    }

    data class ParsedQuery(
        val raw: String,
        val core: String,
        val exactPhrases: List<String>,
        val exclusions: List<String>,
        val siteFilter: String?,
        val filetypeFilter: String?,
        val intitleTerms: List<String>,
        val bang: BangRedirect?
    )

    data class Sitelink(val title: String, val url: String) {
        fun toJson(): JSONObject = JSONObject().put("title", title).put("url", url)
    }

    data class WebResult(
        val title: String,
        val url: String,
        val displayUrl: String,
        val siteName: String,
        val domain: String,
        var snippet: String,
        var date: String? = null,
        val sources: MutableList<String> = mutableListOf(),
        var score: Double = 0.0,
        var sitelinks: List<Sitelink> = emptyList(),
        var boosted: Boolean = false,
        val filetype: String? = null
    ) {
        fun toJson(): JSONObject = JSONObject()
            .put("title", title)
            .put("url", url)
            .put("display_url", displayUrl)
            .put("site_name", siteName)
            .put("domain", domain)
            .put("snippet", snippet)
            .put("date", date ?: JSONObject.NULL)
            .put("sources", JSONArray(sources))
            .put("score", score)
            .put("sitelinks", JSONArray().apply { sitelinks.forEach { put(it.toJson()) } })
            .put("boosted", boosted)
            .put("filetype", filetype ?: JSONObject.NULL)
    }

    data class ImageResult(
        val title: String,
        val imageUrl: String,
        val thumbUrl: String,
        val pageUrl: String,
        val domain: String,
        val width: Int = 0,
        val height: Int = 0,
        val source: String = ""
    ) {
        fun toJson(): JSONObject = JSONObject()
            .put("title", title)
            .put("image_url", imageUrl)
            .put("thumb_url", thumbUrl)
            .put("page_url", pageUrl)
            .put("domain", domain)
            .put("width", width)
            .put("height", height)
            .put("source", source)
    }

    data class VideoResult(
        val title: String,
        val url: String,
        val thumbUrl: String,
        val channel: String,
        val duration: String,
        val views: String,
        val published: String,
        val platform: String,
        val youtubeId: String?
    ) {
        fun toJson(): JSONObject = JSONObject()
            .put("title", title)
            .put("url", url)
            .put("thumb_url", thumbUrl)
            .put("channel", channel)
            .put("duration", duration)
            .put("views", views)
            .put("published", published)
            .put("platform", platform)
            .put("youtube_id", youtubeId ?: JSONObject.NULL)
    }

    data class NewsResult(
        val title: String,
        val url: String,
        val source: String,
        val published: String,
        val snippet: String,
        val imageUrl: String?,
        val domain: String
    ) {
        fun toJson(): JSONObject = JSONObject()
            .put("title", title)
            .put("url", url)
            .put("source", source)
            .put("published", published)
            .put("snippet", snippet)
            .put("image_url", imageUrl ?: JSONObject.NULL)
            .put("domain", domain)
    }

    data class CodeResult(
        val kind: String,
        val title: String,
        val url: String,
        val description: String,
        val language: String? = null,
        val stars: Long? = null,
        val score: Long? = null,
        val answers: Long? = null,
        val answered: Boolean = false,
        val tags: List<String> = emptyList(),
        val updated: String? = null
    ) {
        fun toJson(): JSONObject = JSONObject()
            .put("kind", kind)
            .put("title", title)
            .put("url", url)
            .put("description", description)
            .put("language", language ?: JSONObject.NULL)
            .put("stars", stars ?: JSONObject.NULL)
            .put("score", score ?: JSONObject.NULL)
            .put("answers", answers ?: JSONObject.NULL)
            .put("answered", answered)
            .put("tags", JSONArray(tags))
            .put("updated", updated ?: JSONObject.NULL)
    }

    data class DiscussionResult(
        val kind: String,
        val title: String,
        val url: String,
        val commentsUrl: String? = null,
        val author: String? = null,
        val points: Long? = null,
        val comments: Long? = null,
        val published: String? = null,
        val domain: String = "",
        val snippet: String = ""
    ) {
        fun toJson(): JSONObject = JSONObject()
            .put("kind", kind)
            .put("title", title)
            .put("url", url)
            .put("comments_url", commentsUrl ?: JSONObject.NULL)
            .put("author", author ?: JSONObject.NULL)
            .put("points", points ?: JSONObject.NULL)
            .put("comments", comments ?: JSONObject.NULL)
            .put("published", published ?: JSONObject.NULL)
            .put("domain", domain)
            .put("snippet", snippet)
    }

    data class KnowledgePanel(
        val title: String,
        val subtitle: String,
        val description: String,
        val imageUrl: String?,
        val wikiUrl: String?,
        val officialUrl: String?,
        val facts: List<Pair<String, String>> = emptyList(),
        val related: List<String> = emptyList()
    ) {
        fun toJson(): JSONObject = JSONObject()
            .put("title", title)
            .put("subtitle", subtitle)
            .put("description", description)
            .put("image_url", imageUrl ?: JSONObject.NULL)
            .put("wiki_url", wikiUrl ?: JSONObject.NULL)
            .put("official_url", officialUrl ?: JSONObject.NULL)
            .put("facts", JSONArray().apply {
                facts.forEach { (k, v) -> put(JSONArray().put(k).put(v)) }
            })
            .put("related", JSONArray(related))
    }

    data class ProviderStatus(val name: String, val ok: Boolean, val count: Int, val ms: Long) {
        fun toJson(): JSONObject = JSONObject()
            .put("name", name)
            .put("ok", ok)
            .put("count", count)
            .put("ms", ms)
    }

    data class LocalResult(
        val title: String,
        val url: String,
        val displayUrl: String,
        val kind: String,
        val score: Double
    ) {
        fun toJson(): JSONObject = JSONObject()
            .put("title", title)
            .put("url", url)
            .put("display_url", displayUrl)
            .put("kind", kind)
            .put("score", score)
    }

    data class SuggestionItem(
        val kind: String,
        val text: String,
        val subtitle: String,
        val url: String? = null
    ) {
        fun toJson(): JSONObject = JSONObject()
            .put("kind", kind)
            .put("text", text)
            .put("subtitle", subtitle)
            .put("url", url ?: JSONObject.NULL)
    }

    // -----------------------------------------------------------------------
    // Circuit breaker & caches
    // -----------------------------------------------------------------------

    private data class CircuitState(val failures: Int, val openUntilMs: Long)
    private val health = ConcurrentHashMap<String, CircuitState>()

    private fun isProviderAvailable(name: String): Boolean {
        val st = health[name] ?: return true
        if (st.openUntilMs > 0L) {
            if (System.currentTimeMillis() < st.openUntilMs) return false
            health[name] = CircuitState((CIRCUIT_FAIL_THRESHOLD - 1).coerceAtLeast(0), 0L)
        }
        return true
    }

    private fun recordOk(name: String) {
        health[name] = CircuitState(0, 0L)
    }

    private fun recordFail(name: String) {
        val cur = health[name] ?: CircuitState(0, 0L)
        val fails = cur.failures + 1
        val openUntil = if (fails >= CIRCUIT_FAIL_THRESHOLD) System.currentTimeMillis() + CIRCUIT_OPEN_MS else 0L
        health[name] = CircuitState(fails, openUntil)
    }

    private fun recordCooldown(name: String, durMs: Long = CIRCUIT_OPEN_MS) {
        health[name] = CircuitState(CIRCUIT_FAIL_THRESHOLD, System.currentTimeMillis() + durMs)
    }

    private data class CacheEntry(val insertedMs: Long, val ttlMs: Long, val jsonString: String)
    private val responseCache = ConcurrentHashMap<String, CacheEntry>()
    private data class FxCacheEntry(val insertedMs: Long, val date: String, val rates: Map<String, Double>)
    private val fxCache = ConcurrentHashMap<String, FxCacheEntry>()
    private data class HeadlinesCacheEntry(val insertedMs: Long, val items: List<NewsResult>)
    private val headlinesCache = ConcurrentHashMap<String, HeadlinesCacheEntry>()

    private fun cacheGet(key: String): JSONObject? {
        val entry = responseCache[key] ?: return null
        if (System.currentTimeMillis() - entry.insertedMs < entry.ttlMs) {
            return try {
                JSONObject(entry.jsonString).put("cached", true)
            } catch (_: Exception) {
                responseCache.remove(key)
                null
            }
        }
        responseCache.remove(key)
        return null
    }

    private fun cachePut(key: String, ttlMs: Long, payload: JSONObject) {
        if (responseCache.size >= MAX_CACHE_ENTRIES) {
            val oldest = responseCache.entries.minByOrNull { it.value.insertedMs }?.key
            if (oldest != null) responseCache.remove(oldest)
        }
        responseCache[key] = CacheEntry(System.currentTimeMillis(), ttlMs, payload.toString())
    }

    // -----------------------------------------------------------------------
    // Locale detection
    // -----------------------------------------------------------------------

    fun parseBcp47(raw: String): UserLocale? {
        val stripped = raw.trim().substringBefore('.').substringBefore('@').substringBefore(';').replace('_', '-')
        if (stripped.isEmpty() || stripped.equals("C", true) || stripped.equals("POSIX", true)) return null
        val parts = stripped.split('-').filter { it.isNotEmpty() }
        val lang = parts.firstOrNull()?.lowercase(Locale.US) ?: return null
        if (lang.length !in 2..3 || !lang.all { it in 'a'..'z' }) return null
        val region = parts.drop(1).firstOrNull { p ->
            p.length == 2 && p.all { it in 'a'..'z' || it in 'A'..'Z' }
        }?.uppercase(Locale.US)
        val tag = if (region != null) "$lang-$region" else lang
        return UserLocale(tag, lang, region)
    }

    fun detectSystemLocale(): UserLocale =
        parseBcp47(Locale.getDefault().toLanguageTag()) ?: UserLocale("en-US", "en", "US")

    fun resolveLocale(pref: String): UserLocale {
        val t = pref.trim()
        return if (t.isEmpty() || t.equals("auto", true)) detectSystemLocale()
        else parseBcp47(t) ?: detectSystemLocale()
    }

    // -----------------------------------------------------------------------
    // Bangs & Query parsing
    // -----------------------------------------------------------------------

    private val BANG_TABLE = listOf(
        BangDef("yt", "YouTube", "https://www.youtube.com/results?search_query={q}", "https://www.youtube.com"),
        BangDef("w", "Wikipedia", "https://en.wikipedia.org/wiki/Special:Search?search={q}", "https://en.wikipedia.org"),
        BangDef("gh", "GitHub", "https://github.com/search?q={q}", "https://github.com"),
        BangDef("r", "Reddit", "https://www.reddit.com/search/?q={q}", "https://www.reddit.com"),
        BangDef("so", "Stack Overflow", "https://stackoverflow.com/search?q={q}", "https://stackoverflow.com"),
        BangDef("mdn", "MDN Web Docs", "https://developer.mozilla.org/en-US/search?q={q}", "https://developer.mozilla.org"),
        BangDef("crates", "crates.io", "https://crates.io/search?q={q}", "https://crates.io"),
        BangDef("npm", "npm", "https://www.npmjs.com/search?q={q}", "https://www.npmjs.com"),
        BangDef("pypi", "PyPI", "https://pypi.org/search/?q={q}", "https://pypi.org"),
        BangDef("g", "Google", "https://www.google.com/search?q={q}", "https://www.google.com"),
        BangDef("ddg", "DuckDuckGo", "https://duckduckgo.com/?q={q}", "https://duckduckgo.com"),
        BangDef("bing", "Bing", "https://www.bing.com/search?q={q}", "https://www.bing.com"),
        BangDef("brave", "Brave Search", "https://search.brave.com/search?q={q}", "https://search.brave.com"),
        BangDef("maps", "Google Maps", "https://www.google.com/maps/search/{q}", "https://www.google.com/maps"),
        BangDef("imdb", "IMDb", "https://www.imdb.com/find/?q={q}", "https://www.imdb.com"),
        BangDef("amz", "Amazon", "https://www.amazon.com/s?k={q}", "https://www.amazon.com"),
        BangDef("arch", "Arch Wiki", "https://wiki.archlinux.org/index.php?search={q}", "https://wiki.archlinux.org"),
        BangDef("hn", "Hacker News", "https://hn.algolia.com/?q={q}", "https://news.ycombinator.com"),
        BangDef("steam", "Steam", "https://store.steampowered.com/search/?term={q}", "https://store.steampowered.com"),
        BangDef("tw", "Twitch", "https://www.twitch.tv/search?term={q}", "https://www.twitch.tv"),
        BangDef("sp", "Spotify", "https://open.spotify.com/search/{q}", "https://open.spotify.com"),
        BangDef("tr", "Google Translate", "https://translate.google.com/?sl=auto&tl=en&text={q}", "https://translate.google.com"),
        BangDef("def", "Merriam-Webster", "https://www.merriam-webster.com/dictionary/{q}", "https://www.merriam-webster.com"),
        BangDef("docs", "docs.rs", "https://docs.rs/releases/search?query={q}", "https://docs.rs"),
        BangDef("arcade", "Grid Arcade", "grid://arcade", "grid://arcade"),
        BangDef("pacman", "Pac-Man DX+", "grid://arcade?play=1&game=pacman", "grid://arcade?play=1&game=pacman"),
        BangDef("invaders", "Neon Invaders", "grid://arcade?play=1&game=invaders", "grid://arcade?play=1&game=invaders"),
        BangDef("chess", "Grid Chess", "grid://arcade?play=1&game=chess", "grid://arcade?play=1&game=chess"),
        BangDef("settings", "Grid Settings", "grid://settings", "grid://settings")
    )

    fun parseQuery(raw: String): ParsedQuery {
        val trimmed = raw.trim()
        val exactPhrases = mutableListOf<String>()
        val exclusions = mutableListOf<String>()
        val intitleTerms = mutableListOf<String>()
        var siteFilter: String? = null
        var filetypeFilter: String? = null
        var bangDef: BangDef? = null
        val coreParts = mutableListOf<String>()

        var i = 0
        val len = trimmed.length
        while (i < len) {
            while (i < len && trimmed[i].isWhitespace()) i++
            if (i >= len) break
            if (trimmed[i] == '"') {
                val end = trimmed.indexOf('"', i + 1)
                if (end > i + 1) {
                    val phrase = trimmed.substring(i + 1, end).trim()
                    if (phrase.isNotEmpty()) {
                        exactPhrases.add(phrase)
                        coreParts.add(phrase)
                    }
                    i = end + 1
                    continue
                }
            }
            val start = i
            while (i < len && !trimmed[i].isWhitespace()) i++
            val tok = trimmed.substring(start, i)
            if (bangDef == null && tok.startsWith("!") && tok.length > 1) {
                val trig = tok.substring(1).lowercase(Locale.US)
                val found = BANG_TABLE.firstOrNull { it.trigger == trig }
                if (found != null) {
                    bangDef = found
                    continue
                }
            }
            val lower = tok.lowercase(Locale.US)
            when {
                lower.startsWith("site:") && tok.length > 5 ->
                    siteFilter = normalizeDomain(tok.substring(5))
                (lower.startsWith("filetype:") || lower.startsWith("ext:")) -> {
                    val v = tok.substringAfter(':').trimStart('.').lowercase(Locale.US)
                    if (v.isNotEmpty()) filetypeFilter = v
                }
                lower.startsWith("intitle:") && tok.length > 8 ->
                    intitleTerms.add(tok.substring(8).trim('"').lowercase(Locale.US))
                tok.startsWith("-") && tok.length > 1 && !tok[1].isDigit() ->
                    exclusions.add(tok.substring(1).lowercase(Locale.US))
                else -> coreParts.add(tok)
            }
        }
        val core = coreParts.joinToString(" ").trim()
        val bang = bangDef?.let { def ->
            val targetUrl = when {
                def.template.startsWith("grid://") -> def.template
                core.isEmpty() -> def.home
                else -> def.template.replace("{q}", urlEncode(core))
            }
            BangRedirect("!${def.trigger}", def.name, targetUrl)
        }
        return ParsedQuery(trimmed, core, exactPhrases, exclusions, siteFilter, filetypeFilter, intitleTerms, bang)
    }

    // -----------------------------------------------------------------------
    // 0ms Local Instant Answers
    // -----------------------------------------------------------------------

    fun tryLocalInstantAnswer(raw: String): JSONObject? {
        val trimmed = raw.trim()
        if (trimmed.isEmpty()) return null
        return evalUtilityTool(trimmed)
            ?: parseColorQuery(trimmed)
            ?: evalWorldTime(trimmed)
            ?: evalUnitConversion(trimmed)
            ?: evalCalculator(trimmed)
    }

    private sealed class CalcTok {
        data class Num(val v: Double) : CalcTok()
        data class Ident(val name: String) : CalcTok()
        object Plus : CalcTok(); object Minus : CalcTok(); object Star : CalcTok()
        object Slash : CalcTok(); object Percent : CalcTok(); object Caret : CalcTok()
        object Bang : CalcTok(); object LParen : CalcTok(); object RParen : CalcTok()
    }

    private fun tokenizeCalc(input: String): List<CalcTok>? {
        val out = mutableListOf<CalcTok>()
        var i = 0
        val n = input.length
        while (i < n) {
            val c = input[i]
            if (c.isWhitespace() || c == ',') { i++; continue }
            when (c) {
                '×' -> { out.add(CalcTok.Star); i++; continue }
                '÷' -> { out.add(CalcTok.Slash); i++; continue }
                '−' -> { out.add(CalcTok.Minus); i++; continue }
                'π' -> { out.add(CalcTok.Ident("pi")); i++; continue }
            }
            if (c.isDigit() || (c == '.' && i + 1 < n && input[i + 1].isDigit())) {
                val start = i
                if (c == '0' && i + 1 < n && (input[i + 1] == 'x' || input[i + 1] == 'X')) {
                    i += 2; val hs = i
                    while (i < n && input[i].lowercaseChar() in "0123456789abcdef") i++
                    if (i == hs) return null
                    out.add(CalcTok.Num(input.substring(hs, i).toLongOrNull(16)?.toDouble() ?: return null))
                    continue
                }
                if (c == '0' && i + 1 < n && (input[i + 1] == 'b' || input[i + 1] == 'B')) {
                    i += 2; val bs = i
                    while (i < n && (input[i] == '0' || input[i] == '1')) i++
                    if (i == bs) return null
                    out.add(CalcTok.Num(input.substring(bs, i).toLongOrNull(2)?.toDouble() ?: return null))
                    continue
                }
                while (i < n && (input[i].isDigit() || input[i] == '.')) i++
                if (i < n && (input[i] == 'e' || input[i] == 'E')) {
                    val saved = i; i++
                    if (i < n && (input[i] == '+' || input[i] == '-')) i++
                    val es = i
                    while (i < n && input[i].isDigit()) i++
                    if (i == es) i = saved
                }
                out.add(CalcTok.Num(input.substring(start, i).toDoubleOrNull() ?: return null))
                continue
            }
            if (c in 'a'..'z' || c in 'A'..'Z') {
                val start = i
                while (i < n && (input[i].isLetterOrDigit() || input[i] == '_')) i++
                out.add(CalcTok.Ident(input.substring(start, i).lowercase(Locale.US)))
                continue
            }
            val tok = when (c) {
                '+' -> CalcTok.Plus; '-' -> CalcTok.Minus; '*' -> CalcTok.Star
                '/' -> CalcTok.Slash; '%' -> CalcTok.Percent; '^' -> CalcTok.Caret
                '!' -> CalcTok.Bang; '(' -> CalcTok.LParen; ')' -> CalcTok.RParen
                else -> return null
            }
            out.add(tok)
            i++
        }
        return out
    }

    private class CalcParser(private val toks: List<CalcTok>) {
        var pos = 0
        private fun peek(): CalcTok? = toks.getOrNull(pos)
        private fun next(): CalcTok? = toks.getOrNull(pos)?.also { pos++ }

        fun parseExpr(): Double? {
            var lhs = parseTerm() ?: return null
            while (true) {
                val p = peek()
                if (p === CalcTok.Plus || p === CalcTok.Minus) {
                    val isPlus = p === CalcTok.Plus
                    next()
                    val num = toks.getOrNull(pos)
                    val pct = toks.getOrNull(pos + 1)
                    val after = toks.getOrNull(pos + 2)
                    if (num is CalcTok.Num && pct === CalcTok.Percent &&
                        after !== CalcTok.Star && after !== CalcTok.Slash && after !== CalcTok.Caret
                    ) {
                        pos += 2
                        lhs += if (isPlus) lhs * (num.v / 100.0) else -(lhs * (num.v / 100.0))
                        continue
                    }
                    val rhs = parseTerm() ?: return null
                    lhs = if (isPlus) lhs + rhs else lhs - rhs
                } else break
            }
            return lhs
        }

        private fun parseTerm(): Double? {
            var lhs = parsePower() ?: return null
            while (true) {
                when (peek()) {
                    CalcTok.Star -> { next(); lhs *= parsePower() ?: return null }
                    CalcTok.Slash -> {
                        next(); val rhs = parsePower() ?: return null
                        if (rhs == 0.0) return null; lhs /= rhs
                    }
                    CalcTok.Percent -> {
                        val nx = toks.getOrNull(pos + 1)
                        if (nx is CalcTok.Num || nx === CalcTok.LParen || nx is CalcTok.Ident) {
                            next(); val rhs = parsePower() ?: return null
                            if (rhs == 0.0) return null; lhs %= rhs
                        } else break
                    }
                    CalcTok.LParen, is CalcTok.Ident -> lhs *= parsePower() ?: return null
                    else -> break
                }
            }
            return lhs
        }

        private fun parsePower(): Double? {
            val base = parseUnary() ?: return null
            if (peek() === CalcTok.Caret) {
                next(); val expV = parsePower() ?: return null
                return base.pow(expV)
            }
            return base
        }

        private fun parseUnary(): Double? = when (peek()) {
            CalcTok.Plus -> { next(); parseUnary() }
            CalcTok.Minus -> { next(); parseUnary()?.let { -it } }
            else -> parsePostfix()
        }

        private fun parsePostfix(): Double? {
            var v = parsePrimary() ?: return null
            while (true) {
                when (peek()) {
                    CalcTok.Bang -> {
                        next()
                        if (v < 0.0 || v > 170.0 || abs(v - v.roundToLong()) > 1e-9) return null
                        var acc = 1.0
                        for (k in 2..v.roundToInt()) acc *= k
                        v = acc
                    }
                    CalcTok.Percent -> {
                        val nx = toks.getOrNull(pos + 1)
                        if (nx !is CalcTok.Num && nx !== CalcTok.LParen && nx !is CalcTok.Ident) {
                            next(); v /= 100.0
                        } else break
                    }
                    else -> break
                }
            }
            return v
        }

        private fun parsePrimary(): Double? {
            return when (val t = next() ?: return null) {
                is CalcTok.Num -> t.v
                CalcTok.LParen -> {
                    val v = parseExpr() ?: return null
                    if (next() !== CalcTok.RParen) return null
                    v
                }
                is CalcTok.Ident -> when (t.name) {
                    "pi" -> Math.PI
                    "tau" -> Math.PI * 2.0
                    "e" -> Math.E
                    "phi" -> 1.618033988749895
                    "ans" -> 0.0
                    else -> {
                        val arg = if (peek() === CalcTok.LParen) {
                            next(); val v = parseExpr() ?: return null
                            if (next() !== CalcTok.RParen) return null; v
                        } else parseUnary() ?: return null
                        when (t.name) {
                            "sin" -> sin(arg); "cos" -> cos(arg); "tan" -> tan(arg)
                            "asin" -> asin(arg); "acos" -> acos(arg); "atan" -> atan(arg)
                            "sqrt" -> sqrt(arg); "cbrt" -> cbrt(arg); "abs" -> abs(arg)
                            "ln" -> ln(arg); "log", "log10" -> log10(arg); "log2" -> ln(arg) / ln(2.0)
                            "exp" -> exp(arg); "floor" -> floor(arg); "ceil" -> ceil(arg)
                            "round" -> round(arg); "deg" -> Math.toDegrees(arg); "rad" -> Math.toRadians(arg)
                            else -> null
                        }
                    }
                }
                else -> null
            }
        }
    }

    fun evalCalculator(raw: String): JSONObject? {
        val trimmed = raw.trim()
        val lower = trimmed.lowercase(Locale.US)
        if (lower in setOf("calc", "calculator", "scientific calculator")) {
            return JSONObject().put("kind", "calculator").put("expression", "0")
                .put("result", "0").put("numeric_value", 0.0).put("note", "Scientific Calculator")
        }
        for (sep in listOf(" to ", " in ", " as ")) {
            val idx = lower.indexOf(sep)
            if (idx > 0) {
                val lhs = lower.substring(0, idx).trim()
                val target = lower.substring(idx + sep.length).trim()
                if (target in setOf("hex", "hexadecimal", "bin", "binary", "oct", "octal", "dec", "decimal")) {
                    val v = when {
                        lhs.startsWith("0x") -> lhs.substring(2).toLongOrNull(16)
                        lhs.startsWith("0b") -> lhs.substring(2).toLongOrNull(2)
                        lhs.startsWith("0o") -> lhs.substring(2).toLongOrNull(8)
                        else -> lhs.replace(",", "").toLongOrNull()
                    }
                    if (v != null) {
                        val (res, note) = when (target) {
                            "hex", "hexadecimal" -> "0x${v.toString(16).uppercase(Locale.US)}" to "Hexadecimal"
                            "bin", "binary" -> "0b${v.toString(2)}" to "Binary"
                            "oct", "octal" -> "0o${v.toString(8)}" to "Octal"
                            else -> v.toString() to "Decimal"
                        }
                        return JSONObject().put("kind", "calculator").put("expression", trimmed)
                            .put("result", res).put("numeric_value", v.toDouble()).put("note", note)
                    }
                }
            }
        }
        var expr = trimmed
        for (p in listOf("calc ", "calculate ", "eval ", "what is ", "what's ")) {
            if (lower.startsWith(p)) { expr = trimmed.substring(p.length).trim(); break }
        }
        expr = expr.trimEnd('?', '=').trim()
        if (expr.isEmpty()) return null
        val exprLower = expr.lowercase(Locale.US)
        val pctIdx = exprLower.indexOf("% of ")
        if (pctIdx > 0) {
            val pct = exprLower.substring(0, pctIdx).trim().replace(",", "").toDoubleOrNull() ?: return null
            val base = exprLower.substring(pctIdx + 5).trim().replace(",", "").toDoubleOrNull() ?: return null
            val v = base * (pct / 100.0)
            return JSONObject().put("kind", "calculator").put("expression", "$pct% of $base")
                .put("result", fmtNumber(v)).put("numeric_value", v).put("note", "($pct / 100) × $base")
        }
        val norm = expr.replace("**", "^").replace(" mod ", " % ")
        val toks = tokenizeCalc(norm) ?: return null
        if (toks.isEmpty()) return null
        val hasOp = toks.any {
            it === CalcTok.Plus || it === CalcTok.Minus || it === CalcTok.Star ||
                it === CalcTok.Slash || it === CalcTok.Percent || it === CalcTok.Caret || it === CalcTok.Bang
        }
        val hasFunc = toks.any { it is CalcTok.Ident && it.name !in setOf("pi", "tau", "e", "phi") }
        val hasConstAndNum = toks.size >= 2 &&
            toks.any { it is CalcTok.Num } &&
            toks.any { it is CalcTok.Ident && it.name in setOf("pi", "tau", "e", "phi") }
        val explicitCalc = lower.startsWith("calc ") || lower.startsWith("calculate ") || lower.startsWith("eval ")
        if (!hasOp && !hasFunc && !hasConstAndNum && !explicitCalc) return null
        if (toks.size == 1 && !explicitCalc) return null
        val slashCount = toks.count { it === CalcTok.Slash }
        if (slashCount == 2 && !explicitCalc && toks.size == 5) return null
        val parser = CalcParser(toks)
        val v = parser.parseExpr() ?: return null
        if (parser.pos != toks.size || !v.isFinite()) return null
        return JSONObject().put("kind", "calculator").put("expression", expr)
            .put("result", fmtNumber(v)).put("numeric_value", v).put("note", "Calculator")
    }

    private data class UnitDef(val category: String, val canonical: String, val aliases: Set<String>, val toBase: Double)
    private val UNIT_DEFS = listOf(
        UnitDef("Length", "mm", setOf("mm", "millimeter", "millimeters", "millimetre", "millimetres"), 0.001),
        UnitDef("Length", "cm", setOf("cm", "centimeter", "centimeters", "centimetre", "centimetres"), 0.01),
        UnitDef("Length", "m", setOf("m", "meter", "meters", "metre", "metres"), 1.0),
        UnitDef("Length", "km", setOf("km", "kilometer", "kilometers", "kilometre", "kilometres"), 1000.0),
        UnitDef("Length", "in", setOf("in", "inch", "inches"), 0.0254),
        UnitDef("Length", "ft", setOf("ft", "foot", "feet"), 0.3048),
        UnitDef("Length", "yd", setOf("yd", "yard", "yards"), 0.9144),
        UnitDef("Length", "mi", setOf("mi", "mile", "miles"), 1609.344),
        UnitDef("Length", "nmi", setOf("nmi", "nm", "nautical mile", "nautical miles"), 1852.0),
        UnitDef("Mass", "mg", setOf("mg", "milligram", "milligrams"), 1e-6),
        UnitDef("Mass", "g", setOf("g", "gram", "grams"), 0.001),
        UnitDef("Mass", "kg", setOf("kg", "kilogram", "kilograms", "kilo", "kilos"), 1.0),
        UnitDef("Mass", "t", setOf("t", "tonne", "tonnes", "metric ton", "metric tons"), 1000.0),
        UnitDef("Mass", "oz", setOf("oz", "ounce", "ounces"), 0.028349523125),
        UnitDef("Mass", "lb", setOf("lb", "lbs", "pound", "pounds"), 0.45359237),
        UnitDef("Mass", "st", setOf("st", "stone", "stones"), 6.35029318),
        UnitDef("Volume", "ml", setOf("ml", "milliliter", "milliliters", "millilitre", "millilitres"), 0.001),
        UnitDef("Volume", "l", setOf("l", "liter", "liters", "litre", "litres"), 1.0),
        UnitDef("Volume", "tsp", setOf("tsp", "teaspoon", "teaspoons"), 0.00492892),
        UnitDef("Volume", "tbsp", setOf("tbsp", "tablespoon", "tablespoons"), 0.0147868),
        UnitDef("Volume", "cup", setOf("cup", "cups"), 0.236588),
        UnitDef("Volume", "floz", setOf("floz", "fl oz", "fluid ounce", "fluid ounces"), 0.0295735),
        UnitDef("Volume", "pt", setOf("pt", "pint", "pints"), 0.473176),
        UnitDef("Volume", "qt", setOf("qt", "quart", "quarts"), 0.946353),
        UnitDef("Volume", "gal", setOf("gal", "gallon", "gallons"), 3.785411784),
        UnitDef("Area", "m2", setOf("m2", "sqm", "sq m", "square meter", "square meters"), 1.0),
        UnitDef("Area", "km2", setOf("km2", "sqkm", "sq km", "square kilometer", "square kilometers"), 1_000_000.0),
        UnitDef("Area", "ft2", setOf("ft2", "sqft", "sq ft", "square foot", "square feet"), 0.09290304),
        UnitDef("Area", "mi2", setOf("mi2", "sqmi", "sq mi", "square mile", "square miles"), 2_589_988.11),
        UnitDef("Area", "acre", setOf("acre", "acres"), 4_046.8564224),
        UnitDef("Area", "ha", setOf("ha", "hectare", "hectares"), 10_000.0),
        UnitDef("Speed", "m/s", setOf("m/s", "mps", "meters per second"), 1.0),
        UnitDef("Speed", "km/h", setOf("km/h", "kmh", "kph", "kilometers per hour"), 1.0 / 3.6),
        UnitDef("Speed", "mph", setOf("mph", "miles per hour"), 0.44704),
        UnitDef("Speed", "knot", setOf("kt", "kts", "knot", "knots"), 0.514444),
        UnitDef("Time", "ms", setOf("ms", "millisecond", "milliseconds"), 0.001),
        UnitDef("Time", "s", setOf("s", "sec", "secs", "second", "seconds"), 1.0),
        UnitDef("Time", "min", setOf("min", "mins", "minute", "minutes"), 60.0),
        UnitDef("Time", "h", setOf("h", "hr", "hrs", "hour", "hours"), 3600.0),
        UnitDef("Time", "day", setOf("d", "day", "days"), 86400.0),
        UnitDef("Time", "week", setOf("wk", "wks", "week", "weeks"), 604800.0),
        UnitDef("Time", "year", setOf("yr", "yrs", "year", "years"), 31557600.0),
        UnitDef("Data", "B", setOf("b", "byte", "bytes"), 1.0),
        UnitDef("Data", "KB", setOf("kb", "kilobyte", "kilobytes"), 1e3),
        UnitDef("Data", "MB", setOf("mb", "megabyte", "megabytes"), 1e6),
        UnitDef("Data", "GB", setOf("gb", "gigabyte", "gigabytes"), 1e9),
        UnitDef("Data", "TB", setOf("tb", "terabyte", "terabytes"), 1e12),
        UnitDef("Data", "PB", setOf("pb", "petabyte", "petabytes"), 1e15),
        UnitDef("Data", "KiB", setOf("kib", "kibibyte", "kibibytes"), 1024.0),
        UnitDef("Data", "MiB", setOf("mib", "mebibyte", "mebibytes"), 1048576.0),
        UnitDef("Data", "GiB", setOf("gib", "gibibyte", "gibibytes"), 1073741824.0),
        UnitDef("Data", "TiB", setOf("tib", "tebibyte", "tebibytes"), 1099511627776.0),
        UnitDef("Pressure", "Pa", setOf("pa", "pascal", "pascals"), 1.0),
        UnitDef("Pressure", "kPa", setOf("kpa", "kilopascal", "kilopascals"), 1000.0),
        UnitDef("Pressure", "bar", setOf("bar", "bars"), 100000.0),
        UnitDef("Pressure", "psi", setOf("psi"), 6894.757),
        UnitDef("Pressure", "atm", setOf("atm", "atmosphere", "atmospheres"), 101325.0),
        UnitDef("Energy", "J", setOf("j", "joule", "joules"), 1.0),
        UnitDef("Energy", "kJ", setOf("kj", "kilojoule", "kilojoules"), 1000.0),
        UnitDef("Energy", "cal", setOf("cal", "calorie", "calories"), 4.184),
        UnitDef("Energy", "kcal", setOf("kcal", "kilocalorie", "kilocalories"), 4184.0),
        UnitDef("Energy", "Wh", setOf("wh", "watt hour", "watt hours"), 3600.0),
        UnitDef("Energy", "kWh", setOf("kwh", "kilowatt hour", "kilowatt hours"), 3600000.0)
    )

    private fun tempUnit(raw: String): String? = when (raw.trim().lowercase(Locale.US).trimStart('°')) {
        "c", "celsius", "centigrade", "degc" -> "°C"
        "f", "fahrenheit", "degf" -> "°F"
        "k", "kelvin" -> "K"
        else -> null
    }

    fun evalUnitConversion(raw: String): JSONObject? {
        val lower = raw.trim().lowercase(Locale.US)
        val bare = when (lower) {
            "unit converter", "converter", "metric converter", "length converter" ->
                Triple("Length", 1.0 to "m", Triple("ft", 3.280839895, "1 m = 3.28084 ft"))
            "weight converter", "mass converter" ->
                Triple("Mass", 1.0 to "kg", Triple("lb", 2.2046226218, "1 kg = 2.20462 lb"))
            "temperature converter", "temp converter" ->
                Triple("Temperature", 0.0 to "°C", Triple("°F", 32.0, "(0 × 9/5) + 32"))
            "volume converter" ->
                Triple("Volume", 1.0 to "l", Triple("gal", 0.2641720524, "1 l = 0.264172 gal"))
            "area converter" ->
                Triple("Area", 1.0 to "m2", Triple("ft2", 10.7639104167, "1 m2 = 10.76391 ft2"))
            "speed converter" ->
                Triple("Speed", 100.0 to "km/h", Triple("mph", 62.1371192237, "1 km/h = 0.621371 mph"))
            "time converter" ->
                Triple("Time", 1.0 to "h", Triple("min", 60.0, "1 h = 60 min"))
            "data converter" ->
                Triple("Data", 1.0 to "GB", Triple("MB", 1000.0, "1 GB = 1000 MB"))
            "pressure converter" ->
                Triple("Pressure", 1.0 to "bar", Triple("psi", 14.503773773, "1 bar = 14.503774 psi"))
            "energy converter" ->
                Triple("Energy", 1.0 to "kcal", Triple("kJ", 4.184, "1 kcal = 4.184 kJ"))
            else -> null
        }
        if (bare != null) {
            val (cat, fromPair, toTriple) = bare
            return JSONObject().put("kind", "unit").put("category", cat)
                .put("value", fromPair.first).put("from_unit", fromPair.second).put("to_unit", toTriple.first)
                .put("result", toTriple.second).put("result_text", fmtNumber(toTriple.second))
                .put("formula", toTriple.third)
        }
        val sep = listOf(" to ", " in ", " as ").firstOrNull { lower.contains(it) } ?: return null
        val lhs = lower.substringBefore(sep).trim()
        val rhs = lower.substringAfter(sep).trim()
        var split = 0
        for (idx in lhs.indices) {
            val c = lhs[idx]
            if (c.isDigit() || c == '.' || c == ',' || (idx == 0 && (c == '-' || c == '+'))) split = idx + 1
            else break
        }
        if (split == 0) return null
        val v = lhs.substring(0, split).replace(",", "").toDoubleOrNull() ?: return null
        val fromRaw = lhs.substring(split).trim()
        if (fromRaw.isEmpty() || rhs.isEmpty()) return null

        val fu = tempUnit(fromRaw); val tu = tempUnit(rhs)
        if (fu != null && tu != null) {
            val cVal = when (fu) { "°C" -> v; "°F" -> (v - 32.0) * 5.0 / 9.0; else -> v - 273.15 }
            val res = when (tu) { "°C" -> cVal; "°F" -> cVal * 9.0 / 5.0 + 32.0; else -> cVal + 273.15 }
            val formula = when (fu to tu) {
                "°C" to "°F" -> "($v × 9/5) + 32"
                "°F" to "°C" -> "($v − 32) × 5/9"
                "°C" to "K" -> "$v + 273.15"
                "K" to "°C" -> "$v − 273.15"
                else -> "$fu → $tu"
            }
            return JSONObject().put("kind", "unit").put("category", "Temperature")
                .put("value", v).put("from_unit", fu).put("to_unit", tu)
                .put("result", res).put("result_text", fmtNumber(res)).put("formula", formula)
        }
        val fromDef = UNIT_DEFS.firstOrNull { fromRaw in it.aliases } ?: return null
        val toDef = UNIT_DEFS.firstOrNull { rhs in it.aliases } ?: return null
        if (fromDef.category != toDef.category) return null
        val res = (v * fromDef.toBase) / toDef.toBase
        val ratio = fromDef.toBase / toDef.toBase
        return JSONObject().put("kind", "unit").put("category", fromDef.category)
            .put("value", v).put("from_unit", fromDef.canonical).put("to_unit", toDef.canonical)
            .put("result", res).put("result_text", fmtNumber(res))
            .put("formula", "1 ${fromDef.canonical} = ${fmtNumber(ratio)} ${toDef.canonical}")
    }

    private fun rgbToHsl(r: Int, g: Int, b: Int): Triple<Double, Double, Double> {
        val rf = r / 255.0; val gf = g / 255.0; val bf = b / 255.0
        val mx = max(rf, max(gf, bf)); val mn = min(rf, min(gf, bf))
        val d = mx - mn; val l = (mx + mn) / 2.0
        if (d == 0.0) return Triple(0.0, 0.0, round(l * 1000.0) / 10.0)
        val s = if (l > 0.5) d / (2.0 - mx - mn) else d / (mx + mn)
        val h = when {
            abs(mx - rf) < 1e-9 -> ((gf - bf) / d) + if (gf < bf) 6.0 else 0.0
            abs(mx - gf) < 1e-9 -> ((bf - rf) / d) + 2.0
            else -> ((rf - gf) / d) + 4.0
        }
        return Triple(round(h * 600.0) / 10.0, round(s * 1000.0) / 10.0, round(l * 1000.0) / 10.0)
    }

    fun parseColorQuery(raw: String): JSONObject? {
        val trimmed = raw.trim()
        val lower = trimmed.lowercase(Locale.US)
        fun mkColor(r: Int, g: Int, b: Int): JSONObject {
            val (h, s, l) = rgbToHsl(r, g, b)
            return JSONObject().put("kind", "color")
                .put("hex", String.format(Locale.US, "#%02X%02X%02X", r, g, b))
                .put("r", r).put("g", g).put("b", b).put("h", h).put("s", s).put("l", l)
        }
        if (lower in setOf(
                "color picker", "colour picker", "hex color", "rgb picker",
                "color converter", "colour converter", "hex to rgb", "rgb to hex"
            )
        ) return mkColor(223, 125, 68)
        if (trimmed.startsWith("#")) {
            val hx = trimmed.substring(1)
            if (hx.length == 3 && hx.all { it.lowercaseChar() in "0123456789abcdef" }) {
                return mkColor(
                    "${hx[0]}${hx[0]}".toInt(16), "${hx[1]}${hx[1]}".toInt(16), "${hx[2]}${hx[2]}".toInt(16)
                )
            }
            if (hx.length == 6 && hx.all { it.lowercaseChar() in "0123456789abcdef" }) {
                return mkColor(hx.substring(0, 2).toInt(16), hx.substring(2, 4).toInt(16), hx.substring(4, 6).toInt(16))
            }
            return null
        }
        if (lower.startsWith("rgb(") && lower.endsWith(")")) {
            val p = lower.substring(4, lower.length - 1).split(',').map { it.trim().toIntOrNull() }
            if (p.size == 3 && p.all { it != null && it in 0..255 }) return mkColor(p[0]!!, p[1]!!, p[2]!!)
        }
        if (lower.startsWith("hsl(") && lower.endsWith(")")) {
            val p = lower.substring(4, lower.length - 1).split(',').map { it.trim().trimEnd('%').toDoubleOrNull() }
            if (p.size == 3 && p.all { it != null }) {
                val h = ((p[0]!! % 360.0) + 360.0) % 360.0
                val s = (p[1]!! / 100.0).coerceIn(0.0, 1.0)
                val l = (p[2]!! / 100.0).coerceIn(0.0, 1.0)
                val c = (1.0 - abs(2.0 * l - 1.0)) * s
                val x = c * (1.0 - abs((h / 60.0) % 2.0 - 1.0))
                val m = l - c / 2.0
                val (r, g, b) = when ((h.toInt()) / 60) {
                    0 -> Triple(c, x, 0.0); 1 -> Triple(x, c, 0.0); 2 -> Triple(0.0, c, x)
                    3 -> Triple(0.0, x, c); 4 -> Triple(x, 0.0, c); else -> Triple(c, 0.0, x)
                }
                return mkColor(((r + m) * 255).roundToInt().coerceIn(0, 255),
                    ((g + m) * 255).roundToInt().coerceIn(0, 255),
                    ((b + m) * 255).roundToInt().coerceIn(0, 255))
            }
        }
        return null
    }

    private val WORLD_CITIES = mapOf(
        "utc" to Triple("UTC", 0, "UTC+0"),
        "gmt" to Triple("GMT (London)", 0, "UTC+0"),
        "london" to Triple("London, UK", 0, "GMT / UTC+0"),
        "dublin" to Triple("Dublin, Ireland", 0, "GMT / UTC+0"),
        "lisbon" to Triple("Lisbon, Portugal", 0, "WET / UTC+0"),
        "paris" to Triple("Paris, France", 60, "CET / UTC+1"),
        "berlin" to Triple("Berlin, Germany", 60, "CET / UTC+1"),
        "amsterdam" to Triple("Amsterdam, Netherlands", 60, "CET / UTC+1"),
        "brussels" to Triple("Brussels, Belgium", 60, "CET / UTC+1"),
        "madrid" to Triple("Madrid, Spain", 60, "CET / UTC+1"),
        "rome" to Triple("Rome, Italy", 60, "CET / UTC+1"),
        "zurich" to Triple("Zurich, Switzerland", 60, "CET / UTC+1"),
        "vienna" to Triple("Vienna, Austria", 60, "CET / UTC+1"),
        "prague" to Triple("Prague, Czechia", 60, "CET / UTC+1"),
        "warsaw" to Triple("Warsaw, Poland", 60, "CET / UTC+1"),
        "stockholm" to Triple("Stockholm, Sweden", 60, "CET / UTC+1"),
        "oslo" to Triple("Oslo, Norway", 60, "CET / UTC+1"),
        "copenhagen" to Triple("Copenhagen, Denmark", 60, "CET / UTC+1"),
        "lagos" to Triple("Lagos, Nigeria", 60, "WAT / UTC+1"),
        "athens" to Triple("Athens, Greece", 120, "EET / UTC+2"),
        "helsinki" to Triple("Helsinki, Finland", 120, "EET / UTC+2"),
        "cairo" to Triple("Cairo, Egypt", 120, "EET / UTC+2"),
        "johannesburg" to Triple("Johannesburg, South Africa", 120, "SAST / UTC+2"),
        "cape town" to Triple("Cape Town, South Africa", 120, "SAST / UTC+2"),
        "kyiv" to Triple("Kyiv, Ukraine", 120, "EET / UTC+2"),
        "istanbul" to Triple("Istanbul, Turkey", 180, "TRT / UTC+3"),
        "moscow" to Triple("Moscow, Russia", 180, "MSK / UTC+3"),
        "riyadh" to Triple("Riyadh, Saudi Arabia", 180, "AST / UTC+3"),
        "nairobi" to Triple("Nairobi, Kenya", 180, "EAT / UTC+3"),
        "dubai" to Triple("Dubai, UAE", 240, "GST / UTC+4"),
        "karachi" to Triple("Karachi, Pakistan", 300, "PKT / UTC+5"),
        "mumbai" to Triple("Mumbai, India", 330, "IST / UTC+5:30"),
        "delhi" to Triple("New Delhi, India", 330, "IST / UTC+5:30"),
        "bangalore" to Triple("Bengaluru, India", 330, "IST / UTC+5:30"),
        "bangkok" to Triple("Bangkok, Thailand", 420, "ICT / UTC+7"),
        "jakarta" to Triple("Jakarta, Indonesia", 420, "WIB / UTC+7"),
        "singapore" to Triple("Singapore", 480, "SGT / UTC+8"),
        "hong kong" to Triple("Hong Kong", 480, "HKT / UTC+8"),
        "beijing" to Triple("Beijing, China", 480, "CST / UTC+8"),
        "shanghai" to Triple("Shanghai, China", 480, "CST / UTC+8"),
        "taipei" to Triple("Taipei, Taiwan", 480, "CST / UTC+8"),
        "manila" to Triple("Manila, Philippines", 480, "PHT / UTC+8"),
        "perth" to Triple("Perth, Australia", 480, "AWST / UTC+8"),
        "tokyo" to Triple("Tokyo, Japan", 540, "JST / UTC+9"),
        "osaka" to Triple("Osaka, Japan", 540, "JST / UTC+9"),
        "seoul" to Triple("Seoul, South Korea", 540, "KST / UTC+9"),
        "sydney" to Triple("Sydney, Australia", 660, "AEDT / UTC+11"),
        "melbourne" to Triple("Melbourne, Australia", 660, "AEDT / UTC+11"),
        "brisbane" to Triple("Brisbane, Australia", 600, "AEST / UTC+10"),
        "auckland" to Triple("Auckland, New Zealand", 780, "NZDT / UTC+13"),
        "wellington" to Triple("Wellington, New Zealand", 780, "NZDT / UTC+13"),
        "christchurch" to Triple("Christchurch, New Zealand", 780, "NZDT / UTC+13"),
        "new zealand" to Triple("New Zealand (Auckland)", 780, "NZDT / UTC+13"),
        "fiji" to Triple("Suva, Fiji", 720, "FJT / UTC+12"),
        "honolulu" to Triple("Honolulu, USA", -600, "HST / UTC-10"),
        "los angeles" to Triple("Los Angeles, USA", -480, "PST / UTC-8"),
        "san francisco" to Triple("San Francisco, USA", -480, "PST / UTC-8"),
        "seattle" to Triple("Seattle, USA", -480, "PST / UTC-8"),
        "vancouver" to Triple("Vancouver, Canada", -480, "PST / UTC-8"),
        "denver" to Triple("Denver, USA", -420, "MST / UTC-7"),
        "chicago" to Triple("Chicago, USA", -360, "CST / UTC-6"),
        "dallas" to Triple("Dallas, USA", -360, "CST / UTC-6"),
        "mexico city" to Triple("Mexico City, Mexico", -360, "CST / UTC-6"),
        "new york" to Triple("New York, USA", -300, "EST / UTC-5"),
        "nyc" to Triple("New York, USA", -300, "EST / UTC-5"),
        "boston" to Triple("Boston, USA", -300, "EST / UTC-5"),
        "miami" to Triple("Miami, USA", -300, "EST / UTC-5"),
        "toronto" to Triple("Toronto, Canada", -300, "EST / UTC-5"),
        "sao paulo" to Triple("São Paulo, Brazil", -180, "BRT / UTC-3"),
        "buenos aires" to Triple("Buenos Aires, Argentina", -180, "ART / UTC-3")
    )

    fun evalWorldTime(raw: String): JSONObject? {
        val lower = raw.trim().lowercase(Locale.US).trimEnd('?').trim()
        if (lower in setOf("time", "current time", "what time is it")) {
            val offsetMin = java.util.TimeZone.getDefault().getOffset(System.currentTimeMillis()) / 60000
            val sign = if (offsetMin >= 0) "+" else ""
            return JSONObject().put("kind", "world_time").put("label", "Local Time")
                .put("offset_minutes", offsetMin).put("tz_label", "UTC$sign${offsetMin / 60.0}")
        }
        val city = when {
            lower.startsWith("what time is it in ") -> lower.removePrefix("what time is it in ")
            lower.startsWith("current time in ") -> lower.removePrefix("current time in ")
            lower.startsWith("time in ") -> lower.removePrefix("time in ")
            lower.startsWith("current time ") -> lower.removePrefix("current time ")
            lower.endsWith(" time") -> lower.removeSuffix(" time")
            else -> return null
        }.trim()
        val entry = WORLD_CITIES[city] ?: return null
        return JSONObject().put("kind", "world_time").put("label", entry.first)
            .put("offset_minutes", entry.second).put("tz_label", entry.third)
    }

    fun evalUtilityTool(raw: String): JSONObject? {
        val trimmed = raw.trim()
        val lower = trimmed.lowercase(Locale.US)
        fun util(tool: String, title: String, value: String, detail: String, params: JSONObject = JSONObject()) =
            JSONObject().put("kind", "utility").put("tool", tool).put("title", title)
                .put("value", value).put("detail", detail).put("params", params)

        if (lower in setOf("tip calculator", "split bill", "bill splitter", "tip calc"))
            return util("tip", "Tip & Split Calculator", "$0.00", "Interactive tip & bill splitter",
                JSONObject().put("bill", 60.0).put("tip_pct", 18.0).put("people", 2))

        if (lower in setOf("percentage calculator", "percent calculator", "percent calc"))
            return util("percent", "Percentage Calculator", "0", "Instant percentage solver")

        if (lower in setOf("word counter", "character counter", "letter counter", "word count"))
            return util("wordcount", "Word & Character Counter", "0 words", "Type or paste text below")

        if (lower in setOf("stopwatch", "online stopwatch"))
            return util("stopwatch", "Stopwatch", "00:00.0", "Live precision stopwatch")

        if (lower == "timer" || lower.startsWith("timer ") ||
            lower.startsWith("set a timer for ") || lower.startsWith("set timer for ")
        ) {
            val spec = lower.removePrefix("set a timer for ").removePrefix("set timer for ")
                .removePrefix("timer ").removePrefix("timer").trim().ifEmpty { "5m" }
            var total = 0L
            val parts = spec.split(Regex("\\s+"))
            var i = 0
            while (i < parts.size) {
                val p = parts[i]
                val numEnd = p.indexOfFirst { !it.isDigit() && it != '.' }.let { if (it < 0) p.length else it }
                val n = p.substring(0, numEnd).toLongOrNull()
                if (n != null) {
                    val unit = when {
                        numEnd < p.length -> p.substring(numEnd)
                        i + 1 < parts.size -> { i++; parts[i] }
                        else -> "m"
                    }.trimEnd('s')
                    val mult = when (unit) { "h", "hr", "hour" -> 3600L; "m", "min", "minute" -> 60L; else -> 1L }
                    total += n * mult
                }
                i++
            }
            if (total == 0L) total = 300L
            total = total.coerceAtMost(86400L)
            val h = total / 3600; val m = (total % 3600) / 60; val s = total % 60
            val label = if (h > 0) String.format(Locale.US, "%02d:%02d:%02d", h, m, s)
            else String.format(Locale.US, "%02d:%02d", m, s)
            return util("timer", "Countdown Timer", label, "$total seconds", JSONObject().put("seconds", total))
        }

        if (lower in setOf("coin flip", "flip a coin", "flip coin", "heads or tails"))
            return util("coin", "Coin Flip", if (rng.nextBoolean()) "HEADS" else "TAILS", "50 / 50 fair toss")

        if (lower == "roll dice" || lower == "roll a die" || lower == "dice roller" || lower.startsWith("roll ")) {
            val spec = if (lower.startsWith("roll ")) lower.removePrefix("roll ").trim() else "1d6"
            val (count, sides) = if (spec in setOf("dice", "a die", "die")) 1 to 6 else {
                val di = spec.indexOf('d')
                if (di < 0) return null
                val c = spec.substring(0, di).trim().let { if (it.isEmpty()) 1 else it.toIntOrNull() ?: return null }
                val s = spec.substring(di + 1).trim().toIntOrNull() ?: return null
                c.coerceIn(1, 20) to s.coerceIn(2, 1000)
            }
            val rolls = (0 until count).map { rng.nextInt(sides) + 1 }
            val sum = rolls.sum()
            val detail = if (count > 1) "${count}d$sides → [${rolls.joinToString(", ")}]" else "d$sides roll"
            return util("dice", "Dice (${count}d$sides)", sum.toString(), detail,
                JSONObject().put("count", count).put("sides", sides))
        }

        if (lower.startsWith("random ") || lower == "rng" || lower == "random number") {
            val rest = lower.removePrefix("random number between ").removePrefix("random number ")
                .removePrefix("random ").trim()
            val nums = Regex("-?\\d+").findAll(rest).mapNotNull { it.value.toLongOrNull() }.toList()
            val (lo, hi) = when {
                nums.size >= 2 -> min(nums[0], nums[1]) to max(nums[0], nums[1])
                nums.size == 1 -> 1L to max(nums[0], 1L)
                else -> 1L to 100L
            }
            val span = (hi - lo + 1).coerceAtLeast(1L)
            val v = lo + (abs(rng.nextLong()) % span)
            return util("random", "Random Number", v.toString(), "Range $lo–$hi",
                JSONObject().put("min", lo).put("max", hi))
        }

        if (lower in setOf("password generator", "generate password", "random password", "strong password")) {
            val chars = "ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789!@#$%&*-_"
            val pw = buildString { repeat(18) { append(chars[rng.nextInt(chars.length)]) } }
            return util("password", "Password Generator", pw, "18 characters · generated locally",
                JSONObject().put("length", 18))
        }

        if (lower in setOf("uuid", "generate uuid", "uuid v4", "random uuid", "guid"))
            return util("uuid", "UUID v4 Generator", UUID.randomUUID().toString(), "Generated locally — tap to copy")

        if (trimmed.startsWith("base64 encode ") || trimmed.startsWith("b64 encode ")) {
            val payload = trimmed.substringAfter("encode ")
            val enc = Base64.getEncoder().encodeToString(payload.toByteArray(StandardCharsets.UTF_8))
            return util("base64", "Base64 Encoded", enc, "Input: $payload")
        }
        if (trimmed.startsWith("base64 decode ") || trimmed.startsWith("b64 decode ")) {
            val payload = trimmed.substringAfter("decode ").trim()
            val dec = try { String(Base64.getDecoder().decode(payload), StandardCharsets.UTF_8) } catch (_: Exception) { return null }
            return util("base64", "Base64 Decoded", dec, "Input: $payload")
        }
        if (trimmed.startsWith("url encode ")) {
            val payload = trimmed.removePrefix("url encode ")
            return util("urlencode", "URL Encoded", urlEncode(payload), "Input: $payload")
        }
        return null
    }

    // -----------------------------------------------------------------------
    // Intent detectors
    // -----------------------------------------------------------------------

    private val CURRENCY_CODES = setOf(
        "USD", "EUR", "GBP", "NZD", "AUD", "CAD", "JPY", "CNY", "CHF", "SEK", "NOK", "DKK",
        "HKD", "SGD", "KRW", "INR", "BRL", "MXN", "ZAR", "TRY", "PLN", "THB", "MYR", "IDR",
        "PHP", "CZK", "HUF", "ILS", "RON", "ISK", "BGN"
    )

    private data class GeoLocation(val label: String, val city: String, val lat: Double?, val lon: Double?)
    private data class GeoCacheEntry(val insertedMs: Long, val loc: GeoLocation)
    private val geoCache = ConcurrentHashMap<String, GeoCacheEntry>()
    private val GEO_CACHE_TTL_MS = 1_800_000L

    private fun isBareWeatherQuery(raw: String): Boolean {
        val lower = raw.trim().lowercase(Locale.US).trimEnd('?').trim()
        return lower in setOf("weather", "forecast", "local weather", "weather today")
    }

    fun detectLocalIntent(raw: String): String? {
        val trimmed = raw.trim().trimEnd('?', '.', '!').trim()
        if (trimmed.isEmpty()) return null
        val lower = trimmed.lowercase(Locale.US)
        var core: String? = null
        for (phrase in listOf(
            "closest to me",
            "close to me",
            "around here",
            "in my area",
            "around me",
            "near here",
            "near me",
            "nearby"
        )) {
            val pos = lower.indexOf(phrase)
            if (pos >= 0) {
                val beforeOk = pos == 0 || !lower[pos - 1].isLetterOrDigit()
                val afterIdx = pos + phrase.length
                val afterOk = afterIdx == lower.length || !lower[afterIdx].isLetterOrDigit()
                if (beforeOk && afterOk) {
                    val combined = "${trimmed.substring(0, pos).trim()} ${trimmed.substring(afterIdx).trim()}"
                    core = combined.trim().split(Regex("\\s+")).filter { it.isNotEmpty() }.joinToString(" ")
                    break
                }
            }
        }
        if (core == null) {
            for (prefix in listOf("nearest ", "local ")) {
                if (lower.startsWith(prefix)) {
                    val rest = trimmed.substring(prefix.length).trim()
                    if (rest.isNotEmpty()) { core = rest; break }
                }
            }
        }
        var clean = core ?: return null
        while (true) {
            val low = clean.lowercase(Locale.US)
            val matched = listOf(" in", " at", " for").firstOrNull { low.endsWith(it) } ?: break
            clean = clean.dropLast(matched.length).trim()
        }
        return clean.ifEmpty { null }
    }

    fun haversineKm(lat1: Double, lon1: Double, lat2: Double, lon2: Double): Double {
        val r = 6371.0
        val dLat = Math.toRadians(lat2 - lat1)
        val dLon = Math.toRadians(lon2 - lon1)
        val a = sin(dLat / 2.0).pow(2) +
            cos(Math.toRadians(lat1)) * cos(Math.toRadians(lat2)) * sin(dLon / 2.0).pow(2)
        val c = 2.0 * kotlin.math.atan2(sqrt(a), sqrt((1.0 - a).coerceAtLeast(0.0)))
        return r * c
    }

    fun parseNominatimPlacesJson(jsonStr: String, userLat: Double?, userLon: Double?): JSONArray {
        val raw = mutableListOf<Pair<Double?, JSONObject>>()
        try {
            val arr = JSONArray(jsonStr)
            for (i in 0 until arr.length()) {
                val it = arr.optJSONObject(i) ?: continue
                val lat = it.optString("lat").toDoubleOrNull() ?: it.optDouble("lat", Double.NaN).takeIf { !it.isNaN() } ?: continue
                val lon = it.optString("lon").toDoubleOrNull() ?: it.optDouble("lon", Double.NaN).takeIf { !it.isNaN() } ?: continue
                val display = it.optString("display_name").trim()
                val name = it.optString("name").trim().ifEmpty { display.substringBefore(',').trim() }
                if (name.isEmpty()) continue
                val rawCat = it.optString("type").takeIf { s -> s.isNotEmpty() && s != "yes" }
                    ?: it.optString("category").takeIf { s -> s.isNotEmpty() }
                    ?: "place"
                val category = rawCat.replace('_', ' ')
                val addrObj = it.optJSONObject("address")
                val address = if (addrObj != null) {
                    val parts = mutableListOf<String>()
                    val house = addrObj.optString("house_number").trim()
                    val road = addrObj.optString("road").trim()
                    if (road.isNotEmpty()) parts.add(if (house.isNotEmpty()) "$house $road" else road)
                    for (k in listOf("suburb", "neighbourhood", "city_district", "city", "town", "village")) {
                        val v = addrObj.optString(k).trim()
                        if (v.isNotEmpty() && parts.none { p -> p.equals(v, true) }) {
                            parts.add(v)
                            if (parts.size >= 3) break
                        }
                    }
                    if (parts.isEmpty()) display.split(',').take(3).joinToString(", ") { s -> s.trim() }
                    else parts.joinToString(", ")
                } else {
                    display.split(',').take(3).joinToString(", ") { s -> s.trim() }
                }
                val dist = if (userLat != null && userLon != null) {
                    round(haversineKm(userLat, userLon, lat, lon) * 10.0) / 10.0
                } else null
                val latStr = String.format(Locale.US, "%.6f", lat)
                val lonStr = String.format(Locale.US, "%.6f", lon)
                val osmUrl = "https://www.openstreetmap.org/?mlat=$latStr&mlon=$lonStr#map=16/$latStr/$lonStr"
                val mapsQ = if (address.isEmpty()) name else "$name, $address"
                val mapsUrl = "https://www.google.com/maps/search/?api=1&query=${urlEncode(mapsQ)}"
                val obj = JSONObject()
                    .put("name", name)
                    .put("category", category)
                    .put("address", address)
                    .put("distance_km", dist ?: JSONObject.NULL)
                    .put("lat", lat)
                    .put("lon", lon)
                    .put("osm_url", osmUrl)
                    .put("maps_url", mapsUrl)
                raw.add(dist to obj)
            }
        } catch (_: Exception) {
            return JSONArray()
        }
        val sorted = if (userLat != null && userLon != null) raw.sortedBy { it.first ?: Double.MAX_VALUE } else raw
        return JSONArray().apply { sorted.take(5).forEach { put(it.second) } }
    }

    private fun resolveOptionalLocation(mode: String, label: String): GeoLocation? {
        val m = mode.trim().lowercase(Locale.US)
        if (m == "off" || m.isEmpty()) return null
        val cacheKey = if (m == "manual") {
            val clean = label.trim()
            if (clean.isEmpty()) return null
            "manual:${clean.lowercase(Locale.US)}"
        } else "auto"
        geoCache[cacheKey]?.let { entry ->
            if (System.currentTimeMillis() - entry.insertedMs < GEO_CACHE_TTL_MS) return entry.loc
            geoCache.remove(cacheKey)
        }
        val resolved = try {
            if (m == "auto") {
                val res = httpGet("https://get.geojs.io/v1/ip/geo.json", API_UA, 2200) ?: return null
                if (res.code != 200) return null
                val v = JSONObject(res.body)
                val city = v.optString("city").trim()
                val region = v.optString("region").trim()
                val country = v.optString("country").trim()
                val lat = v.optString("latitude").toDoubleOrNull() ?: v.optDouble("latitude", Double.NaN).takeIf { !it.isNaN() }
                val lon = v.optString("longitude").toDoubleOrNull() ?: v.optDouble("longitude", Double.NaN).takeIf { !it.isNaN() }
                val locLabel = when {
                    city.isNotEmpty() && country.isNotEmpty() -> "$city, $country"
                    city.isNotEmpty() && region.isNotEmpty() -> "$city, $region"
                    city.isNotEmpty() -> city
                    country.isNotEmpty() -> country
                    else -> return null
                }
                GeoLocation(locLabel, city.ifEmpty { country }, lat, lon)
            } else {
                val clean = label.trim()
                val cityPart = clean.substringBefore(',').trim()
                var lat: Double? = null
                var lon: Double? = null
                for (qTry in listOf(clean, cityPart).distinct()) {
                    val res = httpGet("https://geocoding-api.open-meteo.com/v1/search?name=${urlEncode(qTry)}&count=1&format=json", API_UA, 2200)
                    if (res != null && res.code == 200) {
                        val place = JSONObject(res.body).optJSONArray("results")?.optJSONObject(0)
                        if (place != null) {
                            lat = place.optDouble("latitude", Double.NaN).takeIf { !it.isNaN() }
                            lon = place.optDouble("longitude", Double.NaN).takeIf { !it.isNaN() }
                            if (lat != null && lon != null) break
                        }
                    }
                }
                GeoLocation(clean, cityPart, lat, lon)
            }
        } catch (_: Exception) {
            return null
        }
        geoCache[cacheKey] = GeoCacheEntry(System.currentTimeMillis(), resolved)
        return resolved
    }

    internal fun mapLocalOsmCategory(core: String): String? {
        return when (core.trim().lowercase(Locale.US)) {
            "coffee", "coffee shop", "coffee shops", "espresso", "latte" -> "cafe"
            "food", "dinner", "lunch", "eat", "restaurants", "restaurant near" -> "restaurant"
            "takeaway", "takeaways", "takeout" -> "fast food"
            "gas", "gas station", "petrol", "petrol station", "service station" -> "fuel"
            "groceries", "grocery", "grocery store", "supermarkets" -> "supermarket"
            "chemist", "drugstore", "pharmacies" -> "pharmacy"
            "barber", "haircut", "salon", "hair salon" -> "hairdresser"
            "doctor", "gp", "clinic", "medical center", "medical centre" -> "doctors"
            "vet", "animal hospital" -> "veterinary"
            "movies", "movie theater", "movie theatre", "theater", "theatre" -> "cinema"
            "liquor", "liquor store", "bottle shop" -> "alcohol"
            else -> null
        }
    }

    private fun fetchNearbyPlaces(core: String, geo: GeoLocation): JSONObject? {
        val mapped = mapLocalOsmCategory(core)
        val primaryTerm = mapped ?: core
        var items = JSONArray()
        if (geo.lat != null && geo.lon != null) {
            val d = 0.15
            val url = String.format(
                Locale.US,
                "https://nominatim.openstreetmap.org/search?q=%s&format=jsonv2&limit=5&addressdetails=1&viewbox=%.5f,%.5f,%.5f,%.5f&bounded=1",
                urlEncode(primaryTerm), geo.lon - d, geo.lat + d, geo.lon + d, geo.lat - d
            )
            val res = httpGet(url, API_UA, 2800)
            if (res != null && res.code == 200) {
                items = parseNominatimPlacesJson(res.body, geo.lat, geo.lon)
            }
        }
        if (items.length() == 0 && geo.city.isNotEmpty()) {
            val res = httpGet(
                "https://nominatim.openstreetmap.org/search?q=${urlEncode("$core ${geo.city}")}&format=jsonv2&limit=5&addressdetails=1",
                API_UA,
                2800
            )
            if (res != null && res.code == 200) {
                items = parseNominatimPlacesJson(res.body, geo.lat, geo.lon)
            }
        }
        if (items.length() == 0 && mapped != null && !mapped.equals(core, true) && geo.city.isNotEmpty()) {
            val res = httpGet(
                "https://nominatim.openstreetmap.org/search?q=${urlEncode("$mapped ${geo.city}")}&format=jsonv2&limit=5&addressdetails=1",
                API_UA,
                2800
            )
            if (res != null && res.code == 200) {
                items = parseNominatimPlacesJson(res.body, geo.lat, geo.lon)
            }
        }
        return if (items.length() == 0) null else JSONObject()
            .put("kind", "places")
            .put("query", core)
            .put("location", geo.label)
            .put("items", items)
    }

    private fun detectWeatherCity(raw: String, defaultCity: String): String? {
        val lower = raw.trim().lowercase(Locale.US).trimEnd('?').trim()
        if (lower in setOf("weather", "forecast", "local weather", "weather today"))
            return defaultCity.trim().ifEmpty { "Auckland" }
        for (p in listOf("weather in ", "weather for ", "forecast in ", "forecast for ", "temperature in ", "temp in ")) {
            if (lower.startsWith(p)) {
                val c = lower.removePrefix(p).trim()
                if (c.isNotEmpty() && c.length <= 60) return c
            }
        }
        val suf = when {
            lower.endsWith(" weather") -> lower.removeSuffix(" weather")
            lower.endsWith(" forecast") -> lower.removeSuffix(" forecast")
            else -> null
        }?.trim()
        if (!suf.isNullOrEmpty() && suf.split(Regex("\\s+")).size <= 3 && !suf.contains("how")) return suf
        return null
    }

    private fun normalizeCurrency(raw: String): String? = when (raw.trim().uppercase(Locale.US)) {
        "$", "DOLLAR", "DOLLARS" -> "USD"
        "€", "EURO", "EUROS" -> "EUR"
        "£", "POUND", "POUNDS" -> "GBP"
        "¥", "YEN" -> "JPY"
        else -> raw.trim().uppercase(Locale.US).takeIf { it in CURRENCY_CODES }
    }

    private fun defaultRegionCurrency(locale: UserLocale): String = when (locale.region) {
        "NZ" -> "NZD"; "AU" -> "AUD"; "GB" -> "GBP"; "CA" -> "CAD"; "JP" -> "JPY"
        "DE", "FR", "ES", "IT", "NL", "IE", "PT" -> "EUR"
        else -> "USD"
    }

    internal fun detectCurrencyQuery(raw: String, locale: UserLocale = UserLocale("en-US", "en", "US")): Triple<Double, String, String>? {
        val lower = raw.trim().lowercase(Locale.US)
        if (lower in setOf(
                "currency converter", "currency", "exchange rate", "exchange rates",
                "forex", "forex converter", "money converter", "convert currency"
            )
        ) {
            val localCode = defaultRegionCurrency(locale)
            val target = if (localCode == "USD") "EUR" else "USD"
            return Triple(1.0, localCode, target)
        }
        val sep = listOf(" to ", " in ").firstOrNull { lower.contains(it) } ?: return null
        val lhs = lower.substringBefore(sep).trim()
        val rhs = lower.substringAfter(sep).trim()
        var split = 0
        for (idx in lhs.indices) {
            val c = lhs[idx]
            if (c.isDigit() || c == '.' || c == ',') split = idx + 1 else break
        }
        val (amt, fromRaw) = if (split > 0) {
            (lhs.substring(0, split).replace(",", "").toDoubleOrNull() ?: return null) to lhs.substring(split).trim()
        } else 1.0 to lhs
        val fc = normalizeCurrency(fromRaw) ?: return null
        val tc = normalizeCurrency(rhs) ?: return null
        if (fc == tc || !amt.isFinite() || amt < 0.0) return null
        return Triple(amt, fc, tc)
    }

    private fun detectDictionaryWord(raw: String): String? {
        val lower = raw.trim().lowercase(Locale.US).trimEnd('?').trim()
        val cand = when {
            lower.startsWith("define ") -> lower.removePrefix("define ")
            lower.startsWith("definition of ") -> lower.removePrefix("definition of ")
            lower.startsWith("meaning of ") -> lower.removePrefix("meaning of ")
            lower.endsWith(" definition") -> lower.removeSuffix(" definition")
            lower.endsWith(" meaning") -> lower.removeSuffix(" meaning")
            else -> return null
        }.trim()
        return cand.takeIf { it.isNotEmpty() && !it.contains(' ') && it.length <= 40 && it.all { c -> c in 'a'..'z' || c == '-' } }
    }

    private fun hasNewsIntent(q: String): Boolean {
        val l = q.lowercase(Locale.US)
        return listOf("news", "latest", "today", "breaking", "update", "announcement", "headline", "2026", "2027").any { l.contains(it) }
    }
    private fun hasVideoIntent(q: String): Boolean {
        val l = q.lowercase(Locale.US)
        return listOf("tutorial", "video", "youtube", "review", "trailer", "gameplay", "how to", "walkthrough", "song", "music", "podcast", "guide").any { l.contains(it) }
    }
    private fun hasImageIntent(q: String): Boolean {
        val l = q.lowercase(Locale.US)
        return listOf("wallpaper", "photo", "image", "picture", "logo", "icon", "diagram", "map", "art", "drawing", "meme", "aesthetic").any { l.contains(it) }
    }
    private fun hasCodeIntent(q: String): Boolean {
        val l = q.lowercase(Locale.US)
        return listOf("rust", "python", "javascript", "typescript", "golang", "c++", "java", "kotlin", "cargo", "npm", "pip", "github", "api", "error", "exception", "regex", "sql", "docker", "kubernetes", "git ", "async", "linux", "bash", "css", "html", "react", "vue").any { l.contains(it) }
    }
    private fun isQuestionQuery(q: String): Boolean {
        val l = q.trim().lowercase(Locale.US)
        return listOf("what is", "what are", "who is", "who was", "how to", "how does", "why is", "why do", "when was", "when did", "where is").any { l.startsWith(it) }
    }

    // -----------------------------------------------------------------------
    // URL / HTML / XML helpers
    // -----------------------------------------------------------------------

    fun urlEncode(s: String): String = URLEncoder.encode(s, "UTF-8")

    fun fmtNumber(v: Double): String {
        if (!v.isFinite()) return "0"
        if (abs(v) < 1e-12) return "0"
        if (abs(v) >= 1e12 || (abs(v) > 0 && abs(v) < 1e-6)) return String.format(Locale.US, "%.6e", v)
        if (abs(v - v.roundToLong()) < 1e-9 && abs(v) < 1e15) return v.roundToLong().toString()
        val s = String.format(Locale.US, "%.10f", v).trimEnd('0').trimEnd('.')
        return if (s == "-0") "0" else s
    }

    fun normalizeDomain(raw: String): String {
        val t = raw.trim().lowercase(Locale.US).removePrefix("https://").removePrefix("http://")
        return t.substringBefore('/').substringBefore('?').substringBefore('#')
            .substringBefore(':').trimEnd('.').removePrefix("www.")
    }

    fun domainFromUrl(raw: String): String = try {
        URI(raw).host?.lowercase(Locale.US)?.removePrefix("www.") ?: ""
    } catch (_: Exception) { "" }

    fun displayBreadcrumb(raw: String): String = try {
        val u = URI(raw)
        val host = (u.host ?: "").removePrefix("www.")
        val segs = (u.path ?: "").split('/').filter { it.isNotEmpty() }.take(3)
        if (segs.isEmpty()) host else "$host › ${segs.joinToString(" › ")}"
    } catch (_: Exception) { raw }

    private val TRACKING_PARAMS = setOf(
        "fbclid", "gclid", "dclid", "msclkid", "mc_cid", "mc_eid", "ref_src", "igshid", "si"
    )

    fun stripTrackingParams(raw: String): String {
        return try {
            val u = URI(raw)
            if (u.scheme != "http" && u.scheme != "https") return raw
            val q = u.rawQuery ?: return raw
            val kept = q.split('&').filter { pair ->
                val k = pair.substringBefore('=').lowercase(Locale.US)
                !(k.startsWith("utm_") || k in TRACKING_PARAMS)
            }
            val newQ = if (kept.isEmpty()) null else kept.joinToString("&")
            URI(u.scheme, u.rawAuthority, u.rawPath, newQ, u.rawFragment).toASCIIString()
        } catch (_: Exception) { raw }
    }

    fun canonicalDedupKey(raw: String): String {
        val cleaned = stripTrackingParams(raw)
        return try {
            val u = URI(cleaned)
            val host = (u.host ?: "").lowercase(Locale.US).removePrefix("www.")
            val path = (u.rawPath ?: "").trimEnd('/').lowercase(Locale.US)
            if (!u.rawQuery.isNullOrEmpty()) "$host$path?${u.rawQuery}" else "$host$path"
        } catch (_: Exception) { cleaned.lowercase(Locale.US) }
    }

    private fun isSafeHttpUrl(u: String): Boolean {
        val t = u.trim()
        return t.startsWith("https://") || t.startsWith("http://")
    }

    fun decodeHtmlEntities(input: String): String {
        if (!input.contains('&')) return input
        val sb = StringBuilder(input.length)
        var i = 0
        val n = input.length
        while (i < n) {
            val c = input[i]
            if (c == '&') {
                val semi = input.indexOf(';', i + 1)
                if (semi in (i + 2)..(i + 12)) {
                    val ent = input.substring(i + 1, semi)
                    val rep = when {
                        ent == "amp" -> "&"; ent == "lt" -> "<"; ent == "gt" -> ">"
                        ent == "quot" -> "\""; ent == "apos" -> "'"; ent == "nbsp" -> " "
                        ent == "mdash" -> "—"; ent == "ndash" -> "–"; ent == "hellip" -> "…"
                        ent == "rsaquo" -> "›"; ent == "lsaquo" -> "‹"; ent == "middot" -> "·"
                        ent == "bull" -> "•"; ent == "copy" -> "©"; ent == "reg" -> "®"
                        ent == "rsquo" -> "’"; ent == "lsquo" -> "‘"; ent == "rdquo" -> "”"; ent == "ldquo" -> "“"
                        ent.startsWith("#x") || ent.startsWith("#X") ->
                            ent.substring(2).toIntOrNull(16)?.let { String(Character.toChars(it)) }
                        ent.startsWith("#") ->
                            ent.substring(1).toIntOrNull()?.let { String(Character.toChars(it)) }
                        else -> null
                    }
                    if (rep != null) { sb.append(rep); i = semi + 1; continue }
                }
            }
            sb.append(c); i++
        }
        return sb.toString()
    }

    fun stripHtmlTags(input: String): String {
        val cleaned = input.replace(Regex("(?is)<(script|style)[^>]*>.*?</\\1>"), " ")
            .replace(Regex("<[^>]+>"), " ")
        return decodeHtmlEntities(cleaned).replace(Regex("\\s+"), " ").trim()
    }

    private fun extractAttr(tag: String, attr: String): String? {
        val m1 = Regex("""$attr="([^"]*)"""").find(tag)
        if (m1 != null) return m1.groupValues[1]
        val m2 = Regex("""$attr='([^']*)'""").find(tag)
        return m2?.groupValues?.get(1)
    }

    private fun extractXmlTag(block: String, tag: String): String? {
        val m = Regex("""(?is)<$tag(?:\s[^>]*)?>(.*?)</$tag>""").find(block) ?: return null
        val inner = m.groupValues[1].trim()
        val unwrapped = if (inner.startsWith("<![CDATA[") && inner.endsWith("]]>"))
            inner.substring(9, inner.length - 3) else inner
        return decodeHtmlEntities(unwrapped)
    }

    fun unwrapBingUrl(href: String): String? {
        val decoded = decodeHtmlEntities(href)
        val abs = if (decoded.startsWith("//")) "https:$decoded" else decoded
        return try {
            val u = URI(abs)
            if ((u.host ?: "").endsWith("bing.com") && (u.path ?: "").startsWith("/ck/a")) {
                val q = u.rawQuery ?: return null
                for (pair in q.split('&')) {
                    if (pair.startsWith("u=")) {
                        val rawU = URLDecoder.decode(pair.substring(2), "UTF-8")
                            .removePrefix("a1").trimEnd('=')
                        val target = String(Base64.getUrlDecoder().decode(rawU), StandardCharsets.UTF_8)
                        if (isSafeHttpUrl(target)) return stripTrackingParams(target)
                    }
                }
                return null
            }
            if (isSafeHttpUrl(abs)) stripTrackingParams(abs) else null
        } catch (_: Exception) { null }
    }

    fun unwrapDdgUrl(href: String): String? {
        val decoded = decodeHtmlEntities(href)
        val abs = if (decoded.startsWith("//")) "https:$decoded" else decoded
        return try {
            val u = URI(abs)
            if ((u.host ?: "").endsWith("duckduckgo.com")) {
                val p = u.path ?: ""
                val q = u.rawQuery ?: ""
                if (p.startsWith("/y.js") || q.contains("ad_domain=")) return null
                for (pair in q.split('&')) {
                    if (pair.startsWith("uddg=")) {
                        val target = URLDecoder.decode(pair.substring(5), "UTF-8")
                        if (isSafeHttpUrl(target)) return stripTrackingParams(target)
                    }
                }
                return null
            }
            if (isSafeHttpUrl(abs)) stripTrackingParams(abs) else null
        } catch (_: Exception) { null }
    }

    private fun unwrapBingNewsUrl(href: String): String {
        val decoded = decodeHtmlEntities(href)
        return try {
            val u = URI(decoded)
            if ((u.host ?: "").endsWith("bing.com")) {
                for (pair in (u.rawQuery ?: "").split('&')) {
                    if (pair.startsWith("url=")) {
                        val t = URLDecoder.decode(pair.substring(4), "UTF-8")
                        if (isSafeHttpUrl(t)) return stripTrackingParams(t)
                    }
                }
            }
            stripTrackingParams(decoded)
        } catch (_: Exception) { stripTrackingParams(decoded) }
    }

    private fun extractFiletype(url: String): String? {
        val ext = url.substringBefore('?').substringBefore('#').substringAfterLast('.', "").lowercase(Locale.US)
        return ext.uppercase(Locale.US).takeIf { ext in setOf("pdf", "doc", "docx", "ppt", "pptx", "xls", "xlsx") }
    }

    // -----------------------------------------------------------------------
    // Pure Parsers (unit-tested offline)
    // -----------------------------------------------------------------------

    fun parseBingWebHtml(html: String): Triple<List<WebResult>, String?, List<String>> {
        val results = mutableListOf<WebResult>()
        var cursor = 0
        val marker = "<li class=\"b_algo\""
        while (true) {
            val pos = html.indexOf(marker, cursor)
            if (pos < 0) break
            val nextAlgo = html.indexOf(marker, pos + marker.length)
            val endOl = html.indexOf("</ol>", pos + marker.length)
            val end = listOf(nextAlgo, endOl).filter { it > pos }.minOrNull()
                ?: min(html.length, pos + 8000)
            val block = html.substring(pos, min(end, pos + 8000))
            cursor = end.coerceAtLeast(pos + 1)

            val h2 = Regex("(?is)<h2[^>]*>(.*?)</h2>").find(block)?.groupValues?.get(1) ?: continue
            val aMatch = Regex("(?is)<a\\s([^>]*)>(.*?)</a>").find(h2) ?: continue
            val rawHref = extractAttr(aMatch.groupValues[1], "href") ?: continue
            val url = unwrapBingUrl(rawHref) ?: continue
            val title = stripHtmlTags(aMatch.groupValues[2])
            if (title.isEmpty()) continue
            val domain = domainFromUrl(url)
            val siteName = Regex("""(?is)class="tptt"[^>]*>(.*?)</div>""").find(block)
                ?.groupValues?.get(1)?.let { stripHtmlTags(it) }?.takeIf { it.isNotEmpty() } ?: domain

            var snippet = ""
            for (m in listOf("<p class=\"b_lineclamp", "class=\"b_caption\"", "class=\"b_paractl\"")) {
                val mp = block.indexOf(m)
                if (mp >= 0) {
                    val gt = block.indexOf('>', mp)
                    if (gt > mp) {
                        val endP = block.indexOf("</p>", gt + 1).takeIf { it >= 0 }
                            ?: block.indexOf("</div>", gt + 1).takeIf { it >= 0 }
                            ?: min(block.length, gt + 600)
                        val s = stripHtmlTags(block.substring(gt + 1, endP))
                        if (s.length > snippet.length) snippet = s
                    }
                }
            }
            val date = Regex("""(?is)class="news_dt"[^>]*>(.*?)</span>""").find(block)
                ?.groupValues?.get(1)?.let { stripHtmlTags(it) }?.takeIf { it.isNotEmpty() }

            results.add(
                WebResult(
                    title = title, url = url, displayUrl = displayBreadcrumb(url),
                    siteName = siteName, domain = domain, snippet = snippet, date = date,
                    sources = mutableListOf("Bing"), filetype = extractFiletype(url)
                )
            )
        }

        val dym = Regex("""(?is)id="sp_requery".*?<a[^>]*>(.*?)</a>""").find(html)
            ?.groupValues?.get(1)?.let { stripHtmlTags(it) }?.takeIf { it.isNotEmpty() }

        val related = mutableListOf<String>()
        val rsIdx = html.indexOf("class=\"b_rs\"")
        if (rsIdx >= 0) {
            val rsSeg = html.substring(rsIdx, min(html.length, rsIdx + 12000)).substringBefore("</ul>")
            Regex("""(?is)<a[^>]*>(.*?)</a>""").findAll(rsSeg).forEach { m ->
                if (related.size < 8) {
                    val t = stripHtmlTags(m.groupValues[1])
                    if (t.length in 2..70 && related.none { it.equals(t, true) }) related.add(t)
                }
            }
        }
        return Triple(results, dym, related)
    }

    fun parseDdgHtml(html: String): List<WebResult> {
        val out = mutableListOf<WebResult>()
        val marker = "class=\"result results_links"
        var cur = 0
        while (true) {
            val pos = html.indexOf(marker, cur)
            if (pos < 0) break
            val next = html.indexOf(marker, pos + 20).takeIf { it > pos } ?: min(html.length, pos + 4500)
            val block = html.substring(pos, next)
            cur = next
            if (block.take(120).contains("result--ad") || block.contains("badge--ad")) continue
            val aPos = block.indexOf("class=\"result__a\"")
            if (aPos < 0) continue
            val tagStart = block.lastIndexOf('<', aPos).coerceAtLeast(0)
            val gt = block.indexOf('>', tagStart)
            if (gt < 0) continue
            val href = extractAttr(block.substring(tagStart, gt), "href") ?: continue
            val url = unwrapDdgUrl(href) ?: continue
            val endA = block.indexOf("</a>", gt + 1)
            if (endA < 0) continue
            val title = stripHtmlTags(block.substring(gt + 1, endA))
            if (title.isEmpty()) continue
            val snippet = Regex("""(?is)class="result__snippet"[^>]*>(.*?)(?:</a>|</div>)""").find(block)
                ?.groupValues?.get(1)?.let { stripHtmlTags(it) } ?: ""
            val dom = domainFromUrl(url)
            out.add(WebResult(title, url, displayBreadcrumb(url), dom, dom, snippet, sources = mutableListOf("DuckDuckGo"), filetype = extractFiletype(url)))
        }
        return out
    }

    fun parseDdgLiteHtml(html: String): List<WebResult> {
        val out = mutableListOf<WebResult>()
        fun findCls(s: String, start: Int, a: String, b: String): Int {
            val ia = s.indexOf(a, start); val ib = s.indexOf(b, start)
            return when {
                ia >= 0 && ib >= 0 -> min(ia, ib)
                ia >= 0 -> ia
                else -> ib
            }
        }
        var cur = 0
        while (true) {
            val pos = findCls(html, cur, "class='result-link'", "class=\"result-link\"")
            if (pos < 0) break
            val tagStart = html.lastIndexOf('<', pos).coerceAtLeast(0)
            val gt = html.indexOf('>', tagStart)
            if (gt < 0) break
            val endA = html.indexOf("</a>", gt + 1)
            if (endA < 0) break
            val afterA = endA + 4
            val nextCls = findCls(html, afterA, "class='result-link'", "class=\"result-link\"")
            val nextBoundary = if (nextCls >= 0) html.lastIndexOf('<', nextCls).coerceAtLeast(afterA) else min(html.length, afterA + 2000)
            val tail = html.substring(afterA, nextBoundary)
            cur = if (nextCls >= 0) nextBoundary else html.length
            val href = extractAttr(html.substring(tagStart, gt), "href") ?: continue
            val url = unwrapDdgUrl(href) ?: continue
            val title = stripHtmlTags(html.substring(gt + 1, endA))
            if (title.isEmpty()) continue
            val sp = findCls(tail, 0, "class='result-snippet'", "class=\"result-snippet\"")
            val snippet = if (sp >= 0) {
                val sgt = tail.indexOf('>', sp)
                val send = if (sgt >= 0) tail.indexOf("</td>", sgt + 1) else -1
                if (sgt >= 0 && send > sgt) stripHtmlTags(tail.substring(sgt + 1, send)) else ""
            } else ""
            val dom = domainFromUrl(url)
            out.add(WebResult(title, url, displayBreadcrumb(url), dom, dom, snippet, sources = mutableListOf("DuckDuckGo"), filetype = extractFiletype(url)))
        }
        return out
    }

    fun parseGoogleSuggestJson(txt: String): List<String> = try {
        val arr = JSONArray(txt)
        val suggs = arr.optJSONArray(1) ?: return emptyList()
        val out = mutableListOf<String>()
        for (i in 0 until suggs.length()) {
            if (out.size >= 10) break
            val s = suggs.optString(i).trim()
            if (s.isNotEmpty() && out.none { it.equals(s, true) }) out.add(s)
        }
        out
    } catch (_: Exception) { emptyList() }

    fun parseGoogleCseWebJson(txt: String): List<WebResult> = try {
        val items = JSONObject(txt).optJSONArray("items") ?: return emptyList()
        val out = mutableListOf<WebResult>()
        for (i in 0 until items.length()) {
            val it = items.optJSONObject(i) ?: continue
            val rawLink = it.optString("link")
            if (!isSafeHttpUrl(rawLink)) continue
            val url = stripTrackingParams(rawLink)
            val title = stripHtmlTags(it.optString("title"))
            if (title.isEmpty()) continue
            val dom = domainFromUrl(url)
            val site = it.optString("displayLink").removePrefix("www.").ifBlank { dom }
            val ft = it.optString("fileFormat").substringBefore('/').trim().uppercase(Locale.US)
                .takeIf { it.isNotEmpty() } ?: extractFiletype(url)
            out.add(WebResult(title, url, displayBreadcrumb(url), site, dom, stripHtmlTags(it.optString("snippet")), sources = mutableListOf("Google"), filetype = ft))
        }
        out
    } catch (_: Exception) { emptyList() }

    fun parseGoogleCseImagesJson(txt: String): List<ImageResult> = try {
        val items = JSONObject(txt).optJSONArray("items") ?: return emptyList()
        val out = mutableListOf<ImageResult>()
        for (i in 0 until items.length()) {
            val it = items.optJSONObject(i) ?: continue
            val img = it.optString("link")
            if (!isSafeHttpUrl(img)) continue
            val imObj = it.optJSONObject("image")
            val thumb = imObj?.optString("thumbnailLink")?.takeIf { isSafeHttpUrl(it) } ?: img
            val page = imObj?.optString("contextLink")?.takeIf { isSafeHttpUrl(it) } ?: img
            out.add(ImageResult(stripHtmlTags(it.optString("title")), img, thumb, page, domainFromUrl(page), imObj?.optInt("width", 0) ?: 0, imObj?.optInt("height", 0) ?: 0, "Google"))
        }
        out
    } catch (_: Exception) { emptyList() }

    fun parseSearxngWebJson(txt: String): List<WebResult> = try {
        val results = JSONObject(txt).optJSONArray("results") ?: return emptyList()
        val out = mutableListOf<WebResult>()
        for (i in 0 until results.length()) {
            val it = results.optJSONObject(i) ?: continue
            val rawUrl = it.optString("url")
            if (!isSafeHttpUrl(rawUrl)) continue
            val url = stripTrackingParams(rawUrl)
            val title = stripHtmlTags(it.optString("title"))
            if (title.isEmpty()) continue
            val dom = domainFromUrl(url)
            val date = it.optString("publishedDate").trim().take(10).takeIf { it.isNotEmpty() }
            out.add(WebResult(title, url, displayBreadcrumb(url), dom, dom, stripHtmlTags(it.optString("content")), date, mutableListOf("SearXNG"), filetype = extractFiletype(url)))
        }
        out
    } catch (_: Exception) { emptyList() }

    fun parseBingImagesHtml(html: String): List<ImageResult> {
        val out = mutableListOf<ImageResult>()
        val seen = mutableSetOf<String>()
        var cur = 0
        while (out.size < 36) {
            val pos = html.indexOf("class=\"iusc\"", cur)
            if (pos < 0) break
            val gt = html.indexOf('>', pos).takeIf { it > pos } ?: break
            val tag = html.substring(pos, gt)
            cur = gt + 1
            val rawM = extractAttr(tag, "m") ?: continue
            try {
                val v = JSONObject(decodeHtmlEntities(rawM))
                val murl = v.optString("murl")
                if (!isSafeHttpUrl(murl) || !seen.add(murl)) continue
                val turl = v.optString("turl").takeIf { isSafeHttpUrl(it) } ?: murl
                val purl = v.optString("purl").takeIf { isSafeHttpUrl(it) } ?: murl
                val title = stripHtmlTags(v.optString("t").ifEmpty { v.optString("desc") })
                out.add(ImageResult(title, murl, turl, purl, domainFromUrl(purl), 0, 0, "Bing"))
            } catch (_: Exception) {}
        }
        return out
    }

    private fun findMatchingBrace(s: String, start: Int): Int {
        if (start >= s.length || s[start] != '{') return -1
        var depth = 0; var inStr = false; var esc = false
        val limit = min(s.length, start + 120_000)
        for (i in start until limit) {
            val c = s[i]
            if (inStr) {
                if (esc) esc = false
                else if (c == '\\') esc = true
                else if (c == '"') inStr = false
                continue
            }
            when (c) {
                '"' -> inStr = true
                '{' -> depth++
                '}' -> { depth--; if (depth == 0) return i }
            }
        }
        return -1
    }

    fun parseYoutubeVideosHtml(html: String): List<VideoResult> {
        val out = mutableListOf<VideoResult>()
        val seen = mutableSetOf<String>()
        val needle = "\"videoRenderer\":{"
        var cur = 0
        while (out.size < 20) {
            val pos = html.indexOf(needle, cur)
            if (pos < 0) break
            val objStart = pos + "\"videoRenderer\":".length
            val end = findMatchingBrace(html, objStart)
            if (end < 0) { cur = objStart + 1; continue }
            cur = end + 1
            try {
                val v = JSONObject(html.substring(objStart, end + 1))
                val vid = v.optString("videoId")
                if (vid.length != 11 || !seen.add(vid)) continue
                val title = v.optJSONObject("title")?.optJSONArray("runs")?.optJSONObject(0)?.optString("text")
                    ?: v.optJSONObject("title")?.optString("simpleText") ?: ""
                if (title.isEmpty()) continue
                val channel = v.optJSONObject("longBylineText")?.optJSONArray("runs")?.optJSONObject(0)?.optString("text")
                    ?: v.optJSONObject("ownerText")?.optJSONArray("runs")?.optJSONObject(0)?.optString("text") ?: ""
                val duration = v.optJSONObject("lengthText")?.optString("simpleText") ?: ""
                val views = v.optJSONObject("shortViewCountText")?.optString("simpleText")
                    ?: v.optJSONObject("viewCountText")?.optString("simpleText") ?: ""
                val published = v.optJSONObject("publishedTimeText")?.optString("simpleText") ?: ""
                out.add(VideoResult(title, "https://www.youtube.com/watch?v=$vid", "https://i.ytimg.com/vi/$vid/hqdefault.jpg", channel, duration, views, published, "YouTube", vid))
            } catch (_: Exception) {}
        }
        return out
    }

    private fun extractYoutubeId(u: String): String? = try {
        val uri = URI(u)
        val host = (uri.host ?: "").lowercase(Locale.US)
        when {
            host.contains("youtube.com") -> (uri.rawQuery ?: "").split('&')
                .firstOrNull { it.startsWith("v=") }?.substring(2)?.takeIf { it.length == 11 }
            host == "youtu.be" -> (uri.path ?: "").trim('/').takeIf { it.length == 11 }
            else -> null
        }
    } catch (_: Exception) { null }

    fun parseBingVideosHtml(html: String): List<VideoResult> {
        val out = mutableListOf<VideoResult>()
        val seen = mutableSetOf<String>()
        var cur = 0
        while (out.size < 18) {
            val pos = html.indexOf("vrhm=\"", cur)
            if (pos < 0) break
            val endQ = html.indexOf('"', pos + 6)
            if (endQ < 0) break
            val raw = decodeHtmlEntities(html.substring(pos + 6, endQ))
            cur = endQ + 1
            try {
                val v = JSONObject(raw)
                val url = v.optString("pgurl").ifEmpty { v.optString("murl") }
                if (!isSafeHttpUrl(url) || !seen.add(url)) continue
                val ytId = extractYoutubeId(url)
                val thumb = if (ytId != null) "https://i.ytimg.com/vi/$ytId/hqdefault.jpg"
                else v.optString("smturl").takeIf { isSafeHttpUrl(it) } ?: ""
                val dom = domainFromUrl(url)
                val title = stripHtmlTags(v.optString("vt")).ifEmpty { dom }
                val dur = v.optString("du")
                val ch = v.optJSONObject("capt")?.optString("crtnamemore")
                    ?.removePrefix("More ")?.removeSuffix(" videos")?.trim()?.ifEmpty { dom } ?: dom
                out.add(VideoResult(title, url, thumb, ch, dur, "", "", if (ytId != null) "YouTube" else dom, ytId))
            } catch (_: Exception) {}
        }
        return out
    }

    fun parseNewsRss(xml: String, isBing: Boolean): List<NewsResult> {
        val out = mutableListOf<NewsResult>()
        var cur = 0
        while (out.size < 20) {
            val pos = xml.indexOf("<item>", cur)
            if (pos < 0) break
            val end = xml.indexOf("</item>", pos + 6)
            if (end < 0) break
            val item = xml.substring(pos + 6, end)
            cur = end + 7
            val title = extractXmlTag(item, "title")?.let { stripHtmlTags(it) }?.takeIf { it.isNotEmpty() } ?: continue
            val rawLink = extractXmlTag(item, "link") ?: continue
            val url = if (isBing) unwrapBingNewsUrl(rawLink) else stripTrackingParams(rawLink)
            if (!isSafeHttpUrl(url)) continue
            val dom = domainFromUrl(url)
            val source = (extractXmlTag(item, "News:Source") ?: extractXmlTag(item, "source"))
                ?.let { stripHtmlTags(it) }?.takeIf { it.isNotEmpty() } ?: dom
            val snippet = extractXmlTag(item, "description")?.let { stripHtmlTags(it) } ?: ""
            val published = extractXmlTag(item, "pubDate") ?: ""
            val img = extractXmlTag(item, "News:Image")?.replace("http://www.bing.com/th?", "https://www.bing.com/th?")
                ?.takeIf { isSafeHttpUrl(it) }
            out.add(NewsResult(title, url, source, published, snippet, img, dom))
        }
        return out
    }

    private fun titleTokens(s: String): Set<String> =
        s.lowercase(Locale.US).split(Regex("[^a-z0-9]+")).filter { it.length >= 3 }.toSet()

    private fun jaccard(a: Set<String>, b: Set<String>): Double {
        if (a.isEmpty() || b.isEmpty()) return 0.0
        val inter = a.count { it in b }.toDouble()
        val union = (a.size + b.size - inter)
        return if (union <= 0.0) 0.0 else inter / union
    }

    fun dedupeNews(items: List<NewsResult>): List<NewsResult> {
        val kept = mutableListOf<Pair<NewsResult, Set<String>>>()
        for (it in items) {
            val toks = titleTokens(it.title)
            val dup = kept.any { (ex, et) ->
                canonicalDedupKey(ex.url) == canonicalDedupKey(it.url) || jaccard(et, toks) >= 0.60
            }
            if (!dup) kept.add(it to toks)
        }
        return kept.map { it.first }
    }

    // -----------------------------------------------------------------------
    // Language filtering, RRF fusion, & precision spelling
    // -----------------------------------------------------------------------

    private val AUTHORITATIVE_DOMAINS = setOf(
        "rust-lang.org", "docs.rs", "crates.io", "developer.mozilla.org", "github.com",
        "stackoverflow.com", "en.wikipedia.org", "wikipedia.org", "docs.python.org",
        "docs.microsoft.com", "learn.microsoft.com", "wiki.archlinux.org", "pkg.go.dev",
        "nodejs.org", "react.dev", "vuejs.org", "kubernetes.io", "ietf.org", "w3.org",
        "reuters.com", "apnews.com", "bbc.com", "bbc.co.uk", "nature.com", "arxiv.org"
    )
    private val SPAM_FARM_DOMAINS = setOf("pinterest.com", "w3schools.com", "geeksforgeeks.org")

    private fun isNonLatinScriptChar(c: Char): Boolean {
        val cp = c.code
        return cp in 0x0400..0x04FF || cp in 0x0590..0x05FF || cp in 0x0600..0x06FF ||
            cp in 0x0900..0x097F || cp in 0x0E00..0x0E7F || cp in 0x3040..0x30FF ||
            cp in 0x3400..0x4DBF || cp in 0x4E00..0x9FFF || cp in 0xAC00..0xD7AF
    }

    fun isMismatchedWikiSubdomain(domain: String, userLang: String): Boolean {
        for (suf in listOf(".wikipedia.org", ".wiktionary.org", ".wikibooks.org", ".wikiquote.org")) {
            if (domain.endsWith(suf)) {
                val sub = domain.removeSuffix(suf)
                if (sub.isEmpty() || sub == "www" || sub == "m" || sub == "en.m") continue
                val subLang = sub.substringBefore('.')
                if (subLang.length in 2..3 && subLang.all { it in 'a'..'z' } && subLang != userLang) return true
            }
        }
        return false
    }

    fun isForeignScriptTitle(title: String, query: String, locale: UserLocale): Boolean {
        if (!locale.isLatinScriptLang() || query.any { isNonLatinScriptChar(it) }) return false
        var alpha = 0; var nonLatin = 0
        for (c in title) {
            if (c.isLetter()) {
                alpha++
                if (isNonLatinScriptChar(c)) nonLatin++
            }
        }
        return alpha >= 2 && (nonLatin * 100 / alpha) >= 30
    }

    fun fuseAndRankWeb(
        lists: List<Triple<String, Double, List<WebResult>>>,
        parsed: ParsedQuery,
        boostedDomains: List<String>,
        blockedDomains: List<String>,
        locale: UserLocale,
        wikiViews: Map<String, Long>
    ): List<WebResult> {
        val ql = parsed.core.lowercase(Locale.US)
        val isShortAcronym = ql.isNotEmpty() && !ql.contains(' ') && ql.length <= 4
        val queryNonLatin = parsed.core.any { isNonLatinScriptChar(it) }
        val qTokens = ql.split(Regex("[^a-z0-9]+")).filter { it.length >= 2 }
        val compactQ = ql.filter { it.isLetterOrDigit() }
        val boostedSet = boostedDomains.map { normalizeDomain(it) }.toSet()
        val blockedSet = blockedDomains.map { normalizeDomain(it) }.toSet()

        val merged = linkedMapOf<String, WebResult>()
        for ((provider, weight, items) in lists) {
            val denom = if (provider == "Wikipedia") 10.0 else 8.0
            items.forEachIndexed { rank, item ->
                val key = canonicalDedupKey(item.url)
                val rrf = weight / (denom + rank.toDouble())
                val ex = merged[key]
                if (ex != null) {
                    ex.score += rrf
                    if (provider !in ex.sources) ex.sources.add(provider)
                    if (item.snippet.length > ex.snippet.length) ex.snippet = item.snippet
                    if (ex.sitelinks.isEmpty() && item.sitelinks.isNotEmpty()) ex.sitelinks = item.sitelinks
                    if (ex.date == null && item.date != null) ex.date = item.date
                } else {
                    val copy = item.copy(sources = item.sources.toMutableList())
                    copy.score = rrf
                    if (provider !in copy.sources) copy.sources.add(provider)
                    merged[key] = copy
                }
            }
        }

        val isLocalQuery = detectLocalIntent(parsed.raw) != null
        val explicitWikiQuery = ql.contains("wiki") || parsed.siteFilter?.contains("wikipedia") == true
        val localDemoteDomains = setOf("wikipedia.org", "wiktionary.org", "britannica.com", "merriam-webster.com", "dictionary.com")
        val localBoostDomains = setOf("yelp.com", "tripadvisor.com", "yellow.co.nz", "zomato.com", "opentable.com", "ubereats.com", "doordash.com", "google.com")
        val regionCcTld = when (locale.region) {
            "NZ" -> ".nz"; "AU" -> ".au"; "GB" -> ".uk"; "CA" -> ".ca"
            "IE" -> ".ie"; "DE" -> ".de"; "FR" -> ".fr"; "JP" -> ".jp"
            else -> null
        }

        val mainstreamCount = merged.values.count { item ->
            !item.domain.endsWith("wikipedia.org") && item.sources.any { it != "Wikipedia" }
        }
        val hasMainstreamWeb = mainstreamCount >= 3

        val out = merged.values.filter { item ->
            val dom = item.domain
            if (blockedSet.any { it.isNotEmpty() && (dom == it || dom.endsWith(".$it")) }) return@filter false
            if (parsed.siteFilter != null) {
                val s = parsed.siteFilter
                if (!(dom == s || dom.endsWith(".$s"))) return@filter false
            } else if (!queryNonLatin && isMismatchedWikiSubdomain(dom, locale.wikiLang())) return@filter false
            if (parsed.filetypeFilter != null) {
                val p = item.url.substringBefore('?').substringBefore('#').lowercase(Locale.US)
                if (!p.endsWith(".${parsed.filetypeFilter}")) return@filter false
            }
            val hay = "${item.title} ${item.snippet} ${item.url}".lowercase(Locale.US)
            if (parsed.exclusions.any { hay.contains(it) }) return@filter false
            if (parsed.intitleTerms.any { !item.title.lowercase(Locale.US).contains(it) }) return@filter false
            if (hasMainstreamWeb && !explicitWikiQuery) {
                val isWikiOnly = dom.endsWith("wikipedia.org") && item.sources.size == 1 && item.sources[0] == "Wikipedia"
                if (isWikiOnly) {
                    val cleanT = item.title.lowercase(Locale.US)
                        .removeSuffix(" - wikipedia")
                        .removeSuffix(" | wikipedia")
                        .removeSuffix(" — wikipedia")
                        .trim()
                    val views = wikiViews[canonicalDedupKey(item.url)] ?: 0L
                    if (cleanT != ql && views < 50_000L) return@filter false
                }
            }
            true
        }

        for (item in out) {
            val webSources = item.sources.count { it != "Wikipedia" }
            if (webSources >= 2) item.score += 0.35 * (webSources - 1)
            val tl = item.title.lowercase(Locale.US)
            val sl = item.snippet.lowercase(Locale.US)
            val dom = item.domain
            val foreignScript = isForeignScriptTitle(item.title, parsed.core, locale)
            for (phrase in parsed.exactPhrases) {
                val pl = phrase.lowercase(Locale.US)
                if (tl.contains(pl)) item.score += 0.40 else if (sl.contains(pl)) item.score += 0.20
            }
            val cleanTitle = tl
                .removeSuffix(" - wikipedia")
                .removeSuffix(" | wikipedia")
                .removeSuffix(" — wikipedia")
                .trim()
            if (ql.isNotEmpty()) {
                if (cleanTitle == ql) item.score += 0.26
                else if (tl.contains(ql)) item.score += if (isShortAcronym) 0.08 else 0.32
                else if (sl.contains(ql)) item.score += 0.12
            }
            if (qTokens.isNotEmpty()) {
                val matched = qTokens.count { tl.contains(it) || sl.contains(it) || dom.contains(it) }
                item.score += (matched.toDouble() / qTokens.size) * 0.25
            }
            val views = wikiViews[canonicalDedupKey(item.url)] ?: 0L
            if (views > 0L) {
                item.score += (((log10(views.toDouble() + 1.0) - 3.0).coerceAtLeast(0.0)) * 0.09).coerceAtMost(0.22)
            }
            val domLabel = dom.substringBefore('.')
            if (compactQ.length >= 3 && (domLabel == compactQ || dom.replace(".", "") == compactQ)) item.score += 0.65
            val isWikiOnly = dom.endsWith("wikipedia.org") && item.sources.size == 1 && item.sources[0] == "Wikipedia"
            if (hasMainstreamWeb && !explicitWikiQuery && isWikiOnly) {
                item.score -= 0.22
            }
            val allowAuth = !foreignScript && !(hasMainstreamWeb && !explicitWikiQuery && isWikiOnly) &&
                (!isWikiOnly || cleanTitle == ql || views >= 25_000L)
            if (allowAuth && AUTHORITATIVE_DOMAINS.any { dom == it || dom.endsWith(".$it") }) item.score += 0.14
            if (isLocalQuery) {
                if (localDemoteDomains.any { dom == it || dom.endsWith(".$it") }) item.score -= 1.50
                if (regionCcTld != null && dom.endsWith(regionCcTld)) item.score += 0.20
                if (localBoostDomains.any { dom == it || dom.endsWith(".$it") }) item.score += 0.15
            }
            if (dom in SPAM_FARM_DOMAINS) item.score -= 0.18
            if (foreignScript) item.score -= 1.50
            if (boostedSet.any { it.isNotEmpty() && (dom == it || dom.endsWith(".$it")) }) {
                item.score += 0.55; item.boosted = true
            }
        }

        val sorted = out.sortedByDescending { it.score }
        if (parsed.siteFilter == null) {
            val counts = mutableMapOf<String, Int>()
            val primary = mutableListOf<WebResult>()
            val overflow = mutableListOf<WebResult>()
            for (it in sorted) {
                val cap = if (hasMainstreamWeb && !explicitWikiQuery && it.domain.endsWith("wikipedia.org")) 1 else 2
                val c = counts[it.domain] ?: 0
                if (c < cap) { counts[it.domain] = c + 1; primary.add(it) } else overflow.add(it)
            }
            return (primary + overflow).take(18)
        }
        return sorted.take(18)
    }

    fun damerauLevenshtein(a: String, b: String): Int {
        val n = a.length; val m = b.length
        if (n == 0) return m; if (m == 0) return n
        val dp = Array(n + 1) { IntArray(m + 1) }
        for (i in 0..n) dp[i][0] = i
        for (j in 0..m) dp[0][j] = j
        for (i in 1..n) {
            for (j in 1..m) {
                val cost = if (a[i - 1] == b[j - 1]) 0 else 1
                var best = min(min(dp[i - 1][j] + 1, dp[i][j - 1] + 1), dp[i - 1][j - 1] + cost)
                if (i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1])
                    best = min(best, dp[i - 2][j - 2] + cost)
                dp[i][j] = best
            }
        }
        return dp[n][m]
    }

    private fun isShortAcronymSwap(a: String, b: String): Boolean =
        !a.contains(' ') && !b.contains(' ') && a.length <= 4 && b.length <= 4

    fun selectDidYouMean(
        query: String,
        bingDym: String?,
        wikiDym: String?,
        googleSuggest: List<String>,
        webResults: List<WebResult>,
        wikiItems: List<WebResult>
    ): String? {
        val qTrim = query.trim()
        val ql = qTrim.lowercase(Locale.US)
        if (ql.isEmpty()) return null
        val qTokens = ql.split(Regex("[^a-z0-9]+")).filter { it.isNotEmpty() }
        if (qTokens.isEmpty()) return null

        val qPrefix = "$ql "
        val gsExact = googleSuggest.any { it.trim().equals(ql, true) }
        val gsPrefixCount = googleSuggest.count { it.trim().lowercase(Locale.US).startsWith(qPrefix) }
        if (gsExact || gsPrefixCount >= 2) return null

        if (wikiItems.take(3).any { it.title.substringBefore(" (").trim().equals(ql, true) }) return null

        val matchedWeb = webResults.take(6).count { r ->
            val words = "${r.title} ${r.domain} ${r.snippet}".lowercase(Locale.US).split(Regex("[^a-z0-9]+")).toSet()
            qTokens.all { it in words }
        }
        if (bingDym == null && matchedWeb >= 3) return null

        if (bingDym != null) {
            val b = bingDym.trim()
            if (b.isNotEmpty() && !b.equals(qTrim, true) && !(isShortAcronymSwap(ql, b.lowercase(Locale.US)) && matchedWeb >= 2))
                return b
        }

        if (!gsExact && gsPrefixCount == 0 && googleSuggest.isNotEmpty()) {
            val cand = googleSuggest.first().trim()
            val cl = cand.lowercase(Locale.US)
            val cWords = cl.split(Regex("[^a-z0-9]+")).count { it.isNotEmpty() }
            val dist = damerauLevenshtein(ql, cl)
            val maxDist = if (ql.length <= 4) 1 else (ql.length / 3).coerceIn(1, 4)
            if (cand.isNotEmpty() && cl != ql && !cl.startsWith(ql) && !isShortAcronymSwap(ql, cl) &&
                abs(cWords - qTokens.size) <= 1 && dist in 1..maxDist
            ) return cand
        }

        if (wikiDym != null) {
            val cand = wikiDym.trim()
            val cl = cand.lowercase(Locale.US)
            if (cand.isNotEmpty() && cl != ql && ql.length >= 5 && matchedWeb < 2 &&
                !isShortAcronymSwap(ql, cl) && (cl.replace(" ", "") != ql.replace(" ", "") || matchedWeb == 0)
            ) {
                val gsAgrees = googleSuggest.any { it.trim().equals(cand, true) }
                if (gsAgrees || (damerauLevenshtein(ql, cl) <= 2 && matchedWeb == 0)) return cand
            }
        }
        return null
    }

    internal fun mergeKnowledgePanel(
        ddg: KnowledgePanel?,
        wiki: KnowledgePanel?,
        topWikiViews: Long,
        ddgViews: Long
    ): KnowledgePanel? = when {
        ddg != null && wiki != null -> {
            val same = ddg.title.equals(wiki.title, true) ||
                (ddg.wikiUrl != null && wiki.wikiUrl != null &&
                    canonicalDedupKey(ddg.wikiUrl) == canonicalDedupKey(wiki.wikiUrl))
            if (!same && topWikiViews > ddgViews * 2L) wiki
            else ddg.copy(
                description = if (ddg.description.length < wiki.description.length && wiki.description.length >= 60) wiki.description else ddg.description,
                imageUrl = ddg.imageUrl ?: wiki.imageUrl,
                wikiUrl = ddg.wikiUrl ?: wiki.wikiUrl,
                subtitle = if (ddg.subtitle.isEmpty() || ddg.subtitle == "Wikipedia") wiki.subtitle else ddg.subtitle
            )
        }
        ddg != null -> ddg
        else -> wiki
    }

    private val GRID_PAGES = listOf(
        "Grid Arcade — Pac-Man, Invaders & Chess" to "grid://arcade",
        "Play Pac-Man Championship Edition DX+" to "grid://arcade?play=1&game=pacman",
        "Play Neon Invaders" to "grid://arcade?play=1&game=invaders",
        "Play Grid Chess" to "grid://arcade?play=1&game=chess",
        "Grid Settings & AdBlock" to "grid://settings",
        "Grid Bookmarks" to "grid://bookmarks",
        "Grid History" to "grid://history",
        "Grid Downloads" to "grid://downloads"
    )

    private fun searchLocalGrid(query: String, bookmarks: List<LocalItem>, history: List<LocalItem>): List<LocalResult> {
        val ql = query.trim().lowercase(Locale.US)
        if (ql.length < 2) return emptyList()
        val tokens = ql.split(Regex("\\s+")).filter { it.length >= 2 }
        val scored = mutableListOf<LocalResult>()
        val seen = mutableSetOf<String>()
        fun eval(title: String, url: String, kind: String, base: Double): LocalResult? {
            val tl = title.lowercase(Locale.US); val ul = url.lowercase(Locale.US)
            var s = when {
                tl.contains(ql) || ul.contains(ql) -> base + 2.0
                tokens.isNotEmpty() && tokens.all { tl.contains(it) || ul.contains(it) } -> base + 1.0
                else -> return null
            }
            if (tl.startsWith(ql)) s += 0.8
            return LocalResult(title, url, displayBreadcrumb(url), kind, s)
        }
        GRID_PAGES.forEach { (t, u) -> eval(t, u, "grid", 1.2)?.let { if (seen.add(canonicalDedupKey(it.url))) scored.add(it) } }
        bookmarks.forEach { eval(it.title, it.url, "bookmark", 1.5)?.let { h -> if (seen.add(canonicalDedupKey(h.url))) scored.add(h) } }
        history.take(150).forEach {
            if (!it.url.startsWith("grid://")) eval(it.title, it.url, "history", 0.8)?.let { h -> if (seen.add(canonicalDedupKey(h.url))) scored.add(h) }
        }
        return scored.sortedByDescending { it.score }.take(6)
    }

    // -----------------------------------------------------------------------
    // HTTP client helper
    // -----------------------------------------------------------------------

    private data class HttpRes(val code: Int, val body: String)

    private fun httpGet(
        url: String,
        ua: String = API_UA,
        timeoutMs: Int = 3400,
        headers: Map<String, String> = emptyMap()
    ): HttpRes? {
        var conn: HttpURLConnection? = null
        return try {
            conn = (URL(url).openConnection() as HttpURLConnection).apply {
                instanceFollowRedirects = true
                connectTimeout = timeoutMs
                readTimeout = timeoutMs
                requestMethod = "GET"
                setRequestProperty("User-Agent", ua)
                setRequestProperty("Accept-Encoding", "gzip")
                headers.forEach { (k, v) -> setRequestProperty(k, v) }
            }
            val code = conn.responseCode
            val stream = if (code in 200..299) conn.inputStream else (conn.errorStream ?: return HttpRes(code, ""))
            val wrapped = if (conn.contentEncoding?.equals("gzip", true) == true) GZIPInputStream(stream) else stream
            val body = BufferedReader(InputStreamReader(wrapped, StandardCharsets.UTF_8)).use { it.readText() }
            HttpRes(code, body)
        } catch (_: Exception) {
            null
        } finally {
            conn?.disconnect()
        }
    }

    private fun <T> asyncTask(block: () -> T): CompletableFuture<T> =
        CompletableFuture.supplyAsync({ block() }, ioExecutor)

    // -----------------------------------------------------------------------
    // Upstream fetchers
    // -----------------------------------------------------------------------

    private data class BingWebRes(val items: List<WebResult>, val dym: String?, val related: List<String>, val status: ProviderStatus)

    private fun fetchBingWeb(q: String, timeframe: String, safesearch: String, page: Int, locale: UserLocale): BingWebRes {
        val name = "Bing"
        if (!isProviderAvailable(name)) return BingWebRes(emptyList(), null, emptyList(), ProviderStatus(name, false, 0, 0))
        val t0 = System.currentTimeMillis()
        val first = ((page - 1).coerceAtLeast(0) * 10) + 1
        val adlt = when (safesearch.lowercase(Locale.US)) { "strict" -> "strict"; "off" -> "off"; else -> "moderate" }
        val tf = when (timeframe) { "day" -> "&filters=ex1%3a%22ez1%22"; "week" -> "&filters=ex1%3a%22ez2%22"; "month" -> "&filters=ex1%3a%22ez3%22"; else -> "" }
        val url = "https://www.bing.com/search?q=${urlEncode(q)}&${locale.bingMktParams()}&first=$first&adlt=$adlt$tf"
        val res = httpGet(
            url, STD_UA, 5000,
            mapOf(
                "Accept" to "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
                "Accept-Language" to locale.acceptLanguage()
            )
        )
        val ms = System.currentTimeMillis() - t0
        if (res == null || res.code !in 200..299) { recordFail(name); return BingWebRes(emptyList(), null, emptyList(), ProviderStatus(name, false, 0, ms)) }
        val (items, dym, rel) = parseBingWebHtml(res.body)
        if (items.isNotEmpty()) recordOk(name) else recordFail(name)
        return BingWebRes(items, dym, rel, ProviderStatus(name, items.isNotEmpty(), items.size, ms))
    }

    private fun fetchDdgWeb(q: String, timeframe: String, safesearch: String, locale: UserLocale): Pair<List<WebResult>, ProviderStatus> {
        val name = "DuckDuckGo"
        if (!isProviderAvailable(name)) return emptyList<WebResult>() to ProviderStatus(name, false, 0, 0)
        val t0 = System.currentTimeMillis()
        val kp = when (safesearch.lowercase(Locale.US)) { "strict" -> "1"; "off" -> "-2"; else -> "-1" }
        val df = when (timeframe) { "day" -> "&df=d"; "week" -> "&df=w"; "month" -> "&df=m"; "year" -> "&df=y"; else -> "" }
        val url = "https://html.duckduckgo.com/html/?q=${urlEncode(q)}&kp=$kp&kl=${locale.ddgKl()}$df"
        val hdrs = mapOf(
            "Accept" to "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
            "Accept-Language" to locale.acceptLanguage(),
            "Referer" to "https://html.duckduckgo.com/"
        )
        val res = httpGet(url, STD_UA, 3400, hdrs)
        var items: List<WebResult> = emptyList()
        if (res == null) { recordFail(name); return emptyList<WebResult>() to ProviderStatus(name, false, 0, System.currentTimeMillis() - t0) }
        if (res.code == 202 || res.code == 429) {
            recordCooldown(name); return emptyList<WebResult>() to ProviderStatus(name, false, 0, System.currentTimeMillis() - t0)
        }
        if (res.code != 200) { recordFail(name); return emptyList<WebResult>() to ProviderStatus(name, false, 0, System.currentTimeMillis() - t0) }
        if (res.body.contains("anomaly-modal") || res.body.contains("challenge-form")) {
            recordCooldown(name); return emptyList<WebResult>() to ProviderStatus(name, false, 0, System.currentTimeMillis() - t0)
        }
        items = parseDdgHtml(res.body)
        if (items.isEmpty()) {
            val lres = httpGet("https://lite.duckduckgo.com/lite/?q=${urlEncode(q)}", STD_UA, 3000,
                mapOf("Accept" to "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
                    "Accept-Language" to locale.acceptLanguage(), "Referer" to "https://lite.duckduckgo.com/"))
            if (lres != null) {
                if (lres.code == 202 || lres.code == 429 || lres.body.contains("anomaly-modal") || lres.body.contains("challenge-form")) {
                    recordCooldown(name); return emptyList<WebResult>() to ProviderStatus(name, false, 0, System.currentTimeMillis() - t0)
                }
                if (lres.code == 200) items = parseDdgLiteHtml(lres.body)
            }
        }
        val ms = System.currentTimeMillis() - t0
        if (items.isNotEmpty()) recordOk(name) else recordFail(name)
        return items to ProviderStatus(name, items.isNotEmpty(), items.size, ms)
    }

    private fun fetchGoogleSuggest(q: String, locale: UserLocale, timeoutMs: Int): List<String> {
        val url = "https://suggestqueries.google.com/complete/search?client=firefox&hl=${urlEncode(locale.lang)}&q=${urlEncode(q)}"
        val res = httpGet(url, API_UA, timeoutMs) ?: return emptyList()
        return if (res.code == 200) parseGoogleSuggestJson(res.body) else emptyList()
    }

    private fun fetchGoogleCseWeb(q: String, apiKey: String, cx: String, timeframe: String, safesearch: String, page: Int, locale: UserLocale): Pair<List<WebResult>, ProviderStatus> {
        val name = "Google"
        if (apiKey.isEmpty() || cx.isEmpty() || !isProviderAvailable(name)) return emptyList<WebResult>() to ProviderStatus(name, false, 0, 0)
        val t0 = System.currentTimeMillis()
        val start = ((page - 1).coerceAtLeast(0) * 10) + 1
        val gl = locale.region?.let { "&gl=${it.lowercase(Locale.US)}" } ?: ""
        val safe = when (safesearch.lowercase(Locale.US)) { "strict" -> "&safe=active"; "off" -> "&safe=off"; else -> "" }
        val dr = when (timeframe) { "day" -> "&dateRestrict=d1"; "week" -> "&dateRestrict=w1"; "month" -> "&dateRestrict=m1"; "year" -> "&dateRestrict=y1"; else -> "" }
        val url = "https://www.googleapis.com/customsearch/v1?key=${urlEncode(apiKey)}&cx=${urlEncode(cx)}&q=${urlEncode(q)}&hl=${urlEncode(locale.lang)}$gl&num=10&start=$start$safe$dr"
        val res = httpGet(url, API_UA, 3400)
        val ms = System.currentTimeMillis() - t0
        if (res == null) { recordFail(name); return emptyList<WebResult>() to ProviderStatus(name, false, 0, ms) }
        if (res.code == 429) { recordCooldown(name); return emptyList<WebResult>() to ProviderStatus(name, false, 0, ms) }
        if (res.code != 200) { recordFail(name); return emptyList<WebResult>() to ProviderStatus(name, false, 0, ms) }
        val items = parseGoogleCseWebJson(res.body)
        if (items.isNotEmpty()) recordOk(name) else recordFail(name)
        return items to ProviderStatus(name, items.isNotEmpty(), items.size, ms)
    }

    private fun fetchGoogleCseImages(q: String, apiKey: String, cx: String, safesearch: String, page: Int, locale: UserLocale): Pair<List<ImageResult>, ProviderStatus> {
        val name = "Google Images"
        if (apiKey.isEmpty() || cx.isEmpty() || !isProviderAvailable("Google")) return emptyList<ImageResult>() to ProviderStatus(name, false, 0, 0)
        val t0 = System.currentTimeMillis()
        val start = ((page - 1).coerceAtLeast(0) * 10) + 1
        val safe = when (safesearch.lowercase(Locale.US)) { "strict" -> "&safe=active"; "off" -> "&safe=off"; else -> "" }
        val url = "https://www.googleapis.com/customsearch/v1?key=${urlEncode(apiKey)}&cx=${urlEncode(cx)}&q=${urlEncode(q)}&hl=${urlEncode(locale.lang)}&searchType=image&num=10&start=$start$safe"
        val res = httpGet(url, API_UA, 3400)
        val ms = System.currentTimeMillis() - t0
        if (res == null || res.code != 200) return emptyList<ImageResult>() to ProviderStatus(name, false, 0, ms)
        val items = parseGoogleCseImagesJson(res.body)
        return items to ProviderStatus(name, items.isNotEmpty(), items.size, ms)
    }

    private fun fetchSearxngWeb(baseUrl: String, q: String, timeframe: String, safesearch: String, page: Int, locale: UserLocale): Pair<List<WebResult>, ProviderStatus> {
        val name = "SearXNG"
        if (!isSafeHttpUrl(baseUrl) || !isProviderAvailable(name)) return emptyList<WebResult>() to ProviderStatus(name, false, 0, 0)
        val t0 = System.currentTimeMillis()
        val base = baseUrl.trim().trimEnd('/')
        val ss = when (safesearch.lowercase(Locale.US)) { "strict" -> "2"; "off" -> "0"; else -> "1" }
        val tr = if (timeframe in setOf("day", "week", "month", "year")) "&time_range=$timeframe" else ""
        val url = "$base/search?q=${urlEncode(q)}&format=json&pageno=$page&safesearch=$ss&language=${urlEncode(locale.tag)}$tr"
        val res = httpGet(url, API_UA, 3400)
        val ms = System.currentTimeMillis() - t0
        if (res == null) { recordFail(name); return emptyList<WebResult>() to ProviderStatus(name, false, 0, ms) }
        if (res.code == 429) { recordCooldown(name); return emptyList<WebResult>() to ProviderStatus(name, false, 0, ms) }
        if (res.code != 200) { recordFail(name); return emptyList<WebResult>() to ProviderStatus(name, false, 0, ms) }
        val items = parseSearxngWebJson(res.body)
        if (items.isNotEmpty()) recordOk(name) else recordFail(name)
        return items to ProviderStatus(name, items.isNotEmpty(), items.size, ms)
    }

    private data class WikiRes(val items: List<WebResult>, val dym: String?, val viewsByUrl: Map<String, Long>, val status: ProviderStatus)

    private fun fetchWikipediaSearch(q: String, locale: UserLocale): WikiRes {
        val name = "Wikipedia"
        if (!isProviderAvailable(name)) return WikiRes(emptyList(), null, emptyMap(), ProviderStatus(name, false, 0, 0))
        val t0 = System.currentTimeMillis()
        val lang = locale.wikiLang()
        val url = "https://$lang.wikipedia.org/w/api.php?action=query&list=search&srsearch=${urlEncode(q)}&format=json&srlimit=6"
        val res = httpGet(url, API_UA, 3200)
        if (res == null || res.code !in 200..299) {
            recordFail(name); return WikiRes(emptyList(), null, emptyMap(), ProviderStatus(name, false, 0, System.currentTimeMillis() - t0))
        }
        return try {
            val v = JSONObject(res.body)
            recordOk(name)
            val dym = v.optJSONObject("query")?.optJSONObject("searchinfo")?.optString("suggestion")?.takeIf { it.isNotEmpty() }
            val arr = v.optJSONObject("query")?.optJSONArray("search") ?: JSONArray()
            val raw = mutableListOf<Pair<Int, WebResult>>()
            val titles = mutableListOf<String>()
            val dom = "$lang.wikipedia.org"
            for (i in 0 until arr.length()) {
                val e = arr.optJSONObject(i) ?: continue
                val title = e.optString("title")
                if (title.isEmpty()) continue
                val slug = urlEncode(title.replace(' ', '_'))
                val wUrl = "https://$dom/wiki/$slug"
                titles.add(title)
                raw.add(i to WebResult(title, wUrl, displayBreadcrumb(wUrl), "Wikipedia", dom, stripHtmlTags(e.optString("snippet")), sources = mutableListOf("Wikipedia")))
            }
            val viewsByTitle = mutableMapOf<String, Long>()
            val disambigs = mutableSetOf<String>()
            if (titles.isNotEmpty()) {
                val pvUrl = "https://$lang.wikipedia.org/w/api.php?action=query&titles=${urlEncode(titles.joinToString("|"))}&prop=pageviews|pageprops&pvipdays=14&format=json"
                val pvRes = httpGet(pvUrl, API_UA, 1800)
                if (pvRes != null && pvRes.code == 200) {
                    val pages = JSONObject(pvRes.body).optJSONObject("query")?.optJSONObject("pages")
                    pages?.keys()?.forEach { pid ->
                        val pg = pages.optJSONObject(pid) ?: return@forEach
                        val t = pg.optString("title")
                        if (t.isEmpty()) return@forEach
                        // Key on exact MediaWiki title so all-caps disambiguation pages (e.g. "GOLD")
                        // never drop or overwrite the real primary article ("Gold").
                        if (pg.optJSONObject("pageprops")?.has("disambiguation") == true) {
                            disambigs.add(t); return@forEach
                        }
                        var sum = 0L
                        val pvObj = pg.optJSONObject("pageviews")
                        pvObj?.keys()?.forEach { dk -> sum += pvObj.optLong(dk, 0L) }
                        viewsByTitle[t] = sum
                    }
                }
            }
            val viewsByUrl = mutableMapOf<String, Long>()
            val ranked = mutableListOf<Pair<Double, WebResult>>()
            for ((idx, item) in raw) {
                if (item.title in disambigs) continue
                val views = viewsByTitle[item.title] ?: 0L
                viewsByUrl[canonicalDedupKey(item.url)] = views
                val score = (1.0 / (1.0 + idx * 0.25)) + log10(views + 10.0) * 0.85
                ranked.add(score to item)
            }
            val items = ranked.sortedByDescending { it.first }.map { it.second }.take(4)
            WikiRes(items, dym, viewsByUrl, ProviderStatus(name, true, items.size, System.currentTimeMillis() - t0))
        } catch (_: Exception) {
            recordFail(name); WikiRes(emptyList(), null, emptyMap(), ProviderStatus(name, false, 0, System.currentTimeMillis() - t0))
        }
    }

    private fun fetchDdgInstantAnswer(q: String): KnowledgePanel? {
        return try {
        val res = httpGet("https://api.duckduckgo.com/?q=${urlEncode(q)}&format=json&no_html=1&skip_disambig=1", API_UA, 2400)
        if (res == null || res.code != 200) return null
        val v = JSONObject(res.body)
        val heading = v.optString("Heading").trim()
        val absText = v.optString("AbstractText").trim()
        if (heading.isEmpty() || absText.isEmpty()) return null
        val img = v.optString("Image").takeIf { it.isNotEmpty() }
            ?.let { if (it.startsWith("/")) "https://duckduckgo.com$it" else it }?.takeIf { isSafeHttpUrl(it) }
        val wikiUrl = v.optString("AbstractURL").takeIf { isSafeHttpUrl(it) }
        var officialUrl: String? = null
        val facts = mutableListOf<Pair<String, String>>()
        val content = v.optJSONObject("Infobox")?.optJSONArray("content")
        if (content != null) {
            for (i in 0 until content.length()) {
                val row = content.optJSONObject(i) ?: continue
                val lbl = row.optString("label").trim(); val valS = row.optString("value").trim()
                if (lbl.isEmpty() || valS.isEmpty()) continue
                if (lbl.equals("Website", true) && officialUrl == null) {
                    val cand = if (valS.startsWith("http")) valS else "https://$valS"
                    if (isSafeHttpUrl(cand)) officialUrl = cand
                }
                if (facts.size < 7) facts.add(lbl to valS)
            }
        }
        val related = mutableListOf<String>()
        val relArr = v.optJSONArray("RelatedTopics")
        if (relArr != null) {
            for (i in 0 until relArr.length()) {
                if (related.size >= 6) break
                val txt = relArr.optJSONObject(i)?.optString("Text")?.substringBefore(" - ")?.trim() ?: continue
                if (txt.length in 2..45) related.add(txt)
            }
        }
        KnowledgePanel(heading, v.optString("AbstractSource"), absText, img, wikiUrl, officialUrl, facts, related)
        } catch (_: Exception) { null }
    }

    private fun fetchWikipediaSummary(title: String, locale: UserLocale): KnowledgePanel? {
        return try {
        val lang = locale.wikiLang()
        val slug = urlEncode(title.replace(' ', '_'))
        val res = httpGet("https://$lang.wikipedia.org/api/rest_v1/page/summary/$slug", API_UA, 2400)
        if (res == null || res.code != 200) return null
        val v = JSONObject(res.body)
        if (v.optString("type") == "disambiguation") return null
        val extract = v.optString("extract").trim()
        if (extract.isEmpty()) return null
        val img = v.optJSONObject("thumbnail")?.optString("source")?.takeIf { isSafeHttpUrl(it) }
        val wUrl = v.optJSONObject("content_urls")?.optJSONObject("desktop")?.optString("page")?.takeIf { isSafeHttpUrl(it) }
        KnowledgePanel(v.optString("title", title), v.optString("description", "Wikipedia"), extract, img, wUrl, null)
        } catch (_: Exception) { null }
    }

    private fun wmoDesc(code: Int): Pair<String, String> = when (code) {
        0 -> "Clear sky" to "sun"; 1 -> "Mainly clear" to "sun"; 2 -> "Partly cloudy" to "partly"
        3 -> "Overcast" to "cloud"; 45, 48 -> "Fog" to "fog"
        51, 53, 55, 61, 63, 65, 80, 81, 82 -> "Rain" to "rain"
        56, 57, 66, 67 -> "Sleet" to "sleet"; 71, 73, 75, 77, 85, 86 -> "Snow" to "snow"
        95, 96, 99 -> "Thunderstorm" to "storm"; else -> "Fair" to "cloud"
    }

    private fun fetchWeather(city: String): JSONObject? {
        return try {
        val geo = httpGet("https://geocoding-api.open-meteo.com/v1/search?name=${urlEncode(city)}&count=1&format=json", API_UA, 2600) ?: return null
        val place = JSONObject(geo.body).optJSONArray("results")?.optJSONObject(0) ?: return null
        val lat = place.getDouble("latitude"); val lon = place.getDouble("longitude")
        val name = place.optString("name", city); val country = place.optString("country")
        val fc = httpGet("https://api.open-meteo.com/v1/forecast?latitude=$lat&longitude=$lon&current=temperature_2m,relative_humidity_2m,apparent_temperature,weather_code,wind_speed_10m&daily=weather_code,temperature_2m_max,temperature_2m_min&timezone=auto&forecast_days=5", API_UA, 2600) ?: return null
        val fv = JSONObject(fc.body)
        val cur = fv.optJSONObject("current") ?: return null
        val code = cur.optInt("weather_code", 0)
        val (cond, icon) = wmoDesc(code)
        val forecast = JSONArray()
        val daily = fv.optJSONObject("daily")
        val dates = daily?.optJSONArray("time")
        if (dates != null) {
            val codes = daily.optJSONArray("weather_code"); val maxs = daily.optJSONArray("temperature_2m_max"); val mins = daily.optJSONArray("temperature_2m_min")
            for (i in 0 until min(dates.length(), 5)) {
                val dc = codes?.optInt(i, 0) ?: 0
                val (dCond, dIcon) = wmoDesc(dc)
                forecast.put(JSONObject().put("date", dates.optString(i)).put("code", dc).put("condition", dCond).put("icon", dIcon)
                    .put("temp_max_c", maxs?.optDouble(i, 0.0) ?: 0.0).put("temp_min_c", mins?.optDouble(i, 0.0) ?: 0.0))
            }
        }
        JSONObject().put("kind", "weather").put("city", name).put("country", country)
            .put("temp_c", cur.optDouble("temperature_2m", 0.0)).put("feels_like_c", cur.optDouble("apparent_temperature", 0.0))
            .put("humidity", cur.optDouble("relative_humidity_2m", 0.0)).put("wind_kmh", cur.optDouble("wind_speed_10m", 0.0))
            .put("code", code).put("condition", cond).put("icon", icon).put("forecast", forecast)
        } catch (_: Exception) { null }
    }

    private fun fetchCurrency(amount: Double, fromCode: String, toCode: String): JSONObject? {
        return try {
        val cached = fxCache[fromCode]?.takeIf { System.currentTimeMillis() - it.insertedMs < FX_CACHE_TTL_MS }
        val (date, rates) = if (cached != null) cached.date to cached.rates else {
            val res = httpGet("https://api.frankfurter.app/latest?from=$fromCode", API_UA, 2600) ?: return null
            val v = JSONObject(res.body)
            val d = v.optString("date")
            val m = mutableMapOf(fromCode to 1.0)
            val rObj = v.optJSONObject("rates")
            rObj?.keys()?.forEach { k -> m[k] = rObj.optDouble(k, 0.0) }
            fxCache[fromCode] = FxCacheEntry(System.currentTimeMillis(), d, m)
            d to m
        }
        val rate = rates[toCode] ?: return null
        val ratesJson = JSONObject()
        rates.forEach { (k, v) -> ratesJson.put(k, v) }
        JSONObject().put("kind", "currency").put("amount", amount).put("from_code", fromCode)
            .put("to_code", toCode).put("rate", rate).put("result", amount * rate).put("date", date).put("rates", ratesJson)
        } catch (_: Exception) { null }
    }

    private fun fetchDictionary(word: String): JSONObject? {
        return try {
        val res = httpGet("https://api.dictionaryapi.dev/api/v2/entries/en/${urlEncode(word)}", API_UA, 2600) ?: return null
        if (res.code != 200) return null
        val entry = JSONArray(res.body).optJSONObject(0) ?: return null
        var phonetic = entry.optString("phonetic")
        var audio: String? = null
        val phs = entry.optJSONArray("phonetics")
        if (phs != null) {
            for (i in 0 until phs.length()) {
                val p = phs.optJSONObject(i) ?: continue
                if (phonetic.isEmpty()) phonetic = p.optString("text")
                if (audio == null) audio = p.optString("audio").takeIf { isSafeHttpUrl(it) }
            }
        }
        val meanings = JSONArray()
        val ms = entry.optJSONArray("meanings") ?: return null
        for (i in 0 until min(ms.length(), 3)) {
            val m = ms.optJSONObject(i) ?: continue
            val defs = JSONArray()
            val ds = m.optJSONArray("definitions") ?: continue
            for (j in 0 until min(ds.length(), 3)) {
                val d = ds.optJSONObject(j) ?: continue
                val txt = d.optString("definition")
                if (txt.isNotEmpty()) defs.put(JSONObject().put("definition", txt).put("example", d.optString("example").takeIf { it.isNotEmpty() } ?: JSONObject.NULL))
            }
            val syns = JSONArray()
            m.optJSONArray("synonyms")?.let { sa -> for (j in 0 until min(sa.length(), 6)) syns.put(sa.optString(j)) }
            if (defs.length() > 0) meanings.put(JSONObject().put("part_of_speech", m.optString("partOfSpeech")).put("definitions", defs).put("synonyms", syns))
        }
        if (meanings.length() == 0) return null
        JSONObject().put("kind", "dictionary").put("word", entry.optString("word", word))
            .put("phonetic", phonetic).put("audio_url", audio ?: JSONObject.NULL).put("meanings", meanings)
        } catch (_: Exception) { null }
    }

    private fun fetchBingImages(q: String, safesearch: String, page: Int, locale: UserLocale): Pair<List<ImageResult>, ProviderStatus> {
        val name = "Bing Images"; val t0 = System.currentTimeMillis()
        val first = ((page - 1).coerceAtLeast(0) * 28) + 1
        val adlt = when (safesearch.lowercase(Locale.US)) { "strict" -> "strict"; "off" -> "off"; else -> "moderate" }
        val res = httpGet("https://www.bing.com/images/search?q=${urlEncode(q)}&${locale.bingMktParams()}&first=$first&adlt=$adlt&form=HDRSC3", STD_UA, 3400, mapOf("Accept-Language" to locale.acceptLanguage()))
        val ms = System.currentTimeMillis() - t0
        if (res == null || res.code !in 200..299) return emptyList<ImageResult>() to ProviderStatus(name, false, 0, ms)
        val items = parseBingImagesHtml(res.body)
        return items to ProviderStatus(name, items.isNotEmpty(), items.size, ms)
    }

    private fun fetchOpenverseImages(q: String, page: Int): Pair<List<ImageResult>, ProviderStatus> {
        val name = "Openverse"; val t0 = System.currentTimeMillis()
        val res = httpGet("https://api.openverse.org/v1/images/?q=${urlEncode(q)}&page=$page&page_size=18", API_UA, 3000)
        val ms = System.currentTimeMillis() - t0
        if (res == null || res.code != 200) return emptyList<ImageResult>() to ProviderStatus(name, false, 0, ms)
        return try {
            val arr = JSONObject(res.body).optJSONArray("results") ?: JSONArray()
            val out = mutableListOf<ImageResult>()
            for (i in 0 until arr.length()) {
                val it = arr.optJSONObject(i) ?: continue
                val img = it.optString("url")
                if (!isSafeHttpUrl(img)) continue
                val thumb = it.optString("thumbnail").takeIf { isSafeHttpUrl(it) } ?: img
                val pageUrl = it.optString("foreign_landing_url").takeIf { isSafeHttpUrl(it) } ?: img
                out.add(ImageResult(it.optString("title"), img, thumb, pageUrl, domainFromUrl(pageUrl), it.optInt("width", 0), it.optInt("height", 0), "Openverse"))
            }
            out to ProviderStatus(name, out.isNotEmpty(), out.size, ms)
        } catch (_: Exception) { emptyList<ImageResult>() to ProviderStatus(name, false, 0, ms) }
    }

    private fun fetchYoutubeVideos(q: String, locale: UserLocale): Pair<List<VideoResult>, ProviderStatus> {
        val name = "YouTube"; val t0 = System.currentTimeMillis()
        val res = httpGet("https://www.youtube.com/results?search_query=${urlEncode(q)}", STD_UA, 3600, mapOf("Accept-Language" to locale.acceptLanguage()))
        val ms = System.currentTimeMillis() - t0
        if (res == null || res.code !in 200..299) return emptyList<VideoResult>() to ProviderStatus(name, false, 0, ms)
        val items = parseYoutubeVideosHtml(res.body)
        return items to ProviderStatus(name, items.isNotEmpty(), items.size, ms)
    }

    private fun fetchBingVideos(q: String, safesearch: String, locale: UserLocale): Pair<List<VideoResult>, ProviderStatus> {
        val name = "Bing Videos"; val t0 = System.currentTimeMillis()
        val adlt = when (safesearch.lowercase(Locale.US)) { "strict" -> "strict"; "off" -> "off"; else -> "moderate" }
        val res = httpGet("https://www.bing.com/videos/search?q=${urlEncode(q)}&${locale.bingMktParams()}&adlt=$adlt&form=HDRSC4", STD_UA, 3400, mapOf("Accept-Language" to locale.acceptLanguage()))
        val ms = System.currentTimeMillis() - t0
        if (res == null || res.code !in 200..299) return emptyList<VideoResult>() to ProviderStatus(name, false, 0, ms)
        val items = parseBingVideosHtml(res.body)
        return items to ProviderStatus(name, items.isNotEmpty(), items.size, ms)
    }

    private fun fetchBingNews(q: String, locale: UserLocale): Pair<List<NewsResult>, ProviderStatus> {
        val name = "Bing News"; val t0 = System.currentTimeMillis()
        val qry = if (q.isBlank()) "top+stories" else urlEncode(q)
        val res = httpGet("https://www.bing.com/news/search?q=$qry&${locale.bingMktParams()}&format=rss", STD_UA, 3200, mapOf("Accept-Language" to locale.acceptLanguage()))
        val ms = System.currentTimeMillis() - t0
        if (res == null || res.code !in 200..299) return emptyList<NewsResult>() to ProviderStatus(name, false, 0, ms)
        val items = parseNewsRss(res.body, true)
        return items to ProviderStatus(name, items.isNotEmpty(), items.size, ms)
    }

    private fun fetchGoogleNews(q: String, locale: UserLocale): Pair<List<NewsResult>, ProviderStatus> {
        val name = "Google News"; val t0 = System.currentTimeMillis()
        val p = locale.googleNewsParams()
        val url = if (q.isBlank()) "https://news.google.com/rss?$p" else "https://news.google.com/rss/search?q=${urlEncode(q)}&$p"
        val res = httpGet(url, API_UA, 3200)
        val ms = System.currentTimeMillis() - t0
        if (res == null || res.code !in 200..299) return emptyList<NewsResult>() to ProviderStatus(name, false, 0, ms)
        val items = parseNewsRss(res.body, false)
        return items to ProviderStatus(name, items.isNotEmpty(), items.size, ms)
    }

    private fun fetchGithubRepos(q: String): Pair<List<CodeResult>, ProviderStatus> {
        val name = "GitHub"; val t0 = System.currentTimeMillis()
        val res = httpGet("https://api.github.com/search/repositories?q=${urlEncode(q)}&per_page=8", API_UA, 3200, mapOf("Accept" to "application/vnd.github+json"))
        val ms = System.currentTimeMillis() - t0
        if (res == null || res.code != 200) return emptyList<CodeResult>() to ProviderStatus(name, false, 0, ms)
        return try {
            val arr = JSONObject(res.body).optJSONArray("items") ?: JSONArray()
            val out = mutableListOf<CodeResult>()
            for (i in 0 until arr.length()) {
                val it = arr.optJSONObject(i) ?: continue
                val htmlUrl = it.optString("html_url").takeIf { isSafeHttpUrl(it) } ?: continue
                val tags = mutableListOf<String>()
                it.optJSONArray("topics")?.let { ta -> for (j in 0 until min(ta.length(), 4)) tags.add(ta.optString(j)) }
                out.add(CodeResult("github", it.optString("full_name"), htmlUrl, it.optString("description"),
                    it.optString("language").takeIf { it.isNotEmpty() }, it.optLong("stargazers_count", 0L), tags = tags,
                    updated = it.optString("pushed_at").take(10).takeIf { it.isNotEmpty() }))
            }
            out to ProviderStatus(name, out.isNotEmpty(), out.size, ms)
        } catch (_: Exception) { emptyList<CodeResult>() to ProviderStatus(name, false, 0, ms) }
    }

    private fun fetchStackOverflow(q: String): Pair<List<CodeResult>, ProviderStatus> {
        val name = "Stack Overflow"; val t0 = System.currentTimeMillis()
        val res = httpGet("https://api.stackexchange.com/2.3/search/advanced?order=desc&sort=relevance&q=${urlEncode(q)}&site=stackoverflow&pagesize=8", API_UA, 3200)
        val ms = System.currentTimeMillis() - t0
        if (res == null || res.code != 200) return emptyList<CodeResult>() to ProviderStatus(name, false, 0, ms)
        return try {
            val arr = JSONObject(res.body).optJSONArray("items") ?: JSONArray()
            val out = mutableListOf<CodeResult>()
            for (i in 0 until arr.length()) {
                val it = arr.optJSONObject(i) ?: continue
                val link = it.optString("link").takeIf { isSafeHttpUrl(it) } ?: continue
                val tags = mutableListOf<String>()
                it.optJSONArray("tags")?.let { ta -> for (j in 0 until min(ta.length(), 4)) tags.add(ta.optString(j)) }
                out.add(CodeResult("stackoverflow", decodeHtmlEntities(it.optString("title")), link, "",
                    score = it.optLong("score", 0L), answers = it.optLong("answer_count", 0L),
                    answered = it.optBoolean("is_answered", false), tags = tags))
            }
            out to ProviderStatus(name, out.isNotEmpty(), out.size, ms)
        } catch (_: Exception) { emptyList<CodeResult>() to ProviderStatus(name, false, 0, ms) }
    }

    private fun fetchHnStories(q: String): Pair<List<DiscussionResult>, ProviderStatus> {
        val name = "Hacker News"; val t0 = System.currentTimeMillis()
        val res = httpGet("https://hn.algolia.com/api/v1/search?query=${urlEncode(q)}&hitsPerPage=10", API_UA, 3200)
        val ms = System.currentTimeMillis() - t0
        if (res == null || res.code != 200) return emptyList<DiscussionResult>() to ProviderStatus(name, false, 0, ms)
        return try {
            val arr = JSONObject(res.body).optJSONArray("hits") ?: JSONArray()
            val out = mutableListOf<DiscussionResult>()
            for (i in 0 until arr.length()) {
                val it = arr.optJSONObject(i) ?: continue
                val oid = it.optString("objectID")
                val title = it.optString("title").ifEmpty { it.optString("story_title") }
                if (title.isEmpty()) continue
                val hnUrl = "https://news.ycombinator.com/item?id=$oid"
                val extUrl = it.optString("url").takeIf { isSafeHttpUrl(it) } ?: hnUrl
                out.add(DiscussionResult("hn", title, extUrl, if (oid.isNotEmpty()) hnUrl else null,
                    it.optString("author").takeIf { it.isNotEmpty() }, it.optLong("points", 0L),
                    it.optLong("num_comments", 0L), it.optString("created_at").take(10).takeIf { it.isNotEmpty() },
                    domainFromUrl(extUrl), ""))
            }
            out to ProviderStatus(name, out.isNotEmpty(), out.size, ms)
        } catch (_: Exception) { emptyList<DiscussionResult>() to ProviderStatus(name, false, 0, ms) }
    }

    // -----------------------------------------------------------------------
    // Public async API
    // -----------------------------------------------------------------------

    fun fetchHeadlines(language: String): JSONArray {
        val locale = resolveLocale(language)
        val cached = headlinesCache[locale.tag]?.takeIf { System.currentTimeMillis() - it.insertedMs < HEADLINES_CACHE_TTL_MS }
        val items = cached?.items ?: run {
            val bn = fetchBingNews("", locale).first
            val raw = if (bn.isNotEmpty()) bn else fetchGoogleNews("", locale).first
            val top = dedupeNews(raw).take(6)
            if (top.isNotEmpty()) headlinesCache[locale.tag] = HeadlinesCacheEntry(System.currentTimeMillis(), top)
            top
        }
        return JSONArray().apply { items.forEach { put(it.toJson()) } }
    }

    fun fetchHeadlinesAsync(language: String, onDone: (JSONArray) -> Unit) {
        outerExecutor.execute { onDone(fetchHeadlines(language)) }
    }

    fun suggest(req: SuggestRequest): JSONObject {
        val locale = resolveLocale(req.language)
        val q = req.query.trim()
        val ql = q.lowercase(Locale.US)
        val items = mutableListOf<SuggestionItem>()
        val seen = mutableSetOf<String>()
        if (q.isEmpty()) {
            req.recentQueries.take(6).forEach { items.add(SuggestionItem("recent", it, "Recent search")) }
            return JSONObject().put("query", q).put("items", JSONArray().apply { items.forEach { put(it.toJson()) } })
        }
        val localIa = tryLocalInstantAnswer(q)
        if (localIa != null) {
            when (localIa.optString("kind")) {
                "calculator" -> items.add(SuggestionItem("calc", "= ${localIa.optString("result")}", localIa.optString("note")))
                "unit" -> items.add(SuggestionItem("unit", "= ${localIa.optString("result_text")} ${localIa.optString("to_unit")}", localIa.optString("category")))
                "color" -> items.add(SuggestionItem("calc", "${localIa.optString("hex")}  ·  rgb(${localIa.optInt("r")}, ${localIa.optInt("g")}, ${localIa.optInt("b")})", "Color"))
            }
        }
        if (ql.startsWith("!")) {
            val bp = ql.removePrefix("!").substringBefore(' ')
            for (b in BANG_TABLE) {
                if (bp.isEmpty() || b.trigger.startsWith(bp) || b.name.lowercase(Locale.US).startsWith(bp)) {
                    items.add(SuggestionItem("bang", "!${b.trigger} ", b.name, b.home))
                    if (items.size >= 8) break
                }
            }
            return JSONObject().put("query", q).put("items", JSONArray().apply { items.forEach { put(it.toJson()) } })
        }
        var recentAdded = 0
        for (rq in req.recentQueries) {
            if (recentAdded >= 3 || items.size >= 8) break
            val rql = rq.lowercase(Locale.US)
            if ((rql.startsWith(ql) || rql.contains(" $ql") || (ql.length >= 3 && rql.contains(ql))) && seen.add("q:$rql")) {
                items.add(SuggestionItem("recent", rq, "Recent")); recentAdded++
            }
        }
        for (b in req.bookmarks) {
            if (items.size >= 9) break
            if (b.title.lowercase(Locale.US).contains(ql) || b.url.lowercase(Locale.US).contains(ql)) {
                if (seen.add(canonicalDedupKey(b.url))) items.add(SuggestionItem("bookmark", b.title.ifEmpty { b.url }, displayBreadcrumb(b.url), b.url))
            }
        }
        for (h in req.history.take(100)) {
            if (items.size >= 9) break
            if (!h.url.startsWith("grid://") && (h.title.lowercase(Locale.US).contains(ql) || h.url.lowercase(Locale.US).contains(ql))) {
                if (seen.add(canonicalDedupKey(h.url))) items.add(SuggestionItem("history", h.title.ifEmpty { h.url }, displayBreadcrumb(h.url), h.url))
            }
        }
        if (!q.startsWith("http://") && !q.startsWith("https://") && !q.startsWith("grid://")) {
            var remote = fetchGoogleSuggest(q, locale, 1600)
            if (remote.isEmpty()) {
                val r = httpGet("https://duckduckgo.com/ac/?q=${urlEncode(q)}&type=list", API_UA, 1200)
                if (r != null && r.code == 200) remote = parseGoogleSuggestJson(r.body)
            }
            for (st in remote) {
                if (items.size >= 10) break
                if (!st.equals(q, true) && seen.add("q:${st.lowercase(Locale.US)}")) items.add(SuggestionItem("query", st, ""))
            }
        }
        return JSONObject().put("query", q).put("items", JSONArray().apply { items.forEach { put(it.toJson()) } })
    }

    fun suggestAsync(req: SuggestRequest, onDone: (JSONObject) -> Unit) {
        outerExecutor.execute { onDone(suggest(req)) }
    }

    fun execute(req: SearchRequest): JSONObject {
        val start = System.currentTimeMillis()
        val locale = resolveLocale(req.language)
        val vertical = req.vertical.trim().lowercase(Locale.US).takeIf {
            it in setOf("images", "videos", "news", "code", "discussions")
        } ?: "all"
        val page = req.page.coerceIn(1, 5)
        val parsed = parseQuery(req.query)

        val payload = JSONObject()
            .put("query", req.query.trim())
            .put("normalized_query", parsed.core)
            .put("vertical", vertical)
            .put("page", page)
            .put("elapsed_ms", 0L)
            .put("total_estimated", 0)
            .put("did_you_mean", JSONObject.NULL)
            .put("bang", parsed.bang?.toJson() ?: JSONObject.NULL)
            .put("instant_answer", JSONObject.NULL)
            .put("featured_snippet", JSONObject.NULL)
            .put("knowledge_panel", JSONObject.NULL)
            .put("local_results", JSONArray())
            .put("web_results", JSONArray())
            .put("image_results", JSONArray())
            .put("video_results", JSONArray())
            .put("news_results", JSONArray())
            .put("code_results", JSONArray())
            .put("discussion_results", JSONArray())
            .put("related_searches", JSONArray())
            .put("providers", JSONArray())
            .put("has_more", false)
            .put("cached", false)
            .put("location_used", JSONObject.NULL)
            .put("location_prompt", false)

        if (parsed.bang != null) return payload.put("elapsed_ms", System.currentTimeMillis() - start)
        if (parsed.raw.isEmpty()) {
            if (vertical == "news") {
                val hl = fetchHeadlines(req.language)
                payload.put("news_results", hl).put("total_estimated", hl.length())
            }
            return payload.put("elapsed_ms", System.currentTimeMillis() - start)
        }

        val searchQ = parsed.core.ifEmpty { parsed.raw }
        val localHits = searchLocalGrid(searchQ, req.bookmarks, req.history)
        payload.put("local_results", JSONArray().apply { localHits.forEach { put(it.toJson()) } })
        val localIa = if (page == 1 && vertical == "all") tryLocalInstantAnswer(parsed.raw) else null
        if (localIa != null) payload.put("instant_answer", localIa)

        val locMode = when (req.locationMode.trim().lowercase(Locale.US)) {
            "auto" -> "auto"
            "manual" -> "manual"
            else -> "off"
        }
        val localCore = if (vertical == "all") detectLocalIntent(parsed.raw) else null
        val resolvedGeo = if (localCore != null || (isBareWeatherQuery(parsed.raw) && req.defaultWeatherCity.trim().isEmpty())) {
            resolveOptionalLocation(locMode, req.locationLabel)
        } else null
        val locationPrompt = localCore != null && (locMode == "off" || (locMode == "manual" && req.locationLabel.trim().isEmpty()))
        val locationUsed = if (localCore != null) resolvedGeo?.label else null
        val locCacheKey = if (locationUsed != null) "loc:$locMode:${locationUsed.lowercase(Locale.US)}" else "loc:off"
        payload.put("location_prompt", locationPrompt)
        payload.put("location_used", locationUsed ?: JSONObject.NULL)

        val gKey = req.googleApiKey.trim(); val gCx = req.googleCx.trim()
        val hasGoogle = gKey.isNotEmpty() && gCx.isNotEmpty()
        val sxUrl = req.searxngUrl.trim()
        val hasSearx = isSafeHttpUrl(sxUrl)
        val cacheKey = "${locale.tag}|$vertical|${parsed.raw.lowercase(Locale.US)}|${req.timeframe}|${req.safesearch}|$page|${req.boostedDomains.joinToString(",")}|${req.blockedDomains.joinToString(",")}|${if (hasGoogle) "g1" else "g0"}|${if (hasSearx) domainFromUrl(sxUrl) else ""}|$locCacheKey"
        cacheGet(cacheKey)?.let { cached ->
            cached.put("local_results", payload.getJSONArray("local_results"))
            if (localIa != null) cached.put("instant_answer", localIa)
            return cached.put("elapsed_ms", System.currentTimeMillis() - start)
        }

        var upstreamQ = when {
            localCore != null && resolvedGeo != null && resolvedGeo.city.isNotEmpty() -> "$localCore near ${resolvedGeo.city}"
            localCore != null -> "$localCore near me"
            else -> searchQ
        }
        if (parsed.siteFilter != null) upstreamQ += " site:${parsed.siteFilter}"
        if (parsed.filetypeFilter != null) upstreamQ += " filetype:${parsed.filetypeFilter}"

        val provStatuses = mutableListOf<ProviderStatus>()

        when (vertical) {
            "images" -> {
                val fG = if (hasGoogle) asyncTask { fetchGoogleCseImages(upstreamQ, gKey, gCx, req.safesearch, page, locale) } else null
                val fB = asyncTask { fetchBingImages(upstreamQ, req.safesearch, page, locale) }
                val fO = asyncTask { fetchOpenverseImages(searchQ, page) }
                val gR = fG?.get(); val bR = fB.get(); val oR = fO.get()
                val seen = mutableSetOf<String>(); val imgs = JSONArray()
                listOfNotNull(gR?.first, bR.first, oR.first).forEach { list ->
                    list.forEach { if (seen.add(it.imageUrl)) imgs.put(it.toJson()) }
                }
                gR?.second?.let { provStatuses.add(it) }
                provStatuses.add(bR.second); provStatuses.add(oR.second)
                payload.put("image_results", imgs).put("total_estimated", imgs.length()).put("has_more", imgs.length() >= 10)
            }
            "videos" -> {
                val fY = asyncTask { fetchYoutubeVideos(upstreamQ, locale) }
                val fB = asyncTask { fetchBingVideos(upstreamQ, req.safesearch, locale) }
                val yR = fY.get(); val bR = fB.get()
                val seen = mutableSetOf<String>(); val vids = JSONArray()
                listOf(yR.first, bR.first).forEach { list ->
                    list.forEach { if (seen.add(it.youtubeId ?: canonicalDedupKey(it.url))) vids.put(it.toJson()) }
                }
                provStatuses.add(yR.second); provStatuses.add(bR.second)
                payload.put("video_results", vids).put("total_estimated", vids.length())
            }
            "news" -> {
                val fB = asyncTask { fetchBingNews(searchQ, locale) }
                val fG = asyncTask { fetchGoogleNews(searchQ, locale) }
                val bR = fB.get(); val gR = fG.get()
                val merged = dedupeNews(bR.first + gR.first)
                provStatuses.add(bR.second); provStatuses.add(gR.second)
                payload.put("news_results", JSONArray().apply { merged.forEach { put(it.toJson()) } }).put("total_estimated", merged.size)
            }
            "code" -> {
                val fGh = asyncTask { fetchGithubRepos(searchQ) }
                val fSo = asyncTask { fetchStackOverflow(searchQ) }
                val fD = asyncTask { fetchBingWeb("$upstreamQ documentation OR tutorial OR reference", req.timeframe, req.safesearch, page, locale) }
                val ghR = fGh.get(); val soR = fSo.get(); val dR = fD.get()
                val out = mutableListOf<CodeResult>()
                out.addAll(ghR.first); out.addAll(soR.first)
                dR.items.take(6).forEach { out.add(CodeResult("docs", it.title, it.url, it.snippet, tags = listOf(it.domain), updated = it.date)) }
                provStatuses.add(ghR.second); provStatuses.add(soR.second); provStatuses.add(dR.status)
                payload.put("code_results", JSONArray().apply { out.forEach { put(it.toJson()) } }).put("total_estimated", out.size)
            }
            "discussions" -> {
                val fq = "$searchQ (site:reddit.com OR site:lobste.rs OR site:news.ycombinator.com OR site:lemmy.world)"
                val fHn = asyncTask { fetchHnStories(searchQ) }
                val fW = asyncTask { fetchBingWeb(fq, req.timeframe, req.safesearch, page, locale) }
                val hnR = fHn.get(); val wR = fW.get()
                val out = hnR.first.toMutableList()
                wR.items.take(10).forEach { out.add(DiscussionResult("forum", it.title, it.url, published = it.date, domain = it.domain, snippet = it.snippet)) }
                provStatuses.add(hnR.second); provStatuses.add(wR.status)
                payload.put("discussion_results", JSONArray().apply { out.forEach { put(it.toJson()) } }).put("total_estimated", out.size).put("has_more", out.size >= 10)
            }
            else -> {
                val weatherCity = if (page == 1 && localIa == null) {
                    if (isBareWeatherQuery(parsed.raw) && req.defaultWeatherCity.trim().isEmpty()) {
                        resolvedGeo?.city ?: detectWeatherCity(parsed.raw, req.defaultWeatherCity)
                    } else detectWeatherCity(parsed.raw, req.defaultWeatherCity)
                } else null
                val placesInput = if (page == 1 && localIa == null && localCore != null && resolvedGeo != null) {
                    localCore to resolvedGeo
                } else null
                val fxReq = if (page == 1 && localIa == null) detectCurrencyQuery(parsed.raw, locale) else null
                val dictWord = if (page == 1 && localIa == null) detectDictionaryWord(parsed.raw) else null

                val fBing = asyncTask { fetchBingWeb(upstreamQ, req.timeframe, req.safesearch, page, locale) }
                val fDdg = if (page == 1) asyncTask { fetchDdgWeb(upstreamQ, req.timeframe, req.safesearch, locale) } else null
                val fWiki = if (page == 1 && localCore == null) asyncTask { fetchWikipediaSearch(searchQ, locale) } else null
                val fGoogle = if (hasGoogle) asyncTask { fetchGoogleCseWeb(upstreamQ, gKey, gCx, req.timeframe, req.safesearch, page, locale) } else null
                val fSearx = if (hasSearx) asyncTask { fetchSearxngWeb(sxUrl, upstreamQ, req.timeframe, req.safesearch, page, locale) } else null
                val fGs = if (page == 1) asyncTask { fetchGoogleSuggest(searchQ, locale, 2800) } else null
                val fDdgIa = if (page == 1 && localCore == null) asyncTask { fetchDdgInstantAnswer(searchQ) } else null
                val fLiveIa = when {
                    weatherCity != null -> asyncTask { fetchWeather(weatherCity) }
                    fxReq != null -> asyncTask { fetchCurrency(fxReq.first, fxReq.second, fxReq.third) }
                    dictWord != null -> asyncTask { fetchDictionary(dictWord) }
                    placesInput != null -> asyncTask { fetchNearbyPlaces(placesInput.first, placesInput.second) }
                    else -> null
                }
                val fNews = if (page == 1 && hasNewsIntent(searchQ)) asyncTask {
                    val b = asyncTask { fetchBingNews(searchQ, locale) }
                    val g = asyncTask { fetchGoogleNews(searchQ, locale) }
                    dedupeNews(b.get().first + g.get().first).take(4)
                } else null
                val fVids = if (page == 1 && hasVideoIntent(searchQ)) asyncTask { fetchYoutubeVideos(searchQ, locale).first.take(4) } else null
                val fImgs = if (page == 1 && hasImageIntent(searchQ)) asyncTask { fetchBingImages(searchQ, req.safesearch, 1, locale).first.take(6) } else null
                val fCode = if (page == 1 && hasCodeIntent(searchQ)) asyncTask {
                    val gh = asyncTask { fetchGithubRepos(searchQ).first.take(2) }
                    val so = asyncTask { fetchStackOverflow(searchQ).first.take(2) }
                    gh.get() + so.get()
                } else null

                val bingR = fBing.get()
                val ddgR = fDdg?.get() ?: (emptyList<WebResult>() to ProviderStatus("DuckDuckGo", true, 0, 0))
                val wikiR = fWiki?.get() ?: WikiRes(emptyList(), null, emptyMap(), ProviderStatus("Wikipedia", true, 0, 0))
                val gR = fGoogle?.get()
                val sxR = fSearx?.get()
                val gSuggest = fGs?.get() ?: emptyList()
                val ddgIa = fDdgIa?.get()
                if (localIa == null) fLiveIa?.get()?.let { payload.put("instant_answer", it) }

                val topWikiViews = wikiR.items.firstOrNull()?.let { wikiR.viewsByUrl[canonicalDedupKey(it.url)] } ?: 0L
                val wikiSummary = if (page == 1 && localCore == null && wikiR.items.isNotEmpty()) {
                    val ql = searchQ.lowercase(Locale.US)
                    val top = wikiR.items.first()
                    val tClean = top.title.lowercase(Locale.US).substringBefore(" (")
                    val sim = jaccard(titleTokens(searchQ), titleTokens(tClean))
                    val strong = tClean == ql || sim >= 0.55 || topWikiViews >= 10_000L ||
                        (tClean.contains(ql) && ql.length >= 4 && topWikiViews >= 5_000L)
                    if (strong) {
                        fetchWikipediaSummary(top.title, locale)
                            ?: wikiR.items.getOrNull(1)?.let { fetchWikipediaSummary(it.title, locale) }
                    } else null
                } else null
                val ddgViews = ddgIa?.wikiUrl?.let { wikiR.viewsByUrl[canonicalDedupKey(it)] } ?: 0L
                val kp = if (localCore == null) mergeKnowledgePanel(ddgIa, wikiSummary, topWikiViews, ddgViews) else null
                if (kp != null) payload.put("knowledge_panel", kp.toJson())

                val related = bingR.related.toMutableList()
                if (related.size < 6) {
                    for (s in gSuggest) {
                        if (related.size >= 8) break
                        if (!s.equals(searchQ, true) && related.none { it.equals(s, true) }) related.add(s)
                    }
                }
                payload.put("related_searches", JSONArray(related))

                val lists = mutableListOf(
                    Triple("Bing", 2.40, bingR.items),
                    Triple("DuckDuckGo", 2.00, ddgR.first),
                    Triple("Wikipedia", 0.45, wikiR.items)
                )
                provStatuses.add(bingR.status); provStatuses.add(ddgR.second); provStatuses.add(wikiR.status)
                if (gR != null) { lists.add(Triple("Google", 2.80, gR.first)); provStatuses.add(gR.second) }
                if (sxR != null) { lists.add(Triple("SearXNG", 2.20, sxR.first)); provStatuses.add(sxR.second) }

                val fused = fuseAndRankWeb(lists, parsed, req.boostedDomains, req.blockedDomains, locale, wikiR.viewsByUrl)
                payload.put("web_results", JSONArray().apply { fused.forEach { put(it.toJson()) } })

                val dym = selectDidYouMean(searchQ, bingR.dym, wikiR.dym, gSuggest, fused, wikiR.items)
                if (dym != null) payload.put("did_you_mean", dym)

                if (page == 1 && isQuestionQuery(searchQ)) {
                    if (kp != null && kp.description.isNotEmpty()) {
                        payload.put("featured_snippet", JSONObject().put("title", kp.title)
                            .put("url", kp.wikiUrl ?: kp.officialUrl ?: "").put("domain", "wikipedia.org").put("text", kp.description))
                    } else fused.firstOrNull()?.takeIf { it.snippet.length >= 80 }?.let { first ->
                        payload.put("featured_snippet", JSONObject().put("title", first.title)
                            .put("url", first.url).put("domain", first.domain).put("text", first.snippet))
                    }
                }

                fNews?.get()?.let { n -> payload.put("news_results", JSONArray().apply { n.forEach { put(it.toJson()) } }) }
                fVids?.get()?.let { v -> payload.put("video_results", JSONArray().apply { v.forEach { put(it.toJson()) } }) }
                fImgs?.get()?.let { im -> payload.put("image_results", JSONArray().apply { im.forEach { put(it.toJson()) } }) }
                fCode?.get()?.let { c -> payload.put("code_results", JSONArray().apply { c.forEach { put(it.toJson()) } }) }
                payload.put("total_estimated", fused.size).put("has_more", fused.size >= 8 && page < 5)
            }
        }

        payload.put("providers", JSONArray().apply { provStatuses.forEach { put(it.toJson()) } })
        payload.put("elapsed_ms", System.currentTimeMillis() - start)
        val ttl = when {
            vertical == "news" -> NEWS_CACHE_TTL_MS
            provStatuses.any { !it.ok } -> DEGRADED_WEB_CACHE_TTL_MS
            else -> WEB_CACHE_TTL_MS
        }
        if (provStatuses.any { it.ok }) cachePut(cacheKey, ttl, payload)
        return payload
    }

    fun executeAsync(req: SearchRequest, onDone: (JSONObject) -> Unit) {
        outerExecutor.execute { onDone(execute(req)) }
    }
}
