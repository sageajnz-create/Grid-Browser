package com.grid.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class OmniboxSuggestionsTest {

    @Test
    fun formatsDisplayUrlsCleanly() {
        assertEquals("", OmniboxFormatter.formatDisplayUrl("grid://newtab"))
        assertEquals("", OmniboxFormatter.formatDisplayUrl("grid://home"))
        assertEquals("", OmniboxFormatter.formatDisplayUrl(""))
        assertEquals("dragon ball z", OmniboxFormatter.formatDisplayUrl("grid://search?q=dragon+ball+z&t=all"))
        assertEquals("Grid Search", OmniboxFormatter.formatDisplayUrl("grid://search"))
        assertEquals("Grid Arcade", OmniboxFormatter.formatDisplayUrl("grid://arcade"))
        assertEquals("Grid Settings", OmniboxFormatter.formatDisplayUrl("grid://settings"))
        assertEquals("Bookmarks", OmniboxFormatter.formatDisplayUrl("grid://bookmarks"))
        assertEquals("History", OmniboxFormatter.formatDisplayUrl("grid://history"))
        assertEquals("Downloads", OmniboxFormatter.formatDisplayUrl("grid://downloads"))
        assertEquals("github.com", OmniboxFormatter.formatDisplayUrl("https://www.github.com/sageajnz-create/Grid-Browser"))
        assertEquals("en.wikipedia.org", OmniboxFormatter.formatDisplayUrl("https://en.wikipedia.org/wiki/Main_Page"))
        assertEquals("example.com:8080", OmniboxFormatter.formatDisplayUrl("http://example.com:8080/test?a=1"))
    }

    @Test
    fun buildsRankedSuggestions() {
        val bookmarks = listOf(
            Bookmark("1", "GitHub", "https://github.com", "2027-01-01 00:00", ""),
            Bookmark("2", "Wikipedia", "https://en.wikipedia.org", "2027-01-01 00:00", "")
        )
        val history = listOf(
            HistoryEntry("GitHub Docs", "https://docs.github.com", "2027-01-01 01:00"),
            HistoryEntry("GitHub", "https://github.com", "2027-01-01 01:05"),
            HistoryEntry("Rust Lang", "https://www.rust-lang.org", "2027-01-01 01:10")
        )

        val emptyResults = OmniboxFormatter.buildSuggestions("", bookmarks, history, "google", maxItems = 4)
        assertEquals(4, emptyResults.size)
        assertEquals(SuggestionKind.BOOKMARK, emptyResults[0].kind)
        assertEquals("https://github.com", emptyResults[0].url)
        // Duplicate github.com from history should be filtered out
        assertEquals(1, emptyResults.count { it.url == "https://github.com" })

        val queryResults = OmniboxFormatter.buildSuggestions("git", bookmarks, history, "duckduckgo", maxItems = 5)
        assertEquals(SuggestionKind.SEARCH, queryResults[0].kind)
        assertEquals("https://duckduckgo.com/?q=git", queryResults[0].url)
        assertTrue(queryResults.any { it.kind == SuggestionKind.BOOKMARK && it.url == "https://github.com" })
        assertTrue(queryResults.any { it.kind == SuggestionKind.HISTORY && it.url == "https://docs.github.com" })

        val domainResults = OmniboxFormatter.buildSuggestions("rust-lang.org", bookmarks, history, "google", maxItems = 5)
        assertEquals("https://rust-lang.org", domainResults[0].url)
        assertEquals("Go to site", domainResults[0].subtitle)

        val gridResults = OmniboxFormatter.buildSuggestions(
            "2+2",
            bookmarks,
            history,
            "grid",
            maxItems = 6,
            remoteSuggestions = listOf(
                OmniboxSuggestion(SuggestionKind.SEARCH, "= 4", "Calculator", "grid://search?q=2%2B2", "2+2"),
                OmniboxSuggestion(SuggestionKind.SEARCH, "2+2 equals", "Search with Grid", "grid://search?q=2%2B2+equals", "2+2 equals")
            )
        )
        assertEquals("Search with Grid", gridResults[0].subtitle)
        assertEquals("grid://search?q=2%2B2", gridResults[0].url)
        assertEquals("= 4", gridResults[1].title)
        assertTrue(gridResults.any { it.title == "2+2 equals" })
    }
}
