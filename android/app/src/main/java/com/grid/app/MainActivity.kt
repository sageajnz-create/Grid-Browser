package com.grid.app

import android.annotation.SuppressLint
import android.app.DownloadManager
import android.app.UiModeManager
import android.app.role.RoleManager
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.content.pm.ActivityInfo
import android.content.pm.PackageManager
import android.content.res.ColorStateList
import android.content.res.Configuration
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Environment
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.provider.Settings
import android.text.Editable
import android.text.TextWatcher
import android.view.HapticFeedbackConstants
import android.view.InputDevice
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.view.WindowManager
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputMethodManager
import android.webkit.CookieManager
import android.webkit.JavascriptInterface
import android.webkit.RenderProcessGoneDetail
import android.webkit.URLUtil
import android.webkit.ValueCallback
import android.webkit.WebChromeClient
import android.webkit.WebResourceError
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.Button
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.ProgressBar
import android.widget.TextView
import android.widget.Toast
import androidx.activity.OnBackPressedCallback
import androidx.activity.result.contract.ActivityResultContracts
import androidx.appcompat.app.AlertDialog
import androidx.appcompat.app.AppCompatActivity
import androidx.core.content.FileProvider
import androidx.core.graphics.ColorUtils
import androidx.core.graphics.Insets
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.webkit.WebViewCompat
import com.google.android.material.bottomsheet.BottomSheetDialog
import kotlin.math.abs
import org.json.JSONObject
import java.io.ByteArrayInputStream
import java.io.File
import java.net.HttpURLConnection
import java.net.URL
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean

class MainActivity : AppCompatActivity() {

    private data class TabEntry(
        val id: String,
        val webView: WebView,
        var url: String = "grid://newtab",
        var title: String = "New Tab",
        var sessionBlocked: Int = 0,
        var isLoading: Boolean = false,
        var thumbnail: Bitmap? = null
    )

    private data class ClosedTabInfo(
        val url: String,
        val title: String
    )

    private lateinit var dataFile: File
    private lateinit var data: BrowserData

    private lateinit var rootLayout: View
    private lateinit var topChromeContainer: LinearLayout
    private lateinit var bottomChromeContainer: LinearLayout
    private lateinit var chromeBar: View
    private lateinit var topChromeDivider: View
    private lateinit var bottomDivider: View
    private lateinit var bottomNavBar: LinearLayout
    private lateinit var webViewContainer: FrameLayout
    private lateinit var suggestionsOverlay: FrameLayout
    private lateinit var btnArcadeBrowseToggle: View
    private lateinit var btnArcadeBrowseIcon: ImageView
    private lateinit var btnArcadeBrowseLabel: TextView

    private lateinit var omniboxPill: View
    private lateinit var omniboxInput: EditText
    private lateinit var btnShieldWrap: View
    private lateinit var btnShieldIcon: ImageView
    private lateinit var shieldBadge: TextView
    private lateinit var btnOmniboxClear: ImageView
    private lateinit var btnOmniboxAction: ImageView

    private lateinit var tvChromeActions: View
    private lateinit var btnTvArcade: ImageView
    private lateinit var btnTvTabs: View
    private lateinit var tvTabsBadge: TextView
    private lateinit var btnTvMenu: ImageView

    private lateinit var btnNavBack: View
    private lateinit var iconNavBack: ImageView
    private lateinit var btnNavForward: View
    private lateinit var iconNavForward: ImageView
    private lateinit var btnNavArcade: View
    private lateinit var navArcadePill: View
    private lateinit var iconNavArcade: ImageView
    private lateinit var btnNavTabs: View
    private lateinit var tabsCountBadge: TextView
    private lateinit var btnNavMenu: View
    private lateinit var iconNavMenu: ImageView
    private lateinit var menuDownloadDot: View

    private lateinit var pageProgress: ProgressBar

    private lateinit var findBar: View
    private lateinit var findPill: View
    private lateinit var findIcon: ImageView
    private lateinit var findInput: EditText
    private lateinit var findCount: TextView
    private lateinit var findPrev: ImageView
    private lateinit var findNext: ImageView
    private lateinit var findClose: ImageView

    private lateinit var suggestionsController: OmniboxSuggestionsController
    private var suppressOmniboxTextWatcher = false
    private var downloadsHandle: DownloadsSheetHandle? = null
    private var activeMenuDialog: BottomSheetDialog? = null

    private val tabs = mutableListOf<TabEntry>()
    private val tabUrls = ConcurrentHashMap<String, String>()
    private val stateLock = Any()
    private val closedTabs = mutableListOf<ClosedTabInfo>()
    private var activeTabIndex = -1
    private var omniboxSuggestSeq = 0L
    private var pendingOmniboxSuggestRunnable: Runnable? = null
    @Volatile
    private var lastFailedUrl = "https://www.google.com"

    private var fileUploadCallback: ValueCallback<Array<Uri>>? = null
    private var arcadeWebView: WebView? = null
    private var agentWebBridge: AgentWebBridge? = null
    private var lastCutoutInsets: Insets = Insets.NONE
    private var downloadsSheetDialog: BottomSheetDialog? = null
    private var pendingUpdateApk: File? = null

    private val mainHandler = Handler(Looper.getMainLooper())
    private val bgExecutor = Executors.newSingleThreadExecutor()

    private val controllerScript: String by lazy {
        assets.open("controller.js").bufferedReader().use { it.readText() }
    }
    private var controllerOsk: ControllerOskOverlay? = null
    private var controllerCmd: ControllerCommandOverlay? = null
    private var ctrlStickLx = 0f
    private var ctrlStickLy = 0f
    private var ctrlStickRx = 0f
    private var ctrlStickRy = 0f
    private var ctrlHatX = 0
    private var ctrlHatY = 0
    private var ctrlLtDown = false
    private var ctrlRtDown = false
    private var ctrlAnalogTickerRunning = false
    private var ctrlHatHoldBtn: String? = null
    private var ctrlHatHoldSince = 0L
    private var ctrlHatLastFire = 0L
    private var lastDpadKeyEventAt = 0L
    private var remoteOkLongPressed = false
    private var tvModeCached: Boolean? = null

    private val analogTickRunnable = object : Runnable {
        override fun run() {
            val activeHatBtn = when {
                ctrlHatY < 0 -> "dpad_up"
                ctrlHatY > 0 -> "dpad_down"
                ctrlHatX < 0 -> "dpad_left"
                ctrlHatX > 0 -> "dpad_right"
                else -> null
            }
            val anyStick = ctrlStickLx != 0f || ctrlStickLy != 0f || ctrlStickRx != 0f || ctrlStickRy != 0f
            if (!anyStick && activeHatBtn == null) {
                ctrlAnalogTickerRunning = false
                return
            }
            if (anyStick) {
                dispatchControllerAnalog(ctrlStickLx, ctrlStickLy, ctrlStickRx, ctrlStickRy, 16)
            }
            if (activeHatBtn != null && activeHatBtn == ctrlHatHoldBtn) {
                val now = SystemClock.uptimeMillis()
                if (now - ctrlHatHoldSince >= 260L && now - ctrlHatLastFire >= 95L) {
                    ctrlHatLastFire = now
                    dispatchControllerButton(activeHatBtn, pressed = true, repeat = true)
                }
            }
            mainHandler.postDelayed(this, 16L)
        }
    }

    private val defaultBrowserLauncher = registerForActivityResult(
        ActivityResultContracts.StartActivityForResult()
    ) {
        val isDef = isDefaultBrowser()
        if (isDef) {
            toast("Grid is now your default browser!")
        }
        refreshInternalPages()
        pushDefaultBrowserStatusToPages(isDef)
    }

