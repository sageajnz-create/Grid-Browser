package com.grid.app

import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.net.URLDecoder
import java.net.URLEncoder
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import java.util.UUID

data class PacStyle(
    var color: String = "#FFD700",
    var hat: String = "none",
    var trail: String = "classic"
) {
    fun toJson(): JSONObject = JSONObject()
        .put("color", color)
        .put("hat", hat)
        .put("trail", trail)

    companion object {
        fun fromJson(obj: JSONObject?): PacStyle {
            if (obj == null) return PacStyle()
            return PacStyle(
                color = obj.optString("color", "#FFD700"),
                hat = obj.optString("hat", "none"),
                trail = obj.optString("trail", "classic")
            )
        }
    }
}

data class PacScoreEntry(
    val score: Long,
    val level: Int,
    val date: String,
    val username: String
) {
    fun toJson(): JSONObject = JSONObject()
        .put("score", score)
        .put("level", level)
        .put("date", date)
        .put("username", username)

    companion object {
        fun fromJson(obj: JSONObject): PacScoreEntry = PacScoreEntry(
            score = obj.optLong("score", 0L),
            level = obj.optInt("level", 1),
            date = obj.optString("date", ""),
            username = obj.optString("username", "")
        )
    }
}

data class PacManStats(
    var username: String = "",
    var style: PacStyle = PacStyle(),
    var highScore: Long = 0L,
    var gamesPlayed: Long = 0L,
    var totalDotsEaten: Long = 0L,
    var highestLevel: Int = 1,
    val recentScores: MutableList<PacScoreEntry> = mutableListOf(),
    var playerId: String = "pb-${UUID.randomUUID().toString().replace("-", "").take(12)}"
) {
    fun toJson(): JSONObject = JSONObject()
        .put("player_id", playerId)
        .put("username", username)
        .put("style", style.toJson())
        .put("pac_style", style.toJson())
        .put("high_score", highScore)
        .put("games_played", gamesPlayed)
        .put("total_dots_eaten", totalDotsEaten)
        .put("highest_level", highestLevel)
        .put("best_level", highestLevel)
        .put("recent_scores", JSONArray().apply {
            recentScores.forEach { put(it.toJson()) }
        })
        .put("leaderboard", JSONArray().apply {
            recentScores.forEach { entry ->
                put(
                    JSONObject()
                        .put("score", entry.score)
                        .put("level", entry.level)
                        .put("achieved_at", entry.date)
                )
            }
        })

    companion object {
        fun fromJson(obj: JSONObject?): PacManStats {
            if (obj == null) return PacManStats()
            val scores = mutableListOf<PacScoreEntry>()
            val arr = obj.optJSONArray("recent_scores")
            if (arr != null) {
                for (i in 0 until arr.length()) {
                    arr.optJSONObject(i)?.let { scores.add(PacScoreEntry.fromJson(it)) }
                }
            }
            val parsedId = obj.optString("player_id", "").ifBlank {
                "pb-${UUID.randomUUID().toString().replace("-", "").take(12)}"
            }
            return PacManStats(
                username = obj.optString("username", ""),
                style = PacStyle.fromJson(obj.optJSONObject("pac_style") ?: obj.optJSONObject("style")),
                highScore = obj.optLong("high_score", 0L),
                gamesPlayed = obj.optLong("games_played", 0L),
                totalDotsEaten = obj.optLong("total_dots_eaten", 0L),
                highestLevel = obj.optInt("highest_level", obj.optInt("best_level", 1)),
                recentScores = scores,
                playerId = parsedId
            )
        }
    }
}

data class GameStats(
    var highScore: Long = 0L,
    var gamesPlayed: Long = 0L,
    var bestLevel: Int = 1,
    val recentScores: MutableList<PacScoreEntry> = mutableListOf()
) {
    fun toJson(): JSONObject = JSONObject()
        .put("high_score", highScore)
        .put("games_played", gamesPlayed)
        .put("best_level", bestLevel)
        .put("recent_scores", JSONArray().apply { recentScores.forEach { put(it.toJson()) } })
        .put("leaderboard", JSONArray().apply {
            recentScores.forEach { entry ->
                put(
                    JSONObject()
                        .put("score", entry.score)
                        .put("level", entry.level)
                        .put("achieved_at", entry.date)
                )
            }
        })

    companion object {
        fun fromJson(obj: JSONObject?): GameStats {
            if (obj == null) return GameStats()
            val scores = mutableListOf<PacScoreEntry>()
            val arr = obj.optJSONArray("recent_scores")
            if (arr != null) {
                for (i in 0 until arr.length()) {
                    arr.optJSONObject(i)?.let { scores.add(PacScoreEntry.fromJson(it)) }
                }
            }
            return GameStats(
                highScore = obj.optLong("high_score", 0L),
                gamesPlayed = obj.optLong("games_played", 0L),
                bestLevel = obj.optInt("best_level", obj.optInt("highest_level", 1)),
                recentScores = scores
            )
        }
    }
}

data class Bookmark(
    val id: String,
    var title: String,
    val url: String,
    val createdAt: String,
    var folder: String = ""
) {
    fun toJson(): JSONObject = JSONObject()
        .put("id", id)
        .put("title", title)
        .put("url", url)
        .put("created_at", createdAt)
        .put("folder", folder)

    companion object {
        fun fromJson(obj: JSONObject): Bookmark = Bookmark(
            id = obj.optString("id", UUID.randomUUID().toString()),
            title = obj.optString("title", "Bookmark"),
            url = obj.optString("url", ""),
            createdAt = obj.optString("created_at", ""),
            folder = obj.optString("folder", "")
        )
    }
}

