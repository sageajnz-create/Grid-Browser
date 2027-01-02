package com.grid.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class BrowserStateTest {

    @Test
    fun resolvesOmniboxInputsCorrectly() {
        assertEquals("grid://newtab", BrowserData.resolveOmniboxInput("   ", "grid"))
        assertEquals("grid://settings", BrowserData.resolveOmniboxInput("grid://settings", "grid"))
        assertEquals("https://github.com", BrowserData.resolveOmniboxInput("github.com", "grid"))
        assertEquals("http://localhost:8080", BrowserData.resolveOmniboxInput("localhost:8080", "grid"))
        assertEquals(
            "grid://search?q=grid+android",
            BrowserData.resolveOmniboxInput("grid android", "grid")
        )
        assertEquals(
            "https://duckduckgo.com/?q=grid+android",
            BrowserData.resolveOmniboxInput("grid android", "duckduckgo")
        )
        assertEquals("dragon ball z", BrowserData.extractQueryParam("q=dragon+ball+z&t=all", "q"))
    }

    @Test
    fun defaultsToGridSearchAndMigratesLegacyGoogleSetting() {
        assertEquals("grid", Settings().searchEngine)
        assertTrue(Settings().searchEngineMigratedToGrid)

        val tmp = java.io.File.createTempFile("grid-state-", ".json")
        try {
            tmp.writeText("""{"settings":{"search_engine":"google"}}""")
            val loaded = BrowserData.loadFromFile(tmp)
            assertEquals("grid", loaded.settings.searchEngine)
            assertTrue(loaded.settings.searchEngineMigratedToGrid)

            // Once migrated, explicit choice of Google is preserved on next load
            loaded.settings.searchEngine = "google"
            loaded.saveToFile(tmp)
            val reloaded = BrowserData.loadFromFile(tmp)
            assertEquals("google", reloaded.settings.searchEngine)
        } finally {
            tmp.delete()
        }
    }

    @Test
    fun managesSearchStateHelpers() {
        val data = BrowserData()
        data.recordSearchQuery("  Dragon   Ball Z ")
        data.recordSearchQuery("rust")
        data.recordSearchQuery("dragon ball z")
        assertEquals(listOf("dragon ball z", "rust"), data.search.recentQueries)

        data.removeSearchQuery("RUST")
        assertEquals(listOf("dragon ball z"), data.search.recentQueries)

        data.setSearchDomainRule("https://www.Example.COM/page", "boost")
        assertEquals(listOf("example.com"), data.search.boostedDomains)
        data.setSearchDomainRule("example.com", "block")
        assertTrue(data.search.boostedDomains.isEmpty())
        assertEquals(listOf("example.com"), data.search.blockedDomains)
        data.clearSearchDomainRules()
        assertTrue(data.search.blockedDomains.isEmpty())

        data.saveSearchShortcuts(
            listOf(
                SearchShortcut("GitHub", "https://github.com"),
                SearchShortcut("Dup", "https://GITHUB.com"),
                SearchShortcut("Bad", "javascript:alert(1)")
            )
        )
        assertEquals(1, data.search.pinnedShortcuts.size)
        assertEquals("GitHub", data.search.pinnedShortcuts[0].title)

        assertEquals("auto", data.search.locationMode)
        assertEquals("", data.search.locationLabel)
        data.search.locationMode = "off"
        assertEquals("off", SearchState.fromJson(data.search.toJson()).locationMode)
        data.search.locationMode = "manual"
        data.search.locationLabel = "Auckland, NZ"
        val parsed = SearchState.fromJson(data.search.toJson())
        assertEquals("manual", parsed.locationMode)
        assertEquals("Auckland, NZ", parsed.locationLabel)
        assertTrue(parsed.agentEnabled)

        data.search.agentEnabled = false
        data.search.agentProvider = "gemini"
        data.upsertAgentThread(
            AgentThread(
                id = "t-1",
                title = "Rust vs Go",
                focus = "code",
                mode = "deep",
                turns = listOf(AgentTurn("Rust vs Go", "Summary [1]", listOf(AgentCitation(1, "Rust", "https://rust-lang.org", "rust-lang.org", "Fast"))))
            )
        )
        val rt = SearchState.fromJson(data.search.toJson())
        assertFalse(rt.agentEnabled)
        assertEquals("gemini", rt.agentProvider)
        assertEquals(1, rt.agentThreads.size)
        assertEquals("Rust vs Go", rt.agentThreads[0].title)
        data.deleteAgentThread("t-1")
        assertTrue(data.search.agentThreads.isEmpty())
    }

    @Test
    fun exportsAndImportsGridSave() {
        val original = BrowserData()
        original.pacman.username = "PacDroid"
        original.pacman.highScore = 12400
        original.settings.themeAccent = "cyber"
        original.whitelist.add("example.org")
        val saveJson = original.toSaveJson()

        val restored = BrowserData()
        assertTrue(restored.importSaveJson(saveJson))
        assertEquals("PacDroid", restored.pacman.username)
        assertEquals(12400L, restored.pacman.highScore)
        assertEquals("cyber", restored.settings.themeAccent)
        assertTrue(restored.whitelist.contains("example.org"))

        assertFalse(restored.importSaveJson("{\"format\":\"invalid\"}"))
    }

    @Test
    fun emitsArcadeThemeAndPacStyleMetadata() {
        val data = BrowserData()
        assertTrue(data.settings.workMode)
        val defaultTheme = data.toThemeJson()
        assertTrue(defaultTheme.contains("\"work_mode\":true"))
        assertTrue(defaultTheme.contains("\"arcade_only\":false"))

        val arcadeTheme = data.toThemeJson(arcadeOnly = true)
        assertTrue(arcadeTheme.contains("\"work_mode\":false"))
        assertTrue(arcadeTheme.contains("\"arcade_only\":true"))

        data.pacman.style = PacStyle(color = "#22d3ee", hat = "crown", trail = "rainbow")
        val pacJson = data.toPacJson()
        assertTrue(pacJson.contains("\"pac_style\""))
        assertTrue(pacJson.contains("\"player_id\""))
        assertTrue(pacJson.contains("\"crown\""))
    }

    @Test
    fun migratesLegacyBrokenLeaderboardEndpoint() {
        assertEquals(
            Settings.DEFAULT_LEADERBOARD_ENDPOINT,
            Settings().leaderboardEndpoint
        )
        val legacyJson = org.json.JSONObject()
            .put("leaderboard_endpoint", "https://pacbrowse-leaderboard.pacbrowse.workers.dev")
        assertEquals(
            Settings.DEFAULT_LEADERBOARD_ENDPOINT,
            Settings.fromJson(legacyJson).leaderboardEndpoint
        )
        val customJson = org.json.JSONObject()
            .put("leaderboard_endpoint", "https://custom.example.workers.dev/")
        assertEquals(
            "https://custom.example.workers.dev",
            Settings.fromJson(customJson).leaderboardEndpoint
        )
    }

    @Test
    fun roundTripsBottomAddressBarSetting() {
        assertFalse(Settings().bottomAddressBar)
        val json = Settings(bottomAddressBar = true).toJson()
        assertTrue(json.getBoolean("bottom_address_bar"))
        assertTrue(Settings.fromJson(json).bottomAddressBar)
        assertFalse(Settings.fromJson(org.json.JSONObject()).bottomAddressBar)
    }

    @Test
    fun managesAgentConnectedAccountsAndLegacyJson() {
        val legacy = SearchState.fromJson(org.json.JSONObject().put("safe_search", "strict"))
        assertTrue(legacy.agentConnectedAccounts.isEmpty())
        assertEquals("balanced", legacy.agentPersonality)

        val data = BrowserData()
        data.connectAgentAccount("web:gemini")
        data.connectAgentAccount("web:gemini")
        data.connectAgentAccount("perplexity")
        data.connectAgentAccount("muse")
        data.connectAgentAccount("web:muse")
        data.connectAgentAccount("invalid:nope")
        data.search.agentPersonality = "creative"
        assertEquals(listOf("web:gemini", "web:perplexity", "web:muse"), data.search.agentConnectedAccounts)

        val roundTrip = SearchState.fromJson(data.search.toJson())
        assertEquals(listOf("web:gemini", "web:perplexity", "web:muse"), roundTrip.agentConnectedAccounts)
        assertEquals("creative", roundTrip.agentPersonality)

        data.search.agentProvider = "web:gemini"
        data.disconnectAgentAccount("web:gemini")
        assertEquals(listOf("web:perplexity", "web:muse"), data.search.agentConnectedAccounts)
        assertEquals("auto", data.search.agentProvider)

        data.search.agentProvider = "web:muse"
        data.disconnectAgentAccount("muse")
        assertEquals(listOf("web:perplexity"), data.search.agentConnectedAccounts)
        assertEquals("auto", data.search.agentProvider)
    }

    @Test
    fun roundTripsCustomThemeCursorAndTrailSettings() {
        val legacy = Settings.fromJson(org.json.JSONObject().put("theme_accent", "cyber"))
        assertEquals("", legacy.customAccent)
        assertEquals("theme", legacy.cursorStyle)
        assertEquals("medium", legacy.cursorSize)
        assertTrue(legacy.cursorOnWeb)
        assertEquals("theme", legacy.trailStyle)
        assertEquals("always", legacy.trailTrigger)
        assertEquals("medium", legacy.trailIntensity)
        assertEquals("theme", legacy.trailColor)

        val custom = Settings(
            customAccent = "#ff5500",
            customAccent2 = "#00ccaa",
            customBg = "#101218",
            cursorStyle = "reticle",
            cursorSize = "large",
            cursorOnWeb = false,
            trailStyle = "constellation",
            trailTrigger = "drag",
            trailIntensity = "bold",
            trailColor = "rainbow"
        )
        val parsed = Settings.fromJson(custom.toJson())
        assertEquals("#ff5500", parsed.customAccent)
        assertEquals("#00ccaa", parsed.customAccent2)
        assertEquals("#101218", parsed.customBg)
        assertEquals("reticle", parsed.cursorStyle)
        assertEquals("large", parsed.cursorSize)
        assertFalse(parsed.cursorOnWeb)
        assertEquals("constellation", parsed.trailStyle)
        assertEquals("drag", parsed.trailTrigger)
        assertEquals("bold", parsed.trailIntensity)
        assertEquals("rainbow", parsed.trailColor)

        assertEquals("", Settings.sanitizeHexColor("invalid"))
        val themeJson = BrowserData(settings = parsed).toThemeJson()
        assertTrue(themeJson.contains("\"cursor_style\":\"reticle\""))
        assertTrue(themeJson.contains("\"trail_style\":\"constellation\""))
        assertTrue(themeJson.contains("\"trail_color\":\"rainbow\""))
    }
}