    private val installPermissionLauncher = registerForActivityResult(
        ActivityResultContracts.StartActivityForResult()
    ) {
        val apk = pendingUpdateApk ?: return@registerForActivityResult
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O || packageManager.canRequestPackageInstalls()) {
            pendingUpdateApk = null
            launchApkInstaller(apk)
        } else {
            toast("Enable 'Allow from this source' to install updates automatically")
        }
    }

    private val fileChooserLauncher = registerForActivityResult(
        ActivityResultContracts.StartActivityForResult()
    ) { result ->
        val uris = WebChromeClient.FileChooserParams.parseResult(result.resultCode, result.data)
        fileUploadCallback?.onReceiveValue(uris)
        fileUploadCallback = null
    }

    private val importSaveLauncher = registerForActivityResult(
        ActivityResultContracts.OpenDocument()
    ) { uri ->
        if (uri == null) return@registerForActivityResult
        try {
            val content = contentResolver.openInputStream(uri)?.bufferedReader()?.use { it.readText() }
            if (!content.isNullOrBlank() && data.importSaveJson(content)) {
                saveData()
                refreshInternalPages()
                toast("Imported Grid save!")
            } else {
                toast("Invalid .grid save file")
            }
        } catch (e: Exception) {
            toast("Import failed: ${e.message}")
        }
    }

    private val exportSaveLauncher = registerForActivityResult(
        ActivityResultContracts.CreateDocument("application/json")
    ) { uri ->
        if (uri == null) return@registerForActivityResult
        try {
            contentResolver.openOutputStream(uri)?.use { out ->
                out.write(data.toSaveJson().toByteArray())
            }
            toast("Exported Grid save!")
        } catch (e: Exception) {
            toast("Export failed: ${e.message}")
        }
    }

    private val downloadPoller = object : Runnable {
        override fun run() {
            val changed = pollActiveDownloads()
            if (changed) {
                updateDownloadsBadge()
                refreshDownloadsSheetIfOpen()
                pushDownloadsToPages()
            }
            if (data.downloads.any { it.status == "in_progress" }) {
                mainHandler.postDelayed(this, 600)
            }
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        WindowCompat.setDecorFitsSystemWindows(window, false)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            window.attributes = window.attributes.apply {
                layoutInDisplayCutoutMode =
                    WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES
            }
        }
        WindowCompat.getInsetsController(window, window.decorView).apply {
            isAppearanceLightStatusBars = false
            isAppearanceLightNavigationBars = false
        }
        setContentView(R.layout.activity_main)

        dataFile = File(filesDir, "grid_data.json")
        val legacyDataFile = File(filesDir, "pacbrowse_data.json")
        if (!dataFile.exists() && legacyDataFile.exists()) {
            try {
                legacyDataFile.copyTo(dataFile, overwrite = false)
            } catch (_: Exception) {
                dataFile = legacyDataFile
            }
        }
        data = BrowserData.loadFromFile(dataFile)
        val launchWorkMode = savedInstanceState?.getBoolean("pac_work_mode", true) ?: true
        if (data.settings.workMode != launchWorkMode) {
            data.settings.workMode = launchWorkMode
            saveData()
        }

        bindViews()
        setupSuggestionsController()
        setupControllerOverlays()
        setupWindowInsets()
        setupListeners()
        setupBackNavigation()

        val externalLaunchUrl = intent?.dataString?.takeIf {
            it.startsWith("http://") || it.startsWith("https://")
        }
        if (externalLaunchUrl != null && !data.settings.workMode) {
            data.settings.workMode = true
            saveData()
        }

        createTab(externalLaunchUrl ?: "grid://newtab", select = true)
        updateShieldUi()
        updateDownloadsBadge()
        updateThemeUi()
        applyAddressBarPosition()
        applyOrientationAndModeUi()
        updateNavButtonsState()
        if (isTvDevice()) {
            currentTab()?.webView?.requestFocus()
        }
        if (externalLaunchUrl == null) {
            mainHandler.postDelayed({ maybePromptDefaultBrowser() }, 700L)
        }
    }

    private fun isDefaultBrowser(): Boolean {
        return try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                val roleManager = getSystemService(RoleManager::class.java)
                if (roleManager != null && roleManager.isRoleAvailable(RoleManager.ROLE_BROWSER)) {
                    return roleManager.isRoleHeld(RoleManager.ROLE_BROWSER)
                }
            }
            val intent = Intent(Intent.ACTION_VIEW, Uri.parse("https://example.com"))
            val resolved = packageManager.resolveActivity(intent, PackageManager.MATCH_DEFAULT_ONLY)
            resolved?.activityInfo?.packageName == packageName
        } catch (_: Throwable) {
            false
        }
    }

    private fun requestSetDefaultBrowser() {
        try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                val roleManager = getSystemService(RoleManager::class.java)
                if (roleManager != null &&
                    roleManager.isRoleAvailable(RoleManager.ROLE_BROWSER) &&
                    !roleManager.isRoleHeld(RoleManager.ROLE_BROWSER)
                ) {
                    defaultBrowserLauncher.launch(
                        roleManager.createRequestRoleIntent(RoleManager.ROLE_BROWSER)
                    )
                    return
                }
            }
            val settingsIntent = Intent(Settings.ACTION_MANAGE_DEFAULT_APPS_SETTINGS)
            defaultBrowserLauncher.launch(settingsIntent)
        } catch (_: Throwable) {
            try {
                val fallback = Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS).apply {
                    data = Uri.fromParts("package", packageName, null)
                }
                defaultBrowserLauncher.launch(fallback)
            } catch (_: Throwable) {
                toast("Open Android Settings → Apps → Default apps to choose Grid")
            }
        }
    }

    private fun pushDefaultBrowserStatusToPages(isDefault: Boolean) {
        val msg = if (isDefault) {
            "Grid is your default browser!"
        } else {
            "Select Grid in Default browser apps to make it your default."
        }
        val js = "window.__onDefaultBrowserStatus && window.__onDefaultBrowserStatus($isDefault, ${JSONObject.quote(msg)});"
        tabs.forEach { tab ->
            if (tab.url.startsWith("grid://settings")) {
                tab.webView.evaluateJavascript(js, null)
            }
        }
    }

    private fun maybePromptDefaultBrowser() {
        if (isFinishing || isDestroyed) return
        if (data.settings.defaultBrowserPromptDismissed || isDefaultBrowser()) return
        AlertDialog.Builder(this)
            .setTitle("Make Grid your default browser?")
            .setMessage("Open web links from other apps directly in Grid with Ghost-Shield AdBlock.")
            .setPositiveButton("Set as Default") { _, _ ->
                data.settings.defaultBrowserPromptDismissed = true
                saveData()
                requestSetDefaultBrowser()
            }
            .setNegativeButton("Not Now") { _, _ ->
                data.settings.defaultBrowserPromptDismissed = true
                saveData()
            }
            .setCancelable(true)
            .show()
    }

    private fun isTvDevice(): Boolean {
        tvModeCached?.let { return it }
        val uiModeManager = getSystemService(Context.UI_MODE_SERVICE) as? UiModeManager
        val isTvUi = uiModeManager?.currentModeType == Configuration.UI_MODE_TYPE_TELEVISION
        val hasLeanback = packageManager.hasSystemFeature(PackageManager.FEATURE_LEANBACK)
        return (isTvUi || hasLeanback).also { tvModeCached = it }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        val url = intent.dataString ?: return
        if (url.startsWith("http://") || url.startsWith("https://")) {
            if (!data.settings.workMode) {
                setWorkMode(true, showToast = false)
            }
            createTab(url, select = true)
        }
    }

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        ViewCompat.requestApplyInsets(rootLayout)
        updateThemeUi()
        pushThemeToPages()
        if (!data.settings.workMode) {
            applyFullscreenSystemBars(fullscreen = true)
        }
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (hasFocus && !data.settings.workMode) {
            applyFullscreenSystemBars(fullscreen = true)
        }
    }

    override fun onResume() {
        super.onResume()
        if (!data.settings.workMode) {
            arcadeWebView?.onResume()
            arcadeWebView?.evaluateJavascript(
                "window.__enterAndroidArcade && window.__enterAndroidArcade();",
                null
            )
            applyFullscreenSystemBars(fullscreen = true)
        }
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putBoolean("pac_work_mode", data.settings.workMode)
    }

    override fun onPause() {
        super.onPause()
        mainHandler.removeCallbacks(analogTickRunnable)
        ctrlAnalogTickerRunning = false
        ctrlStickLx = 0f
        ctrlStickLy = 0f
        ctrlStickRx = 0f
        ctrlStickRy = 0f
        if (!data.settings.workMode) {
            arcadeWebView?.evaluateJavascript(
                "window.__pauseForBrowse && window.__pauseForBrowse();",
                null
            )
            arcadeWebView?.onPause()
        }
        saveData()
    }

    override fun onDestroy() {
        mainHandler.removeCallbacksAndMessages(null)
        tabs.forEach {
            it.thumbnail?.recycle()
            it.webView.destroy()
        }
        arcadeWebView?.destroy()
        arcadeWebView = null
        agentWebBridge?.destroy()
        agentWebBridge = null
        bgExecutor.shutdownNow()
        super.onDestroy()
    }

    private fun bindViews() {
        rootLayout = findViewById(R.id.root_layout)
        topChromeContainer = findViewById(R.id.top_chrome_container)
        bottomChromeContainer = findViewById(R.id.bottom_chrome_container)
        chromeBar = findViewById(R.id.chrome_bar)
        topChromeDivider = findViewById(R.id.top_chrome_divider)
        bottomDivider = findViewById(R.id.bottom_divider)
        bottomNavBar = findViewById(R.id.bottom_nav_bar)
        webViewContainer = findViewById(R.id.webview_container)
        suggestionsOverlay = findViewById(R.id.suggestions_overlay)
        btnArcadeBrowseToggle = findViewById(R.id.btn_arcade_browse_toggle)
        btnArcadeBrowseIcon = findViewById(R.id.btn_arcade_browse_icon)
        btnArcadeBrowseLabel = findViewById(R.id.btn_arcade_browse_label)

        omniboxPill = findViewById(R.id.omnibox_pill)
        omniboxInput = findViewById(R.id.omnibox_input)
        btnShieldWrap = findViewById(R.id.btn_shield_wrap)
        btnShieldIcon = findViewById(R.id.btn_shield_icon)
        shieldBadge = findViewById(R.id.shield_badge)
        btnOmniboxClear = findViewById(R.id.btn_omnibox_clear)
        btnOmniboxAction = findViewById(R.id.btn_omnibox_action)

        tvChromeActions = findViewById(R.id.tv_chrome_actions)
        btnTvArcade = findViewById(R.id.btn_tv_arcade)
        btnTvTabs = findViewById(R.id.btn_tv_tabs)
        tvTabsBadge = findViewById(R.id.tv_tabs_badge)
        btnTvMenu = findViewById(R.id.btn_tv_menu)

        btnNavBack = findViewById(R.id.btn_nav_back)
        iconNavBack = findViewById(R.id.icon_nav_back)
        btnNavForward = findViewById(R.id.btn_nav_forward)
        iconNavForward = findViewById(R.id.icon_nav_forward)
        btnNavArcade = findViewById(R.id.btn_nav_arcade)
        navArcadePill = findViewById(R.id.nav_arcade_pill)
        iconNavArcade = findViewById(R.id.icon_nav_arcade)
        btnNavTabs = findViewById(R.id.btn_nav_tabs)
        tabsCountBadge = findViewById(R.id.tabs_count_badge)
        btnNavMenu = findViewById(R.id.btn_nav_menu)
        iconNavMenu = findViewById(R.id.icon_nav_menu)
        menuDownloadDot = findViewById(R.id.menu_download_dot)

        pageProgress = findViewById(R.id.page_progress)

        findBar = findViewById(R.id.find_bar)
        findPill = findViewById(R.id.find_pill)
        findIcon = findViewById(R.id.find_icon)
        findInput = findViewById(R.id.find_input)
        findCount = findViewById(R.id.find_count)
        findPrev = findViewById(R.id.find_prev)
        findNext = findViewById(R.id.find_next)
        findClose = findViewById(R.id.find_close)
    }

    private fun setupSuggestionsController() {
        suggestionsController = OmniboxSuggestionsController(
            context = this,
            overlay = suggestionsOverlay,
            onNavigate = { targetUrl ->
                val resolved = BrowserData.resolveOmniboxInput(targetUrl, data.settings.searchEngine)
                hideKeyboard(omniboxInput)
                omniboxInput.clearFocus()
                suggestionsController.hide()
                navigateCurrentTab(resolved)
            },
            onInsertText = { text ->
                suppressOmniboxTextWatcher = true
                omniboxInput.setText(text)
                omniboxInput.setSelection(text.length)
                suppressOmniboxTextWatcher = false
                refreshOmniboxSuggestions(text)
            },
            onCopyUrl = { url ->
                copyTextToClipboard(url, "Link copied")
                hideKeyboard(omniboxInput)
                omniboxInput.clearFocus()
                suggestionsController.hide()
            },
            onShareUrl = { title, url ->
                hideKeyboard(omniboxInput)
                omniboxInput.clearFocus()
                suggestionsController.hide()
                shareUrl(title, url)
            },
            onEditCurrentUrl = { url ->
                suppressOmniboxTextWatcher = true
                omniboxInput.setText(url)
                omniboxInput.setSelection(url.length)
                suppressOmniboxTextWatcher = false
                btnOmniboxClear.visibility = if (url.isNotEmpty()) View.VISIBLE else View.GONE
            },
            onDismiss = {
                hideKeyboard(omniboxInput)
                omniboxInput.clearFocus()
                suggestionsController.hide()
            }
        )
    }

    private fun dismissOmniboxEditing() {
        if (omniboxInput.hasFocus()) {
            hideKeyboard(omniboxInput)
            omniboxInput.clearFocus()
        }
        suggestionsController.hide()
    }

    private fun applyAddressBarPosition() {
        val useBottom = data.settings.bottomAddressBar && !isTvDevice()
        (chromeBar.parent as? ViewGroup)?.removeView(chromeBar)
        (topChromeDivider.parent as? ViewGroup)?.removeView(topChromeDivider)
        if (useBottom) {
            bottomChromeContainer.addView(chromeBar, 0)
            bottomChromeContainer.addView(topChromeDivider, 0)
            topChromeDivider.visibility = View.VISIBLE
            bottomDivider.visibility = View.VISIBLE
        } else {
            topChromeContainer.addView(chromeBar, 0)
            topChromeContainer.addView(topChromeDivider, 1)
            topChromeDivider.visibility = View.VISIBLE
            bottomDivider.visibility = View.VISIBLE
        }
        val tv = isTvDevice()
        bottomNavBar.visibility = if (tv || !data.settings.workMode) View.GONE else View.VISIBLE
        if (tv) bottomDivider.visibility = View.GONE
        tvChromeActions.visibility = if (tv) View.VISIBLE else View.GONE
    }

    private fun setupWindowInsets() {
        ViewCompat.setOnApplyWindowInsetsListener(rootLayout) { _, insets ->
            lastCutoutInsets = insets.getInsets(WindowInsetsCompat.Type.displayCutout())
            if (data.settings.workMode) {
                val barsAndIme = insets.getInsets(
                    WindowInsetsCompat.Type.systemBars() or
                        WindowInsetsCompat.Type.ime() or
                        WindowInsetsCompat.Type.displayCutout()
                )
                rootLayout.setPadding(
                    barsAndIme.left,
                    barsAndIme.top,
                    barsAndIme.right,
                    barsAndIme.bottom
                )
            } else {
                rootLayout.setPadding(0, 0, 0, 0)
            }
            updateArcadeSafeAreaUi()
            insets
        }
    }

    private fun updateArcadeSafeAreaUi() {
        val density = resources.displayMetrics.density.coerceAtLeast(1f)
        val lp = btnArcadeBrowseToggle.layoutParams as? FrameLayout.LayoutParams
        if (lp != null) {
            val marginStart = lastCutoutInsets.left + (8 * density).toInt()
            val marginTop = lastCutoutInsets.top + (6 * density).toInt()
            if (lp.marginStart != marginStart || lp.topMargin != marginTop) {
                lp.marginStart = marginStart
                lp.topMargin = marginTop
                btnArcadeBrowseToggle.layoutParams = lp
            }
        }
        if (!data.settings.workMode) {
            val l = (lastCutoutInsets.left / density).toInt()
            val t = (lastCutoutInsets.top / density).toInt()
            val r = (lastCutoutInsets.right / density).toInt()
            val b = (lastCutoutInsets.bottom / density).toInt()
            arcadeWebView?.evaluateJavascript(
                "window.__setAndroidSafeInsets && window.__setAndroidSafeInsets($l,$t,$r,$b);",
                null
            )
        }
    }

    @SuppressLint("ClickableViewAccessibility")
    private fun setupListeners() {
        omniboxInput.setOnFocusChangeListener { _, hasFocus ->
            val pal = resolveThemePalette()
            val stroke = if (hasFocus) pal.accent else pal.border
            val strokeDp = if (hasFocus) 1.5f else 1f
            omniboxPill.background = ThemePalette.makeRoundedBox(this, pal.pillBg, stroke, 20f, strokeDp)
            val tab = currentTab()
            if (hasFocus) {
                btnOmniboxAction.visibility = View.GONE
                suppressOmniboxTextWatcher = true
                val rawUrl = tab?.url ?: ""
                val editText = when {
                    rawUrl == "grid://newtab" || rawUrl == "pacbrowse://newtab" ||
                        rawUrl == "grid://home" || rawUrl == "pacbrowse://home" -> ""
                    rawUrl.startsWith("grid://search") || rawUrl.startsWith("pacbrowse://search") ->
                        BrowserData.extractQueryParam(rawUrl.substringAfter('?', ""), "q").orEmpty()
                    else -> rawUrl
                }
                omniboxInput.setText(editText)
                omniboxInput.selectAll()
                suppressOmniboxTextWatcher = false
                btnOmniboxClear.visibility = if (editText.isNotEmpty()) View.VISIBLE else View.GONE
                refreshOmniboxSuggestions(editText)
            } else {
                btnOmniboxClear.visibility = View.GONE
                btnOmniboxAction.visibility = View.VISIBLE
                suggestionsController.hide()
                updateOmnibox(tab?.url ?: "grid://newtab")
            }
        }

        omniboxInput.addTextChangedListener(object : TextWatcher {
            override fun beforeTextChanged(s: CharSequence?, start: Int, count: Int, after: Int) {}
            override fun onTextChanged(s: CharSequence?, start: Int, before: Int, count: Int) {}
            override fun afterTextChanged(s: Editable?) {
                if (suppressOmniboxTextWatcher || !omniboxInput.hasFocus()) return
                val text = s?.toString().orEmpty()
                btnOmniboxClear.visibility = if (text.isNotEmpty()) View.VISIBLE else View.GONE
                refreshOmniboxSuggestions(text)
            }
        })

        omniboxInput.setOnEditorActionListener { _, actionId, event ->
            if (actionId == EditorInfo.IME_ACTION_GO ||
                (event?.keyCode == KeyEvent.KEYCODE_ENTER && event.action == KeyEvent.ACTION_DOWN)
            ) {
                val resolved = BrowserData.resolveOmniboxInput(
                    omniboxInput.text.toString(),
                    data.settings.searchEngine
                )
                hideKeyboard(omniboxInput)
                omniboxInput.clearFocus()
                suggestionsController.hide()
                navigateCurrentTab(resolved)
                true
            } else {
                false
            }
        }

        // Swipe horizontally on the omnibox pill (when unfocused) to switch tabs smoothly
        var swipeStartX = 0f
        var swipeStartY = 0f
        var swipeTriggered = false
        omniboxPill.setOnTouchListener { v, event ->
            if (omniboxInput.hasFocus() || tabs.size < 2) return@setOnTouchListener false
            when (event.actionMasked) {
                MotionEvent.ACTION_DOWN -> {
                    swipeStartX = event.rawX
                    swipeStartY = event.rawY
                    swipeTriggered = false
                }
                MotionEvent.ACTION_MOVE -> {
                    if (!swipeTriggered) {
                        val dx = event.rawX - swipeStartX
                        val dy = event.rawY - swipeStartY
                        val threshold = ThemePalette.dpF(this, 64f)
                        if (abs(dx) > threshold && abs(dx) > abs(dy) * 1.5f) {
                            swipeTriggered = true
                            v.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK)
                            val nextIdx = if (dx < 0) {
                                (activeTabIndex + 1) % tabs.size
                            } else {
                                (activeTabIndex + tabs.size - 1) % tabs.size
                            }
                            switchToTab(nextIdx)
                            return@setOnTouchListener true
                        }
                    }
                }
            }
            false
        }

        btnOmniboxClear.setOnClickListener {
            omniboxInput.setText("")
            omniboxInput.requestFocus()
        }

        btnOmniboxAction.setOnClickListener {
            val tab = currentTab() ?: return@setOnClickListener
            if (tab.isLoading) {
                tab.webView.stopLoading()
                tab.isLoading = false
                updateNavButtonsState()
            } else {
                tab.webView.reload()
            }
        }

        btnShieldWrap.setOnClickListener { openSiteShieldSheet() }
        btnArcadeBrowseToggle.setOnClickListener { setWorkMode(true, showToast = false) }

        // Bottom Navigation Bar
        btnNavBack.setOnClickListener {
            currentTab()?.webView?.takeIf { it.canGoBack() }?.goBack()
        }
        btnNavForward.setOnClickListener {
            currentTab()?.webView?.takeIf { it.canGoForward() }?.goForward()
        }
        btnNavArcade.setOnClickListener { toggleWorkArcadeMode() }
        btnNavTabs.setOnClickListener { openTabsSheet() }
        btnNavTabs.setOnLongClickListener {
            it.performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
            createTab("grid://newtab", select = true)
            toast("New tab opened")
            true
        }
        btnNavMenu.setOnClickListener { openMainMenuSheet() }

        // TV-only Chrome Actions
        btnTvArcade.setOnClickListener { toggleWorkArcadeMode() }
        btnTvTabs.setOnClickListener { openTabsSheet() }
        btnTvMenu.setOnClickListener { openMainMenuSheet() }

        // Live Find in Page
        findInput.addTextChangedListener(object : TextWatcher {
            override fun beforeTextChanged(s: CharSequence?, start: Int, count: Int, after: Int) {}
            override fun onTextChanged(s: CharSequence?, start: Int, before: Int, count: Int) {}
            override fun afterTextChanged(s: Editable?) {
                val query = s?.toString().orEmpty()
                if (query.isEmpty()) {
                    currentTab()?.webView?.clearMatches()
                    findCount.text = "0/0"
                } else {
                    currentTab()?.webView?.findAllAsync(query)
                }
            }
        })
        findInput.setOnEditorActionListener { _, _, _ ->
            currentTab()?.webView?.findNext(true)
            true
        }
        findPrev.setOnClickListener { currentTab()?.webView?.findNext(false) }
        findNext.setOnClickListener { currentTab()?.webView?.findNext(true) }
        findClose.setOnClickListener { toggleFindBar(false) }
    }

    private fun refreshOmniboxSuggestions(query: String) {
        if (!omniboxInput.hasFocus() || isTvDevice()) return
        pendingOmniboxSuggestRunnable?.let { mainHandler.removeCallbacks(it) }
        pendingOmniboxSuggestRunnable = null
        val seq = ++omniboxSuggestSeq

        val tab = currentTab()
        val currentUrl = tab?.url.orEmpty()
        val currentTitle = tab?.title.orEmpty()
        val pal = resolveThemePalette()
        val anchorBottom = data.settings.bottomAddressBar && !isTvDevice()
        val engine = data.settings.searchEngine
        val bmsSnapshot = synchronized(stateLock) { data.bookmarks.toList() }
        val histSnapshot = synchronized(stateLock) { data.history.take(40).toList() }

        suggestionsController.show(
            query = query,
            currentUrl = currentUrl,
            currentTitle = currentTitle,
            bookmarks = bmsSnapshot,
            history = histSnapshot,
            searchEngine = engine,
            pal = pal,
            anchorBottom = anchorBottom
        )

        val trimmed = query.trim()
        val isUrlLike = trimmed.startsWith("http://") ||
            trimmed.startsWith("https://") ||
            trimmed.startsWith("grid://") ||
            trimmed.startsWith("pacbrowse://")
        if (trimmed.isEmpty() || trimmed == currentUrl || isUrlLike) return

        val recentSnapshot = synchronized(stateLock) { data.search.recentQueries.toList() }
        val langSnapshot = synchronized(stateLock) { data.search.language }
        val runnable = Runnable {
            if (seq != omniboxSuggestSeq || !omniboxInput.hasFocus()) return@Runnable
            val req = GridSearchEngine.SuggestRequest(
                query = trimmed,
                bookmarks = bmsSnapshot.map { GridSearchEngine.LocalItem(it.title, it.url, "bookmark") },
                history = histSnapshot.map { GridSearchEngine.LocalItem(it.title, it.url, "history") },
                recentQueries = recentSnapshot,
                language = langSnapshot
            )
            GridSearchEngine.suggestAsync(req) { resp ->
                mainHandler.post {
                    if (seq != omniboxSuggestSeq || !omniboxInput.hasFocus()) return@post
                    val itemsArr = resp.optJSONArray("items") ?: return@post
                    val engineLabel = if (engine.equals("grid", ignoreCase = true)) {
                        "Grid"
                    } else {
                        engine.replaceFirstChar { it.uppercase(java.util.Locale.US) }
                    }
                    val remote = mutableListOf<OmniboxSuggestion>()
                    for (i in 0 until itemsArr.length()) {
                        val itObj = itemsArr.optJSONObject(i) ?: continue
                        val kind = itObj.optString("kind")
                        val text = itObj.optString("text").trim()
                        val subtitle = itObj.optString("subtitle").trim()
                        if (text.isEmpty()) continue
                        when (kind) {
                            "calc", "unit" -> remote.add(
                                OmniboxSuggestion(
                                    kind = SuggestionKind.SEARCH,
                                    title = text,
                                    subtitle = subtitle.ifEmpty { "Instant Answer" },
                                    url = BrowserData.searchUrl(trimmed, engine),
                                    insertText = trimmed
                                )
                            )
                            "bang" -> {
                                val bangUrl = itObj.optString("url").trim()
                                if (bangUrl.isNotEmpty()) {
                                    remote.add(
                                        OmniboxSuggestion(
                                            kind = SuggestionKind.SEARCH,
                                            title = text,
                                            subtitle = subtitle.ifEmpty { "Shortcut" },
                                            url = bangUrl,
                                            insertText = "$text "
                                        )
                                    )
                                }
                            }
                            "query" -> remote.add(
                                OmniboxSuggestion(
                                    kind = SuggestionKind.SEARCH,
                                    title = text,
                                    subtitle = "Search with $engineLabel",
                                    url = BrowserData.searchUrl(text, engine),
                                    insertText = text
                                )
                            )
                        }
                    }
                    if (remote.isEmpty()) return@post
                    val active = currentTab()
                    suggestionsController.show(
                        query = query,
                        currentUrl = active?.url.orEmpty(),
                        currentTitle = active?.title.orEmpty(),
                        bookmarks = synchronized(stateLock) { data.bookmarks.toList() },
                        history = synchronized(stateLock) { data.history.take(40).toList() },
                        searchEngine = data.settings.searchEngine,
                        pal = resolveThemePalette(),
                        anchorBottom = data.settings.bottomAddressBar && !isTvDevice(),
                        remoteSuggestions = remote
                    )
                }
            }
        }
        pendingOmniboxSuggestRunnable = runnable
        mainHandler.postDelayed(runnable, 150L)
    }

    private fun copyTextToClipboard(text: String, toastMsg: String) {
        val cm = getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
        cm.setPrimaryClip(ClipData.newPlainText("Grid URL", text))
        toast(toastMsg)
    }

    private fun shareUrl(title: String, url: String) {
        val shareIntent = Intent(Intent.ACTION_SEND).apply {
            type = "text/plain"
            putExtra(Intent.EXTRA_SUBJECT, title)
            putExtra(Intent.EXTRA_TEXT, url)
        }
        startActivity(Intent.createChooser(shareIntent, "Share link"))
    }

    private fun setupBackNavigation() {
        onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
            override fun handleOnBackPressed() {
                if (controllerOsk?.isShowing == true) {
                    controllerOsk?.dismiss()
                    return
                }
                if (controllerCmd?.isShowing == true) {
                    controllerCmd?.dismiss()
                    return
                }
                if (suggestionsController.isVisible() || omniboxInput.hasFocus()) {
                    hideKeyboard(omniboxInput)
                    omniboxInput.clearFocus()
                    suggestionsController.hide()
                    return
                }
                if (!data.settings.workMode) {
                    setWorkMode(true, showToast = false)
                    return
                }
                if (findBar.visibility == View.VISIBLE) {
                    toggleFindBar(false)
                    return
                }
                val tab = currentTab()
                if (tab != null && tab.webView.canGoBack()) {
                    tab.webView.goBack()
                } else if (tabs.size > 1) {
                    closeTab(activeTabIndex)
                } else {
                    isEnabled = false
                    onBackPressedDispatcher.onBackPressed()
                }
            }
        })
    }

    private fun setupControllerOverlays() {
        val host = findViewById<FrameLayout>(android.R.id.content) ?: return
        controllerOsk = ControllerOskOverlay(
            context = this,
            hostContainer = host,
            mainHandler = mainHandler,
            bgExecutor = bgExecutor,
            dataProvider = { data },
            themeProvider = { resolveControllerThemeColors() },
            onSync = { source, value, submit -> handleControllerOskSync(source, value, submit) },
            onClose = {}
        )
        controllerCmd = ControllerCommandOverlay(
            context = this,
            hostContainer = host,
            themeProvider = { resolveControllerThemeColors() },
            itemsProvider = { buildControllerCommandItems() },
            onClose = {}
        )
    }

    private fun resolveControllerThemeColors(): ControllerThemeColors {
        val p = resolveThemePalette()
        return ControllerThemeColors(
            isLight = p.isLight,
            surfaceBg = p.surfaceBg,
            pillBg = p.pillBg,
            btnBg = p.btnBg,
            border = p.border,
            text = p.text,
            muted = p.muted,
            accent = p.accent
        )
    }

    private fun buildControllerCommandItems(): List<ControllerCommandOverlay.CmdItem> = listOf(
        ControllerCommandOverlay.CmdItem("🔍", "Search / URL") {
            val existing = currentTab()?.url?.takeUnless { it.startsWith("grid://newtab") }.orEmpty()
            openControllerOsk("omnibox", existing, "Search Google or enter URL...", "url")
        },
        ControllerCommandOverlay.CmdItem("🏠", "Home") {
            if (!data.settings.workMode) setWorkMode(true, showToast = false)
            navigateCurrentTab("grid://newtab")
        },
        ControllerCommandOverlay.CmdItem("➕", "New Tab") {
            if (!data.settings.workMode) setWorkMode(true, showToast = false)
            createTab("grid://newtab", select = true)
        },
        ControllerCommandOverlay.CmdItem("📑", "Tabs") {
            if (!data.settings.workMode) setWorkMode(true, showToast = false)
            openTabsSheet()
        },
        ControllerCommandOverlay.CmdItem("⬅", "Back") {
            currentTab()?.webView?.takeIf { it.canGoBack() }?.goBack()
        },
        ControllerCommandOverlay.CmdItem("⟳", "Reload") {
            currentTab()?.webView?.reload()
        },
        ControllerCommandOverlay.CmdItem(
            if (data.settings.workMode) "🕹️" else "💼",
            if (data.settings.workMode) "Arcade" else "Work Mode"
        ) { toggleWorkArcadeMode() },
        ControllerCommandOverlay.CmdItem("⭐", "Bookmarks") {
            if (!data.settings.workMode) setWorkMode(true, showToast = false)
            navigateCurrentTab("grid://bookmarks")
        },
        ControllerCommandOverlay.CmdItem("🕒", "History") {
            if (!data.settings.workMode) setWorkMode(true, showToast = false)
            navigateCurrentTab("grid://history")
        },
        ControllerCommandOverlay.CmdItem("⚙", "Settings") {
            if (!data.settings.workMode) setWorkMode(true, showToast = false)
            navigateCurrentTab("grid://settings")
        },
        ControllerCommandOverlay.CmdItem("🎨", "Theme") { cycleTheme() },
        ControllerCommandOverlay.CmdItem("⋮", "Menu") { openMainMenuSheet() }
    )

    private fun openControllerOsk(source: String, initialValue: String, placeholder: String, inputType: String) {
        controllerCmd?.dismiss()
        controllerOsk?.show(source, initialValue, placeholder, inputType)
    }

    private fun handleControllerOskSync(source: String, value: String, submit: Boolean) {
        if (source == "omnibox") {
            if (!data.settings.workMode && submit) {
                setWorkMode(true, showToast = false)
            }
            omniboxInput.setText(value)
            omniboxInput.setSelection(value.length.coerceAtMost(omniboxInput.text?.length ?: 0))
            if (submit) {
                val resolved = BrowserData.resolveOmniboxInput(value, data.settings.searchEngine)
                navigateCurrentTab(resolved)
                hideKeyboard(omniboxInput)
                omniboxInput.clearFocus()
            }
            return
        }
        val targetView = if (!data.settings.workMode) arcadeWebView else currentTab()?.webView
        val valJson = JSONObject.quote(value)
        targetView?.evaluateJavascript(
            "window.__pacCtrl && window.__pacCtrl.applyOskValue($valJson, $submit);",
            null
        )
    }

    private fun activeControllerWebView(): WebView? =
        if (!data.settings.workMode) arcadeWebView else currentTab()?.webView

    private fun dispatchControllerButton(button: String, pressed: Boolean, repeat: Boolean) {
        if (controllerOsk?.isShowing == true) {
            controllerOsk?.handleButton(button, pressed)
            return
        }
        if (controllerCmd?.isShowing == true) {
            controllerCmd?.handleButton(button, pressed)
            return
        }
        val btnJson = JSONObject.quote(button)
        activeControllerWebView()?.evaluateJavascript(
            "window.__pacCtrl && window.__pacCtrl.handleButton($btnJson, $pressed, $repeat);",
            null
        )
    }

    private fun dispatchControllerAnalog(lx: Float, ly: Float, rx: Float, ry: Float, dtMs: Int) {
        if (controllerOsk?.isShowing == true) {
            controllerOsk?.handleAnalog(lx, ly)
            return
        }
        if (controllerCmd?.isShowing == true) {
            controllerCmd?.handleAnalog(lx, ly)
            return
        }
        activeControllerWebView()?.evaluateJavascript(
            "window.__pacCtrl && window.__pacCtrl.handleAnalog($lx, $ly, $rx, $ry, $dtMs);",
            null
        )
    }

    private fun ensureAnalogTickerRunning() {
        val hasHat = ctrlHatX != 0 || ctrlHatY != 0
        val hasStick = ctrlStickLx != 0f || ctrlStickLy != 0f || ctrlStickRx != 0f || ctrlStickRy != 0f
        if ((hasStick || hasHat) && !ctrlAnalogTickerRunning) {
            ctrlAnalogTickerRunning = true
            mainHandler.postDelayed(analogTickRunnable, 16L)
        }
    }

    private fun focusChromeBarFromWeb() {
        if (!data.settings.workMode) return
        activeControllerWebView()?.evaluateJavascript(
            "window.__pacCtrl && window.__pacCtrl.setActive(false);",
            null
        )
        omniboxInput.requestFocus()
    }

    private fun focusWebViewFromChrome() {
        if (!data.settings.workMode) return
        hideKeyboard(omniboxInput)
        omniboxInput.clearFocus()
        val wv = currentTab()?.webView ?: return
        wv.requestFocus()
        wv.evaluateJavascript(
            "window.__pacCtrl && window.__pacCtrl.focusFromChrome && window.__pacCtrl.focusFromChrome();",
            null
        )
    }

    override fun dispatchKeyEvent(event: KeyEvent): Boolean {
        val overlayOpen = controllerOsk?.isShowing == true || controllerCmd?.isShowing == true
        if (event.keyCode == KeyEvent.KEYCODE_BACK && overlayOpen) {
            if (event.action == KeyEvent.ACTION_UP) {
                if (controllerOsk?.isShowing == true) controllerOsk?.dismiss()
                else controllerCmd?.dismiss()
            }
            return true
        }
        val isCtrlSource = event.isFromSource(InputDevice.SOURCE_GAMEPAD) ||
            event.isFromSource(InputDevice.SOURCE_JOYSTICK) ||
            event.isFromSource(InputDevice.SOURCE_DPAD)
        val isTv = isTvDevice()

        if (overlayOpen) {
            val btn = ControllerSupport.mapRemoteKeyCodeToButton(
                event.keyCode,
                isCtrlSource,
                isTvRemoteMode = true
            )
            if (btn != null) {
                when (event.action) {
                    KeyEvent.ACTION_DOWN -> {
                        if (btn.startsWith("dpad_")) lastDpadKeyEventAt = SystemClock.uptimeMillis()
                        dispatchControllerButton(btn, pressed = true, repeat = event.repeatCount > 0)
                        return true
                    }
                    KeyEvent.ACTION_UP -> {
                        if (btn.startsWith("dpad_")) lastDpadKeyEventAt = SystemClock.uptimeMillis()
                        dispatchControllerButton(btn, pressed = false, repeat = false)
                        return true
                    }
                }
            }
            return super.dispatchKeyEvent(event)
        }

        if (findBar.visibility == View.VISIBLE) {
            return super.dispatchKeyEvent(event)
        }

        if (!data.settings.workMode && btnArcadeBrowseToggle.hasFocus()) {
            when (event.keyCode) {
                KeyEvent.KEYCODE_DPAD_DOWN -> {
                    if (event.action == KeyEvent.ACTION_DOWN) {
                        btnArcadeBrowseToggle.clearFocus()
                        arcadeWebView?.let { awv ->
                            awv.requestFocus()
                            awv.evaluateJavascript(
                                "window.__pacCtrl && window.__pacCtrl.focusFromChrome && window.__pacCtrl.focusFromChrome();",
                                null
                            )
                        }
                    }
                    return true
                }
                KeyEvent.KEYCODE_MENU, KeyEvent.KEYCODE_INFO -> {
                    if (event.action == KeyEvent.ACTION_UP) controllerCmd?.show()
                    return true
                }
            }
            return super.dispatchKeyEvent(event)
        }

        if (data.settings.workMode && chromeBar.hasFocus()) {
            when (event.keyCode) {
                KeyEvent.KEYCODE_MENU, KeyEvent.KEYCODE_INFO -> {
                    if (event.action == KeyEvent.ACTION_UP) controllerCmd?.show()
                    return true
                }
                KeyEvent.KEYCODE_SEARCH -> {
                    if (event.action == KeyEvent.ACTION_UP) {
                        val existing = currentTab()?.url?.takeUnless { it.startsWith("grid://newtab") }.orEmpty()
                        openControllerOsk("omnibox", existing, "Search Google or enter URL...", "url")
                    }
                    return true
                }
                KeyEvent.KEYCODE_DPAD_DOWN -> {
                    if (event.action == KeyEvent.ACTION_DOWN) {
                        focusWebViewFromChrome()
                    }
                    return true
                }
                KeyEvent.KEYCODE_DPAD_CENTER,
                KeyEvent.KEYCODE_ENTER,
                KeyEvent.KEYCODE_NUMPAD_ENTER -> {
                    if (isTv && omniboxInput.hasFocus()) {
                        if (event.action == KeyEvent.ACTION_UP) {
                            val existing = currentTab()?.url?.takeUnless { it.startsWith("grid://newtab") }.orEmpty()
                            openControllerOsk("omnibox", existing, "Search Google or enter URL...", "url")
                        }
                        return true
                    }
                }
            }
            return super.dispatchKeyEvent(event)
        }

        val btn = ControllerSupport.mapRemoteKeyCodeToButton(event.keyCode, isCtrlSource, isTv)
        if (btn != null && (isCtrlSource || isTv)) {
            val isRemoteOk = isTv && !isCtrlSource && data.settings.workMode && (
                event.keyCode == KeyEvent.KEYCODE_DPAD_CENTER ||
                    event.keyCode == KeyEvent.KEYCODE_ENTER ||
                    event.keyCode == KeyEvent.KEYCODE_NUMPAD_ENTER
                )
            if (isRemoteOk) {
                when (event.action) {
                    KeyEvent.ACTION_DOWN -> {
                        if (event.repeatCount == 0) {
                            remoteOkLongPressed = false
                        } else if (event.repeatCount >= 4 && !remoteOkLongPressed) {
                            remoteOkLongPressed = true
                            controllerCmd?.show()
                        }
                        return true
                    }
                    KeyEvent.ACTION_UP -> {
                        if (remoteOkLongPressed) {
                            remoteOkLongPressed = false
                        } else {
                            dispatchControllerButton("a", pressed = true, repeat = false)
                            dispatchControllerButton("a", pressed = false, repeat = false)
                        }
                        return true
                    }
                }
            }
            when (event.action) {
                KeyEvent.ACTION_DOWN -> {
                    if (btn.startsWith("dpad_")) lastDpadKeyEventAt = SystemClock.uptimeMillis()
                    dispatchControllerButton(btn, pressed = true, repeat = event.repeatCount > 0)
                    return true
                }
                KeyEvent.ACTION_UP -> {
                    if (btn.startsWith("dpad_")) lastDpadKeyEventAt = SystemClock.uptimeMillis()
                    dispatchControllerButton(btn, pressed = false, repeat = false)
                    return true
                }
            }
        }
        return super.dispatchKeyEvent(event)
    }

    override fun dispatchGenericMotionEvent(event: MotionEvent): Boolean {
        val isCtrl = event.isFromSource(InputDevice.SOURCE_JOYSTICK) ||
            event.isFromSource(InputDevice.SOURCE_GAMEPAD)
        if (!isCtrl || event.action != MotionEvent.ACTION_MOVE) {
            return super.dispatchGenericMotionEvent(event)
        }

        val (lx, ly) = ControllerSupport.applyRadialDeadzone(
            event.getAxisValue(MotionEvent.AXIS_X),
            event.getAxisValue(MotionEvent.AXIS_Y)
        )
        ctrlStickLx = lx
        ctrlStickLy = ly
        val rawZ = event.getAxisValue(MotionEvent.AXIS_Z)
        val rawRx = event.getAxisValue(MotionEvent.AXIS_RX)
        val rawRz = event.getAxisValue(MotionEvent.AXIS_RZ)
        val rawRy = event.getAxisValue(MotionEvent.AXIS_RY)
        val (rx, ry) = ControllerSupport.applyRadialDeadzone(
            if (kotlin.math.abs(rawZ) > 0.05f) rawZ else rawRx,
            if (kotlin.math.abs(rawRz) > 0.05f) rawRz else rawRy
        )
        ctrlStickRx = rx
        ctrlStickRy = ry

        val hatX = when {
            event.getAxisValue(MotionEvent.AXIS_HAT_X) < -0.5f -> -1
            event.getAxisValue(MotionEvent.AXIS_HAT_X) > 0.5f -> 1
            else -> 0
        }
        val hatY = when {
            event.getAxisValue(MotionEvent.AXIS_HAT_Y) < -0.5f -> -1
            event.getAxisValue(MotionEvent.AXIS_HAT_Y) > 0.5f -> 1
            else -> 0
        }
        // PS5/BT pads can report DPAD as both HAT axes and key events; prefer key
        // events when seen recently to avoid double moves.
        val hatDpadSuppressed = (SystemClock.uptimeMillis() - lastDpadKeyEventAt) < 300L
        if (hatX != ctrlHatX) {
            if (ctrlHatX < 0) dispatchControllerButton("dpad_left", pressed = false, repeat = false)
            else if (ctrlHatX > 0) dispatchControllerButton("dpad_right", pressed = false, repeat = false)
            ctrlHatX = hatX
            val btn = if (hatX < 0) "dpad_left" else if (hatX > 0) "dpad_right" else null
            if (btn != null && !hatDpadSuppressed) {
                ctrlHatHoldBtn = btn
                ctrlHatHoldSince = SystemClock.uptimeMillis()
                ctrlHatLastFire = ctrlHatHoldSince
                dispatchControllerButton(btn, pressed = true, repeat = false)
            } else if (ctrlHatY == 0) {
                ctrlHatHoldBtn = null
            }
        }
        if (hatY != ctrlHatY) {
            if (ctrlHatY < 0) dispatchControllerButton("dpad_up", pressed = false, repeat = false)
            else if (ctrlHatY > 0) dispatchControllerButton("dpad_down", pressed = false, repeat = false)
            ctrlHatY = hatY
            val btn = if (hatY < 0) "dpad_up" else if (hatY > 0) "dpad_down" else null
            if (btn != null && !hatDpadSuppressed) {
                ctrlHatHoldBtn = btn
                ctrlHatHoldSince = SystemClock.uptimeMillis()
                ctrlHatLastFire = ctrlHatHoldSince
                dispatchControllerButton(btn, pressed = true, repeat = false)
            } else if (ctrlHatX == 0) {
                ctrlHatHoldBtn = null
            }
        }

        val lt = maxOf(
            event.getAxisValue(MotionEvent.AXIS_LTRIGGER),
            event.getAxisValue(MotionEvent.AXIS_BRAKE)
        ) > 0.45f
        val rt = maxOf(
            event.getAxisValue(MotionEvent.AXIS_RTRIGGER),
            event.getAxisValue(MotionEvent.AXIS_GAS)
        ) > 0.45f
        if (lt != ctrlLtDown) {
            ctrlLtDown = lt
            dispatchControllerButton("lt", pressed = lt, repeat = false)
        }
        if (rt != ctrlRtDown) {
            ctrlRtDown = rt
            dispatchControllerButton("rt", pressed = rt, repeat = false)
        }

        dispatchControllerAnalog(ctrlStickLx, ctrlStickLy, ctrlStickRx, ctrlStickRy, 16)
        ensureAnalogTickerRunning()
        return true
    }

    private fun currentTab(): TabEntry? = tabs.getOrNull(activeTabIndex)

    @SuppressLint("SetJavaScriptEnabled")
    private fun createWebViewForTab(tabId: String): WebView {
        val wv = WebView(this)
        wv.layoutParams = FrameLayout.LayoutParams(
            ViewGroup.LayoutParams.MATCH_PARENT,
            ViewGroup.LayoutParams.MATCH_PARENT
        )
        wv.setBackgroundColor(Color.parseColor("#080A14"))

        val s = wv.settings
        s.javaScriptEnabled = true
        s.domStorageEnabled = true
        s.databaseEnabled = true
        s.mediaPlaybackRequiresUserGesture = false
        s.useWideViewPort = true
        s.loadWithOverviewMode = true
        s.builtInZoomControls = true
        s.displayZoomControls = false
        s.setSupportMultipleWindows(true)
        s.mixedContentMode = WebSettings.MIXED_CONTENT_COMPATIBILITY_MODE
        applyDesktopMode(wv, data.settings.desktopSite)

        CookieManager.getInstance().setAcceptThirdPartyCookies(wv, true)
        wv.addJavascriptInterface(GridBridge(tabId), "GridBridge")

        wv.setFindListener { activeMatchOrdinal, numberOfMatches, isDoneCounting ->
            if (isDoneCounting) {
                val current = if (numberOfMatches > 0) activeMatchOrdinal + 1 else 0
                findCount.text = "$current/$numberOfMatches"
            }
        }

        wv.setDownloadListener { url, userAgent, contentDisposition, mimeType, contentLength ->
            handleDownload(url, userAgent, contentDisposition, mimeType, contentLength)
        }

        wv.webViewClient = object : WebViewClient() {
            override fun shouldInterceptRequest(
                view: WebView?,
                request: WebResourceRequest?
            ): WebResourceResponse? {
                return try {
                    val reqUrl = request?.url?.toString() ?: return null
                    PageRenderer.interceptInternalRequest(
                        reqUrl,
                        assets,
                        data,
                        lastFailedUrl,
                        isDefaultBrowser = isDefaultBrowser()
                    )?.let {
                        return it
                    }

                    val currentUrl = tabUrls[tabId] ?: ""
                    val pageHost = AdBlocker.extractHost(currentUrl)
                    val blocked = synchronized(stateLock) {
                        AdBlocker.shouldBlock(
                            data.settings.adblockEnabled,
                            reqUrl,
                            pageHost,
                            data.whitelist.toSet(),
                            data.customRules.toList()
                        )
                    }
                    if (blocked) {
                        mainHandler.post {
                            data.totalAdsBlocked += 1
                            tabs.find { it.id == tabId }?.let { it.sessionBlocked += 1 }
                            updateShieldUi()
                        }
                        WebResourceResponse(
                            "text/plain",
                            "UTF-8",
                            ByteArrayInputStream(ByteArray(0))
                        )
                    } else {
                        null
                    }
                } catch (_: Throwable) {
                    null
                }
            }

            override fun onRenderProcessGone(
                view: WebView?,
                detail: RenderProcessGoneDetail?
            ): Boolean {
                val idx = tabs.indexOfFirst { it.id == tabId }
                if (idx >= 0) {
                    val old = tabs[idx]
                    val targetUrl = old.url
                    webViewContainer.removeView(old.webView)
                    old.webView.destroy()
                    try {
                        val fresh = createWebViewForTab(tabId)
                        tabs[idx] = TabEntry(id = tabId, webView = fresh, url = targetUrl)
                        tabUrls[tabId] = targetUrl
                        webViewContainer.addView(fresh)
                        if (idx == activeTabIndex) {
                            fresh.visibility = View.VISIBLE
                        } else {
                            fresh.visibility = View.GONE
                        }
                        fresh.loadUrl(PageRenderer.toWebViewUrl(targetUrl))
                    } catch (t: Throwable) {
                        showWebViewRecoveryCard(t)
                    }
                }
                return true
            }

            override fun shouldOverrideUrlLoading(
                view: WebView?,
                request: WebResourceRequest?
            ): Boolean {
                val reqUrl = request?.url?.toString() ?: return false
                if (reqUrl.startsWith("grid://") || reqUrl.startsWith("pacbrowse://")) {
                    view?.loadUrl(PageRenderer.toWebViewUrl(reqUrl))
                    return true
                }
                if (!reqUrl.startsWith("http://") && !reqUrl.startsWith("https://") &&
                    !reqUrl.startsWith("about:") && !reqUrl.startsWith("data:")
                ) {
                    try {
                        startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(reqUrl)))
                    } catch (_: Exception) {
                    }
                    return true
                }
                return false
            }

            override fun onPageStarted(view: WebView?, url: String?, favicon: android.graphics.Bitmap?) {
                val tab = tabs.find { it.id == tabId } ?: return
                val displayUrl = PageRenderer.toDisplayUrl(url ?: "grid://newtab")
                tab.url = displayUrl
                tabUrls[tabId] = displayUrl
                tab.sessionBlocked = 0
                tab.isLoading = true
                if (currentTab()?.id == tabId) {
                    updateOmnibox(displayUrl)
                    updateShieldUi()
                    updateNavButtonsState()
                }
            }

            override fun onPageFinished(view: WebView?, url: String?) {
                val tab = tabs.find { it.id == tabId } ?: return
                val displayUrl = PageRenderer.toDisplayUrl(url ?: "grid://newtab")
                tab.url = displayUrl
                tabUrls[tabId] = displayUrl
                tab.title = view?.title?.takeIf { it.isNotBlank() } ?: displayUrl
                tab.isLoading = false
                if (!PageRenderer.isInternalUrl(displayUrl)) {
                    data.recordHistory(tab.title, displayUrl)
                    saveData()
                    if (data.settings.adblockEnabled && data.settings.cosmeticFiltering) {
                        view?.evaluateJavascript(
                            AdBlocker.cosmeticScript(synchronized(stateLock) { data.whitelist.toSet() }),
                            null
                        )
                    }
                }
                view?.evaluateJavascript(controllerScript, null)
                if (isTvDevice()) {
                    view?.evaluateJavascript("window.__setTvMode && window.__setTvMode(true);", null)
                }
                if (currentTab()?.id == tabId) {
                    updateOmnibox(displayUrl)
                    updateNavButtonsState()
                    if (isTvDevice() && data.settings.workMode && !chromeBar.hasFocus()) {
                        view?.evaluateJavascript(
                            "window.__pacCtrl && window.__pacCtrl.focusFromChrome && window.__pacCtrl.focusFromChrome();",
                            null
                        )
                    }
                }
            }

            override fun doUpdateVisitedHistory(view: WebView?, url: String?, isReload: Boolean) {
                super.doUpdateVisitedHistory(view, url, isReload)
                if (url != null && PageRenderer.isInternalUrl(url)) {
                    val tab = tabs.find { it.id == tabId }
                    if (tab != null) {
                        val displayUrl = PageRenderer.toDisplayUrl(url)
                        tab.url = displayUrl
                        tabUrls[tabId] = displayUrl
                        if (currentTab()?.id == tabId && !omniboxInput.hasFocus()) {
                            updateOmnibox(displayUrl)
                        }
                    }
                }
                if (currentTab()?.id == tabId) {
                    updateNavButtonsState()
                }
            }

            override fun onReceivedError(
                view: WebView?,
                request: WebResourceRequest?,
                error: WebResourceError?
            ) {
                if (request?.isForMainFrame == true) {
                    val failed = request.url?.toString() ?: ""
                    if (!PageRenderer.isInternalUrl(failed)) {
                        lastFailedUrl = failed
                        view?.loadUrl(PageRenderer.toWebViewUrl("grid://offline"))
                    }
                }
            }
        }

        wv.webChromeClient = object : WebChromeClient() {
            override fun onProgressChanged(view: WebView?, newProgress: Int) {
                if (currentTab()?.id != tabId) return
                if (newProgress in 1..99) {
                    pageProgress.visibility = View.VISIBLE
                    pageProgress.progress = newProgress
                } else {
                    pageProgress.visibility = View.GONE
                }
            }

            override fun onReceivedTitle(view: WebView?, title: String?) {
                val tab = tabs.find { it.id == tabId } ?: return
                if (!title.isNullOrBlank()) tab.title = title
            }

            override fun onCreateWindow(
                view: WebView?,
                isDialog: Boolean,
                isUserGesture: Boolean,
                resultMsg: android.os.Message?
            ): Boolean {
                if (data.settings.blockPopups && !isUserGesture) {
                    data.totalAdsBlocked += 1
                    updateShieldUi()
                    return false
                }
                val href = view?.hitTestResult?.extra
                if (!href.isNullOrBlank()) {
                    createTab(href, select = true)
                    return false
                }
                return false
            }

            override fun onShowFileChooser(
                webView: WebView?,
                filePathCallback: ValueCallback<Array<Uri>>?,
                fileChooserParams: FileChooserParams?
            ): Boolean {
                fileUploadCallback?.onReceiveValue(null)
                fileUploadCallback = filePathCallback
                return try {
                    val intent = fileChooserParams?.createIntent() ?: Intent(Intent.ACTION_GET_CONTENT).apply {
                        addCategory(Intent.CATEGORY_OPENABLE)
                        type = "*/*"
                    }
                    fileChooserLauncher.launch(intent)
                    true
                } catch (_: Exception) {
                    fileUploadCallback = null
                    false
                }
            }
        }

        return wv
    }

    private fun createTab(url: String, select: Boolean) {
        val id = UUID.randomUUID().toString()
        val wv = try {
            createWebViewForTab(id)
        } catch (t: Throwable) {
            showWebViewRecoveryCard(t)
            return
        }
        val entry = TabEntry(id = id, webView = wv, url = url)
        tabs.add(entry)
        tabUrls[id] = url
        webViewContainer.addView(wv)
        wv.loadUrl(PageRenderer.toWebViewUrl(url))
        if (select) {
            switchToTab(tabs.lastIndex)
        } else {
            wv.visibility = View.GONE
        }
        updateTabsCountBadge()
    }

    private fun showWebViewRecoveryCard(error: Throwable) {
        val wvPkg = try {
            WebViewCompat.getCurrentWebViewPackage(this)
        } catch (_: Throwable) {
            null
        }
        val pkgSummary = if (wvPkg != null) {
            "Active WebView provider: ${wvPkg.packageName} (${wvPkg.versionName ?: "unknown"})"
        } else {
            "No active Android System WebView provider detected."
        }
        val panel = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(48, 64, 48, 48)
            setBackgroundColor(Color.parseColor("#080A14"))
        }
        val title = TextView(this).apply {
            text = "WebView Initialization Issue"
            textSize = 20f
            setTextColor(Color.parseColor("#FFD700"))
        }
        val body = TextView(this).apply {
            text = "$pkgSummary\n\nError: ${error.message ?: error.javaClass.simpleName}\n\nTry updating or restarting Android System WebView, then tap Retry."
            textSize = 14f
            setTextColor(Color.parseColor("#CBD5E1"))
            setPadding(0, 24, 0, 32)
        }
        val retryBtn = Button(this).apply {
            text = "Retry Launch"
            setOnClickListener {
                arcadeWebView = null
                webViewContainer.removeAllViews()
                createTab("grid://newtab", select = true)
                applyOrientationAndModeUi()
            }
        }
        val playBtn = Button(this).apply {
            text = "Open Android System WebView in Play Store"
            setOnClickListener {
                try {
                    startActivity(
                        Intent(
                            Intent.ACTION_VIEW,
                            Uri.parse("https://play.google.com/store/apps/details?id=com.google.android.webview")
                        )
                    )
                } catch (_: Exception) {
                }
            }
        }
        panel.addView(title)
        panel.addView(body)
        panel.addView(retryBtn)
        panel.addView(playBtn)
        arcadeWebView = null
        webViewContainer.removeAllViews()
        webViewContainer.addView(panel)
    }

    private fun captureTabThumbnail(tab: TabEntry) {
        val wv = tab.webView
        if (wv.width <= 0 || wv.height <= 0 || wv.visibility != View.VISIBLE) return
        try {
            val targetW = (wv.width * 0.25f).toInt().coerceIn(120, 320)
            val targetH = (wv.height * 0.25f).toInt().coerceIn(120, 420)
            val bmp = Bitmap.createBitmap(targetW, targetH, Bitmap.Config.RGB_565)
            val canvas = Canvas(bmp)
            val sx = targetW.toFloat() / wv.width.toFloat()
            val sy = targetH.toFloat() / wv.height.toFloat()
            canvas.scale(sx, sy)
            wv.draw(canvas)
            tab.thumbnail?.recycle()
            tab.thumbnail = bmp
        } catch (_: Throwable) {
            // Skip thumbnail safely on low-memory devices
        }
    }

    private fun switchToTab(index: Int) {
        if (index !in tabs.indices) return
        currentTab()?.let { prev ->
            if (prev.id != tabs[index].id) captureTabThumbnail(prev)
        }
        activeTabIndex = index
        tabs.forEachIndexed { idx, tab ->
            tab.webView.visibility =
                if (data.settings.workMode && idx == index) View.VISIBLE else View.GONE
        }
        val active = tabs[index]
        updateOmnibox(active.url)
        updateShieldUi()
        updateTabsCountBadge()
        updateNavButtonsState()
    }

    private fun closeTab(index: Int) {
        if (index !in tabs.indices) return
        val removed = tabs.removeAt(index)
        tabUrls.remove(removed.id)
        closedTabs.add(0, ClosedTabInfo(removed.url, removed.title))
        if (closedTabs.size > 15) closedTabs.removeAt(closedTabs.lastIndex)
        webViewContainer.removeView(removed.webView)
        removed.thumbnail?.recycle()
        removed.webView.destroy()

        if (tabs.isEmpty()) {
            createTab("grid://newtab", select = true)
        } else {
            val nextIdx = (index.coerceAtMost(tabs.lastIndex)).coerceAtLeast(0)
            switchToTab(nextIdx)
        }
    }

    private fun closeAllTabs() {
        tabs.forEach { t ->
            tabUrls.remove(t.id)
            closedTabs.add(0, ClosedTabInfo(t.url, t.title))
            webViewContainer.removeView(t.webView)
            t.thumbnail?.recycle()
            t.webView.destroy()
        }
        while (closedTabs.size > 15) closedTabs.removeAt(closedTabs.lastIndex)
        tabs.clear()
        activeTabIndex = -1
        createTab("grid://newtab", select = true)
    }

    private fun navigateCurrentTab(url: String) {
        val tab = currentTab() ?: return
        tab.url = url
        tabUrls[tab.id] = url
        tab.webView.loadUrl(PageRenderer.toWebViewUrl(url))
        updateOmnibox(url)
        updateNavButtonsState()
    }

    private fun updateOmnibox(url: String) {
        if (omniboxInput.hasFocus()) return
        suppressOmniboxTextWatcher = true
        omniboxInput.setText(OmniboxFormatter.formatDisplayUrl(url))
        suppressOmniboxTextWatcher = false
        updateShieldUi()
    }

    private fun updateBookmarkStar(url: String) {
        // Bookmark state is now surfaced cleanly inside the Main Menu Sheet header.
    }

    private fun updateNavButtonsState() {
        val tab = currentTab()
        val canBack = tab?.webView?.canGoBack() == true
        val canFwd = tab?.webView?.canGoForward() == true
        btnNavBack.isEnabled = canBack
        btnNavForward.isEnabled = canFwd
        iconNavBack.alpha = if (canBack) 1.0f else 0.30f
        iconNavForward.alpha = if (canFwd) 1.0f else 0.30f

        val loading = tab?.isLoading == true
        btnOmniboxAction.setImageResource(if (loading) R.drawable.ic_close else R.drawable.ic_refresh)
        btnOmniboxAction.contentDescription = if (loading) "Stop loading" else "Reload page"
    }

    private fun updateShieldUi() {
        val pal = resolveThemePalette()
        val enabled = data.settings.adblockEnabled
        val tab = currentTab()
        val host = OmniboxFormatter.extractCleanHost(tab?.url.orEmpty())
        val isWhitelisted = host.isNotBlank() && synchronized(stateLock) { data.whitelist.contains(host) }
        val active = enabled && !isWhitelisted
        val isInternal = PageRenderer.isInternalUrl(tab?.url.orEmpty())
        val tabBlocked = tab?.sessionBlocked ?: 0

        btnShieldIcon.setImageResource(if (active) R.drawable.ic_shield else R.drawable.ic_shield_off)
        val iconTint = when {
            isInternal && active -> pal.accent
            active -> pal.shieldGreen
            else -> pal.muted
        }
        ThemePalette.applyTint(btnShieldIcon, iconTint)
        btnShieldIcon.alpha = if (active) 1.0f else 0.55f

        if (tabBlocked > 0 && active) {
            shieldBadge.visibility = View.VISIBLE
            shieldBadge.text = if (tabBlocked > 99) "99+" else tabBlocked.toString()
            shieldBadge.background = ThemePalette.makeRoundedBox(this, pal.shieldGreen, Color.TRANSPARENT, 999f, 0f)
        } else {
            shieldBadge.visibility = View.GONE
        }
    }

    private fun updateTabsCountBadge() {
        val label = if (tabs.size > 99) "99" else tabs.size.toString()
        tabsCountBadge.text = label
        tvTabsBadge.text = label
    }

    private fun resolveThemePalette(): AndroidThemePalette =
        ThemePalette.resolve(this, data.settings.themeAccent, data.settings.themeMode)

    private fun cycleTheme() {
        val order = listOf("arcade", "cyber", "emerald", "crimson", "midnight")
        val cur = ThemePalette.canonicalThemeName(data.settings.themeAccent)
        val idx = order.indexOf(cur)
        val next = order[(idx + 1) % order.size]
        applyThemeAccent(next, showToast = true)
    }

    private fun applyThemeAccent(accent: String, showToast: Boolean = false) {
        data.settings.themeAccent = accent
        saveData()
        updateThemeUi()
        pushThemeToPages()
        if (showToast) {
            val label = when (accent) {
                "cyber" -> "Cyber Neon"
                "emerald" -> "Retro Matrix"
                "crimson" -> "Ghost Crimson"
                "midnight" -> "Stealth Slate"
                else -> "Classic Arcade"
            }
            toast("Theme: $label")
        }
    }

    private fun applyThemeMode(mode: String) {
        data.settings.themeMode = mode
        saveData()
        updateThemeUi()
        pushThemeToPages()
    }

    private fun updateThemeUi() {
        val pal = resolveThemePalette()

        rootLayout.setBackgroundColor(pal.pageBg)
        chromeBar.setBackgroundColor(pal.barBg)
        topChromeDivider.setBackgroundColor(pal.divider)
        bottomDivider.setBackgroundColor(pal.divider)
        bottomNavBar.setBackgroundColor(pal.barBg)
        findBar.setBackgroundColor(pal.barBg)
        webViewContainer.setBackgroundColor(pal.pageBg)

        val omniStroke = if (omniboxInput.hasFocus()) pal.accent else pal.border
        val omniStrokeDp = if (omniboxInput.hasFocus()) 1.5f else 1f
        omniboxPill.background = ThemePalette.makeRoundedBox(this, pal.pillBg, omniStroke, 20f, omniStrokeDp)
        omniboxInput.setTextColor(pal.text)
        omniboxInput.setHintTextColor(pal.muted)

        btnShieldWrap.background = ThemePalette.makeFocusableBox(
            this, Color.TRANSPARENT, Color.TRANSPARENT, pal.accent, 999f, pal.btnBg, pal.ripple
        )
        btnOmniboxClear.background = ThemePalette.makeRippleBox(this, Color.TRANSPARENT, Color.TRANSPARENT, pal.ripple, 999f, 0f)
        btnOmniboxAction.background = ThemePalette.makeRippleBox(this, Color.TRANSPARENT, Color.TRANSPARENT, pal.ripple, 999f, 0f)
        ThemePalette.applyTint(btnOmniboxClear, pal.muted)
        ThemePalette.applyTint(btnOmniboxAction, pal.muted)

        // Bottom Navigation Bar
        btnNavBack.background = ThemePalette.makeRippleBox(this, Color.TRANSPARENT, Color.TRANSPARENT, pal.ripple, 12f, 0f)
        btnNavForward.background = ThemePalette.makeRippleBox(this, Color.TRANSPARENT, Color.TRANSPARENT, pal.ripple, 12f, 0f)
        btnNavArcade.background = ThemePalette.makeRippleBox(this, Color.TRANSPARENT, Color.TRANSPARENT, pal.ripple, 12f, 0f)
        btnNavTabs.background = ThemePalette.makeRippleBox(this, Color.TRANSPARENT, Color.TRANSPARENT, pal.ripple, 12f, 0f)
        btnNavMenu.background = ThemePalette.makeRippleBox(this, Color.TRANSPARENT, Color.TRANSPARENT, pal.ripple, 12f, 0f)
        ThemePalette.applyTint(iconNavBack, pal.text)
        ThemePalette.applyTint(iconNavForward, pal.text)
        ThemePalette.applyTint(iconNavMenu, pal.text)

        navArcadePill.background = ThemePalette.makeRoundedBox(
            this, pal.accentSoft, ColorUtils.setAlphaComponent(pal.accent, 95), 999f, 1f
        )
        ThemePalette.applyTint(iconNavArcade, pal.accent)

        tabsCountBadge.setTextColor(pal.text)
        tabsCountBadge.background = ThemePalette.makeRoundedBox(this, Color.TRANSPARENT, pal.text, 6f, 1.5f)
        menuDownloadDot.background = ThemePalette.makeRoundedBox(this, pal.accent, pal.barBg, 999f, 1f)

        // TV Chrome Actions
        btnTvArcade.background = ThemePalette.makeFocusableBox(this, pal.accentSoft, Color.TRANSPARENT, pal.accent, 10f, pal.btnBg, pal.ripple)
        ThemePalette.applyTint(btnTvArcade, pal.accent)
        btnTvTabs.background = ThemePalette.makeFocusableBox(this, Color.TRANSPARENT, Color.TRANSPARENT, pal.accent, 10f, pal.btnBg, pal.ripple)
        tvTabsBadge.setTextColor(pal.text)
        tvTabsBadge.background = ThemePalette.makeRoundedBox(this, Color.TRANSPARENT, pal.text, 6f, 1.5f)
        btnTvMenu.background = ThemePalette.makeFocusableBox(this, Color.TRANSPARENT, Color.TRANSPARENT, pal.accent, 10f, pal.btnBg, pal.ripple)
        ThemePalette.applyTint(btnTvMenu, pal.text)

        // Find Bar
        findPill.background = ThemePalette.makeRoundedBox(this, pal.pillBg, pal.border, 19f, 1f)
        ThemePalette.applyTint(findIcon, pal.muted)
        findInput.setTextColor(pal.text)
        findInput.setHintTextColor(pal.muted)
        findCount.setTextColor(pal.muted)
        findCount.background = ThemePalette.makeRoundedBox(this, pal.btnBg, Color.TRANSPARENT, 999f, 0f)
        ThemePalette.applyTint(findPrev, pal.text)
        ThemePalette.applyTint(findNext, pal.text)
        ThemePalette.applyTint(findClose, pal.muted)
        findPrev.background = ThemePalette.makeRippleBox(this, Color.TRANSPARENT, Color.TRANSPARENT, pal.ripple, 999f, 0f)
        findNext.background = ThemePalette.makeRippleBox(this, Color.TRANSPARENT, Color.TRANSPARENT, pal.ripple, 999f, 0f)
        findClose.background = ThemePalette.makeRippleBox(this, Color.TRANSPARENT, Color.TRANSPARENT, pal.ripple, 999f, 0f)

        // Progress Bar
        pageProgress.progressTintList = ColorStateList.valueOf(pal.accent)
        pageProgress.progressBackgroundTintList = ColorStateList.valueOf(pal.barBg)

        // Sleek Arcade Exit Pill
        btnArcadeBrowseToggle.background = ThemePalette.makeFocusableBox(
            this,
            pal.arcadePillBg,
            ColorUtils.setAlphaComponent(Color.WHITE, 55),
            pal.accent,
            999f,
            pal.btnBg,
            pal.ripple
        )
        ThemePalette.applyTint(btnArcadeBrowseIcon, Color.WHITE)
        btnArcadeBrowseLabel.setTextColor(Color.WHITE)

        updateShieldUi()
        updateDownloadsBadge()

        @Suppress("DEPRECATION")
        window.statusBarColor = pal.barBg
        @Suppress("DEPRECATION")
        window.navigationBarColor = pal.barBg
        val insetsController = WindowInsetsControllerCompat(window, window.decorView)
        insetsController.isAppearanceLightStatusBars = pal.isLight
        insetsController.isAppearanceLightNavigationBars = pal.isLight
    }

    private fun toggleWorkArcadeMode() {
        setWorkMode(!data.settings.workMode, showToast = false)
    }

    private fun setWorkMode(work: Boolean, showToast: Boolean = false) {
        if (data.settings.workMode == work) return
        data.settings.workMode = work
        saveData()
        applyOrientationAndModeUi()
        pushWorkModeToPages()
        if (showToast) {
            val modeLabel = if (work) {
                if (isTvDevice()) "Browse Mode (Landscape)" else "Browse Mode (Portrait)"
            } else {
                "Arcade Mode (Fullscreen)"
            }
            toast(modeLabel)
        }
    }

    private fun applyFullscreenSystemBars(fullscreen: Boolean) {
        val controller = WindowCompat.getInsetsController(window, window.decorView)
        if (fullscreen) {
            window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
            controller.systemBarsBehavior =
                WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
            controller.hide(WindowInsetsCompat.Type.systemBars())
        } else {
            window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
            controller.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_DEFAULT
            controller.show(WindowInsetsCompat.Type.systemBars())
        }
    }

    private fun applyOrientationAndModeUi() {
        val work = data.settings.workMode
        val tv = isTvDevice()
        requestedOrientation = if (work && !tv) {
            ActivityInfo.SCREEN_ORIENTATION_PORTRAIT
        } else {
            ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
        }
        applyFullscreenSystemBars(fullscreen = !work)

        if (work) {
            chromeBar.visibility = View.VISIBLE
            bottomNavBar.visibility = if (tv) View.GONE else View.VISIBLE
            bottomDivider.visibility = if (tv) View.GONE else View.VISIBLE
            btnArcadeBrowseToggle.visibility = View.GONE
            exitArcadeSurface()
            currentTab()?.webView?.let { wv ->
                wv.visibility = View.VISIBLE
                wv.onResume()
            }
            applyAddressBarPosition()
        } else {
            hideKeyboard(omniboxInput)
            omniboxInput.clearFocus()
            suggestionsController.hide()
            if (findBar.visibility == View.VISIBLE) {
                toggleFindBar(false)
            }
            downloadsSheetDialog?.dismiss()
            activeMenuDialog?.dismiss()
            chromeBar.visibility = View.GONE
            topChromeDivider.visibility = View.GONE
            bottomNavBar.visibility = View.GONE
            bottomDivider.visibility = View.GONE
            pageProgress.visibility = View.GONE
            btnArcadeBrowseToggle.visibility = View.VISIBLE
            tabs.forEach { tab ->
                tab.webView.visibility = View.GONE
                tab.webView.onPause()
            }
            enterArcadeSurface()
        }
        ViewCompat.requestApplyInsets(rootLayout)
    }

    @SuppressLint("SetJavaScriptEnabled")
    private fun createArcadeWebView(): WebView {
        val wv = WebView(this)
        wv.layoutParams = FrameLayout.LayoutParams(
            ViewGroup.LayoutParams.MATCH_PARENT,
            ViewGroup.LayoutParams.MATCH_PARENT
        )
        wv.setBackgroundColor(Color.parseColor("#080A14"))
        val s = wv.settings
        s.javaScriptEnabled = true
        s.domStorageEnabled = true
        s.databaseEnabled = true
        s.mediaPlaybackRequiresUserGesture = false
        s.useWideViewPort = true
        s.loadWithOverviewMode = true
        s.builtInZoomControls = false
        s.displayZoomControls = false
        wv.addJavascriptInterface(GridBridge("__arcade__"), "GridBridge")
        wv.webChromeClient = WebChromeClient()
        wv.webViewClient = object : WebViewClient() {
            override fun shouldInterceptRequest(
                view: WebView?,
                request: WebResourceRequest?
            ): WebResourceResponse? {
                return try {
                    val reqUrl = request?.url?.toString() ?: return null
                    PageRenderer.interceptInternalRequest(
                        reqUrl,
                        assets,
                        data,
                        lastFailedUrl,
                        isDefaultBrowser = isDefaultBrowser()
                    )
                } catch (_: Throwable) {
                    null
                }
            }

            override fun shouldOverrideUrlLoading(
                view: WebView?,
                request: WebResourceRequest?
            ): Boolean {
                val reqUrl = request?.url?.toString() ?: return false
                if (reqUrl.startsWith("grid://arcade") ||
                    reqUrl.startsWith("pacbrowse://arcade") ||
                    reqUrl.startsWith("${PageRenderer.INTERNAL_ORIGIN}/arcade")
                ) {
                    return false
                }
                setWorkMode(true, showToast = false)
                navigateCurrentTab(reqUrl)
                return true
            }

            override fun onPageCommitVisible(view: WebView?, url: String?) {
                // Reveal as soon as the page commits a visible frame; the early
                // THEME_JSON boot script has already applied arcade-only classes.
                if (!data.settings.workMode && view === arcadeWebView) {
                    view?.visibility = View.VISIBLE
                }
            }

            override fun onPageFinished(view: WebView?, url: String?) {
                updateArcadeSafeAreaUi()
                view?.evaluateJavascript(
                    "window.__applyTheme && window.__applyTheme(${data.toThemeJson(arcadeOnly = true)});",
                    null
                )
                view?.evaluateJavascript(
                    "window.__onProfileUpdated && window.__onProfileUpdated(${data.toPacJson()});",
                    null
                )
                view?.evaluateJavascript(
                    "window.__onInvadersProfileUpdated && window.__onInvadersProfileUpdated(${data.toInvadersJson()});",
                    null
                )
                view?.evaluateJavascript(
                    "window.__onChessProfileUpdated && window.__onChessProfileUpdated(${data.toChessJson()});",
                    null
                )
                view?.evaluateJavascript(controllerScript, null)
                if (isTvDevice()) {
                    view?.evaluateJavascript("window.__setTvMode && window.__setTvMode(true);", null)
                }
                if (!data.settings.workMode && view === arcadeWebView) {
                    view?.visibility = View.VISIBLE
                }
            }

            override fun onRenderProcessGone(
                view: WebView?,
                detail: RenderProcessGoneDetail?
            ): Boolean {
                arcadeWebView?.let { old ->
                    webViewContainer.removeView(old)
                    old.destroy()
                }
                arcadeWebView = null
                if (!data.settings.workMode) {
                    enterArcadeSurface()
                }
                return true
            }
        }
        return wv
    }

    private fun enterArcadeSurface() {
        val existing = arcadeWebView
        if (existing == null) {
            val wv = try {
                createArcadeWebView()
            } catch (t: Throwable) {
                showWebViewRecoveryCard(t)
                return
            }
            // Keep hidden until onPageFinished applies arcade-only state to avoid
            // a brief flash of the wrong (default landing) screen.
            wv.visibility = View.INVISIBLE
            arcadeWebView = wv
            webViewContainer.addView(wv)
            wv.loadUrl(PageRenderer.toWebViewUrl("grid://arcade"))
        } else {
            existing.visibility = View.VISIBLE
            existing.onResume()
            existing.bringToFront()
            updateArcadeSafeAreaUi()
            existing.evaluateJavascript(
                "window.__applyTheme && window.__applyTheme(${data.toThemeJson(arcadeOnly = true)});" +
                    "window.__onProfileUpdated && window.__onProfileUpdated(${data.toPacJson()});" +
                    (if (isTvDevice()) "window.__setTvMode && window.__setTvMode(true);" else "") +
                    "window.__enterAndroidArcade && window.__enterAndroidArcade();",
                null
            )
        }
    }

    private fun exitArcadeSurface() {
        arcadeWebView?.let { wv ->
            wv.evaluateJavascript("window.__pauseForBrowse && window.__pauseForBrowse();", null)
            wv.visibility = View.GONE
            wv.onPause()
        }
    }

    private fun updateDownloadsBadge() {
        val active = data.downloads.count { it.status == "in_progress" }
        menuDownloadDot.visibility = if (active > 0) View.VISIBLE else View.GONE
    }

    private fun toggleFindBar(show: Boolean) {
        if (show) {
            findBar.visibility = View.VISIBLE
            findInput.requestFocus()
        } else {
            findBar.visibility = View.GONE
            currentTab()?.webView?.clearMatches()
            findCount.text = "0/0"
            hideKeyboard(findInput)
        }
    }

    private fun applyDesktopMode(wv: WebView, desktop: Boolean) {
        val defaultUa = WebSettings.getDefaultUserAgent(this)
        wv.settings.userAgentString = if (desktop) {
            defaultUa.replace("Mobile", "").replace("Android", "X11; Linux x86_64")
        } else {
            defaultUa
        }
        wv.settings.useWideViewPort = true
        wv.settings.loadWithOverviewMode = true
    }

    private fun openTabsSheet() {
        dismissOmniboxEditing()
        currentTab()?.let { captureTabThumbnail(it) }
        val previews = tabs.mapIndexed { idx, tab ->
            TabPreviewItem(
                index = idx,
                title = tab.title,
                url = tab.url,
                isActive = idx == activeTabIndex,
                thumbnail = tab.thumbnail
            )
        }
        BrowserSheets.showTabsSheet(
            context = this,
            pal = resolveThemePalette(),
            tabs = previews,
            canReopen = closedTabs.isNotEmpty(),
            onSelectTab = { idx -> switchToTab(idx) },
            onCloseTab = { idx ->
                closeTab(idx)
                if (tabs.isNotEmpty()) openTabsSheet()
            },
            onCloseAll = { closeAllTabs() },
            onNewTab = { createTab("grid://newtab", select = true) },
            onReopenTab = {
                val last = closedTabs.removeFirstOrNull() ?: return@showTabsSheet
                createTab(last.url, select = true)
            }
        )
    }

    private fun openDownloadsSheet() {
        dismissOmniboxEditing()
        val pal = resolveThemePalette()
        val handle = BrowserSheets.showDownloadsSheet(
            context = this,
            pal = pal,
            downloads = data.downloads.toList(),
            formatBytes = { formatBytes(it) },
            onClear = {
                data.downloads.clear()
                saveData()
                updateDownloadsBadge()
                refreshDownloadsSheetIfOpen()
                pushDownloadsToPages()
            },
            onOpenAllPage = { navigateCurrentTab("grid://downloads") },
            onOpenFile = { dl -> openDownloadedFile(dl.path) },
            onRemove = { dl ->
                data.downloads.removeAll { it.id == dl.id }
                saveData()
                updateDownloadsBadge()
                refreshDownloadsSheetIfOpen()
                pushDownloadsToPages()
            },
            onDismiss = {
                downloadsSheetDialog = null
                downloadsHandle = null
            }
        )
        downloadsHandle = handle
        downloadsSheetDialog = handle.dialog
    }

    private fun refreshDownloadsSheetIfOpen() {
        downloadsHandle?.refresh(
            downloads = data.downloads.toList(),
            pal = resolveThemePalette(),
            formatBytes = { formatBytes(it) },
            onOpen = { dl -> openDownloadedFile(dl.path) },
            onRemove = { dl ->
                data.downloads.removeAll { it.id == dl.id }
                saveData()
                updateDownloadsBadge()
                refreshDownloadsSheetIfOpen()
                pushDownloadsToPages()
            }
        )
    }

    private fun openSiteShieldSheet() {
        dismissOmniboxEditing()
        val tab = currentTab() ?: return
        val host = OmniboxFormatter.extractCleanHost(tab.url)
        val isWhitelisted = host.isNotBlank() && synchronized(stateLock) { data.whitelist.contains(host) }
        BrowserSheets.showSiteShieldSheet(
            context = this,
            pal = resolveThemePalette(),
            url = tab.url,
            sessionBlocked = tab.sessionBlocked,
            totalBlocked = data.totalAdsBlocked,
            adblockEnabled = data.settings.adblockEnabled,
            isWhitelisted = isWhitelisted,
            desktopSite = data.settings.desktopSite,
            onToggleAdblock = { enabled ->
                data.settings.adblockEnabled = enabled
                saveData()
                updateShieldUi()
                pushAdblockToPages()
                tab.webView.reload()
                toast(if (enabled) "Ghost-Shield ON" else "Ghost-Shield OFF")
            },
            onToggleWhitelist = { siteHost ->
                val paused = synchronized(stateLock) {
                    if (data.whitelist.contains(siteHost)) {
                        data.whitelist.remove(siteHost)
                        false
                    } else {
                        data.whitelist.add(siteHost)
                        true
                    }
                }
                saveData()
                updateShieldUi()
                tab.webView.reload()
                toast(if (paused) "Paused shield on $siteHost" else "Resumed shield on $siteHost")
            },
            onReload = { tab.webView.reload() },
            onShare = { shareUrl(tab.title, tab.url) },
            onCopyUrl = { copyTextToClipboard(tab.url, "Link copied") },
            onToggleDesktop = { toggleDesktopSite() }
        )
    }

    private fun toggleDesktopSite() {
        data.settings.desktopSite = !data.settings.desktopSite
        saveData()
        tabs.forEach { applyDesktopMode(it.webView, data.settings.desktopSite) }
        currentTab()?.webView?.reload()
        toast(if (data.settings.desktopSite) "Desktop site ON" else "Mobile site ON")
    }

    private fun openMainMenuSheet() {
        dismissOmniboxEditing()
        val tab = currentTab()
        val activeDl = data.downloads.count { it.status == "in_progress" }
        val url = tab?.url.orEmpty()
        activeMenuDialog = BrowserSheets.showMainMenuSheet(
            context = this,
            palProvider = { resolveThemePalette() },
            currentTitle = tab?.title.orEmpty(),
            currentUrl = url,
            isBookmarked = data.isBookmarked(url),
            isWorkMode = data.settings.workMode,
            desktopSite = data.settings.desktopSite,
            themeAccent = data.settings.themeAccent,
            themeMode = data.settings.themeMode,
            bottomAddressBar = data.settings.bottomAddressBar,
            isTv = isTvDevice(),
            downloadsCount = data.downloads.size,
            activeDownloads = activeDl,
            versionName = BuildConfig.VERSION_NAME,
            onToggleBookmark = {
                val t = currentTab() ?: return@showMainMenuSheet
                val added = data.toggleBookmark(t.title, t.url)
                saveData()
                toast(if (added) "Bookmarked!" else "Removed bookmark")
            },
            onShare = {
                val t = currentTab() ?: return@showMainMenuSheet
                shareUrl(t.title, t.url)
            },
            onCopyUrl = {
                val t = currentTab() ?: return@showMainMenuSheet
                copyTextToClipboard(t.url, "Link copied")
            },
            onNewTab = { createTab("grid://newtab", select = true) },
            onBookmarks = { navigateCurrentTab("grid://bookmarks") },
            onHistory = { navigateCurrentTab("grid://history") },
            onDownloads = { openDownloadsSheet() },
            onFindInPage = { toggleFindBar(true) },
            onToggleDesktop = { toggleDesktopSite() },
            onToggleArcade = { toggleWorkArcadeMode() },
            onSettings = { navigateCurrentTab("grid://settings") },
            onSelectThemeAccent = { accent -> applyThemeAccent(accent, showToast = false) },
            onSelectThemeMode = { mode -> applyThemeMode(mode) },
            onToggleAddressBarPos = {
                data.settings.bottomAddressBar = !data.settings.bottomAddressBar
                saveData()
                applyAddressBarPosition()
                toast(if (data.settings.bottomAddressBar) "Address bar at bottom" else "Address bar at top")
            },
            onExportSave = { exportSaveLauncher.launch("Grid-Save.grid") },
            onImportSave = { importSaveLauncher.launch(arrayOf("*/*")) },
            onCheckUpdates = { checkForUpdates() }
        ).also { dlg ->
            dlg.setOnDismissListener { if (activeMenuDialog === dlg) activeMenuDialog = null }
        }
    }

    private fun handleDownload(
        url: String,
        userAgent: String?,
        contentDisposition: String?,
        mimeType: String?,
        contentLength: Long
    ) {
        val filename = URLUtil.guessFileName(url, contentDisposition, mimeType)
        val dm = getSystemService(Context.DOWNLOAD_SERVICE) as DownloadManager
        val request = DownloadManager.Request(Uri.parse(url)).apply {
            setTitle(filename)
            setDescription("Downloading with Grid")
            if (!userAgent.isNullOrBlank()) addRequestHeader("User-Agent", userAgent)
            val cookies = CookieManager.getInstance().getCookie(url)
            if (!cookies.isNullOrBlank()) addRequestHeader("Cookie", cookies)
            setNotificationVisibility(DownloadManager.Request.VISIBILITY_VISIBLE_NOTIFY_COMPLETED)
            setDestinationInExternalPublicDir(Environment.DIRECTORY_DOWNLOADS, filename)
        }

        val dlId = try {
            dm.enqueue(request)
        } catch (e: Exception) {
            toast("Download failed: ${e.message}")
            return
        }

        val destFile = File(
            Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOWNLOADS),
            filename
        )
        val entry = DownloadEntry(
            id = UUID.randomUUID().toString(),
            url = url,
            filename = filename,
            path = destFile.absolutePath,
            totalBytes = contentLength.coerceAtLeast(0L),
            receivedBytes = 0L,
            status = "in_progress",
            startedAt = BrowserData.nowTimestamp(),
            systemDownloadId = dlId
        )
        data.downloads.add(0, entry)
        saveData()
        updateDownloadsBadge()
        pushDownloadsToPages()
        toast("Downloading $filename…")
        mainHandler.removeCallbacks(downloadPoller)
        mainHandler.postDelayed(downloadPoller, 500)
    }

    private fun pollActiveDownloads(): Boolean {
        val dm = getSystemService(Context.DOWNLOAD_SERVICE) as DownloadManager
        var changed = false
        for (dl in data.downloads) {
            if (dl.status != "in_progress" || dl.systemDownloadId < 0) continue
            val query = DownloadManager.Query().setFilterById(dl.systemDownloadId)
            dm.query(query)?.use { c ->
                if (c.moveToFirst()) {
                    val statusIdx = c.getColumnIndex(DownloadManager.COLUMN_STATUS)
                    val totalIdx = c.getColumnIndex(DownloadManager.COLUMN_TOTAL_SIZE_BYTES)
                    val soFarIdx = c.getColumnIndex(DownloadManager.COLUMN_BYTES_DOWNLOADED_SO_FAR)
                    val localUriIdx = c.getColumnIndex(DownloadManager.COLUMN_LOCAL_URI)
                    val sysStatus = if (statusIdx >= 0) c.getInt(statusIdx) else DownloadManager.STATUS_RUNNING
                    val total = if (totalIdx >= 0) c.getLong(totalIdx) else dl.totalBytes
                    val soFar = if (soFarIdx >= 0) c.getLong(soFarIdx) else dl.receivedBytes
                    val localUri = if (localUriIdx >= 0) c.getString(localUriIdx) else null
                    if (!localUri.isNullOrBlank()) {
                        Uri.parse(localUri).path?.let { dl.path = it }
                    }
                    if (total > 0) dl.totalBytes = total
                    dl.receivedBytes = soFar
                    dl.status = when (sysStatus) {
                        DownloadManager.STATUS_SUCCESSFUL -> "completed"
                        DownloadManager.STATUS_FAILED -> "failed"
                        else -> "in_progress"
                    }
                    changed = true
                }
            }
        }
        if (changed) saveData()
        return changed
    }

    private fun openDownloadedFile(path: String) {
        val file = File(path)
        if (!file.exists()) {
            toast("File not found")
            return
        }
        try {
            val uri = FileProvider.getUriForFile(this, "$packageName.fileprovider", file)
            val mime = contentResolver.getType(uri) ?: "*/*"
            val intent = Intent(Intent.ACTION_VIEW).apply {
                setDataAndType(uri, mime)
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            }
            startActivity(Intent.createChooser(intent, "Open with"))
        } catch (e: Exception) {
            toast("Cannot open file: ${e.message}")
        }
    }

    private fun checkForUpdates() {
        toast("Checking GitHub releases…")
        bgExecutor.execute {
            try {
                val conn = (URL("https://api.github.com/repos/sageajnz-create/Grid-Browser/releases/latest")
                    .openConnection() as HttpURLConnection).apply {
                    requestMethod = "GET"
                    setRequestProperty("Accept", "application/vnd.github+json")
                    setRequestProperty("User-Agent", "Grid-Android/${BuildConfig.VERSION_NAME}")
                    connectTimeout = 8000
                    readTimeout = 8000
                }
                val body = conn.inputStream.bufferedReader().use { it.readText() }
                val json = JSONObject(body)
                val tag = json.optString("tag_name", "")
                val htmlUrl = json.optString("html_url", "https://github.com/sageajnz-create/Grid-Browser/releases")
                var directApkUrl: String? = null
                val assetsArr = json.optJSONArray("assets")
                if (assetsArr != null) {
                    for (i in 0 until assetsArr.length()) {
                        val asset = assetsArr.optJSONObject(i) ?: continue
                        if (asset.optString("name") == "Grid-android.apk") {
                            val dl = asset.optString("browser_download_url")
                            if (dl.isNotBlank()) directApkUrl = dl
                            break
                        }
                    }
                }
                val latest = tag.removePrefix("v")
                val current = BuildConfig.VERSION_NAME

                mainHandler.post {
                    if (latest.isNotBlank() && isNewerVersion(latest, current)) {
                        if (directApkUrl != null) {
                            AlertDialog.Builder(this)
                                .setTitle("Update Available ($tag)")
                                .setMessage("You are running v$current. Grid $tag is ready to download and install automatically.")
                                .setPositiveButton("Update Now") { _, _ ->
                                    downloadAndInstallUpdate(directApkUrl, tag)
                                }
                                .setNegativeButton("Later", null)
                                .show()
                        } else {
                            AlertDialog.Builder(this)
                                .setTitle("Update Available ($tag)")
                                .setMessage("You are running v$current. Grid $tag is available on GitHub.")
                                .setPositiveButton("Open Release") { _, _ ->
                                    navigateCurrentTab(htmlUrl)
                                }
                                .setNegativeButton("Later", null)
                                .show()
                        }
                    } else {
                        toast("Grid v$current is up to date!")
                    }
                }
            } catch (e: Exception) {
                mainHandler.post { toast("Update check failed: ${e.message}") }
            }
        }
    }

    private fun openRedirectingConnection(startUrl: String): HttpURLConnection {
        var currentUrl = startUrl
        repeat(6) {
            val conn = (URL(currentUrl).openConnection() as HttpURLConnection).apply {
                instanceFollowRedirects = false
                connectTimeout = 15000
                readTimeout = 30000
                setRequestProperty("User-Agent", "Grid-Android/${BuildConfig.VERSION_NAME}")
            }
            val code = conn.responseCode
            if (code in 300..399) {
                val loc = conn.getHeaderField("Location")
                conn.disconnect()
                if (loc.isNullOrBlank()) throw IllegalStateException("Redirect missing Location")
                currentUrl = URL(URL(currentUrl), loc).toString()
            } else {
                if (code !in 200..299) {
                    conn.disconnect()
                    throw IllegalStateException("HTTP $code downloading update")
                }
                return conn
            }
        }
        throw IllegalStateException("Too many redirects downloading update")
    }

    private fun downloadAndInstallUpdate(apkUrl: String, tag: String) {
        val density = resources.displayMetrics.density.coerceAtLeast(1f)
        val pad = (20 * density).toInt()
        val box = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(pad, pad, pad, pad / 2)
        }
        val statusText = TextView(this).apply {
            text = "Downloading Grid $tag…"
            textSize = 14f
        }
        val bar = ProgressBar(this, null, android.R.attr.progressBarStyleHorizontal).apply {
            isIndeterminate = true
            max = 100
            setPadding(0, (12 * density).toInt(), 0, 0)
        }
        box.addView(statusText)
        box.addView(bar)

        val cancelled = AtomicBoolean(false)
        val progressDialog = AlertDialog.Builder(this)
            .setTitle("Updating Grid")
            .setView(box)
            .setCancelable(false)
            .setNegativeButton("Cancel") { d, _ ->
                cancelled.set(true)
                d.dismiss()
            }
            .show()

        bgExecutor.execute {
            val updatesDir = File(cacheDir, "updates").apply { mkdirs() }
            updatesDir.listFiles()?.forEach { old -> old.delete() }
            val safeTag = tag.replace(Regex("[^A-Za-z0-9._-]"), "_")
            val tmpFile = File(updatesDir, "Grid-$safeTag.apk.tmp")
            val destFile = File(updatesDir, "Grid-$safeTag.apk")
            try {
                val conn = openRedirectingConnection(apkUrl)
                val total = conn.contentLengthLong
                var downloaded = 0L
                var lastUiBytes = 0L

                conn.inputStream.use { input ->
                    tmpFile.outputStream().use { output ->
                        val buf = ByteArray(16 * 1024)
                        while (!cancelled.get()) {
                            val read = input.read(buf)
                            if (read <= 0) break
                            output.write(buf, 0, read)
                            downloaded += read
                            if (downloaded - lastUiBytes >= 131072L) {
                                lastUiBytes = downloaded
                                val pct = if (total > 0L) ((downloaded * 100L) / total).toInt().coerceIn(0, 100) else -1
                                val mbDone = String.format("%.1f", downloaded / (1024.0 * 1024.0))
                                mainHandler.post {
                                    if (!cancelled.get()) {
                                        if (pct >= 0) {
                                            val mbTot = String.format("%.1f", total / (1024.0 * 1024.0))
                                            bar.isIndeterminate = false
                                            bar.progress = pct
                                            statusText.text = "Downloading Grid $tag… $pct% ($mbDone / $mbTot MB)"
                                        } else {
                                            statusText.text = "Downloading Grid $tag… $mbDone MB"
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                conn.disconnect()

                if (cancelled.get()) {
                    tmpFile.delete()
                    return@execute
                }
                if (tmpFile.length() < 1024L) {
                    tmpFile.delete()
                    throw IllegalStateException("Downloaded APK is empty")
                }
                if (destFile.exists()) destFile.delete()
                if (!tmpFile.renameTo(destFile)) {
                    throw IllegalStateException("Could not finalize update file")
                }
                mainHandler.post {
                    if (progressDialog.isShowing) progressDialog.dismiss()
                    promptInstallApk(destFile)
                }
            } catch (e: Exception) {
                tmpFile.delete()
                mainHandler.post {
                    if (progressDialog.isShowing) progressDialog.dismiss()
                    if (!cancelled.get()) {
                        toast("Update download failed: ${e.message}")
                    }
                }
            }
        }
    }

    private fun promptInstallApk(apkFile: File) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O && !packageManager.canRequestPackageInstalls()) {
            pendingUpdateApk = apkFile
            AlertDialog.Builder(this)
                .setTitle("Allow App Installs")
                .setMessage("To install updates automatically, allow Grid to install unknown apps, then press Back.")
                .setPositiveButton("Open Settings") { _, _ ->
                    try {
                        val intent = Intent(
                            Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
                            Uri.parse("package:$packageName")
                        )
                        installPermissionLauncher.launch(intent)
                    } catch (_: Exception) {
                        toast("Enable Unknown Sources for Grid in TV Settings > Security & Restrictions")
                    }
                }
                .setNegativeButton("Cancel") { _, _ ->
                    pendingUpdateApk = null
                }
                .show()
            return
        }
        launchApkInstaller(apkFile)
    }

    private fun launchApkInstaller(apkFile: File) {
        try {
            val uri = FileProvider.getUriForFile(this, "$packageName.fileprovider", apkFile)
            val intent = Intent(Intent.ACTION_VIEW).apply {
                setDataAndType(uri, "application/vnd.android.package-archive")
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_GRANT_READ_URI_PERMISSION)
            }
            startActivity(intent)
        } catch (e: Exception) {
            toast("Could not start installer: ${e.message}")
        }
    }

    private fun isNewerVersion(latest: String, current: String): Boolean {
        val lParts = latest.split('.').map { it.takeWhile { c -> c.isDigit() }.toIntOrNull() ?: 0 }
        val cParts = current.split('.').map { it.takeWhile { c -> c.isDigit() }.toIntOrNull() ?: 0 }
        val maxLen = maxOf(lParts.size, cParts.size)
        for (i in 0 until maxLen) {
            val l = lParts.getOrElse(i) { 0 }
            val c = cParts.getOrElse(i) { 0 }
            if (l != c) return l > c
        }
        return false
    }

    private fun refreshInternalPages() {
        tabs.forEach { tab ->
            if (PageRenderer.isInternalUrl(tab.url)) {
                tab.webView.reload()
            }
        }
        arcadeWebView?.reload()
    }

    private fun pushPacToPages() {
        val js = "window.__onProfileUpdated && window.__onProfileUpdated(${data.toPacJson()});"
        tabs.forEach { if (PageRenderer.isInternalUrl(it.url)) it.webView.evaluateJavascript(js, null) }
        arcadeWebView?.evaluateJavascript(js, null)
    }

    private fun pushInvadersToPages() {
        val js = "window.__onInvadersProfileUpdated && window.__onInvadersProfileUpdated(${data.toInvadersJson()});"
        tabs.forEach { if (PageRenderer.isInternalUrl(it.url)) it.webView.evaluateJavascript(js, null) }
        arcadeWebView?.evaluateJavascript(js, null)
    }

    private fun pushChessToPages() {
        val js = "window.__onChessProfileUpdated && window.__onChessProfileUpdated(${data.toChessJson()});"
        tabs.forEach { if (PageRenderer.isInternalUrl(it.url)) it.webView.evaluateJavascript(js, null) }
        arcadeWebView?.evaluateJavascript(js, null)
    }

    private fun pushAdblockToPages() {
        val js = "window.__onAdblockUpdated && window.__onAdblockUpdated(${data.settings.adblockEnabled}, ${data.totalAdsBlocked});"
        tabs.forEach { if (PageRenderer.isInternalUrl(it.url)) it.webView.evaluateJavascript(js, null) }
    }

    private fun isArcadeTabUrl(url: String): Boolean {
        val lower = url.lowercase(java.util.Locale.US)
        return lower.startsWith("grid://arcade") ||
            lower.startsWith("grid://pacman") ||
            lower.startsWith("grid://invaders") ||
            lower.startsWith("grid://chess") ||
            lower.startsWith("pacbrowse://arcade") ||
            lower.startsWith("pacbrowse://pacman") ||
            lower.startsWith("pacbrowse://invaders") ||
            lower.startsWith("pacbrowse://chess")
    }

    private fun pushWorkModeToPages() {
        val js = "window.__applyTheme && window.__applyTheme(${data.toThemeJson(arcadeOnly = false)});"
        val arcadeJs = "window.__applyTheme && window.__applyTheme(${data.toThemeJson(arcadeOnly = true)});"
        tabs.forEach {
            if (PageRenderer.isInternalUrl(it.url)) {
                it.webView.evaluateJavascript(if (isArcadeTabUrl(it.url)) arcadeJs else js, null)
            }
        }
    }

    private fun pushThemeToPages() {
        val js = "window.__applyTheme && window.__applyTheme(${data.toThemeJson(arcadeOnly = false)});"
        val arcadeJs = "window.__applyTheme && window.__applyTheme(${data.toThemeJson(arcadeOnly = true)});"
        tabs.forEach {
            if (PageRenderer.isInternalUrl(it.url)) {
                it.webView.evaluateJavascript(if (isArcadeTabUrl(it.url)) arcadeJs else js, null)
            }
        }
        arcadeWebView?.evaluateJavascript(arcadeJs, null)
    }

    private fun pushDownloadsToPages() {
        val js = "window.__onDownloadsPageUpdated && window.__onDownloadsPageUpdated(${data.toDownloadsJson()});"
        tabs.forEach { if (PageRenderer.isInternalUrl(it.url)) it.webView.evaluateJavascript(js, null) }
    }

    private fun isInternalTab(tabId: String): Boolean {
        val url = tabUrls[tabId] ?: tabs.find { it.id == tabId }?.url ?: return false
        return PageRenderer.isInternalUrl(url)
    }

    private fun pushSearchStateToPages() {
        val safeJson = PageRenderer.jsonForScript(data.toSearchStateJson())
        val js = "window.__onGridSearchStateUpdated && window.__onGridSearchStateUpdated($safeJson);"
        tabs.forEach { if (PageRenderer.isInternalUrl(it.url)) it.webView.evaluateJavascript(js, null) }
    }

    private fun saveData() {
        data.saveToFile(dataFile)
    }

    private fun hideKeyboard(view: View) {
        val imm = getSystemService(Context.INPUT_METHOD_SERVICE) as InputMethodManager
        imm.hideSoftInputFromWindow(view.windowToken, 0)
    }

    private fun formatBytes(bytes: Long): String {
        if (bytes < 1024) return "$bytes B"
        val kb = bytes / 1024.0
        if (kb < 1024) return String.format("%.1f KB", kb)
        val mb = kb / 1024.0
        return String.format("%.2f MB", mb)
    }

    private fun toast(msg: String) {
        Toast.makeText(this, msg, Toast.LENGTH_SHORT).show()
    }

    inner class GridBridge(private val tabId: String) {
        @JavascriptInterface
        fun postMessage(raw: String) {
            mainHandler.post { handleIpcMessage(tabId, raw) }
        }
    }

    private fun handleIpcMessage(tabId: String, raw: String) {
        val obj = try {
            JSONObject(raw)
        } catch (_: Exception) {
            return
        }
        val cmd = obj.optString("type").ifBlank { obj.optString("cmd") }
        when (cmd) {
            "navigate" -> {
                val url = BrowserData.resolveOmniboxInput(
                    obj.optString("url"),
                    data.settings.searchEngine
                )
                if (tabId == "__arcade__") {
                    setWorkMode(true, showToast = false)
                    navigateCurrentTab(url)
                    return
                }
                val tab = tabs.find { it.id == tabId } ?: return
                tab.url = url
                tabUrls[tabId] = url
                tab.webView.loadUrl(PageRenderer.toWebViewUrl(url))
                if (currentTab()?.id == tabId) updateOmnibox(url)
            }
            "nav_back" -> currentTab()?.webView?.takeIf { it.canGoBack() }?.goBack()
            "nav_forward" -> currentTab()?.webView?.takeIf { it.canGoForward() }?.goForward()
            "nav_reload" -> currentTab()?.webView?.reload()
            "prev_tab" -> if (tabs.size > 1) {
                switchToTab((activeTabIndex + tabs.size - 1) % tabs.size)
            }
            "next_tab" -> if (tabs.size > 1) {
                switchToTab((activeTabIndex + 1) % tabs.size)
            }
            "controller_open_osk" -> {
                val src = obj.optString("source", "omnibox")
                val rawVal = obj.optString("value", "")
                val initVal = if (src == "omnibox" && rawVal.startsWith("grid://newtab")) "" else rawVal
                val ph = obj.optString("placeholder", "")
                val inputType = obj.optString("input_type", "text")
                openControllerOsk(src, initVal, ph, inputType)
            }
            "controller_command_menu" -> {
                controllerCmd?.show()
            }
            "focus_chrome_bar" -> {
                focusChromeBarFromWeb()
            }
            "focus_arcade_work_btn" -> {
                if (!data.settings.workMode && btnArcadeBrowseToggle.visibility == View.VISIBLE) {
                    arcadeWebView?.evaluateJavascript(
                        "window.__pacCtrl && window.__pacCtrl.setActive(false);",
                        null
                    )
                    btnArcadeBrowseToggle.requestFocus()
                }
            }
            "toggle_bookmark" -> {
                val tab = currentTab() ?: return
                data.toggleBookmark(tab.title, tab.url)
                saveData()
                updateBookmarkStar(tab.url)
            }
            "new_tab" -> {
                val url = obj.optString("url").ifBlank { "grid://newtab" }
                if (tabId == "__arcade__") {
                    setWorkMode(true, showToast = false)
                }
                createTab(url, select = true)
            }
            "set_default_browser" -> {
                data.settings.defaultBrowserPromptDismissed = true
                saveData()
                requestSetDefaultBrowser()
            }
            "pacman_score" -> {
                val score = obj.optLong("score", 0L)
                val level = obj.optInt("level", 1)
                data.recordPacScore(score, level)
                saveData()
                pushPacToPages()
            }
            "invaders_score" -> {
                val score = obj.optLong("score", 0L)
                val level = obj.optInt("level", 1)
                data.recordInvadersScore(score, level)
                saveData()
                pushInvadersToPages()
            }
            "chess_score" -> {
                val score = obj.optLong("score", 0L)
                val level = obj.optInt("level", 1)
                data.recordChessScore(score, level)
                saveData()
                pushChessToPages()
            }
            "claim_username" -> {
                val name = obj.optString("username").trim().take(20)
                if (name.isNotEmpty()) {
                    data.pacman.username = name
                    saveData()
                    pushPacToPages()
                }
            }
            "update_pac_style" -> {
                data.pacman.style.color = obj.optString("color", data.pacman.style.color)
                data.pacman.style.hat = obj.optString("hat", data.pacman.style.hat)
                data.pacman.style.trail = obj.optString("trail", data.pacman.style.trail)
                saveData()
                pushPacToPages()
            }
            "toggle_adblock" -> {
                data.settings.adblockEnabled = !data.settings.adblockEnabled
                saveData()
                updateShieldUi()
                pushAdblockToPages()
            }
            "toggle_work_mode" -> {
                toggleWorkArcadeMode()
            }
            "set_crt" -> {
                data.settings.crtEnabled = obj.optBoolean("enabled", !data.settings.crtEnabled)
                saveData()
                pushThemeToPages()
            }
            "update_settings" -> {
                data.settings.adblockEnabled = obj.optBoolean("adblock_enabled", data.settings.adblockEnabled)
                data.settings.cosmeticFiltering = obj.optBoolean("cosmetic_filtering", data.settings.cosmeticFiltering)
                data.settings.blockPopups = obj.optBoolean("block_popups", data.settings.blockPopups)
                data.settings.showBookmarksBar = obj.optBoolean("show_bookmarks_bar", data.settings.showBookmarksBar)
                data.settings.searchEngine = obj.optString("search_engine", data.settings.searchEngine)
                if (obj.has("leaderboard_endpoint")) {
                    data.settings.leaderboardEndpoint = obj.optString("leaderboard_endpoint", data.settings.leaderboardEndpoint)
                }
                if (obj.has("theme_accent")) {
                    data.settings.themeAccent = obj.optString("theme_accent", data.settings.themeAccent)
                }
                if (obj.has("theme_mode")) {
                    data.settings.themeMode = obj.optString("theme_mode", data.settings.themeMode)
                }
                if (obj.has("crt_enabled")) {
                    data.settings.crtEnabled = obj.optBoolean("crt_enabled", data.settings.crtEnabled)
                }
                if (obj.has("work_mode")) {
                    data.settings.workMode = obj.optBoolean("work_mode", data.settings.workMode)
                }
                if (obj.has("custom_accent")) {
                    data.settings.customAccent = com.grid.app.Settings.sanitizeHexColor(obj.optString("custom_accent"))
                }
                if (obj.has("custom_accent_2")) {
                    data.settings.customAccent2 = com.grid.app.Settings.sanitizeHexColor(obj.optString("custom_accent_2"))
                }
                if (obj.has("custom_bg")) {
                    data.settings.customBg = com.grid.app.Settings.sanitizeHexColor(obj.optString("custom_bg"))
                }
                if (obj.has("cursor_style")) {
                    val v = obj.optString("cursor_style").trim().lowercase(java.util.Locale.US)
                    data.settings.cursorStyle = if (v in setOf("cassette", "reticle", "pixel", "neon", "dot", "system")) v else "theme"
                }
                if (obj.has("cursor_size")) {
                    val v = obj.optString("cursor_size").trim().lowercase(java.util.Locale.US)
                    data.settings.cursorSize = if (v in setOf("small", "large")) v else "medium"
                }
                if (obj.has("cursor_on_web")) {
                    data.settings.cursorOnWeb = obj.optBoolean("cursor_on_web", data.settings.cursorOnWeb)
                }
                if (obj.has("trail_style")) {
                    val v = obj.optString("trail_style").trim().lowercase(java.util.Locale.US)
                    data.settings.trailStyle = if (v in setOf("ribbon", "sparks", "glyphs", "constellation", "pixel", "rings", "stardust", "off")) v else "theme"
                }
                if (obj.has("trail_trigger")) {
                    val v = obj.optString("trail_trigger").trim().lowercase(java.util.Locale.US)
                    data.settings.trailTrigger = if (v in setOf("drag", "click")) v else "always"
                }
                if (obj.has("trail_intensity")) {
                    val v = obj.optString("trail_intensity").trim().lowercase(java.util.Locale.US)
                    data.settings.trailIntensity = if (v in setOf("subtle", "bold")) v else "medium"
                }
                if (obj.has("trail_color")) {
                    val v = obj.optString("trail_color").trim().lowercase(java.util.Locale.US)
                    data.settings.trailColor = if (v in setOf("accent", "accent2", "rainbow")) v else "theme"
                }
                if (obj.has("bottom_address_bar")) {
                    data.settings.bottomAddressBar = obj.optBoolean("bottom_address_bar", data.settings.bottomAddressBar)
                    applyAddressBarPosition()
                }
                saveData()
                updateShieldUi()
                updateThemeUi()
                applyOrientationAndModeUi()
                pushAdblockToPages()
                pushThemeToPages()
            }
            "whitelist_add" -> {
                val dom = obj.optString("domain").trim().lowercase().removePrefix("www.")
                if (dom.isNotEmpty()) {
                    synchronized(stateLock) { data.whitelist.add(dom) }
                    saveData()
                    refreshInternalPages()
                }
            }
            "whitelist_remove" -> {
                val dom = obj.optString("domain").trim().lowercase().removePrefix("www.")
                synchronized(stateLock) { data.whitelist.remove(dom) }
                saveData()
                refreshInternalPages()
            }
            "save_custom_rules" -> {
                val rulesArr = obj.optJSONArray("rules")
                val parsed = if (rulesArr != null) {
                    (0 until rulesArr.length())
                        .map { rulesArr.optString(it).trim() }
                        .filter { it.isNotEmpty() }
                } else {
                    obj.optString("rules").lines().map { it.trim() }.filter { it.isNotEmpty() }
                }
                synchronized(stateLock) {
                    data.customRules.clear()
                    data.customRules.addAll(parsed)
                }
                saveData()
            }
            "add_bookmark" -> {
                val title = obj.optString("title")
                val url = obj.optString("url")
                if (url.isNotBlank() && !data.isBookmarked(url)) {
                    data.toggleBookmark(title, url)
                    saveData()
                    refreshInternalPages()
                }
            }
            "delete_bookmark" -> {
                val id = obj.optString("id")
                data.bookmarks.removeAll { it.id == id }
                saveData()
                currentTab()?.let { updateBookmarkStar(it.url) }
                refreshInternalPages()
            }
            "rename_bookmark" -> {
                val id = obj.optString("id")
                val title = obj.optString("title").trim()
                if (title.isNotEmpty()) {
                    data.bookmarks.find { it.id == id }?.title = title
                    saveData()
                    refreshInternalPages()
                }
            }
            "set_bookmark_folder" -> {
                val id = obj.optString("id")
                val folder = obj.optString("folder").trim()
                data.bookmarks.find { it.id == id }?.folder = folder
                saveData()
                refreshInternalPages()
            }
            "clear_history" -> {
                data.history.clear()
                saveData()
                refreshInternalPages()
            }
            "clear_downloads" -> {
                data.downloads.clear()
                saveData()
                updateDownloadsBadge()
                pushDownloadsToPages()
            }
            "remove_download" -> {
                val id = obj.optString("id")
                data.downloads.removeAll { it.id == id }
                saveData()
                updateDownloadsBadge()
                pushDownloadsToPages()
            }
            "open_download_file" -> {
                val path = obj.optString("path")
                openDownloadedFile(path)
            }
            "save_to_documents" -> {
                exportSaveLauncher.launch("Grid-Save.grid")
            }
            "load_from_documents" -> {
                importSaveLauncher.launch(arrayOf("*/*"))
            }
            "search_execute" -> {
                if (!isInternalTab(tabId)) return
                val reqId = obj.optString("req_id")
                val query = obj.optString("query")
                val museAction = obj.optString("muse_action")
                val vertical = obj.optString("vertical", "all")
                val timeframe = obj.optString("timeframe", "")
                val reqSafe = obj.optString("safesearch", "")
                val page = obj.optInt("page", 1).coerceIn(1, 5)
                val feelingLucky = obj.optBoolean("feeling_lucky", false)
                val req = synchronized(stateLock) {
                    if (query.trim().isNotEmpty() && !query.trim().startsWith("!") && page == 1) {
                        data.recordSearchQuery(query)
                    }
                    GridSearchEngine.SearchRequest(
                        query = query,
                        vertical = vertical,
                        timeframe = timeframe,
                        safesearch = reqSafe.ifBlank { data.search.safeSearch },
                        page = page,
                        feelingLucky = feelingLucky,
                        bookmarks = data.bookmarks.map { GridSearchEngine.LocalItem(it.title, it.url, "bookmark") },
                        history = data.history.take(150).map { GridSearchEngine.LocalItem(it.title, it.url, "history") },
                        boostedDomains = data.search.boostedDomains.toList(),
                        blockedDomains = data.search.blockedDomains.toList(),
                        defaultWeatherCity = data.search.defaultWeatherCity,
                        locationMode = data.search.locationMode,
                        locationLabel = data.search.locationLabel,
                        language = data.search.language,
                        googleApiKey = data.search.googleApiKey,
                        googleCx = data.search.googleCx,
                        searxngUrl = data.search.searxngUrl
                    )
                }
                if (query.trim().isNotEmpty() && !query.trim().startsWith("!") && page == 1) {
                    saveData()
                }
                GridSearchEngine.executeAsync(req) { resp ->
                    mainHandler.post {
                        val target = tabs.find { it.id == tabId } ?: return@post
                        if (!PageRenderer.isInternalUrl(target.url)) return@post
                        val reqJson = PageRenderer.jsonForScript(JSONObject.quote(reqId))
                        val payJson = PageRenderer.jsonForScript(resp.toString())
                        target.webView.evaluateJavascript(
                            "window.__onGridSearchResult && window.__onGridSearchResult($reqJson, $payJson);",
                            null
                        )
                    }
                }
            }
            "search_suggest" -> {
                if (!isInternalTab(tabId)) return
                val reqId = obj.optString("req_id")
                val query = obj.optString("query")
                val req = synchronized(stateLock) {
                    GridSearchEngine.SuggestRequest(
                        query = query,
                        bookmarks = data.bookmarks.map { GridSearchEngine.LocalItem(it.title, it.url, "bookmark") },
                        history = data.history.take(100).map { GridSearchEngine.LocalItem(it.title, it.url, "history") },
                        recentQueries = data.search.recentQueries.toList(),
                        language = data.search.language
                    )
                }
                GridSearchEngine.suggestAsync(req) { resp ->
                    mainHandler.post {
                        val target = tabs.find { it.id == tabId } ?: return@post
                        if (!PageRenderer.isInternalUrl(target.url)) return@post
                        val reqJson = PageRenderer.jsonForScript(JSONObject.quote(reqId))
                        val qJson = PageRenderer.jsonForScript(JSONObject.quote(query))
                        val payJson = PageRenderer.jsonForScript(resp.toString())
                        target.webView.evaluateJavascript(
                            "window.__onGridSearchSuggestions && window.__onGridSearchSuggestions($reqJson, $qJson, $payJson);",
                            null
                        )
                    }
                }
            }
            "search_fetch_headlines" -> {
                if (!isInternalTab(tabId)) return
                val lang = synchronized(stateLock) { data.search.language }
                GridSearchEngine.fetchHeadlinesAsync(lang) { items ->
                    mainHandler.post {
                        val target = tabs.find { it.id == tabId } ?: return@post
                        if (!PageRenderer.isInternalUrl(target.url)) return@post
                        val payJson = PageRenderer.jsonForScript(items.toString())
                        target.webView.evaluateJavascript(
                            "window.__onGridSearchHeadlines && window.__onGridSearchHeadlines($payJson);",
                            null
                        )
                    }
                }
            }
            "search_save_pref" -> {
                if (!isInternalTab(tabId)) return
                synchronized(stateLock) {
                    if (obj.has("safe_search")) {
                        val norm = when (obj.optString("safe_search").trim().lowercase(java.util.Locale.US)) {
                            "strict" -> "strict"
                            "off" -> "off"
                            else -> "moderate"
                        }
                        data.search.safeSearch = norm
                    }
                    if (obj.has("show_discover_strip")) {
                        data.search.showDiscoverStrip = obj.optBoolean("show_discover_strip", true)
                    }
                    if (obj.has("default_weather_city")) {
                        data.search.defaultWeatherCity = obj.optString("default_weather_city").trim().take(60)
                    }
                    if (obj.has("location_mode")) {
                        val norm = when (obj.optString("location_mode").trim().lowercase(java.util.Locale.US)) {
                            "auto" -> "auto"
                            "manual" -> "manual"
                            else -> "off"
                        }
                        data.search.locationMode = norm
                    }
                    if (obj.has("location_label")) {
                        data.search.locationLabel = obj.optString("location_label").trim().take(80)
                    }
                    if (obj.has("language")) {
                        val cleaned = obj.optString("language").trim().replace('_', '-')
                        if (cleaned.isEmpty() || cleaned.equals("auto", ignoreCase = true)) {
                            data.search.language = "auto"
                        } else if (cleaned.length <= 16 && cleaned.all { it.isLetterOrDigit() || it == '-' }) {
                            data.search.language = cleaned
                        }
                    }
                    if (obj.has("google_api_key")) {
                        data.search.googleApiKey = obj.optString("google_api_key").trim().take(256)
                    }
                    if (obj.has("google_cx")) {
                        data.search.googleCx = obj.optString("google_cx").trim().take(128)
                    }
                    if (obj.has("searxng_url")) {
                        val t = obj.optString("searxng_url").trim()
                        if (t.isEmpty() || t.startsWith("https://") || t.startsWith("http://")) {
                            data.search.searxngUrl = t.take(256)
                        }
                    }
                    if (obj.has("agent_enabled")) {
                        data.search.agentEnabled = obj.optBoolean("agent_enabled", true)
                    }
                    if (obj.has("agent_mode")) {
                        data.search.agentMode = if (obj.optString("agent_mode").equals("deep", true)) "deep" else "quick"
                    }
                    if (obj.has("agent_focus")) {
                        val norm = obj.optString("agent_focus").trim().lowercase(java.util.Locale.US)
                        data.search.agentFocus = if (norm in setOf("academic", "code", "news", "discussions", "writing")) norm else "all"
                    }
                    if (obj.has("agent_provider")) {
                        val norm = obj.optString("agent_provider").trim().lowercase(java.util.Locale.US)
                        data.search.agentProvider = if (norm in setOf("native", "gemini", "openai", "anthropic", "ollama", "web:gemini", "web:perplexity", "web:chatgpt", "web:claude", "web:muse")) norm else "auto"
                    }
                    if (obj.has("agent_personality")) {
                        val norm = obj.optString("agent_personality").trim().lowercase(java.util.Locale.US)
                        data.search.agentPersonality = if (norm in setOf("friendly", "creative", "concise", "technical")) norm else "balanced"
                    }
                    if (obj.has("agent_api_key")) {
                        data.search.agentApiKey = obj.optString("agent_api_key").trim().take(256)
                    }
                    if (obj.has("agent_model")) {
                        data.search.agentModel = obj.optString("agent_model").trim().take(128)
                    }
                    if (obj.has("agent_endpoint")) {
                        val t = obj.optString("agent_endpoint").trim()
                        if (t.isEmpty() || t.startsWith("https://") || t.startsWith("http://")) {
                            data.search.agentEndpoint = t.take(256)
                        }
                    }
                }
                saveData()
                pushSearchStateToPages()
            }
            "agent_execute" -> {
                if (!isInternalTab(tabId)) return
                val reqId = obj.optString("req_id")
                val query = obj.optString("query")
                val museAction = obj.optString("muse_action")
                val histList = mutableListOf<GridAgentEngine.HistoryTurn>()
                obj.optJSONArray("history")?.let { arr ->
                    for (i in 0 until arr.length()) {
                        arr.optJSONObject(i)?.let {
                            histList.add(GridAgentEngine.HistoryTurn(it.optString("query"), it.optString("answer_summary")))
                        }
                    }
                }
                val pageCtx = obj.optJSONObject("page_context")?.let {
                    val u = it.optString("url").trim()
                    if (u.startsWith("http://") || u.startsWith("https://")) GridAgentEngine.PageContext(it.optString("title"), u) else null
                }
                val (req, webProvider) = synchronized(stateLock) {
                    val mode = obj.optString("mode").ifBlank { data.search.agentMode }
                    val focus = obj.optString("focus").ifBlank { data.search.agentFocus }
                    val wp = if (mode.equals("overview", true)) null
                    else AgentWebBridge.resolveWebProvider(
                        data.search.agentProvider,
                        data.search.agentApiKey,
                        data.search.agentConnectedAccounts
                    )
                    val built = GridAgentEngine.AgentRequest(
                        reqId = reqId,
                        query = query,
                        mode = mode,
                        focus = focus,
                        history = histList,
                        pageContext = pageCtx,
                        locationMode = data.search.locationMode,
                        locationLabel = data.search.locationLabel,
                        language = data.search.language,
                        googleApiKey = data.search.googleApiKey,
                        googleCx = data.search.googleCx,
                        searxngUrl = data.search.searxngUrl,
                        agentProvider = data.search.agentProvider,
                        agentPersonality = data.search.agentPersonality,
                        agentApiKey = data.search.agentApiKey,
                        agentModel = data.search.agentModel,
                        agentEndpoint = data.search.agentEndpoint
                    )
                    built to wp
                }
                val emitToTab: (JSONObject) -> Unit = { ev ->
                    mainHandler.post {
                        val target = tabs.find { it.id == tabId } ?: return@post
                        if (!PageRenderer.isInternalUrl(target.url)) return@post
                        val reqJson = PageRenderer.jsonForScript(JSONObject.quote(reqId))
                        val payJson = PageRenderer.jsonForScript(ev.toString())
                        target.webView.evaluateJavascript(
                            "window.__onGridAgentEvent && window.__onGridAgentEvent($reqJson, $payJson);",
                            null
                        )
                    }
                }
                if (webProvider != null) {
                    val bridge = agentWebBridge ?: AgentWebBridge(this, webViewContainer) { provId ->
                        synchronized(stateLock) { data.connectAgentAccount(provId) }
                        saveData()
                        pushSearchStateToPages()
                    }.also { agentWebBridge = it }
                    val formatted = AgentWebBridge.formatWebPrompt(query, req.mode, req.focus, histList, pageCtx, req.agentPersonality, museAction)
                    bridge.execute(tabId, reqId, webProvider, formatted, req.mode, emitToTab)
                    return
                }
                GridAgentEngine.executeAsync(req, emitToTab)
            }
            "agent_save_thread" -> {
                if (!isInternalTab(tabId)) return
                val tObj = obj.optJSONObject("thread") ?: return
                synchronized(stateLock) { data.upsertAgentThread(AgentThread.fromJson(tObj)) }
                saveData()
                pushSearchStateToPages()
            }
            "agent_delete_thread" -> {
                if (!isInternalTab(tabId)) return
                val id = obj.optString("id")
                synchronized(stateLock) { data.deleteAgentThread(id) }
                saveData()
                pushSearchStateToPages()
            }
            "agent_clear_threads" -> {
                if (!isInternalTab(tabId)) return
                synchronized(stateLock) { data.clearAgentThreads() }
                saveData()
                pushSearchStateToPages()
            }
            "agent_open_login" -> {
                if (!isInternalTab(tabId)) return
                val wp = AgentWebBridge.WebAiProvider.fromId(obj.optString("provider")) ?: return
                synchronized(stateLock) {
                    data.connectAgentAccount(wp.id)
                    if (data.search.agentProvider.lowercase(java.util.Locale.US) in setOf("auto", "native", "")) {
                        data.search.agentProvider = wp.id
                    }
                }
                saveData()
                pushSearchStateToPages()
                createTab(wp.loginUrl, select = true)
            }
            "agent_disconnect_account" -> {
                if (!isInternalTab(tabId)) return
                val prov = obj.optString("provider")
                synchronized(stateLock) { data.disconnectAgentAccount(prov) }
                saveData()
                pushSearchStateToPages()
            }
            "search_domain_rule" -> {
                if (!isInternalTab(tabId)) return
                val domain = obj.optString("domain")
                val action = obj.optString("action")
                synchronized(stateLock) { data.setSearchDomainRule(domain, action) }
                saveData()
                pushSearchStateToPages()
            }
            "search_remove_recent" -> {
                if (!isInternalTab(tabId)) return
                val q = obj.optString("query")
                synchronized(stateLock) { data.removeSearchQuery(q) }
                saveData()
                pushSearchStateToPages()
            }
            "search_clear_recent" -> {
                if (!isInternalTab(tabId)) return
                synchronized(stateLock) { data.clearSearchQueries() }
                saveData()
                pushSearchStateToPages()
            }
            "search_clear_domain_rules" -> {
                if (!isInternalTab(tabId)) return
                synchronized(stateLock) { data.clearSearchDomainRules() }
                saveData()
                pushSearchStateToPages()
            }
            "search_save_shortcuts" -> {
                if (!isInternalTab(tabId)) return
                val arr = obj.optJSONArray("shortcuts")
                val list = mutableListOf<SearchShortcut>()
                if (arr != null) {
                    for (i in 0 until arr.length()) {
                        arr.optJSONObject(i)?.let { list.add(SearchShortcut.fromJson(it)) }
                    }
                }
                synchronized(stateLock) { data.saveSearchShortcuts(list) }
                saveData()
                pushSearchStateToPages()
            }
            "open_split_url" -> {
                val rawUrl = obj.optString("url").trim()
                if (rawUrl.isNotEmpty()) {
                    val url = BrowserData.resolveOmniboxInput(rawUrl, data.settings.searchEngine)
                    createTab(url, select = true)
                }
            }
        }
    }
}