data class HistoryEntry(
    val title: String,
    val url: String,
    val visitedAt: String
) {
    fun toJson(): JSONObject = JSONObject()
        .put("title", title)
        .put("url", url)
        .put("visited_at", visitedAt)

    companion object {
        fun fromJson(obj: JSONObject): HistoryEntry = HistoryEntry(
            title = obj.optString("title", ""),
            url = obj.optString("url", ""),
            visitedAt = obj.optString("visited_at", "")
        )
    }
}

data class DownloadEntry(
    val id: String,
    val url: String,
    var filename: String,
    var path: String,
    var totalBytes: Long = 0L,
    var receivedBytes: Long = 0L,
    var status: String = "in_progress",
    val startedAt: String,
    var systemDownloadId: Long = -1L
) {
    fun toJson(): JSONObject = JSONObject()
        .put("id", id)
        .put("url", url)
        .put("filename", filename)
        .put("path", path)
        .put("total_bytes", totalBytes)
        .put("received_bytes", receivedBytes)
        .put("status", status)
        .put("started_at", startedAt)

    companion object {
        fun fromJson(obj: JSONObject): DownloadEntry = DownloadEntry(
            id = obj.optString("id", UUID.randomUUID().toString()),
            url = obj.optString("url", ""),
            filename = obj.optString("filename", "download"),
            path = obj.optString("path", ""),
            totalBytes = obj.optLong("total_bytes", 0L),
            receivedBytes = obj.optLong("received_bytes", 0L),
            status = obj.optString("status", "completed"),
            startedAt = obj.optString("started_at", "")
        )
    }
}

data class SearchShortcut(
    val title: String,
    val url: String
) {
    fun toJson(): JSONObject = JSONObject()
        .put("title", title)
        .put("url", url)

    companion object {
        fun fromJson(obj: JSONObject): SearchShortcut = SearchShortcut(
            title = obj.optString("title", "").trim(),
            url = obj.optString("url", "").trim()
        )
    }
}

data class AgentCitation(
    val idx: Int = 1,
    val title: String = "",
    val url: String = "",
    val domain: String = "",
    val snippet: String = ""
) {
    fun toJson(): JSONObject = JSONObject()
        .put("idx", idx)
        .put("title", title)
        .put("url", url)
        .put("domain", domain)
        .put("snippet", snippet)

    companion object {
        fun fromJson(obj: JSONObject): AgentCitation = AgentCitation(
            idx = obj.optInt("idx", 1),
            title = obj.optString("title", ""),
            url = obj.optString("url", ""),
            domain = obj.optString("domain", ""),
            snippet = obj.optString("snippet", "")
        )
    }
}

data class AgentTurn(
    val query: String = "",
    val answerMd: String = "",
    val citations: List<AgentCitation> = emptyList(),
    val followUps: List<String> = emptyList(),
    val steps: List<String> = emptyList(),
    val providerLabel: String = ""
) {
    fun toJson(): JSONObject = JSONObject()
        .put("query", query)
        .put("answer_md", answerMd)
        .put("citations", JSONArray().apply { citations.forEach { put(it.toJson()) } })
        .put("follow_ups", JSONArray().apply { followUps.forEach { put(it) } })
        .put("steps", JSONArray().apply { steps.forEach { put(it) } })
        .put("provider_label", providerLabel)

    companion object {
        fun fromJson(obj: JSONObject): AgentTurn {
            val cits = mutableListOf<AgentCitation>()
            obj.optJSONArray("citations")?.let { arr ->
                for (i in 0 until arr.length()) arr.optJSONObject(i)?.let { cits.add(AgentCitation.fromJson(it)) }
            }
            val fus = mutableListOf<String>()
            obj.optJSONArray("follow_ups")?.let { arr ->
                for (i in 0 until arr.length()) arr.optString(i).trim().takeIf { it.isNotEmpty() }?.let { fus.add(it) }
            }
            val stps = mutableListOf<String>()
            obj.optJSONArray("steps")?.let { arr ->
                for (i in 0 until arr.length()) arr.optString(i).trim().takeIf { it.isNotEmpty() }?.let { stps.add(it) }
            }
            return AgentTurn(
                query = obj.optString("query", ""),
                answerMd = obj.optString("answer_md", ""),
                citations = cits,
                followUps = fus,
                steps = stps,
                providerLabel = obj.optString("provider_label", "")
            )
        }
    }
}

data class AgentThread(
    val id: String = "",
    val title: String = "",
    val focus: String = "all",
    val mode: String = "quick",
    val updatedAt: String = "",
    val turns: List<AgentTurn> = emptyList()
) {
    fun toJson(): JSONObject = JSONObject()
        .put("id", id)
        .put("title", title)
        .put("focus", focus)
        .put("mode", mode)
        .put("updated_at", updatedAt)
        .put("turns", JSONArray().apply { turns.forEach { put(it.toJson()) } })

    companion object {
        fun fromJson(obj: JSONObject): AgentThread {
            val turns = mutableListOf<AgentTurn>()
            obj.optJSONArray("turns")?.let { arr ->
                for (i in 0 until arr.length()) arr.optJSONObject(i)?.let { turns.add(AgentTurn.fromJson(it)) }
            }
            return AgentThread(
                id = obj.optString("id", ""),
                title = obj.optString("title", ""),
                focus = obj.optString("focus", "all"),
                mode = obj.optString("mode", "quick"),
                updatedAt = obj.optString("updated_at", ""),
                turns = turns
            )
        }
    }
}

