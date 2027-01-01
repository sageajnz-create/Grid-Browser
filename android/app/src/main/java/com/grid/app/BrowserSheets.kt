package com.grid.app

import android.content.Context
import android.content.res.ColorStateList
import android.graphics.Bitmap
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.text.TextUtils
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.widget.FrameLayout
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.ProgressBar
import android.widget.ScrollView
import android.widget.TextView
import androidx.core.graphics.ColorUtils
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import com.google.android.material.bottomsheet.BottomSheetBehavior
import com.google.android.material.bottomsheet.BottomSheetDialog
import com.google.android.material.materialswitch.MaterialSwitch
import java.util.Locale

data class TabPreviewItem(
    val index: Int,
    val title: String,
    val url: String,
    val isActive: Boolean,
    val thumbnail: Bitmap?
)

class DownloadsSheetHandle(
    val dialog: BottomSheetDialog,
    private val listContainer: LinearLayout,
    private val emptyView: View,
    private val context: Context
) {
    fun refresh(
        downloads: List<DownloadEntry>,
        pal: AndroidThemePalette,
        formatBytes: (Long) -> String,
        onOpen: (DownloadEntry) -> Unit,
        onRemove: (DownloadEntry) -> Unit
    ) {
        listContainer.removeAllViews()
        if (downloads.isEmpty()) {
            emptyView.visibility = View.VISIBLE
            return
        }
        emptyView.visibility = View.GONE
        val dp = { v: Int -> ThemePalette.dp(context, v) }

        for (dl in downloads) {
            val card = LinearLayout(context).apply {
                orientation = LinearLayout.VERTICAL
                background = ThemePalette.makeRoundedBox(context, pal.cardBg, pal.border, 16f, 1f)
                setPadding(dp(12), dp(12), dp(10), dp(12))
                layoutParams = LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT,
                    ViewGroup.LayoutParams.WRAP_CONTENT
                ).apply { bottomMargin = dp(8) }
            }

            val topRow = LinearLayout(context).apply {
                orientation = LinearLayout.HORIZONTAL
                gravity = Gravity.CENTER_VERTICAL
            }

            val badge = FrameLayout(context).apply {
                val bgCol = when (dl.status) {
                    "completed" -> ColorUtils.setAlphaComponent(pal.shieldGreen, 38)
                    "failed" -> ColorUtils.setAlphaComponent(pal.dangerRed, 38)
                    else -> pal.accentSoft
                }
                background = ThemePalette.makeRoundedBox(context, bgCol, Color.TRANSPARENT, 12f, 0f)
                layoutParams = LinearLayout.LayoutParams(dp(38), dp(38))
            }
            badge.addView(ImageView(context).apply {
                setImageResource(
                    when (dl.status) {
                        "completed" -> R.drawable.ic_check
                        "failed" -> R.drawable.ic_close
                        else -> R.drawable.ic_download
                    }
                )
                ThemePalette.applyTint(
                    this,
                    when (dl.status) {
                        "completed" -> pal.shieldGreen
                        "failed" -> pal.dangerRed
                        else -> pal.accent
                    }
                )
                layoutParams = FrameLayout.LayoutParams(dp(18), dp(18), Gravity.CENTER)
            })
            topRow.addView(badge)

            val meta = LinearLayout(context).apply {
                orientation = LinearLayout.VERTICAL
                layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f).apply {
                    marginStart = dp(12)
                    marginEnd = dp(8)
                }
            }
            meta.addView(TextView(context).apply {
                text = dl.filename
                textSize = 13.5f
                setTypeface(null, Typeface.BOLD)
                setTextColor(pal.text)
                maxLines = 1
                ellipsize = TextUtils.TruncateAt.MIDDLE
            })
            val pct = if (dl.totalBytes > 0) ((dl.receivedBytes * 100) / dl.totalBytes).toInt().coerceIn(0, 100) else 0
            meta.addView(TextView(context).apply {
                text = when (dl.status) {
                    "completed" -> "Completed • ${formatBytes(dl.totalBytes.coerceAtLeast(dl.receivedBytes))}"
                    "failed" -> "Download failed"
                    else -> "Downloading $pct% • ${formatBytes(dl.receivedBytes)}"
                }
                textSize = 11.5f
                setTextColor(if (dl.status == "failed") pal.dangerRed else pal.muted)
            })
            topRow.addView(meta)

            if (dl.status == "completed") {
                topRow.addView(TextView(context).apply {
                    text = "Open"
                    textSize = 12f
                    setTypeface(null, Typeface.BOLD)
                    setTextColor(pal.accentOnFill)
                    background = ThemePalette.makeRippleBox(context, pal.accent, Color.TRANSPARENT, pal.ripple, 999f, 0f)
                    setPadding(dp(14), dp(7), dp(14), dp(7))
                    isClickable = true
                    isFocusable = true
                    setOnClickListener { onOpen(dl) }
                })
            }

            topRow.addView(ImageView(context).apply {
                setImageResource(R.drawable.ic_close)
                ThemePalette.applyTint(this, pal.muted)
                contentDescription = "Remove download"
                setPadding(dp(8), dp(8), dp(8), dp(8))
                background = ThemePalette.makeRippleBox(context, Color.TRANSPARENT, Color.TRANSPARENT, pal.ripple, 999f, 0f)
                layoutParams = LinearLayout.LayoutParams(dp(34), dp(34)).apply { marginStart = dp(4) }
                isClickable = true
                isFocusable = true
                setOnClickListener { onRemove(dl) }
            })
            card.addView(topRow)

            if (dl.status == "in_progress") {
                card.addView(ProgressBar(context, null, android.R.attr.progressBarStyleHorizontal).apply {
                    max = 100
                    isIndeterminate = dl.totalBytes <= 0
                    progress = pct
                    progressTintList = android.content.res.ColorStateList.valueOf(pal.accent)
                    progressBackgroundTintList = android.content.res.ColorStateList.valueOf(pal.btnBg)
                    layoutParams = LinearLayout.LayoutParams(
                        ViewGroup.LayoutParams.MATCH_PARENT,
                        dp(4)
                    ).apply { topMargin = dp(10) }
                })
            }

            listContainer.addView(card)
        }
    }
}

