package com.grid.app

import android.content.Context
import android.content.res.ColorStateList
import android.content.res.Configuration
import android.graphics.Color
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.RippleDrawable
import android.graphics.drawable.StateListDrawable
import android.view.View
import android.widget.ImageView
import androidx.core.graphics.ColorUtils

data class AndroidThemePalette(
    val isLight: Boolean,
    val pageBg: Int,
    val barBg: Int,
    val surfaceBg: Int,
    val sheetBg: Int,
    val cardBg: Int,
    val pillBg: Int,
    val btnBg: Int,
    val border: Int,
    val divider: Int,
    val text: Int,
    val muted: Int,
    val accent: Int,
    val accentSoft: Int,
    val accentOnFill: Int,
    val ripple: Int,
    val shieldGreen: Int,
    val dangerRed: Int,
    val arcadePillBg: Int
)

object ThemePalette {

    data class ThemeSwatch(
        val id: String,
        val label: String,
        val darkColor: Int,
        val lightColor: Int
    )

    val swatches = listOf(
        ThemeSwatch("arcade", "Arcade", Color.parseColor("#FFD700"), Color.parseColor("#D97706")),
        ThemeSwatch("cyber", "Cyber", Color.parseColor("#F472B6"), Color.parseColor("#DB2777")),
        ThemeSwatch("emerald", "Matrix", Color.parseColor("#34D399"), Color.parseColor("#059669")),
        ThemeSwatch("crimson", "Crimson", Color.parseColor("#FB7185"), Color.parseColor("#E11D48")),
        ThemeSwatch("midnight", "Slate", Color.parseColor("#38BDF8"), Color.parseColor("#0284C7"))
    )

    fun canonicalThemeName(raw: String): String = when (raw) {
        "matrix" -> "emerald"
        "amber" -> "crimson"
        "frost" -> "midnight"
        "cyber", "emerald", "crimson", "midnight", "arcade" -> raw
        else -> "arcade"
    }

    fun isLightModeActive(context: Context, themeMode: String): Boolean = when (themeMode) {
        "light" -> true
        "system" -> (context.resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK) ==
            Configuration.UI_MODE_NIGHT_NO
        else -> false
    }