data class SearchState(
    var safeSearch: String = "moderate",
    val recentQueries: MutableList<String> = mutableListOf(),
    val pinnedShortcuts: MutableList<SearchShortcut> = mutableListOf(),
    val boostedDomains: MutableList<String> = mutableListOf(),
    val blockedDomains: MutableList<String> = mutableListOf(),
    var showDiscoverStrip: Boolean = true,
    var defaultWeatherCity: String = "",
    var locationMode: String = "auto",
    var locationLabel: String = "",
    var language: String = "auto",
    var googleApiKey: String = "",
    var googleCx: String = "",
    var searxngUrl: String = "",
    var agentEnabled: Boolean = true,
    var agentMode: String = "quick",
    var agentFocus: String = "all",
    var agentProvider: String = "auto",
    var agentPersonality: String = "balanced",
    var agentApiKey: String = "",
    var agentModel: String = "",
    var agentEndpoint: String = "",
    val agentThreads: MutableList<AgentThread> = mutableListOf(),
    val agentConnectedAccounts: MutableList<String> = mutableListOf()
) {
    fun toJson(): JSONObject = JSONObject()
        .put("safe_search", safeSearch)
        .put("recent_queries", JSONArray().apply { recentQueries.forEach { put(it) } })
        .put("pinned_shortcuts", JSONArray().apply { pinnedShortcuts.forEach { put(it.toJson()) } })
        .put("boosted_domains", JSONArray().apply { boostedDomains.forEach { put(it) } })
        .put("blocked_domains", JSONArray().apply { blockedDomains.forEach { put(it) } })
        .put("show_discover_strip", showDiscoverStrip)
        .put("default_weather_city", defaultWeatherCity)
        .put("location_mode", locationMode)
        .put("location_label", locationLabel)
        .put("language", language)
        .put("google_api_key", googleApiKey)
        .put("google_cx", googleCx)
        .put("searxng_url", searxngUrl)
        .put("agent_enabled", agentEnabled)
        .put("agent_mode", agentMode)
        .put("agent_focus", agentFocus)
        .put("agent_provider", agentProvider)
        .put("agent_personality", agentPersonality)
        .put("agent_api_key", agentApiKey)
        .put("agent_model", agentModel)
        .put("agent_endpoint", agentEndpoint)
        .put("agent_threads", JSONArray().apply { agentThreads.forEach { put(it.toJson()) } })
        .put("agent_connected_accounts", JSONArray().apply { agentConnectedAccounts.forEach { put(it) } })

    companion object {
        fun fromJson(obj: JSONObject?): SearchState {
            if (obj == null) return SearchState()
            val recent = mutableListOf<String>()
            obj.optJSONArray("recent_queries")?.let { arr ->
                for (i in 0 until arr.length()) {
                    val v = arr.optString(i).trim()
                    if (v.isNotEmpty()) recent.add(v)
                }
            }
            val shortcuts = mutableListOf<SearchShortcut>()
            obj.optJSONArray("pinned_shortcuts")?.let { arr ->
                for (i in 0 until arr.length()) {
                    arr.optJSONObject(i)?.let {
                        val sc = SearchShortcut.fromJson(it)
                        if (sc.url.isNotEmpty()) shortcuts.add(sc)
                    }
                }
            }
            val boosted = mutableListOf<String>()
            obj.optJSONArray("boosted_domains")?.let { arr ->
                for (i in 0 until arr.length()) {
                    val v = arr.optString(i).trim()
                    if (v.isNotEmpty()) boosted.add(v)
                }
            }
            val blocked = mutableListOf<String>()
            obj.optJSONArray("blocked_domains")?.let { arr ->
                for (i in 0 until arr.length()) {
                    val v = arr.optString(i).trim()
                    if (v.isNotEmpty()) blocked.add(v)
                }
            }
            val safe = when (obj.optString("safe_search", "moderate").trim().lowercase(Locale.US)) {
                "strict" -> "strict"
                "off" -> "off"
                else -> "moderate"
            }
            val lang = obj.optString("language", "auto").trim().ifEmpty { "auto" }
            val locMode = when (obj.optString("location_mode", "auto").trim().lowercase(Locale.US)) {
                "off" -> "off"
                "manual" -> "manual"
                else -> "auto"
            }
            val agentThreads = mutableListOf<AgentThread>()
            obj.optJSONArray("agent_threads")?.let { arr ->
                for (i in 0 until arr.length()) {
                    arr.optJSONObject(i)?.let {
                        val t = AgentThread.fromJson(it)
                        if (t.id.isNotEmpty()) agentThreads.add(t)
                    }
                }
            }
            val agentConnected = mutableListOf<String>()
            val validWeb = setOf("web:gemini", "web:perplexity", "web:chatgpt", "web:claude", "web:muse")
            obj.optJSONArray("agent_connected_accounts")?.let { arr ->
                for (i in 0 until arr.length()) {
                    val v = arr.optString(i).trim().lowercase(Locale.US)
                    if (v in validWeb && v !in agentConnected) agentConnected.add(v)
                }
            }
            val aMode = if (obj.optString("agent_mode", "quick").equals("deep", true)) "deep" else "quick"
            val aFocus = obj.optString("agent_focus", "all").trim().lowercase(Locale.US).takeIf {
                it in setOf("all", "academic", "code", "news", "discussions", "writing")
            } ?: "all"
            val aProv = obj.optString("agent_provider", "auto").trim().lowercase(Locale.US).takeIf {
                it in setOf("auto", "native", "gemini", "openai", "anthropic", "ollama", "web:gemini", "web:perplexity", "web:chatgpt", "web:claude", "web:muse")
            } ?: "auto"
            val aPers = obj.optString("agent_personality", "balanced").trim().lowercase(Locale.US).takeIf {
                it in setOf("balanced", "friendly", "creative", "concise", "technical")
            } ?: "balanced"
            return SearchState(
                safeSearch = safe,
                recentQueries = recent,
                pinnedShortcuts = shortcuts,
                boostedDomains = boosted,
                blockedDomains = blocked,
                showDiscoverStrip = obj.optBoolean("show_discover_strip", true),
                defaultWeatherCity = obj.optString("default_weather_city", ""),
                locationMode = locMode,
                locationLabel = obj.optString("location_label", "").trim().take(80),
                language = lang,
                googleApiKey = obj.optString("google_api_key", ""),
                googleCx = obj.optString("google_cx", ""),
                searxngUrl = obj.optString("searxng_url", ""),
                agentEnabled = obj.optBoolean("agent_enabled", true),
                agentMode = aMode,
                agentFocus = aFocus,
                agentProvider = aProv,
                agentPersonality = aPers,
                agentApiKey = obj.optString("agent_api_key", ""),
                agentModel = obj.optString("agent_model", ""),
                agentEndpoint = obj.optString("agent_endpoint", ""),
                agentThreads = agentThreads,
                agentConnectedAccounts = agentConnected
            )
        }
    }
}