object BrowserSheets {

    private fun createSheet(context: Context, pal: AndroidThemePalette): Pair<BottomSheetDialog, LinearLayout> {
        val dialog = BottomSheetDialog(context, R.style.ThemeOverlay_Grid_BottomSheetDialog)
        val root = LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            background = ThemePalette.makeTopRoundedBox(context, pal.sheetBg, pal.border, 24f)
            val padH = ThemePalette.dp(context, 16)
            val baseTop = ThemePalette.dp(context, 10)
            val baseBottom = ThemePalette.dp(context, 20)
            setPadding(padH, baseTop, padH, baseBottom)
            ViewCompat.setOnApplyWindowInsetsListener(this) { v, insets ->
                val navBottom = insets.getInsets(WindowInsetsCompat.Type.systemBars()).bottom
                v.setPadding(padH, baseTop, padH, baseBottom + navBottom)
                insets
            }
        }
        val handle = ThemePalette.makeDragHandle(context, ColorUtils.setAlphaComponent(pal.muted, 90))
        root.addView(handle, LinearLayout.LayoutParams(ThemePalette.dp(context, 38), ThemePalette.dp(context, 4)).apply {
            gravity = Gravity.CENTER_HORIZONTAL
            bottomMargin = ThemePalette.dp(context, 14)
        })
        dialog.setOnShowListener {
            dialog.findViewById<View>(com.google.android.material.R.id.design_bottom_sheet)?.let { sheet ->
                sheet.setBackgroundColor(Color.TRANSPARENT)
                BottomSheetBehavior.from(sheet).apply {
                    state = BottomSheetBehavior.STATE_EXPANDED
                    skipCollapsed = true
                }
            }
        }
        return dialog to root
    }

    fun showMainMenuSheet(
        context: Context,
        palProvider: () -> AndroidThemePalette,
        currentTitle: String,
        currentUrl: String,
        isBookmarked: Boolean,
        isWorkMode: Boolean,
        desktopSite: Boolean,
        themeAccent: String,
        themeMode: String,
        bottomAddressBar: Boolean,
        isTv: Boolean,
        downloadsCount: Int,
        activeDownloads: Int,
        versionName: String,
        onToggleBookmark: () -> Unit,
        onShare: () -> Unit,
        onCopyUrl: () -> Unit,
        onNewTab: () -> Unit,
        onBookmarks: () -> Unit,
        onHistory: () -> Unit,
        onDownloads: () -> Unit,
        onFindInPage: () -> Unit,
        onToggleDesktop: () -> Unit,
        onToggleArcade: () -> Unit,
        onSettings: () -> Unit,
        onSelectThemeAccent: (String) -> Unit,
        onSelectThemeMode: (String) -> Unit,
        onToggleAddressBarPos: () -> Unit,
        onExportSave: () -> Unit,
        onImportSave: () -> Unit,
        onCheckUpdates: () -> Unit
    ): BottomSheetDialog {
        val dp = { v: Int -> ThemePalette.dp(context, v) }
        val pal = palProvider()
        val (dialog, root) = createSheet(context, pal)
        val scroll = ScrollView(context).apply { isVerticalScrollBarEnabled = false }
        val body = LinearLayout(context).apply { orientation = LinearLayout.VERTICAL }
        scroll.addView(body)
        root.addView(scroll)

        fun rebuildContent(
            curAccent: String,
            curMode: String,
            curBottom: Boolean,
            curBookmarked: Boolean
        ) {
            val p = palProvider()
            root.background = ThemePalette.makeTopRoundedBox(context, p.sheetBg, p.border, 24f)
            body.removeAllViews()
            var bmState = curBookmarked

            // Page Header Card (when on a web page)
            val isWebPage = currentUrl.startsWith("http://") || currentUrl.startsWith("https://")
            if (isWebPage) {
                val header = LinearLayout(context).apply {
                    orientation = LinearLayout.HORIZONTAL
                    gravity = Gravity.CENTER_VERTICAL
                    background = ThemePalette.makeRoundedBox(context, p.cardBg, p.border, 16f, 1f)
                    setPadding(dp(14), dp(10), dp(8), dp(10))
                    layoutParams = LinearLayout.LayoutParams(
                        ViewGroup.LayoutParams.MATCH_PARENT,
                        ViewGroup.LayoutParams.WRAP_CONTENT
                    ).apply { bottomMargin = dp(14) }
                }
                val textCol = LinearLayout(context).apply {
                    orientation = LinearLayout.VERTICAL
                    layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f).apply {
                        marginEnd = dp(8)
                    }
                }
                textCol.addView(TextView(context).apply {
                    text = currentTitle.ifBlank { OmniboxFormatter.extractCleanHost(currentUrl) }
                    textSize = 14f
                    setTypeface(null, Typeface.BOLD)
                    setTextColor(p.text)
                    maxLines = 1
                    ellipsize = TextUtils.TruncateAt.END
                })
                textCol.addView(TextView(context).apply {
                    text = OmniboxFormatter.extractCleanHost(currentUrl)
                    textSize = 11.5f
                    setTextColor(p.muted)
                    maxLines = 1
                    ellipsize = TextUtils.TruncateAt.END
                })
                header.addView(textCol)

                val starBtn = ImageView(context)
                fun updateStar() {
                    starBtn.setImageResource(if (bmState) R.drawable.ic_star else R.drawable.ic_star_border)
                    ThemePalette.applyTint(starBtn, if (bmState) p.accent else p.text)
                }
                starBtn.apply {
                    contentDescription = "Bookmark page"
                    setPadding(dp(8), dp(8), dp(8), dp(8))
                    background = ThemePalette.makeRippleBox(context, Color.TRANSPARENT, Color.TRANSPARENT, p.ripple, 999f, 0f)
                    layoutParams = LinearLayout.LayoutParams(dp(38), dp(38))
                    isClickable = true
                    isFocusable = true
                    setOnClickListener {
                        bmState = !bmState
                        updateStar()
                        onToggleBookmark()
                    }
                }
                updateStar()
                header.addView(starBtn)

                header.addView(makeSmallHeaderIcon(context, R.drawable.ic_share, "Share", p) {
                    dialog.dismiss()
                    onShare()
                })
                header.addView(makeSmallHeaderIcon(context, R.drawable.ic_copy, "Copy link", p) {
                    dialog.dismiss()
                    onCopyUrl()
                })
                body.addView(header)
            }

            // 4x2 Quick Action Tile Grid
            val row1 = LinearLayout(context).apply {
                orientation = LinearLayout.HORIZONTAL
                layoutParams = LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT,
                    ViewGroup.LayoutParams.WRAP_CONTENT
                ).apply { bottomMargin = dp(8) }
            }
            val row2 = LinearLayout(context).apply {
                orientation = LinearLayout.HORIZONTAL
                layoutParams = LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT,
                    ViewGroup.LayoutParams.WRAP_CONTENT
                ).apply { bottomMargin = dp(14) }
            }

            fun addTile(
                parent: LinearLayout,
                iconRes: Int,
                label: String,
                pTheme: AndroidThemePalette,
                accentStyle: Boolean = false,
                badgeText: String? = null,
                badgeColor: Int = pTheme.accent,
                onClick: () -> Unit
            ) {
                val fill = if (accentStyle) pTheme.accentSoft else pTheme.cardBg
                val stroke = if (accentStyle) ColorUtils.setAlphaComponent(pTheme.accent, 110) else pTheme.border
                val iconTint = if (accentStyle) pTheme.accent else pTheme.text
                val textCol = if (accentStyle) pTheme.accent else pTheme.text

                val tile = FrameLayout(context).apply {
                    background = ThemePalette.makeFocusableBox(
                        context, fill, stroke, pTheme.accent, 16f, pTheme.btnBg, pTheme.ripple
                    )
                    layoutParams = LinearLayout.LayoutParams(0, dp(72), 1f).apply {
                        marginStart = dp(3)
                        marginEnd = dp(3)
                    }
                    isClickable = true
                    isFocusable = true
                    setOnClickListener {
                        dialog.dismiss()
                        onClick()
                    }
                }

                val inner = LinearLayout(context).apply {
                    orientation = LinearLayout.VERTICAL
                    gravity = Gravity.CENTER
                    layoutParams = FrameLayout.LayoutParams(
                        ViewGroup.LayoutParams.MATCH_PARENT,
                        ViewGroup.LayoutParams.MATCH_PARENT
                    )
                }
                inner.addView(ImageView(context).apply {
                    setImageResource(iconRes)
                    ThemePalette.applyTint(this, iconTint)
                    layoutParams = LinearLayout.LayoutParams(dp(22), dp(22))
                })
                inner.addView(TextView(context).apply {
                    text = label
                    textSize = 11f
                    setTypeface(null, if (accentStyle) Typeface.BOLD else Typeface.NORMAL)
                    setTextColor(textCol)
                    maxLines = 1
                    ellipsize = TextUtils.TruncateAt.END
                    layoutParams = LinearLayout.LayoutParams(
                        ViewGroup.LayoutParams.WRAP_CONTENT,
                        ViewGroup.LayoutParams.WRAP_CONTENT
                    ).apply { topMargin = dp(6) }
                })
                tile.addView(inner)

                if (!badgeText.isNullOrBlank()) {
                    tile.addView(TextView(context).apply {
                        text = badgeText
                        textSize = 9f
                        setTypeface(null, Typeface.BOLD)
                        setTextColor(pTheme.accentOnFill)
                        background = ThemePalette.makeRoundedBox(context, badgeColor, Color.TRANSPARENT, 999f, 0f)
                        setPadding(dp(5), dp(1), dp(5), dp(1))
                        layoutParams = FrameLayout.LayoutParams(
                            ViewGroup.LayoutParams.WRAP_CONTENT,
                            ViewGroup.LayoutParams.WRAP_CONTENT,
                            Gravity.TOP or Gravity.END
                        ).apply {
                            topMargin = dp(6)
                            marginEnd = dp(6)
                        }
                    })
                }
                parent.addView(tile)
            }

            addTile(row1, R.drawable.ic_add, "New Tab", p) { onNewTab() }
            addTile(row1, R.drawable.ic_bookmarks, "Bookmarks", p) { onBookmarks() }
            addTile(row1, R.drawable.ic_history, "History", p) { onHistory() }
            val dlBadge = when {
                activeDownloads > 0 -> activeDownloads.toString()
                downloadsCount > 0 -> downloadsCount.coerceAtMost(99).toString()
                else -> null
            }
            addTile(
                row1,
                R.drawable.ic_download,
                "Downloads",
                p,
                badgeText = dlBadge,
                badgeColor = if (activeDownloads > 0) p.accent else p.shieldGreen
            ) { onDownloads() }

            addTile(row2, R.drawable.ic_search, "Find", p) { onFindInPage() }
            addTile(row2, R.drawable.ic_desktop, if (desktopSite) "Desktop ON" else "Desktop", p, accentStyle = desktopSite) {
                onToggleDesktop()
            }
            addTile(
                row2,
                if (isWorkMode) R.drawable.ic_gamepad else R.drawable.ic_work,
                if (isWorkMode) "Arcade" else "Work",
                p,
                accentStyle = true
            ) { onToggleArcade() }
            addTile(row2, R.drawable.ic_settings, "Settings", p) { onSettings() }

            body.addView(row1)
            body.addView(row2)

            // Quick Appearance Card (Theme Swatches + Dark/Light/Auto + Top/Bottom Bar)
            val appearCard = LinearLayout(context).apply {
                orientation = LinearLayout.VERTICAL
                background = ThemePalette.makeRoundedBox(context, p.cardBg, p.border, 16f, 1f)
                setPadding(dp(14), dp(12), dp(14), dp(12))
                layoutParams = LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT,
                    ViewGroup.LayoutParams.WRAP_CONTENT
                ).apply { bottomMargin = dp(12) }
            }

            val swatchRow = LinearLayout(context).apply {
                orientation = LinearLayout.HORIZONTAL
                gravity = Gravity.CENTER_VERTICAL
                layoutParams = LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT,
                    ViewGroup.LayoutParams.WRAP_CONTENT
                ).apply { bottomMargin = dp(12) }
            }
            swatchRow.addView(TextView(context).apply {
                text = "Theme"
                textSize = 12.5f
                setTypeface(null, Typeface.BOLD)
                setTextColor(p.muted)
                layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f)
            })
            val canonical = ThemePalette.canonicalThemeName(curAccent)
            for (sw in ThemePalette.swatches) {
                val active = canonical == sw.id
                val dotColor = if (p.isLight) sw.lightColor else sw.darkColor
                val wrap = FrameLayout(context).apply {
                    contentDescription = "${sw.label} theme"
                    layoutParams = LinearLayout.LayoutParams(dp(34), dp(34)).apply {
                        marginStart = dp(4)
                    }
                    background = if (active) {
                        ThemePalette.makeRoundedBox(context, Color.TRANSPARENT, p.text, 999f, 2f)
                    } else {
                        ThemePalette.makeRippleBox(context, Color.TRANSPARENT, Color.TRANSPARENT, p.ripple, 999f, 0f)
                    }
                    isClickable = true
                    isFocusable = true
                    setOnClickListener {
                        onSelectThemeAccent(sw.id)
                        rebuildContent(sw.id, curMode, curBottom, bmState)
                    }
                }
                val dot = FrameLayout(context).apply {
                    background = ThemePalette.makeRoundedBox(context, dotColor, Color.TRANSPARENT, 999f, 0f)
                    layoutParams = FrameLayout.LayoutParams(dp(24), dp(24), Gravity.CENTER)
                }
                if (active) {
                    dot.addView(ImageView(context).apply {
                        setImageResource(R.drawable.ic_check)
                        ThemePalette.applyTint(
                            this,
                            if (ColorUtils.calculateLuminance(dotColor) > 0.45) Color.parseColor("#0B0D14") else Color.WHITE
                        )
                        layoutParams = FrameLayout.LayoutParams(dp(14), dp(14), Gravity.CENTER)
                    })
                }
                wrap.addView(dot)
                swatchRow.addView(wrap)
            }
            appearCard.addView(swatchRow)

            // Row 2: Mode Segmented Pill + Address Bar Position Pill
            val controlsRow = LinearLayout(context).apply {
                orientation = LinearLayout.HORIZONTAL
                gravity = Gravity.CENTER_VERTICAL
            }
            val seg = LinearLayout(context).apply {
                orientation = LinearLayout.HORIZONTAL
                background = ThemePalette.makeRoundedBox(context, p.btnBg, p.border, 999f, 1f)
                setPadding(dp(3), dp(3), dp(3), dp(3))
                layoutParams = LinearLayout.LayoutParams(0, dp(36), 1f)
            }
            listOf("dark" to "Dark", "light" to "Light", "system" to "Auto").forEach { (id, lbl) ->
                val selected = curMode == id
                seg.addView(TextView(context).apply {
                    text = lbl
                    textSize = 11.5f
                    setTypeface(null, if (selected) Typeface.BOLD else Typeface.NORMAL)
                    setTextColor(if (selected) p.accentOnFill else p.text)
                    gravity = Gravity.CENTER
                    background = if (selected) {
                        ThemePalette.makeRoundedBox(context, p.accent, Color.TRANSPARENT, 999f, 0f)
                    } else {
                        ThemePalette.makeRippleBox(context, Color.TRANSPARENT, Color.TRANSPARENT, p.ripple, 999f, 0f)
                    }
                    layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.MATCH_PARENT, 1f)
                    isClickable = true
                    isFocusable = true
                    setOnClickListener {
                        onSelectThemeMode(id)
                        rebuildContent(curAccent, id, curBottom, bmState)
                    }
                })
            }
            controlsRow.addView(seg)

            if (!isTv) {
                val posBtn = LinearLayout(context).apply {
                    orientation = LinearLayout.HORIZONTAL
                    gravity = Gravity.CENTER
                    background = ThemePalette.makeRippleBox(
                        context,
                        if (curBottom) p.accentSoft else p.btnBg,
                        if (curBottom) ColorUtils.setAlphaComponent(p.accent, 110) else p.border,
                        p.ripple,
                        999f,
                        1f
                    )
                    setPadding(dp(12), 0, dp(12), 0)
                    layoutParams = LinearLayout.LayoutParams(
                        ViewGroup.LayoutParams.WRAP_CONTENT,
                        dp(36)
                    ).apply { marginStart = dp(8) }
                    isClickable = true
                    isFocusable = true
                    setOnClickListener {
                        onToggleAddressBarPos()
                        rebuildContent(curAccent, curMode, !curBottom, bmState)
                    }
                }
                posBtn.addView(ImageView(context).apply {
                    setImageResource(R.drawable.ic_vertical_align)
                    rotation = if (curBottom) 180f else 0f
                    ThemePalette.applyTint(this, if (curBottom) p.accent else p.text)
                    layoutParams = LinearLayout.LayoutParams(dp(15), dp(15))
                })
                posBtn.addView(TextView(context).apply {
                    text = if (curBottom) "Bottom" else "Top"
                    textSize = 11.5f
                    setTypeface(null, Typeface.BOLD)
                    setTextColor(if (curBottom) p.accent else p.text)
                    layoutParams = LinearLayout.LayoutParams(
                        ViewGroup.LayoutParams.WRAP_CONTENT,
                        ViewGroup.LayoutParams.WRAP_CONTENT
                    ).apply { marginStart = dp(5) }
                })
                controlsRow.addView(posBtn)
            }
            appearCard.addView(controlsRow)
            body.addView(appearCard)

            // Utilities Footer Row (Export, Import, Updates)
            val footer = LinearLayout(context).apply {
                orientation = LinearLayout.HORIZONTAL
                gravity = Gravity.CENTER_VERTICAL
            }
            fun addFooterPill(iconRes: Int, label: String, accentText: Boolean = false, onClick: () -> Unit) {
                val pill = LinearLayout(context).apply {
                    orientation = LinearLayout.HORIZONTAL
                    gravity = Gravity.CENTER
                    background = ThemePalette.makeRippleBox(context, p.cardBg, p.border, p.ripple, 12f, 1f)
                    setPadding(dp(8), dp(10), dp(8), dp(10))
                    layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f).apply {
                        marginStart = dp(3)
                        marginEnd = dp(3)
                    }
                    isClickable = true
                    isFocusable = true
                    setOnClickListener {
                        dialog.dismiss()
                        onClick()
                    }
                }
                pill.addView(ImageView(context).apply {
                    setImageResource(iconRes)
                    ThemePalette.applyTint(this, if (accentText) p.accent else p.muted)
                    layoutParams = LinearLayout.LayoutParams(dp(15), dp(15))
                })
                pill.addView(TextView(context).apply {
                    text = label
                    textSize = 11.5f
                    setTypeface(null, Typeface.BOLD)
                    setTextColor(if (accentText) p.accent else p.text)
                    maxLines = 1
                    ellipsize = TextUtils.TruncateAt.END
                    layoutParams = LinearLayout.LayoutParams(
                        ViewGroup.LayoutParams.WRAP_CONTENT,
                        ViewGroup.LayoutParams.WRAP_CONTENT
                    ).apply { marginStart = dp(5) }
                })
                footer.addView(pill)
            }
            addFooterPill(R.drawable.ic_upload, "Export") { onExportSave() }
            addFooterPill(R.drawable.ic_download, "Import") { onImportSave() }
            addFooterPill(R.drawable.ic_sync, "v$versionName", accentText = true) { onCheckUpdates() }
            body.addView(footer)
        }

        rebuildContent(themeAccent, themeMode, bottomAddressBar, isBookmarked)
        dialog.setContentView(root)
        dialog.show()
        return dialog
    }

    fun showTabsSheet(
        context: Context,
        pal: AndroidThemePalette,
        tabs: List<TabPreviewItem>,
        canReopen: Boolean,
        onSelectTab: (Int) -> Unit,
        onCloseTab: (Int) -> Unit,
        onCloseAll: () -> Unit,
        onNewTab: () -> Unit,
        onReopenTab: () -> Unit
    ): BottomSheetDialog {
        val dp = { v: Int -> ThemePalette.dp(context, v) }
        val (dialog, root) = createSheet(context, pal)

        // Header
        val header = LinearLayout(context).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT
            ).apply { bottomMargin = dp(14) }
        }
        header.addView(TextView(context).apply {
            text = "Tabs (${tabs.size})"
            textSize = 18f
            setTypeface(null, Typeface.BOLD)
            setTextColor(pal.text)
            layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f)
        })
        if (canReopen) {
            header.addView(TextView(context).apply {
                text = "Reopen"
                textSize = 12f
                setTypeface(null, Typeface.BOLD)
                setTextColor(pal.text)
                background = ThemePalette.makeRippleBox(context, pal.cardBg, pal.border, pal.ripple, 999f, 1f)
                setPadding(dp(12), dp(7), dp(12), dp(7))
                layoutParams = LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.WRAP_CONTENT,
                    ViewGroup.LayoutParams.WRAP_CONTENT
                ).apply { marginEnd = dp(6) }
                isClickable = true
                isFocusable = true
                setOnClickListener {
                    dialog.dismiss()
                    onReopenTab()
                }
            })
        }
        if (tabs.size > 1) {
            header.addView(TextView(context).apply {
                text = "Close All"
                textSize = 12f
                setTextColor(pal.muted)
                setPadding(dp(8), dp(7), dp(8), dp(7))
                layoutParams = LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.WRAP_CONTENT,
                    ViewGroup.LayoutParams.WRAP_CONTENT
                ).apply { marginEnd = dp(6) }
                isClickable = true
                isFocusable = true
                setOnClickListener {
                    dialog.dismiss()
                    onCloseAll()
                }
            })
        }
        val newTabBtn = LinearLayout(context).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER
            background = ThemePalette.makeRippleBox(context, pal.accent, Color.TRANSPARENT, pal.ripple, 999f, 0f)
            setPadding(dp(12), dp(7), dp(14), dp(7))
            isClickable = true
            isFocusable = true
            setOnClickListener {
                dialog.dismiss()
                onNewTab()
            }
        }
        newTabBtn.addView(ImageView(context).apply {
            setImageResource(R.drawable.ic_add)
            ThemePalette.applyTint(this, pal.accentOnFill)
            layoutParams = LinearLayout.LayoutParams(dp(16), dp(16))
        })
        newTabBtn.addView(TextView(context).apply {
            text = "New"
            textSize = 12.5f
            setTypeface(null, Typeface.BOLD)
            setTextColor(pal.accentOnFill)
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT,
                ViewGroup.LayoutParams.WRAP_CONTENT
            ).apply { marginStart = dp(4) }
        })
        header.addView(newTabBtn)
        root.addView(header)

        // 2-Column Tab Card Grid inside ScrollView
        val scroll = ScrollView(context).apply {
            isVerticalScrollBarEnabled = false
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT
            ).apply { weight = 1f }
        }
        val grid = LinearLayout(context).apply { orientation = LinearLayout.VERTICAL }
        val maxScrollHeight = (context.resources.displayMetrics.heightPixels * 0.56f).toInt()
        scroll.addView(grid)
        root.addView(scroll, LinearLayout.LayoutParams(
            ViewGroup.LayoutParams.MATCH_PARENT,
            ViewGroup.LayoutParams.WRAP_CONTENT
        ).apply {
            // Cap height nicely when many tabs are open
            if (tabs.size > 4) height = maxScrollHeight
        })

        tabs.chunked(2).forEach { pair ->
            val row = LinearLayout(context).apply {
                orientation = LinearLayout.HORIZONTAL
                layoutParams = LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT,
                    ViewGroup.LayoutParams.WRAP_CONTENT
                ).apply { bottomMargin = dp(10) }
            }
            for (i in 0 until 2) {
                val item = pair.getOrNull(i)
                if (item == null) {
                    row.addView(View(context), LinearLayout.LayoutParams(0, 1, 1f).apply {
                        marginStart = dp(5)
                    })
                    continue
                }
                val card = LinearLayout(context).apply {
                    orientation = LinearLayout.VERTICAL
                    clipToOutline = true
                    background = ThemePalette.makeRoundedBox(
                        context,
                        pal.cardBg,
                        if (item.isActive) pal.accent else pal.border,
                        16f,
                        if (item.isActive) 2f else 1f
                    )
                    layoutParams = LinearLayout.LayoutParams(0, dp(138), 1f).apply {
                        if (i == 0) marginEnd = dp(5) else marginStart = dp(5)
                    }
                    isClickable = true
                    isFocusable = true
                    setOnClickListener {
                        dialog.dismiss()
                        onSelectTab(item.index)
                    }
                }

                // Card top header
                val cardTop = LinearLayout(context).apply {
                    orientation = LinearLayout.HORIZONTAL
                    gravity = Gravity.CENTER_VERTICAL
                    setPadding(dp(10), dp(6), dp(4), dp(6))
                    setBackgroundColor(if (item.isActive) pal.accentSoft else pal.btnBg)
                }
                val host = OmniboxFormatter.extractCleanHost(item.url)
                val initial = when {
                    item.url.startsWith("grid://") -> "G"
                    host.isNotEmpty() -> host.first().uppercaseChar().toString()
                    else -> "•"
                }
                cardTop.addView(TextView(context).apply {
                    text = initial
                    textSize = 10.5f
                    setTypeface(null, Typeface.BOLD)
                    setTextColor(if (item.isActive) pal.accentOnFill else pal.text)
                    gravity = Gravity.CENTER
                    background = ThemePalette.makeRoundedBox(
                        context,
                        if (item.isActive) pal.accent else pal.cardBg,
                        Color.TRANSPARENT,
                        6f,
                        0f
                    )
                    layoutParams = LinearLayout.LayoutParams(dp(20), dp(20))
                })
                cardTop.addView(TextView(context).apply {
                    text = item.title.ifBlank { OmniboxFormatter.formatDisplayUrl(item.url).ifBlank { "New Tab" } }
                    textSize = 12f
                    setTypeface(null, Typeface.BOLD)
                    setTextColor(pal.text)
                    maxLines = 1
                    ellipsize = TextUtils.TruncateAt.END
                    layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f).apply {
                        marginStart = dp(7)
                    }
                })
                cardTop.addView(ImageView(context).apply {
                    setImageResource(R.drawable.ic_close)
                    ThemePalette.applyTint(this, pal.muted)
                    contentDescription = "Close tab"
                    setPadding(dp(6), dp(6), dp(6), dp(6))
                    layoutParams = LinearLayout.LayoutParams(dp(28), dp(28))
                    isClickable = true
                    isFocusable = true
                    setOnClickListener {
                        dialog.dismiss()
                        onCloseTab(item.index)
                    }
                })
                card.addView(cardTop)

                // Thumbnail or crisp stylized fallback
                if (item.thumbnail != null && !item.thumbnail.isRecycled) {
                    card.addView(ImageView(context).apply {
                        setImageBitmap(item.thumbnail)
                        scaleType = ImageView.ScaleType.CENTER_CROP
                        layoutParams = LinearLayout.LayoutParams(
                            ViewGroup.LayoutParams.MATCH_PARENT,
                            0,
                            1f
                        )
                    })
                } else {
                    val fallback = LinearLayout(context).apply {
                        orientation = LinearLayout.VERTICAL
                        gravity = Gravity.CENTER
                        setPadding(dp(10), dp(8), dp(10), dp(8))
                        layoutParams = LinearLayout.LayoutParams(
                            ViewGroup.LayoutParams.MATCH_PARENT,
                            0,
                            1f
                        )
                    }
                    fallback.addView(ImageView(context).apply {
                        setImageResource(
                            if (item.url.startsWith("grid://")) R.drawable.ic_tab_layers else R.drawable.ic_globe
                        )
                        ThemePalette.applyTint(this, if (item.isActive) pal.accent else pal.muted)
                        layoutParams = LinearLayout.LayoutParams(dp(24), dp(24))
                    })
                    fallback.addView(TextView(context).apply {
                        text = OmniboxFormatter.formatDisplayUrl(item.url).ifBlank { "Grid New Tab" }
                        textSize = 11f
                        setTextColor(pal.muted)
                        maxLines = 1
                        ellipsize = TextUtils.TruncateAt.END
                        gravity = Gravity.CENTER
                        layoutParams = LinearLayout.LayoutParams(
                            ViewGroup.LayoutParams.WRAP_CONTENT,
                            ViewGroup.LayoutParams.WRAP_CONTENT
                        ).apply { topMargin = dp(6) }
                    })
                    card.addView(fallback)
                }

                row.addView(card)
            }
            grid.addView(row)
        }

        dialog.setContentView(root)
        dialog.show()
        return dialog
    }

    fun showSiteShieldSheet(
        context: Context,
        pal: AndroidThemePalette,
        url: String,
        sessionBlocked: Int,
        totalBlocked: Long,
        adblockEnabled: Boolean,
        isWhitelisted: Boolean,
        desktopSite: Boolean,
        onToggleAdblock: (Boolean) -> Unit,
        onToggleWhitelist: (String) -> Unit,
        onReload: () -> Unit,
        onShare: () -> Unit,
        onCopyUrl: () -> Unit,
        onToggleDesktop: () -> Unit
    ): BottomSheetDialog {
        val dp = { v: Int -> ThemePalette.dp(context, v) }
        val (dialog, root) = createSheet(context, pal)
        val isInternal = PageRenderer.isInternalUrl(url)
        val isHttps = url.startsWith("https://")
        val host = OmniboxFormatter.extractCleanHost(url)

        // Header: Host + Connection Security
        val top = LinearLayout(context).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT
            ).apply { bottomMargin = dp(14) }
        }
        val secBadge = FrameLayout(context).apply {
            val tint = when {
                isInternal -> pal.accent
                isHttps -> pal.shieldGreen
                else -> pal.dangerRed
            }
            background = ThemePalette.makeRoundedBox(
                context, ColorUtils.setAlphaComponent(tint, 34), Color.TRANSPARENT, 14f, 0f
            )
            layoutParams = LinearLayout.LayoutParams(dp(42), dp(42))
        }
        secBadge.addView(ImageView(context).apply {
            setImageResource(
                when {
                    isInternal -> R.drawable.ic_shield
                    isHttps -> R.drawable.ic_lock
                    else -> R.drawable.ic_globe
                }
            )
            ThemePalette.applyTint(
                this,
                when {
                    isInternal -> pal.accent
                    isHttps -> pal.shieldGreen
                    else -> pal.dangerRed
                }
            )
            layoutParams = FrameLayout.LayoutParams(dp(20), dp(20), Gravity.CENTER)
        })
        top.addView(secBadge)

        val titleCol = LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f).apply {
                marginStart = dp(12)
            }
        }
        titleCol.addView(TextView(context).apply {
            text = if (isInternal) OmniboxFormatter.formatDisplayUrl(url).ifBlank { "Grid New Tab" } else host
            textSize = 16.5f
            setTypeface(null, Typeface.BOLD)
            setTextColor(pal.text)
            maxLines = 1
            ellipsize = TextUtils.TruncateAt.END
        })
        titleCol.addView(TextView(context).apply {
            text = when {
                isInternal -> "Internal Grid page"
                isHttps -> "Secure HTTPS connection"
                else -> "Connection is not encrypted"
            }
            textSize = 12f
            setTextColor(if (isHttps && !isInternal) pal.shieldGreen else pal.muted)
        })
        top.addView(titleCol)
        root.addView(top)

        // Ghost-Shield Hero Card
        val heroCard = LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            background = ThemePalette.makeRoundedBox(context, pal.cardBg, pal.border, 18f, 1f)
            setPadding(dp(16), dp(14), dp(16), dp(14))
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT
            ).apply { bottomMargin = dp(14) }
        }

        val shieldHeader = LinearLayout(context).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
        }
        shieldHeader.addView(ImageView(context).apply {
            setImageResource(if (adblockEnabled) R.drawable.ic_shield else R.drawable.ic_shield_off)
            ThemePalette.applyTint(this, if (adblockEnabled) pal.shieldGreen else pal.muted)
            layoutParams = LinearLayout.LayoutParams(dp(22), dp(22))
        })
        val shieldText = LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f).apply {
                marginStart = dp(10)
            }
        }
        shieldText.addView(TextView(context).apply {
            text = "Ghost-Shield"
            textSize = 15f
            setTypeface(null, Typeface.BOLD)
            setTextColor(pal.text)
        })
        shieldText.addView(TextView(context).apply {
            text = if (adblockEnabled && !isWhitelisted) "Active • blocking ads & trackers"
            else if (!adblockEnabled) "Paused globally"
            else "Paused on this site"
            textSize = 11.5f
            setTextColor(pal.muted)
        })
        shieldHeader.addView(shieldText)
        val globalSwitch = MaterialSwitch(context).apply {
            isChecked = adblockEnabled
            val states = arrayOf(
                intArrayOf(android.R.attr.state_checked),
                intArrayOf()
            )
            thumbTintList = ColorStateList(
                states,
                intArrayOf(Color.WHITE, pal.muted)
            )
            trackTintList = ColorStateList(
                states,
                intArrayOf(pal.shieldGreen, pal.btnBg)
            )
            trackDecorationTintList = ColorStateList(
                states,
                intArrayOf(pal.shieldGreen, pal.border)
            )
            setOnCheckedChangeListener { _, checked ->
                onToggleAdblock(checked)
                dialog.dismiss()
            }
        }
        shieldHeader.addView(globalSwitch)
        heroCard.addView(shieldHeader)

        // Stats Strip
        val statsRow = LinearLayout(context).apply {
            orientation = LinearLayout.HORIZONTAL
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT
            ).apply { topMargin = dp(14) }
        }
        fun addStat(value: String, label: String, color: Int, marginEndDp: Int) {
            val box = LinearLayout(context).apply {
                orientation = LinearLayout.VERTICAL
                background = ThemePalette.makeRoundedBox(context, pal.btnBg, Color.TRANSPARENT, 12f, 0f)
                setPadding(dp(12), dp(10), dp(12), dp(10))
                layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f).apply {
                    marginEnd = dp(marginEndDp)
                }
            }
            box.addView(TextView(context).apply {
                text = value
                textSize = 20f
                setTypeface(null, Typeface.BOLD)
                setTextColor(color)
            })
            box.addView(TextView(context).apply {
                text = label
                textSize = 11f
                setTextColor(pal.muted)
            })
            statsRow.addView(box)
        }
        addStat(sessionBlocked.toString(), "Blocked on tab", if (adblockEnabled) pal.shieldGreen else pal.muted, 8)
        addStat(formatCount(totalBlocked), "Total blocked", pal.accent, 0)
        heroCard.addView(statsRow)

        // Per-site Whitelist toggle (only on web pages)
        if (!isInternal && host.isNotBlank()) {
            heroCard.addView(View(context).apply {
                setBackgroundColor(pal.divider)
                layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(1)).apply {
                    topMargin = dp(12)
                    bottomMargin = dp(10)
                }
            })
            val siteRow = LinearLayout(context).apply {
                orientation = LinearLayout.HORIZONTAL
                gravity = Gravity.CENTER_VERTICAL
                isClickable = true
                isFocusable = true
                setOnClickListener {
                    onToggleWhitelist(host)
                    dialog.dismiss()
                }
            }
            siteRow.addView(ImageView(context).apply {
                setImageResource(R.drawable.ic_block)
                ThemePalette.applyTint(this, if (isWhitelisted) pal.accent else pal.muted)
                layoutParams = LinearLayout.LayoutParams(dp(18), dp(18))
            })
            siteRow.addView(TextView(context).apply {
                text = if (isWhitelisted) "Resume shield on $host" else "Pause shield on $host"
                textSize = 13f
                setTypeface(null, Typeface.BOLD)
                setTextColor(if (isWhitelisted) pal.accent else pal.text)
                maxLines = 1
                ellipsize = TextUtils.TruncateAt.END
                layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f).apply {
                    marginStart = dp(10)
                }
            })
            heroCard.addView(siteRow)
        }

        root.addView(heroCard)

        // Quick Action Chips
        val chips = LinearLayout(context).apply {
            orientation = LinearLayout.HORIZONTAL
        }
        fun addChip(iconRes: Int, label: String, active: Boolean = false, onClick: () -> Unit) {
            val pill = LinearLayout(context).apply {
                orientation = LinearLayout.VERTICAL
                gravity = Gravity.CENTER
                background = ThemePalette.makeRippleBox(
                    context,
                    if (active) pal.accentSoft else pal.cardBg,
                    if (active) ColorUtils.setAlphaComponent(pal.accent, 110) else pal.border,
                    pal.ripple,
                    14f,
                    1f
                )
                setPadding(dp(6), dp(10), dp(6), dp(10))
                layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f).apply {
                    marginStart = dp(3)
                    marginEnd = dp(3)
                }
                isClickable = true
                isFocusable = true
                setOnClickListener {
                    dialog.dismiss()
                    onClick()
                }
            }
            pill.addView(ImageView(context).apply {
                setImageResource(iconRes)
                ThemePalette.applyTint(this, if (active) pal.accent else pal.text)
                layoutParams = LinearLayout.LayoutParams(dp(18), dp(18))
            })
            pill.addView(TextView(context).apply {
                text = label
                textSize = 11f
                setTextColor(if (active) pal.accent else pal.text)
                layoutParams = LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.WRAP_CONTENT,
                    ViewGroup.LayoutParams.WRAP_CONTENT
                ).apply { topMargin = dp(4) }
            })
            chips.addView(pill)
        }
        addChip(R.drawable.ic_refresh, "Reload") { onReload() }
        if (!isInternal) {
            addChip(R.drawable.ic_share, "Share") { onShare() }
            addChip(R.drawable.ic_copy, "Copy") { onCopyUrl() }
        }
        addChip(R.drawable.ic_desktop, if (desktopSite) "Desktop" else "Mobile", active = desktopSite) {
            onToggleDesktop()
        }
        root.addView(chips)

        dialog.setContentView(root)
        dialog.show()
        return dialog
    }

    fun showDownloadsSheet(
        context: Context,
        pal: AndroidThemePalette,
        downloads: List<DownloadEntry>,
        formatBytes: (Long) -> String,
        onClear: () -> Unit,
        onOpenAllPage: () -> Unit,
        onOpenFile: (DownloadEntry) -> Unit,
        onRemove: (DownloadEntry) -> Unit,
        onDismiss: () -> Unit
    ): DownloadsSheetHandle {
        val dp = { v: Int -> ThemePalette.dp(context, v) }
        val (dialog, root) = createSheet(context, pal)

        val header = LinearLayout(context).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT
            ).apply { bottomMargin = dp(12) }
        }
        header.addView(TextView(context).apply {
            text = "Downloads"
            textSize = 18f
            setTypeface(null, Typeface.BOLD)
            setTextColor(pal.text)
            layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f)
        })
        header.addView(TextView(context).apply {
            text = "Clear"
            textSize = 12.5f
            setTextColor(pal.muted)
            setPadding(dp(10), dp(6), dp(10), dp(6))
            isClickable = true
            isFocusable = true
            setOnClickListener { onClear() }
        })
        header.addView(TextView(context).apply {
            text = "Open All"
            textSize = 12f
            setTypeface(null, Typeface.BOLD)
            setTextColor(pal.accentOnFill)
            background = ThemePalette.makeRippleBox(context, pal.accent, Color.TRANSPARENT, pal.ripple, 999f, 0f)
            setPadding(dp(12), dp(7), dp(12), dp(7))
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT,
                ViewGroup.LayoutParams.WRAP_CONTENT
            ).apply { marginStart = dp(6) }
            isClickable = true
            isFocusable = true
            setOnClickListener {
                dialog.dismiss()
                onOpenAllPage()
            }
        })
        root.addView(header)

        val emptyView = LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            gravity = Gravity.CENTER
            setPadding(dp(16), dp(28), dp(16), dp(28))
            visibility = View.GONE
        }
        emptyView.addView(ImageView(context).apply {
            setImageResource(R.drawable.ic_download)
            ThemePalette.applyTint(this, pal.muted)
            alpha = 0.55f
            layoutParams = LinearLayout.LayoutParams(dp(34), dp(34))
        })
        emptyView.addView(TextView(context).apply {
            text = "No downloads yet"
            textSize = 14f
            setTextColor(pal.muted)
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT,
                ViewGroup.LayoutParams.WRAP_CONTENT
            ).apply { topMargin = dp(8) }
        })
        root.addView(emptyView)

        val listContainer = LinearLayout(context).apply { orientation = LinearLayout.VERTICAL }
        val scroll = ScrollView(context).apply {
            isVerticalScrollBarEnabled = false
            addView(listContainer)
        }
        val maxH = (context.resources.displayMetrics.heightPixels * 0.45f).toInt()
        root.addView(scroll, LinearLayout.LayoutParams(
            ViewGroup.LayoutParams.MATCH_PARENT,
            if (downloads.size > 4) maxH else ViewGroup.LayoutParams.WRAP_CONTENT
        ))

        val handle = DownloadsSheetHandle(dialog, listContainer, emptyView, context)
        handle.refresh(downloads, pal, formatBytes, onOpenFile, onRemove)

        dialog.setOnDismissListener { onDismiss() }
        dialog.setContentView(root)
        dialog.show()
        return handle
    }

    private fun makeSmallHeaderIcon(
        context: Context,
        iconRes: Int,
        desc: String,
        pal: AndroidThemePalette,
        onClick: () -> Unit
    ): ImageView = ImageView(context).apply {
        val dp = { v: Int -> ThemePalette.dp(context, v) }
        setImageResource(iconRes)
        ThemePalette.applyTint(this, pal.text)
        contentDescription = desc
        setPadding(dp(8), dp(8), dp(8), dp(8))
        background = ThemePalette.makeRippleBox(context, Color.TRANSPARENT, Color.TRANSPARENT, pal.ripple, 999f, 0f)
        layoutParams = LinearLayout.LayoutParams(dp(38), dp(38))
        isClickable = true
        isFocusable = true
        setOnClickListener { onClick() }
    }

    private fun formatCount(n: Long): String = when {
        n >= 1_000_000 -> String.format(Locale.US, "%.1fM", n / 1_000_000.0)
        n >= 1_000 -> String.format(Locale.US, "%.1fK", n / 1_000.0)
        else -> n.toString()
    }
}