    fun resolve(context: Context, themeAccent: String, themeMode: String): AndroidThemePalette {
        val light = isLightModeActive(context, themeMode)
        val theme = canonicalThemeName(themeAccent)
        return if (!light) {
            val shield = Color.parseColor("#22C55E")
            val danger = Color.parseColor("#F43F5E")
            when (theme) {
                "cyber" -> buildDark(
                    pageBg = "#090514",
                    barBg = "#110B24",
                    surfaceBg = "#181031",
                    sheetBg = "#130C29",
                    cardBg = "#1E143D",
                    pillBg = "#1C1338",
                    btnBg = "#261A4D",
                    accent = "#F472B6",
                    text = "#F8FAFC",
                    muted = "#B2AED4",
                    arcadePill = "#CC110B24",
                    shield = shield,
                    danger = danger
                )
                "emerald" -> buildDark(
                    pageBg = "#040D09",
                    barBg = "#091710",
                    surfaceBg = "#0E2218",
                    sheetBg = "#0A1B13",
                    cardBg = "#122B1F",
                    pillBg = "#10261B",
                    btnBg = "#163526",
                    accent = "#34D399",
                    text = "#ECFDF5",
                    muted = "#87BDA6",
                    arcadePill = "#CC091710",
                    shield = shield,
                    danger = danger
                )
                "crimson" -> buildDark(
                    pageBg = "#0F0609",
                    barBg = "#1A0B11",
                    surfaceBg = "#241018",
                    sheetBg = "#1D0D13",
                    cardBg = "#2C141D",
                    pillBg = "#28121B",
                    btnBg = "#361823",
                    accent = "#FB7185",
                    text = "#FFF1F2",
                    muted = "#C9A1AA",
                    arcadePill = "#CC1A0B11",
                    shield = shield,
                    danger = danger
                )
                "midnight" -> buildDark(
                    pageBg = "#090A0D",
                    barBg = "#111318",
                    surfaceBg = "#181B22",
                    sheetBg = "#13161C",
                    cardBg = "#1E222B",
                    pillBg = "#1B1F27",
                    btnBg = "#252A35",
                    accent = "#38BDF8",
                    text = "#F8FAFC",
                    muted = "#94A3B8",
                    arcadePill = "#CC111318",
                    shield = shield,
                    danger = danger
                )
                else -> buildDark(
                    pageBg = "#080A12",
                    barBg = "#0F1320",
                    surfaceBg = "#151B2C",
                    sheetBg = "#111625",
                    cardBg = "#1B2237",
                    pillBg = "#181F32",
                    btnBg = "#222B45",
                    accent = "#FFD700",
                    text = "#F1F5F9",
                    muted = "#94A3B8",
                    arcadePill = "#CC0F1320",
                    shield = shield,
                    danger = danger
                )
            }
        } else {
            val shield = Color.parseColor("#16A34A")
            val danger = Color.parseColor("#E11D48")
            when (theme) {
                "cyber" -> buildLight(
                    pageBg = "#FAF7FC",
                    barBg = "#FFFFFF",
                    surfaceBg = "#F3ECF8",
                    sheetBg = "#FFFFFF",
                    cardBg = "#F6F0FA",
                    pillBg = "#F1EAF6",
                    btnBg = "#EFE7F5",
                    accent = "#DB2777",
                    text = "#0F172A",
                    muted = "#64748B",
                    arcadePill = "#CC110B24",
                    shield = shield,
                    danger = danger
                )
                "emerald" -> buildLight(
                    pageBg = "#F4FBF7",
                    barBg = "#FFFFFF",
                    surfaceBg = "#E9F5EE",
                    sheetBg = "#FFFFFF",
                    cardBg = "#EDF7F1",
                    pillBg = "#E7F2EC",
                    btnBg = "#E2F0E8",
                    accent = "#059669",
                    text = "#0F172A",
                    muted = "#5B6B65",
                    arcadePill = "#CC091710",
                    shield = shield,
                    danger = danger
                )
                "crimson" -> buildLight(
                    pageBg = "#FDF6F7",
                    barBg = "#FFFFFF",
                    surfaceBg = "#F8ECEE",
                    sheetBg = "#FFFFFF",
                    cardBg = "#FAF0F2",
                    pillBg = "#F5E9EC",
                    btnBg = "#F3E3E7",
                    accent = "#E11D48",
                    text = "#0F172A",
                    muted = "#6B5E62",
                    arcadePill = "#CC1A0B11",
                    shield = shield,
                    danger = danger
                )
                "midnight" -> buildLight(
                    pageBg = "#F5F9FC",
                    barBg = "#FFFFFF",
                    surfaceBg = "#EBF3F8",
                    sheetBg = "#FFFFFF",
                    cardBg = "#EFF6FA",
                    pillBg = "#E8F0F6",
                    btnBg = "#E2ECF4",
                    accent = "#0284C7",
                    text = "#0F172A",
                    muted = "#5B6B7C",
                    arcadePill = "#CC111318",
                    shield = shield,
                    danger = danger
                )
                else -> buildLight(
                    pageBg = "#F8FAFC",
                    barBg = "#FFFFFF",
                    surfaceBg = "#F1F5F9",
                    sheetBg = "#FFFFFF",
                    cardBg = "#F3F5F8",
                    pillBg = "#EEF1F5",
                    btnBg = "#E8ECF1",
                    accent = "#D97706",
                    text = "#0F172A",
                    muted = "#64748B",
                    arcadePill = "#CC0F1320",
                    shield = shield,
                    danger = danger
                )
            }
        }
    }

    private fun buildDark(
        pageBg: String,
        barBg: String,
        surfaceBg: String,
        sheetBg: String,
        cardBg: String,
        pillBg: String,
        btnBg: String,
        accent: String,
        text: String,
        muted: String,
        arcadePill: String,
        shield: Int,
        danger: Int
    ): AndroidThemePalette {
        val acc = Color.parseColor(accent)
        return AndroidThemePalette(
            isLight = false,
            pageBg = Color.parseColor(pageBg),
            barBg = Color.parseColor(barBg),
            surfaceBg = Color.parseColor(surfaceBg),
            sheetBg = Color.parseColor(sheetBg),
            cardBg = Color.parseColor(cardBg),
            pillBg = Color.parseColor(pillBg),
            btnBg = Color.parseColor(btnBg),
            border = ColorUtils.setAlphaComponent(Color.WHITE, 26),
            divider = ColorUtils.setAlphaComponent(Color.WHITE, 18),
            text = Color.parseColor(text),
            muted = Color.parseColor(muted),
            accent = acc,
            accentSoft = ColorUtils.setAlphaComponent(acc, 42),
            accentOnFill = if (ColorUtils.calculateLuminance(acc) > 0.45) Color.parseColor("#0B0D14") else Color.WHITE,
            ripple = ColorUtils.setAlphaComponent(Color.WHITE, 34),
            shieldGreen = shield,
            dangerRed = danger,
            arcadePillBg = Color.parseColor(arcadePill)
        )
    }

