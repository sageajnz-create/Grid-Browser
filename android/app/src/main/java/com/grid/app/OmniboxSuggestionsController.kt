package com.grid.app

import android.content.Context
import android.graphics.Color
import android.graphics.Typeface
import android.text.TextUtils
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.widget.FrameLayout
import android.widget.HorizontalScrollView
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import androidx.core.graphics.ColorUtils
import java.util.Locale

enum class SuggestionKind {
    SEARCH,
    BOOKMARK,
    HISTORY
}

data class OmniboxSuggestion(
    val kind: SuggestionKind,
    val title: String,
    val subtitle: String,
    val url: String,
    val insertText: String
)

object OmniboxFormatter {

    fun formatDisplayUrl(url: String): String {
        val trimmed = url.trim()
        if (trimmed.isEmpty() || trimmed == "grid://newtab" || trimmed == "pacbrowse://newtab") {
            return ""
        }
        if (trimmed.startsWith("grid://") || trimmed.startsWith("pacbrowse://")) {
            val rawPath = trimmed.removePrefix("grid://").removePrefix("pacbrowse://")
            val path = rawPath.substringBefore('?').substringBefore('#').trimStart('/')
            val rawQuery = rawPath.substringAfter('?', "").substringBefore('#')
            return when (path) {
                "", "newtab", "home" -> ""
                "search" -> {
                    val q = BrowserData.extractQueryParam(rawQuery, "q")?.trim().orEmpty()
                    q.ifEmpty { "Grid Search" }
                }
                "settings" -> "Grid Settings"
                "bookmarks" -> "Bookmarks"
                "history" -> "History"
                "downloads" -> "Downloads"
                "arcade" -> "Grid Arcade"
                "offline" -> "Offline"
                else -> "grid://$path"
            }
        }
        return extractCleanHost(trimmed)
    }

    fun extractCleanHost(url: String): String {
        val trimmed = url.trim()
        if (trimmed.isEmpty()) return ""
        val withoutScheme = trimmed
            .substringAfter("://", trimmed)
            .substringBefore('/')
            .substringBefore('?')
            .substringBefore('#')
            .substringAfterLast('@')
        val host = withoutScheme.lowercase(Locale.US).removePrefix("www.")
        return host.ifBlank { trimmed }
    }

    fun buildSuggestions(
        rawQuery: String,
        bookmarks: List<Bookmark>,
        history: List<HistoryEntry>,
        searchEngine: String,
        maxItems: Int = 6,
        remoteSuggestions: List<OmniboxSuggestion> = emptyList()
    ): List<OmniboxSuggestion> {
        val query = rawQuery.trim()
        val results = mutableListOf<OmniboxSuggestion>()
        val seenUrls = mutableSetOf<String>()

        if (query.isEmpty()) {
            // Top bookmarks first, then recent history
            for (bm in bookmarks.take(maxItems)) {
                if (seenUrls.add(bm.url)) {
                    results.add(
                        OmniboxSuggestion(
                            kind = SuggestionKind.BOOKMARK,
                            title = bm.title.ifBlank { extractCleanHost(bm.url) },
                            subtitle = extractCleanHost(bm.url),
                            url = bm.url,
                            insertText = bm.url
                        )
                    )
                }
            }
            for (entry in history) {
                if (results.size >= maxItems) break
                if (seenUrls.add(entry.url)) {
                    results.add(
                        OmniboxSuggestion(
                            kind = SuggestionKind.HISTORY,
                            title = entry.title.ifBlank { extractCleanHost(entry.url) },
                            subtitle = extractCleanHost(entry.url),
                            url = entry.url,
                            insertText = entry.url
                        )
                    )
                }
            }
            return results
        }

        val q = query.lowercase(Locale.US)
        val looksLikeUrl = !query.contains(' ') && query.contains('.') &&
            !query.startsWith('.') && !query.endsWith('.')
        if (looksLikeUrl || query.startsWith("http://") || query.startsWith("https://") ||
            query.startsWith("grid://")
        ) {
            val resolved = BrowserData.resolveOmniboxInput(query, searchEngine)
            if (seenUrls.add(resolved)) {
                results.add(
                    OmniboxSuggestion(
                        kind = SuggestionKind.SEARCH,
                        title = query,
                        subtitle = "Go to site",
                        url = resolved,
                        insertText = query
                    )
                )
            }
        } else {
            val searchUrl = BrowserData.searchUrl(query, searchEngine)
            val engineLabel = if (searchEngine.equals("grid", ignoreCase = true)) {
                "Grid"
            } else {
                searchEngine.replaceFirstChar { it.uppercase(Locale.US) }
            }
            seenUrls.add(searchUrl)
            results.add(
                OmniboxSuggestion(
                    kind = SuggestionKind.SEARCH,
                    title = query,
                    subtitle = "Search with $engineLabel",
                    url = searchUrl,
                    insertText = query
                )
            )
        }

        // Surface instant calc / unit previews immediately beneath the primary search action.
        val instantRemote = remoteSuggestions.filter { it.title.startsWith("=") || it.subtitle == "Color" }
        val queryRemote = remoteSuggestions.filterNot { it.title.startsWith("=") || it.subtitle == "Color" }
        for (item in instantRemote) {
            if (results.size >= maxItems) break
            results.add(item)
        }

        for (bm in bookmarks) {
            if (results.size >= maxItems) break
            if (bm.title.lowercase(Locale.US).contains(q) || bm.url.lowercase(Locale.US).contains(q)) {
                if (seenUrls.add(bm.url)) {
                    results.add(
                        OmniboxSuggestion(
                            kind = SuggestionKind.BOOKMARK,
                            title = bm.title.ifBlank { extractCleanHost(bm.url) },
                            subtitle = extractCleanHost(bm.url),
                            url = bm.url,
                            insertText = bm.url
                        )
                    )
                }
            }
        }

        for (entry in history) {
            if (results.size >= maxItems) break
            if (entry.title.lowercase(Locale.US).contains(q) || entry.url.lowercase(Locale.US).contains(q)) {
                if (seenUrls.add(entry.url)) {
                    results.add(
                        OmniboxSuggestion(
                            kind = SuggestionKind.HISTORY,
                            title = entry.title.ifBlank { extractCleanHost(entry.url) },
                            subtitle = extractCleanHost(entry.url),
                            url = entry.url,
                            insertText = entry.url
                        )
                    )
                }
            }
        }

        val seenRemoteTitles = mutableSetOf(q)
        for (item in queryRemote) {
            if (results.size >= maxItems) break
            val key = item.title.trim().lowercase(Locale.US)
            if (key.isNotEmpty() && seenRemoteTitles.add(key) && seenUrls.add(item.url)) {
                results.add(item)
            }
        }

        return results
    }
}