data class Settings(
    var adblockEnabled: Boolean = true,
    var cosmeticFiltering: Boolean = true,
    var blockPopups: Boolean = true,
    var showBookmarksBar: Boolean = true,
    var searchEngine: String = "grid",
    var searchEngineMigratedToGrid: Boolean = true,
    var leaderboardEndpoint: String = DEFAULT_LEADERBOARD_ENDPOINT,
    var themeAccent: String = "arcade",
    var themeMode: String = "dark",
    var crtEnabled: Boolean = true,
    var workMode: Boolean = true,
    var desktopSite: Boolean = false,
    var defaultBrowserPromptDismissed: Boolean = false,
    var bottomAddressBar: Boolean = false,
    var customAccent: String = "",
    var customAccent2: String = "",
    var customBg: String = "",
    var cursorStyle: String = "theme",
    var cursorSize: String = "medium",
    var cursorOnWeb: Boolean = true,
    var trailStyle: String = "theme",
    var trailTrigger: String = "always",
    var trailIntensity: String = "medium",
    var trailColor: String = "theme"
) {
    fun toJson(): JSONObject = JSONObject()
        .put("adblock_enabled", adblockEnabled)
        .put("cosmetic_filtering", cosmeticFiltering)
        .put("block_popups", blockPopups)
        .put("show_bookmarks_bar", showBookmarksBar)
        .put("search_engine", searchEngine)
        .put("search_engine_migrated_to_grid", searchEngineMigratedToGrid)
        .put("leaderboard_endpoint", leaderboardEndpoint)
        .put("theme_accent", themeAccent)
        .put("theme_mode", themeMode)
        .put("crt_enabled", crtEnabled)
        .put("work_mode", workMode)
        .put("desktop_site", desktopSite)
        .put("default_browser_prompt_dismissed", defaultBrowserPromptDismissed)
        .put("bottom_address_bar", bottomAddressBar)
        .put("custom_accent", customAccent)
        .put("custom_accent_2", customAccent2)
        .put("custom_bg", customBg)
        .put("cursor_style", cursorStyle)
        .put("cursor_size", cursorSize)
        .put("cursor_on_web", cursorOnWeb)
        .put("trail_style", trailStyle)
        .put("trail_trigger", trailTrigger)
        .put("trail_intensity", trailIntensity)
        .put("trail_color", trailColor)

    companion object {
        const val DEFAULT_LEADERBOARD_ENDPOINT = "https://pacbrowse-leaderboard.pacbrowselb.workers.dev"
        private const val LEGACY_BROKEN_LEADERBOARD_ENDPOINT = "https://pacbrowse-leaderboard.pacbrowse.workers.dev"

        fun sanitizeHexColor(raw: String?): String {
            val s = raw?.trim().orEmpty()
            return if (s.length == 7 && s.startsWith("#") && s.substring(1).all { it.isDigit() || it.lowercaseChar() in 'a'..'f' }) {
                s.lowercase(Locale.US)
            } else ""
        }

        fun normalizeLeaderboardEndpoint(raw: String?): String {
            val clean = raw?.trim()?.trimEnd('/').orEmpty()
            return if (clean.isEmpty() || clean == LEGACY_BROKEN_LEADERBOARD_ENDPOINT) {
                DEFAULT_LEADERBOARD_ENDPOINT
            } else {
                clean
            }
        }

        fun fromJson(obj: JSONObject?): Settings {
            if (obj == null) return Settings()
            val curStyle = obj.optString("cursor_style", "theme").trim().lowercase(Locale.US)
                .takeIf { it in setOf("theme", "cassette", "reticle", "pixel", "neon", "dot", "system") } ?: "theme"
            val curSize = obj.optString("cursor_size", "medium").trim().lowercase(Locale.US)
                .takeIf { it in setOf("small", "medium", "large") } ?: "medium"
            val trStyle = obj.optString("trail_style", "theme").trim().lowercase(Locale.US)
                .takeIf { it in setOf("theme", "ribbon", "sparks", "glyphs", "constellation", "pixel", "rings", "stardust", "off") } ?: "theme"
            val trTrig = obj.optString("trail_trigger", "always").trim().lowercase(Locale.US)
                .takeIf { it in setOf("always", "drag", "click") } ?: "always"
            val trInt = obj.optString("trail_intensity", "medium").trim().lowercase(Locale.US)
                .takeIf { it in setOf("subtle", "medium", "bold") } ?: "medium"
            val trCol = obj.optString("trail_color", "theme").trim().lowercase(Locale.US)
                .takeIf { it in setOf("theme", "accent", "accent2", "rainbow") } ?: "theme"
            return Settings(
                adblockEnabled = obj.optBoolean("adblock_enabled", true),
                cosmeticFiltering = obj.optBoolean("cosmetic_filtering", true),
                blockPopups = obj.optBoolean("block_popups", true),
                showBookmarksBar = obj.optBoolean("show_bookmarks_bar", true),
                searchEngine = obj.optString("search_engine", "grid"),
                searchEngineMigratedToGrid = obj.optBoolean("search_engine_migrated_to_grid", false),
                leaderboardEndpoint = normalizeLeaderboardEndpoint(
                    obj.optString("leaderboard_endpoint", DEFAULT_LEADERBOARD_ENDPOINT)
                ),
                themeAccent = obj.optString("theme_accent", "arcade"),
                themeMode = obj.optString("theme_mode", "dark"),
                crtEnabled = obj.optBoolean("crt_enabled", true),
                workMode = obj.optBoolean("work_mode", true),
                desktopSite = obj.optBoolean("desktop_site", false),
                defaultBrowserPromptDismissed = obj.optBoolean("default_browser_prompt_dismissed", false),
                bottomAddressBar = obj.optBoolean("bottom_address_bar", false),
                customAccent = sanitizeHexColor(obj.optString("custom_accent", "")),
                customAccent2 = sanitizeHexColor(obj.optString("custom_accent_2", "")),
                customBg = sanitizeHexColor(obj.optString("custom_bg", "")),
                cursorStyle = curStyle,
                cursorSize = curSize,
                cursorOnWeb = obj.optBoolean("cursor_on_web", true),
                trailStyle = trStyle,
                trailTrigger = trTrig,
                trailIntensity = trInt,
                trailColor = trCol
            )
        }
    }
}