    private fun buildLight(
        pageBg: String,
        barBg: String,
        surfaceBg: String,
        sheetBg: String,
        cardBg: String,
        pillBg: String,
        btnBg: String,
        accent: String,
        text: String,
        muted: String,
        arcadePill: String,
        shield: Int,
        danger: Int
    ): AndroidThemePalette {
        val acc = Color.parseColor(accent)
        return AndroidThemePalette(
            isLight = true,
            pageBg = Color.parseColor(pageBg),
            barBg = Color.parseColor(barBg),
            surfaceBg = Color.parseColor(surfaceBg),
            sheetBg = Color.parseColor(sheetBg),
            cardBg = Color.parseColor(cardBg),
            pillBg = Color.parseColor(pillBg),
            btnBg = Color.parseColor(btnBg),
            border = ColorUtils.setAlphaComponent(Color.BLACK, 22),
            divider = ColorUtils.setAlphaComponent(Color.BLACK, 16),
            text = Color.parseColor(text),
            muted = Color.parseColor(muted),
            accent = acc,
            accentSoft = ColorUtils.setAlphaComponent(acc, 32),
            accentOnFill = if (ColorUtils.calculateLuminance(acc) > 0.55) Color.parseColor("#0F172A") else Color.WHITE,
            ripple = ColorUtils.setAlphaComponent(Color.BLACK, 22),
            shieldGreen = shield,
            dangerRed = danger,
            arcadePillBg = Color.parseColor(arcadePill)
        )
    }

    fun dp(context: Context, v: Int): Int =
        (v * context.resources.displayMetrics.density).toInt()

    fun dpF(context: Context, v: Float): Float =
        v * context.resources.displayMetrics.density

    fun makeRoundedBox(
        context: Context,
        fillColor: Int,
        strokeColor: Int = Color.TRANSPARENT,
        radiusDp: Float = 12f,
        strokeDp: Float = 1f
    ): GradientDrawable = GradientDrawable().apply {
        shape = GradientDrawable.RECTANGLE
        setColor(fillColor)
        if (strokeColor != Color.TRANSPARENT && strokeDp > 0f) {
            setStroke(dpF(context, strokeDp).toInt().coerceAtLeast(1), strokeColor)
        }
        cornerRadius = dpF(context, radiusDp)
    }

    fun makeTopRoundedBox(
        context: Context,
        fillColor: Int,
        strokeColor: Int = Color.TRANSPARENT,
        radiusDp: Float = 24f
    ): GradientDrawable = GradientDrawable().apply {
        shape = GradientDrawable.RECTANGLE
        setColor(fillColor)
        val r = dpF(context, radiusDp)
        cornerRadii = floatArrayOf(r, r, r, r, 0f, 0f, 0f, 0f)
        if (strokeColor != Color.TRANSPARENT) {
            setStroke(dpF(context, 1f).toInt().coerceAtLeast(1), strokeColor)
        }
    }

    fun makeRippleBox(
        context: Context,
        fillColor: Int,
        strokeColor: Int = Color.TRANSPARENT,
        rippleColor: Int,
        radiusDp: Float = 12f,
        strokeDp: Float = 1f
    ): RippleDrawable {
        val content = makeRoundedBox(context, fillColor, strokeColor, radiusDp, strokeDp)
        val mask = makeRoundedBox(context, Color.WHITE, Color.TRANSPARENT, radiusDp, 0f)
        return RippleDrawable(ColorStateList.valueOf(rippleColor), content, mask)
    }

    fun makeFocusableBox(
        context: Context,
        fillColor: Int,
        strokeColor: Int,
        focusStrokeColor: Int,
        radiusDp: Float,
        focusFillColor: Int = fillColor,
        rippleColor: Int = Color.TRANSPARENT
    ): StateListDrawable {
        val focused = makeRoundedBox(context, focusFillColor, focusStrokeColor, radiusDp, 2f)
        val normal = if (rippleColor != Color.TRANSPARENT) {
            makeRippleBox(context, fillColor, strokeColor, rippleColor, radiusDp, 1f)
        } else {
            makeRoundedBox(context, fillColor, strokeColor, radiusDp, 1f)
        }
        return StateListDrawable().apply {
            addState(intArrayOf(android.R.attr.state_focused), focused)
            addState(intArrayOf(android.R.attr.state_selected), focused)
            addState(intArrayOf(), normal)
        }
    }

    fun makeDragHandle(context: Context, color: Int): View = View(context).apply {
        background = makeRoundedBox(context, color, Color.TRANSPARENT, 999f, 0f)
    }

    fun applyTint(imageView: ImageView, color: Int) {
        imageView.imageTintList = ColorStateList.valueOf(color)
    }
}