class OmniboxSuggestionsController(
    private val context: Context,
    private val overlay: FrameLayout,
    private val onNavigate: (String) -> Unit,
    private val onInsertText: (String) -> Unit,
    private val onCopyUrl: (String) -> Unit,
    private val onShareUrl: (String, String) -> Unit,
    private val onEditCurrentUrl: (String) -> Unit,
    private val onDismiss: () -> Unit
) {

    fun isVisible(): Boolean = overlay.visibility == View.VISIBLE

    fun hide() {
        if (overlay.visibility != View.GONE) {
            overlay.visibility = View.GONE
            overlay.removeAllViews()
        }
    }

    fun show(
        query: String,
        currentUrl: String,
        currentTitle: String,
        bookmarks: List<Bookmark>,
        history: List<HistoryEntry>,
        searchEngine: String,
        pal: AndroidThemePalette,
        anchorBottom: Boolean,
        remoteSuggestions: List<OmniboxSuggestion> = emptyList()
    ) {
        overlay.removeAllViews()
        overlay.setBackgroundColor(ColorUtils.setAlphaComponent(Color.BLACK, if (pal.isLight) 60 else 135))
        overlay.setOnClickListener { onDismiss() }

        val card = LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            background = ThemePalette.makeRoundedBox(context, pal.sheetBg, pal.border, 20f, 1f)
            elevation = ThemePalette.dpF(context, 12f)
            val padH = ThemePalette.dp(context, 12)
            val padV = ThemePalette.dp(context, 12)
            setPadding(padH, padV, padH, padV)
            isClickable = true
            isFocusable = false
        }

        val showCurrentCard = (currentUrl.startsWith("http://") || currentUrl.startsWith("https://")) &&
            (query.isBlank() || query.trim() == currentUrl)

        if (showCurrentCard) {
            card.addView(buildCurrentPageCard(currentTitle, currentUrl, pal))
            card.addView(buildSpacer(10))
        }

        val effectiveQuery = if (query.trim() == currentUrl) "" else query
        val suggestions = OmniboxFormatter.buildSuggestions(
            rawQuery = effectiveQuery,
            bookmarks = bookmarks,
            history = history,
            searchEngine = searchEngine,
            maxItems = if (remoteSuggestions.isNotEmpty()) 8 else 6,
            remoteSuggestions = remoteSuggestions
        )

        if (effectiveQuery.isEmpty() && bookmarks.isNotEmpty()) {
            // Quick bookmark chips strip
            card.addView(buildSectionLabel("Bookmarks", pal))
            card.addView(buildBookmarkChipsRow(bookmarks.take(8), pal))
            val historyItems = suggestions.filter { it.kind == SuggestionKind.HISTORY }.take(4)
            if (historyItems.isNotEmpty()) {
                card.addView(buildSpacer(10))
                card.addView(buildSectionLabel("Recent", pal))
                historyItems.forEach { card.addView(buildSuggestionRow(it, pal)) }
            }
        } else {
            suggestions.forEach { card.addView(buildSuggestionRow(it, pal)) }
        }

        if (card.childCount == 0) {
            val emptyTv = TextView(context).apply {
                text = "Type a web address or search query"
                textSize = 13f
                setTextColor(pal.muted)
                gravity = Gravity.CENTER
                setPadding(0, ThemePalette.dp(context, 14), 0, ThemePalette.dp(context, 14))
            }
            card.addView(emptyTv)
        }

        val scroll = ScrollView(context).apply {
            isVerticalScrollBarEnabled = false
            addView(card)
        }
        val lp = FrameLayout.LayoutParams(
            ViewGroup.LayoutParams.MATCH_PARENT,
            ViewGroup.LayoutParams.WRAP_CONTENT
        ).apply {
            val m = ThemePalette.dp(context, 10)
            setMargins(m, m, m, m)
            gravity = if (anchorBottom) Gravity.BOTTOM else Gravity.TOP
        }
        overlay.addView(scroll, lp)
        overlay.visibility = View.VISIBLE
    }

    private fun buildCurrentPageCard(title: String, url: String, pal: AndroidThemePalette): View {
        val row = LinearLayout(context).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            background = ThemePalette.makeRoundedBox(context, pal.cardBg, pal.border, 14f, 1f)
            setPadding(
                ThemePalette.dp(context, 12),
                ThemePalette.dp(context, 10),
                ThemePalette.dp(context, 8),
                ThemePalette.dp(context, 10)
            )
        }

        val globe = ImageView(context).apply {
            setImageResource(R.drawable.ic_lock.takeIf { url.startsWith("https://") } ?: R.drawable.ic_globe)
            ThemePalette.applyTint(this, if (url.startsWith("https://")) pal.shieldGreen else pal.muted)
            layoutParams = LinearLayout.LayoutParams(ThemePalette.dp(context, 18), ThemePalette.dp(context, 18))
        }
        row.addView(globe)

        val textCol = LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f).apply {
                marginStart = ThemePalette.dp(context, 10)
                marginEnd = ThemePalette.dp(context, 6)
            }
        }
        textCol.addView(TextView(context).apply {
            text = title.ifBlank { OmniboxFormatter.extractCleanHost(url) }
            textSize = 13.5f
            setTypeface(null, Typeface.BOLD)
            setTextColor(pal.text)
            singleLine(this)
        })
        textCol.addView(TextView(context).apply {
            text = OmniboxFormatter.extractCleanHost(url)
            textSize = 11.5f
            setTextColor(pal.muted)
            singleLine(this)
        })
        row.addView(textCol)

        row.addView(makeIconAction(R.drawable.ic_copy, "Copy link", pal) { onCopyUrl(url) })
        row.addView(makeIconAction(R.drawable.ic_share, "Share link", pal) { onShareUrl(title, url) })
        row.addView(makeIconAction(R.drawable.ic_edit, "Edit URL", pal) { onEditCurrentUrl(url) })
        return row
    }

    private fun buildBookmarkChipsRow(bookmarks: List<Bookmark>, pal: AndroidThemePalette): View {
        val scroll = HorizontalScrollView(context).apply {
            isHorizontalScrollBarEnabled = false
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT
            ).apply { topMargin = ThemePalette.dp(context, 6) }
        }
        val strip = LinearLayout(context).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
        }
        for (bm in bookmarks) {
            val chip = LinearLayout(context).apply {
                orientation = LinearLayout.HORIZONTAL
                gravity = Gravity.CENTER_VERTICAL
                background = ThemePalette.makeRippleBox(context, pal.cardBg, pal.border, pal.ripple, 12f, 1f)
                setPadding(
                    ThemePalette.dp(context, 12),
                    ThemePalette.dp(context, 8),
                    ThemePalette.dp(context, 12),
                    ThemePalette.dp(context, 8)
                )
                isClickable = true
                isFocusable = true
                layoutParams = LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.WRAP_CONTENT,
                    ViewGroup.LayoutParams.WRAP_CONTENT
                ).apply { marginEnd = ThemePalette.dp(context, 8) }
                setOnClickListener { onNavigate(bm.url) }
            }
            chip.addView(ImageView(context).apply {
                setImageResource(R.drawable.ic_star)
                ThemePalette.applyTint(this, pal.accent)
                layoutParams = LinearLayout.LayoutParams(ThemePalette.dp(context, 14), ThemePalette.dp(context, 14))
            })
            chip.addView(TextView(context).apply {
                text = bm.title.ifBlank { OmniboxFormatter.extractCleanHost(bm.url) }
                textSize = 12.5f
                setTypeface(null, Typeface.BOLD)
                setTextColor(pal.text)
                maxWidth = ThemePalette.dp(context, 130)
                singleLine(this)
                layoutParams = LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.WRAP_CONTENT,
                    ViewGroup.LayoutParams.WRAP_CONTENT
                ).apply { marginStart = ThemePalette.dp(context, 6) }
            })
            strip.addView(chip)
        }
        scroll.addView(strip)
        return scroll
    }

    private fun buildSuggestionRow(item: OmniboxSuggestion, pal: AndroidThemePalette): View {
        val row = LinearLayout(context).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            background = ThemePalette.makeRippleBox(context, Color.TRANSPARENT, Color.TRANSPARENT, pal.ripple, 12f, 0f)
            setPadding(
                ThemePalette.dp(context, 8),
                ThemePalette.dp(context, 9),
                ThemePalette.dp(context, 4),
                ThemePalette.dp(context, 9)
            )
            isClickable = true
            isFocusable = true
            setOnClickListener { onNavigate(item.url) }
        }

        val iconBadge = FrameLayout(context).apply {
            background = ThemePalette.makeRoundedBox(
                context,
                if (item.kind == SuggestionKind.SEARCH) pal.accentSoft else pal.btnBg,
                Color.TRANSPARENT,
                999f,
                0f
            )
            layoutParams = LinearLayout.LayoutParams(ThemePalette.dp(context, 34), ThemePalette.dp(context, 34))
        }
        val iconRes = when (item.kind) {
            SuggestionKind.SEARCH -> R.drawable.ic_search
            SuggestionKind.BOOKMARK -> R.drawable.ic_star
            SuggestionKind.HISTORY -> R.drawable.ic_history
        }
        val iconTint = when (item.kind) {
            SuggestionKind.SEARCH -> pal.accent
            SuggestionKind.BOOKMARK -> pal.accent
            SuggestionKind.HISTORY -> pal.muted
        }
        iconBadge.addView(ImageView(context).apply {
            setImageResource(iconRes)
            ThemePalette.applyTint(this, iconTint)
            layoutParams = FrameLayout.LayoutParams(
                ThemePalette.dp(context, 17),
                ThemePalette.dp(context, 17),
                Gravity.CENTER
            )
        })
        row.addView(iconBadge)

        val textCol = LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f).apply {
                marginStart = ThemePalette.dp(context, 12)
                marginEnd = ThemePalette.dp(context, 6)
            }
        }
        textCol.addView(TextView(context).apply {
            text = item.title
            textSize = 14f
            setTextColor(pal.text)
            singleLine(this)
        })
        if (item.subtitle.isNotBlank()) {
            textCol.addView(TextView(context).apply {
                text = item.subtitle
                textSize = 11.5f
                setTextColor(pal.muted)
                singleLine(this)
            })
        }
        row.addView(textCol)

        row.addView(makeIconAction(R.drawable.ic_north_west, "Insert into address bar", pal) {
            onInsertText(item.insertText)
        })
        return row
    }

    private fun makeIconAction(
        iconRes: Int,
        desc: String,
        pal: AndroidThemePalette,
        onClick: () -> Unit
    ): ImageView = ImageView(context).apply {
        setImageResource(iconRes)
        ThemePalette.applyTint(this, pal.muted)
        contentDescription = desc
        val pad = ThemePalette.dp(context, 8)
        setPadding(pad, pad, pad, pad)
        background = ThemePalette.makeRippleBox(context, Color.TRANSPARENT, Color.TRANSPARENT, pal.ripple, 999f, 0f)
        layoutParams = LinearLayout.LayoutParams(ThemePalette.dp(context, 36), ThemePalette.dp(context, 36))
        isClickable = true
        isFocusable = true
        setOnClickListener { onClick() }
    }

    private fun buildSectionLabel(text: String, pal: AndroidThemePalette): TextView = TextView(context).apply {
        this.text = text.uppercase(Locale.US)
        textSize = 10.5f
        letterSpacing = 0.08f
        setTypeface(null, Typeface.BOLD)
        setTextColor(pal.muted)
        setPadding(ThemePalette.dp(context, 6), 0, 0, 0)
    }

    private fun buildSpacer(heightDp: Int): View = View(context).apply {
        layoutParams = LinearLayout.LayoutParams(
            ViewGroup.LayoutParams.MATCH_PARENT,
            ThemePalette.dp(context, heightDp)
        )
    }

    private fun singleLine(tv: TextView) {
        tv.maxLines = 1
        tv.ellipsize = TextUtils.TruncateAt.END
    }
}
