package com.grid.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class AgentEngineTest {

    @Test
    fun plansQuickDeepAcademicWritingAndFollowUpQueries() {
        val quick = GridAgentEngine.planResearchQueries("rust async runtime", "quick", "all", emptyList())
        assertEquals(listOf("rust async runtime"), quick)

        val deep = GridAgentEngine.planResearchQueries("electric cars", "deep", "all", emptyList())
        assertEquals(3, deep.size)
        assertTrue(deep[1].contains("analysis"))

        val acad = GridAgentEngine.planResearchQueries("transformer attention", "quick", "academic", emptyList())
        assertTrue(acad[0].contains("site:arxiv.org"))

        val writing = GridAgentEngine.planResearchQueries("Write a short email to my team", "quick", "writing", emptyList())
        assertTrue(writing.isEmpty())

        val hist = listOf(GridAgentEngine.HistoryTurn("tokio runtime", "Async Rust runtime"))
        val followUp = GridAgentEngine.planResearchQueries("how does it compare?", "quick", "all", hist)
        assertTrue(followUp[0].contains("tokio runtime"))
    }

    @Test
    fun extractsReadableTextAndStripsBoilerplate() {
        val html = """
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
        """.trimIndent()
        val text = GridAgentEngine.extractReadableText(html)
        assertFalse(text.contains("alert(1)"))
        assertFalse(text.contains("Accept cookies"))
        assertFalse(text.contains("All rights reserved"))
        assertTrue(text.contains("ownership and borrowing model"))
        assertTrue(text.contains("asynchronous runtime"))
    }

    @Test
    fun synthesizesCitedMarkdownAndFollowUps() {
        val sources = listOf(
            GridAgentEngine.SourceWithText(
                AgentCitation(
                    idx = 1,
                    title = "Rust Lang",
                    url = "https://rust-lang.org",
                    domain = "rust-lang.org",
                    snippet = "Rust is blazingly fast and memory-efficient with no runtime or garbage collector."
                ),
                "Rust empowers everyone to build reliable and efficient software across platforms. Its rich type system and ownership model guarantee memory safety and thread safety at compile time."
            ),
            GridAgentEngine.SourceWithText(
                AgentCitation(
                    idx = 2,
                    title = "Tokio Docs",
                    url = "https://tokio.rs",
                    domain = "tokio.rs",
                    snippet = "Tokio is an event-driven, non-blocking I/O platform for writing asynchronous applications with Rust."
                ),
                "Tokio scales seamlessly on modern multicore hardware using a work-stealing scheduler."
            )
        )
        val ans = GridAgentEngine.synthesizeNativeAnswer("rust memory safety", "deep", "code", sources)
        assertTrue(ans.contains("### Executive Summary"))
        assertTrue(ans.contains("[1]"))
        assertTrue(ans.contains("[2]"))

        val fus = GridAgentEngine.generateFollowUps(
            "rust memory safety",
            listOf("rust memory safety", "rust borrow checker"),
            "code"
        )
        assertTrue(fus.contains("rust borrow checker"))
        assertTrue(fus.none { it.equals("rust memory safety", ignoreCase = true) })
        assertTrue(fus.size >= 3)
    }

    @Test
    fun detectsCreativeAndConversationalIntent() {
        assertTrue(GridAgentEngine.isCreativeOrConversational("write me a poem about the ocean"))
        assertTrue(GridAgentEngine.isCreativeOrConversational("the meaning of life in a poem"))
        assertTrue(GridAgentEngine.isCreativeOrConversational("can you writew a poewm"))
        assertTrue(GridAgentEngine.isCreativeOrConversational("hello"))
        assertFalse(GridAgentEngine.isCreativeOrConversational("rust async runtime benchmark"))

        assertTrue(GridAgentEngine.planResearchQueries("write me a poem about the ocean", "quick", "all", emptyList()).isEmpty())
        assertTrue(GridAgentEngine.planResearchQueries("the meaning of life in a poem", "quick", "all", emptyList()).isEmpty())
        assertTrue(GridAgentEngine.planResearchQueries("anything at all", "quick", "writing", emptyList()).isEmpty())
        assertTrue(GridAgentEngine.planResearchQueries("hi", "quick", "all", emptyList()).isEmpty())

        val filtered = GridAgentEngine.synthesizeNativeAnswer(
            "the meaning of life in a poem",
            "quick",
            "all",
            emptyList(),
            "The Life of a Showgirl is the twelfth studio album by Taylor Swift released in 2025.",
            null,
            "balanced"
        )
        assertFalse(filtered.contains("Taylor Swift"))

        val poemAns = GridAgentEngine.synthesizeNativeAnswer("write me a poem about the ocean", "quick", "all", emptyList())
        assertTrue(poemAns.contains("Google Gemini"))
        assertTrue(poemAns.contains("Perplexity"))

        val hiAns = GridAgentEngine.synthesizeNativeAnswer("hello", "quick", "all", emptyList())
        assertTrue(hiAns.contains("Grid Agent"))
    }
}