class BrowserData(
    val settings: Settings = Settings(),
    val bookmarks: MutableList<Bookmark> = defaultBookmarks(),
    val history: MutableList<HistoryEntry> = mutableListOf(),
    val downloads: MutableList<DownloadEntry> = mutableListOf(),
    val whitelist: MutableSet<String> = mutableSetOf(),
    val customRules: MutableList<String> = mutableListOf(),
    var totalAdsBlocked: Long = 0L,
    val pacman: PacManStats = PacManStats(),
    val invaders: GameStats = GameStats(),
    val chess: GameStats = GameStats(),
    val search: SearchState = SearchState()
) {
    fun toJson(): JSONObject = JSONObject()
        .put("settings", settings.toJson())
        .put("bookmarks", JSONArray().apply { bookmarks.forEach { put(it.toJson()) } })
        .put("history", JSONArray().apply { history.forEach { put(it.toJson()) } })
        .put("downloads", JSONArray().apply { downloads.forEach { put(it.toJson()) } })
        .put("whitelist", JSONArray().apply { whitelist.forEach { put(it) } })
        .put("custom_rules", JSONArray().apply { customRules.forEach { put(it) } })
        .put("total_ads_blocked", totalAdsBlocked)
        .put("pacman", pacman.toJson())
        .put("invaders", invaders.toJson())
        .put("chess", chess.toJson())
        .put("search", search.toJson())

    fun toPacJson(): String = pacman.toJson().toString()

    fun toInvadersJson(): String = invaders.toJson().toString()

    fun toChessJson(): String = chess.toJson().toString()

    fun toThemeJson(arcadeOnly: Boolean = false): String = JSONObject()
        .put("theme_accent", settings.themeAccent)
        .put("theme_mode", settings.themeMode)
        .put("crt_enabled", settings.crtEnabled)
        .put("work_mode", if (arcadeOnly) false else settings.workMode)
        .put("arcade_only", arcadeOnly)
        .put("custom_accent", settings.customAccent)
        .put("custom_accent_2", settings.customAccent2)
        .put("custom_bg", settings.customBg)
        .put("cursor_style", settings.cursorStyle)
        .put("cursor_size", settings.cursorSize)
        .put("cursor_on_web", settings.cursorOnWeb)
        .put("trail_style", settings.trailStyle)
        .put("trail_trigger", settings.trailTrigger)
        .put("trail_intensity", settings.trailIntensity)
        .put("trail_color", settings.trailColor)
        .toString()

    fun toDownloadsJson(): String = JSONArray().apply {
        downloads.forEach { put(it.toJson()) }
    }.toString()

    fun toSearchStateJson(): String = search.toJson().toString()

    fun toSaveJson(): String = JSONObject()
        .put("format", "grid-save-v1")
        .put("exported_at", nowTimestamp())
        .put("pacman", pacman.toJson())
        .put("invaders", invaders.toJson())
        .put("chess", chess.toJson())
        .put("bookmarks", JSONArray().apply { bookmarks.forEach { put(it.toJson()) } })
        .put("settings", settings.toJson())
        .put("search", search.toJson())
        .put("whitelist", JSONArray().apply { whitelist.forEach { put(it) } })
        .put("custom_rules", JSONArray().apply { customRules.forEach { put(it) } })
        .toString(2)

    fun importSaveJson(raw: String): Boolean {
        return try {
            val obj = JSONObject(raw)
            val fmt = obj.optString("format")
            if (fmt != "grid-save-v1" && fmt != "pacbrowse-save-v1") return false
            obj.optJSONObject("pacman")?.let { p ->
                val parsed = PacManStats.fromJson(p)
                pacman.username = parsed.username
                pacman.style = parsed.style
                pacman.highScore = parsed.highScore
                pacman.gamesPlayed = parsed.gamesPlayed
                pacman.totalDotsEaten = parsed.totalDotsEaten
                pacman.highestLevel = parsed.highestLevel
                pacman.recentScores.clear()
                pacman.recentScores.addAll(parsed.recentScores)
            }
            obj.optJSONObject("invaders")?.let { inv ->
                val parsed = GameStats.fromJson(inv)
                invaders.highScore = parsed.highScore
                invaders.gamesPlayed = parsed.gamesPlayed
                invaders.bestLevel = parsed.bestLevel
                invaders.recentScores.clear()
                invaders.recentScores.addAll(parsed.recentScores)
            }
            obj.optJSONObject("chess")?.let { ch ->
                val parsed = GameStats.fromJson(ch)
                chess.highScore = parsed.highScore
                chess.gamesPlayed = parsed.gamesPlayed
                chess.bestLevel = parsed.bestLevel
                chess.recentScores.clear()
                chess.recentScores.addAll(parsed.recentScores)
            }
            obj.optJSONObject("settings")?.let { s ->
                val parsed = Settings.fromJson(s)
                settings.adblockEnabled = parsed.adblockEnabled
                settings.cosmeticFiltering = parsed.cosmeticFiltering
                settings.blockPopups = parsed.blockPopups
                settings.showBookmarksBar = parsed.showBookmarksBar
                settings.searchEngine = parsed.searchEngine
                settings.themeAccent = parsed.themeAccent
                settings.themeMode = parsed.themeMode
                settings.crtEnabled = parsed.crtEnabled
                settings.workMode = parsed.workMode
            }
            obj.optJSONArray("bookmarks")?.let { arr ->
                bookmarks.clear()
                for (i in 0 until arr.length()) {
                    arr.optJSONObject(i)?.let { bookmarks.add(Bookmark.fromJson(it)) }
                }
            }
            obj.optJSONArray("whitelist")?.let { arr ->
                whitelist.clear()
                for (i in 0 until arr.length()) {
                    val v = arr.optString(i)
                    if (v.isNotBlank()) whitelist.add(v)
                }
            }
            obj.optJSONArray("custom_rules")?.let { arr ->
                customRules.clear()
                for (i in 0 until arr.length()) {
                    val v = arr.optString(i)
                    if (v.isNotBlank()) customRules.add(v)
                }
            }
            obj.optJSONObject("search")?.let { sc ->
                val parsed = SearchState.fromJson(sc)
                search.safeSearch = parsed.safeSearch
                search.recentQueries.clear()
                search.recentQueries.addAll(parsed.recentQueries)
                search.pinnedShortcuts.clear()
                search.pinnedShortcuts.addAll(parsed.pinnedShortcuts)
                search.boostedDomains.clear()
                search.boostedDomains.addAll(parsed.boostedDomains)
                search.blockedDomains.clear()
                search.blockedDomains.addAll(parsed.blockedDomains)
                search.showDiscoverStrip = parsed.showDiscoverStrip
                search.defaultWeatherCity = parsed.defaultWeatherCity
                search.locationMode = parsed.locationMode
                search.locationLabel = parsed.locationLabel
                search.language = parsed.language
                search.googleApiKey = parsed.googleApiKey
                search.googleCx = parsed.googleCx
                search.searxngUrl = parsed.searxngUrl
                search.agentEnabled = parsed.agentEnabled
                search.agentMode = parsed.agentMode
                search.agentFocus = parsed.agentFocus
                search.agentProvider = parsed.agentProvider
                search.agentPersonality = parsed.agentPersonality
                search.agentApiKey = parsed.agentApiKey
                search.agentModel = parsed.agentModel
                search.agentEndpoint = parsed.agentEndpoint
                search.agentThreads.clear()
                search.agentThreads.addAll(parsed.agentThreads)
                search.agentConnectedAccounts.clear()
                search.agentConnectedAccounts.addAll(parsed.agentConnectedAccounts)
            }
            true
        } catch (_: Exception) {
            false
        }
    }

    fun recordHistory(title: String, url: String) {
        if (url.startsWith("grid://") || url.startsWith("pacbrowse://") || url.isBlank()) return
        if (history.firstOrNull()?.url == url) return
        history.add(0, HistoryEntry(title.ifBlank { url }, url, nowTimestamp()))
        if (history.size > 500) {
            history.subList(500, history.size).clear()
        }
    }

    fun recordSearchQuery(query: String) {
        val clean = query.trim().split(Regex("\\s+")).filter { it.isNotEmpty() }.joinToString(" ")
        if (clean.isEmpty() || clean.length > 240) return
        val lower = clean.lowercase(Locale.US)
        search.recentQueries.removeAll { it.lowercase(Locale.US) == lower }
        search.recentQueries.add(0, clean)
        if (search.recentQueries.size > 30) {
            search.recentQueries.subList(30, search.recentQueries.size).clear()
        }
    }

    fun removeSearchQuery(query: String) {
        val needle = query.trim().lowercase(Locale.US)
        search.recentQueries.removeAll { it.trim().lowercase(Locale.US) == needle }
    }

    fun clearSearchQueries() {
        search.recentQueries.clear()
    }

    fun setSearchDomainRule(domain: String, action: String) {
        val clean = normalizeSearchDomain(domain)
        if (clean.isEmpty() || !clean.contains('.')) return
        search.boostedDomains.removeAll { it == clean }
        search.blockedDomains.removeAll { it == clean }
        when (action.trim().lowercase(Locale.US)) {
            "boost" -> {
                search.boostedDomains.add(clean)
                search.boostedDomains.sort()
            }
            "block" -> {
                search.blockedDomains.add(clean)
                search.blockedDomains.sort()
            }
        }
    }

    fun clearSearchDomainRules() {
        search.boostedDomains.clear()
        search.blockedDomains.clear()
    }

    fun upsertAgentThread(thread: AgentThread) {
        val cleanId = thread.id.trim()
        if (cleanId.isEmpty()) return
        val cappedTurns = if (thread.turns.size > 12) thread.turns.takeLast(12) else thread.turns
        val title = thread.title.trim().ifEmpty {
            cappedTurns.firstOrNull()?.query?.take(60) ?: "Research Thread"
        }.take(80)
        val updated = thread.copy(
            id = cleanId,
            title = title,
            updatedAt = thread.updatedAt.trim().ifEmpty { java.time.Instant.now().toString() },
            turns = cappedTurns
        )
        search.agentThreads.removeAll { it.id == cleanId }
        search.agentThreads.add(0, updated)
        while (search.agentThreads.size > 20) {
            search.agentThreads.removeAt(search.agentThreads.size - 1)
        }
    }

    fun deleteAgentThread(id: String) {
        search.agentThreads.removeAll { it.id == id }
    }

    fun clearAgentThreads() {
        search.agentThreads.clear()
    }

    private fun normalizeWebAccountId(provider: String): String? = when (provider.trim().lowercase(Locale.US)) {
        "web:gemini", "gemini" -> "web:gemini"
        "web:perplexity", "perplexity" -> "web:perplexity"
        "web:chatgpt", "chatgpt" -> "web:chatgpt"
        "web:claude", "claude" -> "web:claude"
        "web:muse", "muse" -> "web:muse"
        else -> null
    }

    fun connectAgentAccount(provider: String) {
        val norm = normalizeWebAccountId(provider) ?: return
        if (norm !in search.agentConnectedAccounts) {
            search.agentConnectedAccounts.add(norm)
        }
    }

    fun disconnectAgentAccount(provider: String) {
        val norm = normalizeWebAccountId(provider) ?: return
        search.agentConnectedAccounts.removeAll { it == norm }
        if (search.agentProvider.equals(norm, ignoreCase = true)) {
            search.agentProvider = "auto"
        }
    }

    fun saveSearchShortcuts(shortcuts: List<SearchShortcut>) {
        val out = mutableListOf<SearchShortcut>()
        val seen = mutableSetOf<String>()
        for (sc in shortcuts) {
            val url = sc.url.trim()
            val validUrl = url.startsWith("http://") || url.startsWith("https://") || url.startsWith("grid://")
            if (!validUrl) continue
            val key = url.lowercase(Locale.US)
            if (!seen.add(key)) continue
            val fallbackTitle = url.substringAfter("://", url).substringBefore('/').removePrefix("www.")
            val title = sc.title.trim().ifEmpty { fallbackTitle }.take(40)
            out.add(SearchShortcut(title = title, url = url))
            if (out.size >= 12) break
        }
        search.pinnedShortcuts.clear()
        search.pinnedShortcuts.addAll(out)
    }

    fun recordPacScore(score: Long, level: Int) {
        pacman.gamesPlayed += 1
        if (score > pacman.highScore) pacman.highScore = score
        if (level > pacman.highestLevel) pacman.highestLevel = level
        if (score > 0) {
            pacman.recentScores.add(
                0,
                PacScoreEntry(
                    score = score,
                    level = level,
                    date = nowDateOnly(),
                    username = pacman.username
                )
            )
            if (pacman.recentScores.size > 15) {
                pacman.recentScores.subList(15, pacman.recentScores.size).clear()
            }
        }
    }

    fun recordInvadersScore(score: Long, level: Int) {
        invaders.gamesPlayed += 1
        if (score > invaders.highScore) invaders.highScore = score
        if (level > invaders.bestLevel) invaders.bestLevel = level
        if (score > 0) {
            invaders.recentScores.add(
                0,
                PacScoreEntry(
                    score = score,
                    level = level,
                    date = nowDateOnly(),
                    username = pacman.username
                )
            )
            if (invaders.recentScores.size > 15) {
                invaders.recentScores.subList(15, invaders.recentScores.size).clear()
            }
        }
    }

    fun recordChessScore(score: Long, level: Int) {
        chess.gamesPlayed += 1
        if (score > chess.highScore) chess.highScore = score
        if (level > chess.bestLevel) chess.bestLevel = level
        if (score > 0) {
            chess.recentScores.add(
                0,
                PacScoreEntry(
                    score = score,
                    level = level,
                    date = nowDateOnly(),
                    username = pacman.username
                )
            )
            if (chess.recentScores.size > 15) {
                chess.recentScores.subList(15, chess.recentScores.size).clear()
            }
        }
    }

    fun isBookmarked(url: String): Boolean = bookmarks.any { it.url == url }

    fun toggleBookmark(title: String, url: String): Boolean {
        val idx = bookmarks.indexOfFirst { it.url == url }
        return if (idx >= 0) {
            bookmarks.removeAt(idx)
            false
        } else {
            bookmarks.add(
                0,
                Bookmark(
                    id = UUID.randomUUID().toString(),
                    title = title.ifBlank { url },
                    url = url,
                    createdAt = nowTimestamp()
                )
            )
            true
        }
    }

    fun saveToFile(file: File) {
        try {
            file.writeText(toJson().toString())
        } catch (_: Exception) {
        }
    }

    companion object {
        fun defaultBookmarks(): MutableList<Bookmark> = mutableListOf(
            Bookmark("1", "GitHub", "https://github.com", nowTimestamp(), ""),
            Bookmark("2", "Wikipedia", "https://en.wikipedia.org", nowTimestamp(), ""),
            Bookmark("3", "DuckDuckGo", "https://duckduckgo.com", nowTimestamp(), "")
        )

        fun loadFromFile(file: File): BrowserData {
            if (!file.exists()) return BrowserData()
            return try {
                val obj = JSONObject(file.readText())
                val settings = Settings.fromJson(obj.optJSONObject("settings"))
                val bookmarks = mutableListOf<Bookmark>()
                obj.optJSONArray("bookmarks")?.let { arr ->
                    for (i in 0 until arr.length()) {
                        arr.optJSONObject(i)?.let { bookmarks.add(Bookmark.fromJson(it)) }
                    }
                }
                val history = mutableListOf<HistoryEntry>()
                obj.optJSONArray("history")?.let { arr ->
                    for (i in 0 until arr.length()) {
                        arr.optJSONObject(i)?.let { history.add(HistoryEntry.fromJson(it)) }
                    }
                }
                val downloads = mutableListOf<DownloadEntry>()
                obj.optJSONArray("downloads")?.let { arr ->
                    for (i in 0 until arr.length()) {
                        arr.optJSONObject(i)?.let { downloads.add(DownloadEntry.fromJson(it)) }
                    }
                }
                val whitelist = mutableSetOf<String>()
                obj.optJSONArray("whitelist")?.let { arr ->
                    for (i in 0 until arr.length()) {
                        val v = arr.optString(i)
                        if (v.isNotBlank()) whitelist.add(v)
                    }
                }
                val customRules = mutableListOf<String>()
                obj.optJSONArray("custom_rules")?.let { arr ->
                    for (i in 0 until arr.length()) {
                        val v = arr.optString(i)
                        if (v.isNotBlank()) customRules.add(v)
                    }
                }
                val totalAdsBlocked = obj.optLong("total_ads_blocked", 0L)
                val pacman = PacManStats.fromJson(obj.optJSONObject("pacman"))
                val invaders = GameStats.fromJson(obj.optJSONObject("invaders"))
                val chess = GameStats.fromJson(obj.optJSONObject("chess"))
                val search = SearchState.fromJson(obj.optJSONObject("search"))
                if (!settings.searchEngineMigratedToGrid) {
                    if (settings.searchEngine.equals("google", ignoreCase = true) || settings.searchEngine.isBlank()) {
                        settings.searchEngine = "grid"
                    }
                    settings.searchEngineMigratedToGrid = true
                }
                BrowserData(
                    settings = settings,
                    bookmarks = if (bookmarks.isEmpty()) defaultBookmarks() else bookmarks,
                    history = history,
                    downloads = downloads,
                    whitelist = whitelist,
                    customRules = customRules,
                    totalAdsBlocked = totalAdsBlocked,
                    pacman = pacman,
                    invaders = invaders,
                    chess = chess,
                    search = search
                )
            } catch (_: Exception) {
                BrowserData()
            }
        }

        fun nowTimestamp(): String =
            SimpleDateFormat("yyyy-MM-dd HH:mm", Locale.US).format(Date())

        fun nowDateOnly(): String =
            SimpleDateFormat("yyyy-MM-dd", Locale.US).format(Date())

        fun resolveOmniboxInput(raw: String, searchEngine: String): String {
            val trimmed = raw.trim()
            if (trimmed.isEmpty()) return "grid://newtab"
            if (trimmed.startsWith("pacbrowse://")) return "grid://" + trimmed.removePrefix("pacbrowse://")
            if (trimmed.startsWith("grid://") ||
                trimmed.startsWith("http://") ||
                trimmed.startsWith("https://")
            ) {
                return trimmed
            }
            if (trimmed.startsWith("localhost") || trimmed.startsWith("127.0.0.1")) {
                return "http://$trimmed"
            }
            val looksLikeDomain = !trimmed.contains(' ') &&
                trimmed.contains('.') &&
                !trimmed.startsWith('.') &&
                !trimmed.endsWith('.')
            return if (looksLikeDomain) {
                "https://$trimmed"
            } else {
                searchUrl(trimmed, searchEngine)
            }
        }

        fun searchUrl(query: String, engine: String): String {
            val encoded = URLEncoder.encode(query, "UTF-8")
            return when (engine.lowercase(Locale.US)) {
                "grid" -> "grid://search?q=$encoded"
                "duckduckgo" -> "https://duckduckgo.com/?q=$encoded"
                "bing" -> "https://www.bing.com/search?q=$encoded"
                "brave" -> "https://search.brave.com/search?q=$encoded"
                else -> "https://www.google.com/search?q=$encoded"
            }
        }

        fun normalizeSearchDomain(raw: String): String {
            val trimmed = raw.trim().lowercase(Locale.US)
            val withoutScheme = trimmed.substringAfter("://", trimmed)
            val host = withoutScheme.substringBefore('/').substringBefore('?').substringBefore('#')
                .substringAfterLast('@').substringBefore(':')
            return host.removePrefix("www.")
        }

        fun extractQueryParam(rawQuery: String, name: String): String? {
            if (rawQuery.isBlank()) return null
            val parts = rawQuery.trimStart('?').split('&')
            for (part in parts) {
                val eq = part.indexOf('=')
                val k = if (eq >= 0) part.substring(0, eq) else part
                if (k == name) {
                    val v = if (eq >= 0) part.substring(eq + 1) else ""
                    return try {
                        URLDecoder.decode(v, "UTF-8")
                    } catch (_: Exception) {
                        v
                    }
                }
            }
            return null
        }
    }
}
