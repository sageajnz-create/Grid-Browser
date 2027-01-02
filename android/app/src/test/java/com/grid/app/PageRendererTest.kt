package com.grid.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

class PageRendererTest {

    @Test
    fun convertsInternalUrlsBackAndForth() {
        assertEquals("https://grid.app/newtab", PageRenderer.toWebViewUrl("grid://newtab"))
        assertEquals("https://grid.app/home", PageRenderer.toWebViewUrl("grid://home"))
        assertEquals("https://grid.app/search?q=dbz", PageRenderer.toWebViewUrl("grid://search?q=dbz"))
        assertEquals("https://grid.app/arcade", PageRenderer.toWebViewUrl("grid://arcade"))
        assertEquals(
            "https://grid.app/newtab?customize=pac",
            PageRenderer.toWebViewUrl("grid://newtab?customize=pac")
        )
        assertEquals("grid://settings", PageRenderer.toDisplayUrl("https://grid.app/settings"))
        assertEquals("grid://search?q=dbz", PageRenderer.toDisplayUrl("https://grid.app/search?q=dbz"))
        assertEquals("grid://arcade", PageRenderer.toDisplayUrl("https://grid.app/arcade"))
        assertTrue(PageRenderer.isInternalUrl("https://grid.app/newtab"))
        assertTrue(PageRenderer.isInternalUrl("https://grid.app/search?q=dbz"))
        assertTrue(PageRenderer.isInternalUrl("https://grid.app/arcade"))
        assertFalse(PageRenderer.isInternalUrl("https://example.com"))
    }

    @Test
    fun rendersSharedAssetsAndInjectsIpcShim() {
        // Gradle unit test runs with working directory at android/app
        val candidates = listOf(File("../../assets"), File("assets"), File("../assets"))
        val assetsRoot = candidates.firstOrNull { File(it, "newtab.html").exists() }
            ?: error("Could not locate shared assets folder from ${File(".").absolutePath}")

        assertTrue(File(assetsRoot, "sfx/eat_dot_0.wav").exists())
        assertTrue(File(assetsRoot, "sfx/start.wav").exists())
        assertTrue(File(assetsRoot, "icon.png").exists())
        assertTrue(File(assetsRoot, "arcade-bg.jpg").exists())

        val data = BrowserData()
        val loader: (String) -> String = { name -> File(assetsRoot, name).readText() }

        val newtab = PageRenderer.renderFromLoader("newtab", data, "", readAsset = loader)
        assertTrue(newtab.contains("GridBridge.postMessage"))
        assertTrue(newtab.contains("__onGridSearchResult"))
        assertFalse(newtab.contains("/*ICON_DATA_URI*/"))
        assertFalse(newtab.contains("/*THEME_JSON*/{}"))
        assertFalse(newtab.contains("/*BOOKMARKS_JSON*/[]"))
        assertFalse(newtab.contains("/*HISTORY_JSON*/[]"))
        assertFalse(newtab.contains("/*SEARCH_STATE_JSON*/{}"))
        assertFalse(newtab.contains("/*ADBLOCK_JSON*/{}"))
        assertFalse(newtab.contains("/*ARCADE_SUMMARY_JSON*/{}"))
        assertFalse(newtab.contains("/*RESTORE_SESSION_JSON*/[]"))
        assertFalse(newtab.contains("/*INITIAL_QUERY_JSON*/\"\""))
        assertFalse(newtab.contains("/*INITIAL_VERTICAL_JSON*/\"all\""))
        assertTrue(newtab.contains("\"work_mode\":true"))

        val searchPage = PageRenderer.renderFromLoader(
            "search",
            data,
            "",
            rawQuery = "q=dragon+ball+z&t=videos",
            readAsset = loader
        )
        assertTrue(searchPage.contains("GridBridge.postMessage"))
        assertTrue(searchPage.contains("\"dragon ball z\""))
        assertTrue(searchPage.contains("\"videos\""))

        val homePage = PageRenderer.renderFromLoader("home", data, "", readAsset = loader)
        assertTrue(homePage.contains("__onGridSearchResult"))

        val customizePac = PageRenderer.renderFromLoader(
            "newtab",
            data,
            "",
            rawQuery = "customize=pac",
            readAsset = loader
        )
        assertTrue(customizePac.contains("GridBridge.postMessage"))
        assertFalse(customizePac.contains("/*PACMAN_JS*/"))
        assertFalse(customizePac.contains("/*ARCADE_BG_DATA_URI*/"))
        assertTrue(customizePac.contains("\"arcade_only\":false"))

        val playGame = PageRenderer.renderFromLoader(
            "newtab",
            data,
            "",
            rawQuery = "play=1&game=pacman",
            readAsset = loader
        )
        assertFalse(playGame.contains("/*PACMAN_JS*/"))

        val scriptEscape = PageRenderer.renderFromLoader(
            "search",
            data,
            "",
            rawQuery = "q=%3C%2Fscript%3Ealert(1)",
            readAsset = loader
        )
        assertFalse(scriptEscape.contains("\"</script>alert(1)\""))
        assertTrue(scriptEscape.contains("<\\/script>alert(1)"))

        val arcade = PageRenderer.renderFromLoader("arcade", data, "", readAsset = loader)
        assertTrue(arcade.contains("GridBridge.postMessage"))
        assertFalse(arcade.contains("/*ICON_DATA_URI*/"))
        assertFalse(arcade.contains("/*ARCADE_BG_DATA_URI*/"))
        assertFalse(arcade.contains("/*PACMAN_JS*/"))
        assertFalse(arcade.contains("/*PACMAN_CSS*/"))
        assertFalse(arcade.contains("/*CHESS_JS*/"))
        assertFalse(arcade.contains("/*CHESS_STATS_JSON*/{}"))
        assertFalse(arcade.contains("/*CHESS_ART_JSON*/{}"))
        assertTrue(File(assetsRoot, "art/chess-backdrop.jpg").exists())
        assertTrue(File(assetsRoot, "art/chess-emblem.jpg").exists())
        assertTrue(File(assetsRoot, "art/enemy-scout.webp").exists())
        assertTrue(File(assetsRoot, "art/enemy-boss.webp").exists())
        assertTrue(arcade.contains("\"arcade_only\":true"))
        assertTrue(arcade.contains("\"work_mode\":false"))

        val offline = PageRenderer.renderFromLoader("offline", data, "https://example.com", readAsset = loader)
        assertTrue(offline.contains("https://example.com"))
        assertFalse(offline.contains("/*PACMAN_JS*/"))
        assertFalse(offline.contains("/*ARCADE_BG_DATA_URI*/"))

        val settings = PageRenderer.renderFromLoader("settings", data, "", readAsset = loader)
        assertTrue(settings.contains("GridBridge.postMessage"))
        assertFalse(settings.contains("/*BROWSER_DATA_JSON*/{}"))
    }
}
