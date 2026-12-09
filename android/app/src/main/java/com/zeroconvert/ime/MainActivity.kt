package com.zeroconvert.ime

import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import android.provider.Settings
import android.view.inputmethod.InputMethodManager
import androidx.activity.ComponentActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.PagerDefaults
import androidx.compose.foundation.pager.PagerSnapDistance
import androidx.compose.foundation.pager.PagerState
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.requiredWidth
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Check
import androidx.compose.material.icons.outlined.Delete
import android.widget.Toast
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Checkbox
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.LocalTextStyle
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderDefaults
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import com.zeroconvert.ime.assist.AutoTypoCorrectionStrength
import com.zeroconvert.ime.benchmark.BenchmarkKind
import com.zeroconvert.ime.benchmark.BenchmarkProgress
import com.zeroconvert.ime.benchmark.BenchmarkRunner
import com.zeroconvert.ime.benchmark.ConversionBenchmarkScope
import com.zeroconvert.ime.model.ConversionModelDownloadManager
import com.zeroconvert.ime.model.DictionaryDownloadManager
import com.zeroconvert.ime.model.ModelInfo
import com.zeroconvert.ime.model.ModelManager
import com.zeroconvert.ime.theme.CustomThemeRepository
import com.zeroconvert.ime.theme.KeyboardThemeCatalog
import com.zeroconvert.ime.theme.KeyboardThemeSpec
import com.zeroconvert.ime.layout.KeyboardLayoutProfile
import com.zeroconvert.ime.layout.LayoutProfilePreferences
import com.zeroconvert.ime.theme.ThemeBackgroundCache
import com.zeroconvert.ime.theme.ThemePreferences
import com.zeroconvert.ime.theme.keyboardThemeBackground
import com.zeroconvert.ime.theme.toZeroConPalette
import com.zeroconvert.ime.translation.TranslationEngine
import com.zeroconvert.ime.translation.TranslationModelManager
import com.zeroconvert.ime.translation.TranslationText
import com.zeroconvert.ime.update.AppUpdateManager
import com.zeroconvert.ime.update.AppUpdateNotifier
import com.zeroconvert.ime.update.UpdateCheckResult
import com.zeroconvert.ime.update.UpdateDownloadProgress
import com.zeroconvert.ime.update.UpdateDownloadStage
import android.Manifest
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlin.math.roundToInt

class MainActivity : ComponentActivity() {

    private val modelStatus = mutableStateOf("ZeroCon Model をロード中…")
    private val requestedTabId = mutableStateOf<String?>(null)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        requestedTabId.value = intent?.getStringExtra(AppUpdateNotifier.EXTRA_OPEN_TAB)

        CoroutineScope(Dispatchers.IO).launch {
            KanaKanjiConverter.ensureInitialized(applicationContext)
            val ok = ZenzNative.init(applicationContext)
            modelStatus.value = if (ok) {
                "${ZenzNative.currentModelName} — 準備完了"
            } else {
                "エラー: モデルのロードに失敗しました"
            }
        }

        setContent {
            MainScreen(
                modelStatus = modelStatus.value,
                requestedTabId = requestedTabId.value,
                onRequestedTabConsumed = { requestedTabId.value = null },
                onModelStatusChange = { modelStatus.value = it },
                onEnableKeyboard = {
                    val intent = Intent(Settings.ACTION_INPUT_METHOD_SETTINGS)
                    startActivity(intent)
                },
                onSelectKeyboard = {
                    val imm = getSystemService(INPUT_METHOD_SERVICE) as? InputMethodManager
                    imm?.showInputMethodPicker()
                }
            )
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        intent.getStringExtra(AppUpdateNotifier.EXTRA_OPEN_TAB)?.let { tab ->
            requestedTabId.value = tab
        }
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
fun MainScreen(
    modelStatus: String,
    requestedTabId: String? = null,
    onRequestedTabConsumed: () -> Unit = {},
    onModelStatusChange: (String) -> Unit = {},
    onEnableKeyboard: () -> Unit,
    onSelectKeyboard: () -> Unit
) {
    val context = LocalContext.current
    val imePrefs = remember {
        context.getSharedPreferences(ZeroConvertInputMethodService.PREFS_SETTINGS, Context.MODE_PRIVATE)
    }

    var appThemeMode by remember {
        mutableStateOf(ThemePreferences.readAppThemeMode(imePrefs))
    }
    var keyboardThemeId by remember {
        mutableStateOf(ThemePreferences.readKeyboardThemeId(imePrefs))
    }
    var customThemeRevision by remember {
        mutableStateOf(imePrefs.getLong(ZeroConvertInputMethodService.KEY_CUSTOM_THEME_REVISION, 0L))
    }
    var customThemes by remember { mutableStateOf<List<KeyboardThemeSpec>>(emptyList()) }
    var editorTarget by remember { mutableStateOf<Pair<KeyboardThemeSpec, Boolean>?>(null) }
    // 現在表示しているタブ。選択中のカテゴリだけを表示して画面をすっきり保つ。
    var selectedTabIndex by rememberSaveable { mutableStateOf(0) }
    val palette = rememberZeroConPalette(appThemeMode)
    val mainScope = rememberCoroutineScope()

    var updateCheckResult by remember { mutableStateOf<UpdateCheckResult?>(null) }
    var updateChecking by remember { mutableStateOf(false) }
    var updateDownloading by remember { mutableStateOf(false) }
    var updateProgress by remember { mutableStateOf<UpdateDownloadProgress?>(null) }
    var updateError by remember { mutableStateOf<String?>(null) }
    var pendingInstallApk by remember { mutableStateOf<java.io.File?>(null) }
    var needsInstallPermission by remember { mutableStateOf(false) }
    var notificationPermissionGranted by remember {
        mutableStateOf(AppUpdateNotifier.hasNotificationPermission(context))
    }

    val notificationPermissionLauncher = rememberLauncherForActivityResult(
        contract = ActivityResultContracts.RequestPermission()
    ) { granted ->
        notificationPermissionGranted = granted
        val available = updateCheckResult
        if (granted && available != null && available.updateAvailable) {
            AppUpdateNotifier.notifyIfNewVersion(context, available.latestVersion, available.releaseName)
        }
    }

    fun triggerUpdateCheck(allowNotification: Boolean = true) {
        if (updateChecking || updateDownloading) return
        updateChecking = true
        updateError = null
        mainScope.launch {
            val checked = AppUpdateManager.checkForUpdates(BuildConfig.VERSION_NAME)
            checked.onSuccess { res ->
                updateCheckResult = res
                if (allowNotification && res.updateAvailable) {
                    AppUpdateNotifier.notifyIfNewVersion(context, res.latestVersion, res.releaseName)
                }
            }.onFailure { err ->
                updateError = err.message ?: "更新の確認に失敗しました"
            }
            updateChecking = false
        }
    }

    fun triggerUpdateDownloadAndInstall() {
        val available = updateCheckResult ?: return
        if (updateDownloading) return
        updateDownloading = true
        updateError = null
        needsInstallPermission = false
        updateProgress = UpdateDownloadProgress(
            stage = UpdateDownloadStage.DOWNLOADING,
            downloadedBytes = 0L,
            totalBytes = available.apkAsset?.size,
            percent = 0
        )
        mainScope.launch {
            val result = AppUpdateManager.downloadAndVerifyApk(context, available) { progress ->
                updateProgress = progress
            }
            result.onSuccess { apkFile ->
                updateDownloading = false
                if (!AppUpdateManager.canRequestPackageInstalls(context)) {
                    pendingInstallApk = apkFile
                    needsInstallPermission = true
                    updateProgress = null
                } else {
                    pendingInstallApk = null
                    needsInstallPermission = false
                    updateProgress = null
                    AppUpdateManager.launchApkInstaller(context, apkFile).onFailure { err ->
                        updateError = err.message ?: "インストーラーを起動できませんでした"
                    }
                }
            }.onFailure { err ->
                updateDownloading = false
                updateProgress = null
                updateError = err.message ?: "アップデートのダウンロードに失敗しました"
            }
        }
    }

    LaunchedEffect(Unit) {
        triggerUpdateCheck(allowNotification = true)
    }

    val updateLifecycleOwner = androidx.compose.ui.platform.LocalLifecycleOwner.current
    DisposableEffect(updateLifecycleOwner, pendingInstallApk) {
        val observer = androidx.lifecycle.LifecycleEventObserver { _, event ->
            if (event == androidx.lifecycle.Lifecycle.Event.ON_RESUME) {
                notificationPermissionGranted = AppUpdateNotifier.hasNotificationPermission(context)
                val apk = pendingInstallApk
                if (apk != null && apk.isFile && AppUpdateManager.canRequestPackageInstalls(context)) {
                    pendingInstallApk = null
                    needsInstallPermission = false
                    AppUpdateManager.launchApkInstaller(context, apk).onFailure { err ->
                        updateError = err.message ?: "インストーラーを起動できませんでした"
                    }
                }
            }
        }
        updateLifecycleOwner.lifecycle.addObserver(observer)
        onDispose { updateLifecycleOwner.lifecycle.removeObserver(observer) }
    }

    LaunchedEffect(customThemeRevision) {
        customThemes = withContext(Dispatchers.IO) {
            CustomThemeRepository.forContext(context).listThemes()
        }
    }

    var testText by remember { mutableStateOf("") }
    val scrollState = rememberScrollState()

    fun isKeyboardEnabled(): Boolean =
        (context.getSystemService(Context.INPUT_METHOD_SERVICE) as? InputMethodManager)
            ?.enabledInputMethodList?.any { it.packageName == context.packageName } == true
    fun isKeyboardSelected(): Boolean =
        Settings.Secure.getString(context.contentResolver, Settings.Secure.DEFAULT_INPUT_METHOD)
            ?.contains(context.packageName) == true

    var keyboardEnabled by remember { mutableStateOf(isKeyboardEnabled()) }
    var keyboardSelected by remember { mutableStateOf(isKeyboardSelected()) }

    val lifecycleOwner = androidx.compose.ui.platform.LocalLifecycleOwner.current
    DisposableEffect(lifecycleOwner) {
        val observer = LifecycleEventObserver { _, event ->
            if (event == Lifecycle.Event.ON_RESUME) {
                keyboardEnabled = isKeyboardEnabled()
                keyboardSelected = isKeyboardSelected()
            }
        }
        lifecycleOwner.lifecycle.addObserver(observer)
        onDispose { lifecycleOwner.lifecycle.removeObserver(observer) }
    }

    LaunchedEffect(Unit) {
        while (!keyboardSelected) {
            delay(500)
            keyboardEnabled = isKeyboardEnabled()
            keyboardSelected = isKeyboardSelected()
        }
    }
    val coroutineScope = rememberCoroutineScope()

    var isRealtimeInline by remember {
        mutableStateOf(imePrefs.getBoolean(ZeroConvertInputMethodService.KEY_REALTIME_INLINE, true))
    }
    var japaneseLayout by remember {
        mutableStateOf(
            imePrefs.getString(
                ZeroConvertInputMethodService.KEY_JAPANESE_LAYOUT,
                JapaneseInputLayout.FLICK_12KEY.name
            ) ?: JapaneseInputLayout.FLICK_12KEY.name
        )
    }
    var flickLayoutProfile by remember {
        mutableStateOf(LayoutProfilePreferences.readFlickProfile(imePrefs))
    }
    var qwertyLayoutProfile by remember {
        mutableStateOf(LayoutProfilePreferences.readQwertyProfile(imePrefs))
    }
    var isFlickOnly by remember {
        mutableStateOf(
            imePrefs.getBoolean(ZeroConvertInputMethodService.KEY_FLICK_ONLY, true)
        )
    }
    var isQwertyNumberRow by remember {
        mutableStateOf(
            imePrefs.getBoolean(ZeroConvertInputMethodService.KEY_QWERTY_NUMBER_ROW, false)
        )
    }
    var isFollowInputTypeMode by remember {
        mutableStateOf(
            imePrefs.getBoolean(ZeroConvertInputMethodService.KEY_FOLLOW_INPUT_TYPE_MODE, false)
        )
    }
    var keyboardKeyHeight by remember {
        mutableStateOf(imePrefs.getInt(ZeroConvertInputMethodService.KEY_KEY_HEIGHT_DP, 46).coerceIn(40, 64))
    }
    var isVibrationEnabled by remember {
        mutableStateOf(imePrefs.getBoolean(ZeroConvertInputMethodService.KEY_VIBRATION_ENABLED, true))
    }
    var vibrationDuration by remember {
        mutableStateOf(imePrefs.getInt(ZeroConvertInputMethodService.KEY_VIBRATION_DURATION, 15))
    }
    var isKeyPreviewEnabled by remember {
        mutableStateOf(imePrefs.getBoolean(ZeroConvertInputMethodService.KEY_KEY_PREVIEW_ENABLED, true))
    }
    var flickSensitivityDp by remember {
        mutableStateOf(imePrefs.getInt(ZeroConvertInputMethodService.KEY_FLICK_SENSITIVITY_DP, 18).coerceIn(12, 28))
    }
    var isKeyBordersEnabled by remember {
        mutableStateOf(imePrefs.getBoolean(ZeroConvertInputMethodService.KEY_KEY_BORDERS_ENABLED, true))
    }
    var oneHandedMode by remember {
        mutableStateOf(
            OneHandedMode.fromName(
                imePrefs.getString(ZeroConvertInputMethodService.KEY_ONE_HANDED_MODE, OneHandedMode.OFF.name)
            )
        )
    }
    fun saveOneHandedMode(mode: OneHandedMode) {
        oneHandedMode = mode
        val editor = imePrefs.edit().putString(ZeroConvertInputMethodService.KEY_ONE_HANDED_MODE, mode.name)
        if (mode != OneHandedMode.OFF) editor.putBoolean(ZeroConvertInputMethodService.KEY_SPLIT_KEYBOARD, false)
        editor.apply()
    }
    var oneHandedWidthPercent by rememberSaveable {
        mutableStateOf(
            OneHandedLayout.clampWidthPercent(
                imePrefs.getInt(
                    ZeroConvertInputMethodService.KEY_ONE_HANDED_WIDTH_PERCENT,
                    OneHandedLayout.DEFAULT_WIDTH_PERCENT
                )
            )
        )
    }
    fun saveOneHandedWidthPercent(percent: Int) {
        oneHandedWidthPercent = OneHandedLayout.clampWidthPercent(percent)
        imePrefs.edit()
            .putInt(ZeroConvertInputMethodService.KEY_ONE_HANDED_WIDTH_PERCENT, oneHandedWidthPercent)
            .apply()
    }
    var keyboardBottomPaddingDp by remember {
        mutableStateOf(imePrefs.getInt(ZeroConvertInputMethodService.KEY_KEYBOARD_BOTTOM_PADDING_DP, 0).coerceIn(0, 32))
    }
    var topBarConfig by remember {
        mutableStateOf(
            TopBarConfig.parse(imePrefs.getString(ZeroConvertInputMethodService.KEY_TOP_BAR_CONFIG, null))
        )
    }
    var splitGapPercent by rememberSaveable {
        mutableStateOf(QwertySplitLayout.clampGapPercent(imePrefs.getInt(
            ZeroConvertInputMethodService.KEY_SPLIT_GAP_PERCENT, QwertySplitLayout.DEFAULT_GAP_PERCENT
        )))
    }
    var splitDuplicateKeys by remember {
        mutableStateOf(imePrefs.getBoolean(
            ZeroConvertInputMethodService.KEY_SPLIT_DUPLICATE_KEYS, QwertySplitLayout.DEFAULT_DUPLICATE_MIDDLE_KEYS
        ))
    }
    val initialTouchAssistSettings = remember { TouchAssistSettings.load(imePrefs) }
    var isDynamicTouchAssistEnabled by remember {
        mutableStateOf(initialTouchAssistSettings.hitAreaEnabled)
    }
    var isTouchTypoCorrectionEnabled by remember {
        mutableStateOf(initialTouchAssistSettings.correctionEnabled)
    }
    var autoCommitMode by remember {
        mutableStateOf(
            AutoCommitMode.readFrom(
                imePrefs,
                ZeroConvertInputMethodService.KEY_AUTO_COMMIT_MODE,
                ZeroConvertInputMethodService.KEY_AUTO_COMMIT_ENABLED,
            )
        )
    }
    var autoCommitMenuExpanded by remember { mutableStateOf(false) }
    var isAutoCommitRewind by remember {
        mutableStateOf(imePrefs.getBoolean(ZeroConvertInputMethodService.KEY_AUTO_COMMIT_REWIND_ON_BACKSPACE, false))
    }
    var isAiAssistEnabled by remember {
        mutableStateOf(imePrefs.getBoolean(ZeroConvertInputMethodService.KEY_EXPERIMENTAL_AI_ASSIST, true))
    }
    var isDictionaryTypoCorrection by remember {
        mutableStateOf(imePrefs.getBoolean(ZeroConvertInputMethodService.KEY_DICTIONARY_TYPO_CORRECTION,
            ZeroConvertInputMethodService.DEFAULT_DICTIONARY_TYPO_CORRECTION))
    }
    var isEnglishFallbackCorrection by remember {
        mutableStateOf(imePrefs.getBoolean(ZeroConvertInputMethodService.KEY_ENGLISH_FALLBACK_CORRECTION,
            ZeroConvertInputMethodService.DEFAULT_ENGLISH_FALLBACK_CORRECTION))
    }
    var isPredictiveConversion by remember {
        mutableStateOf(imePrefs.getBoolean(ZeroConvertInputMethodService.KEY_PREDICTIVE_CONVERSION, true))
    }
    var isPostCompositionPrediction by remember {
        mutableStateOf(imePrefs.getBoolean(
            ZeroConvertInputMethodService.KEY_POST_COMPOSITION_PREDICTION,
            ZeroConvertInputMethodService.DEFAULT_POST_COMPOSITION_PREDICTION
        ))
    }
    var isEnglishSpaceAdoptsCandidate by remember {
        mutableStateOf(imePrefs.getBoolean(ZeroConvertInputMethodService.KEY_ENGLISH_SPACE_ADOPTS_CANDIDATE, false))
    }
    var isAlwaysHalfwidthSpace by remember {
        mutableStateOf(imePrefs.getBoolean(ZeroConvertInputMethodService.KEY_ALWAYS_HALFWIDTH_SPACE, false))
    }
    var isBracketCursorInside by remember {
        mutableStateOf(imePrefs.getBoolean(ZeroConvertInputMethodService.KEY_BRACKET_CURSOR_INSIDE, true))
    }
    var isBackspaceSwipeDelete by remember {
        mutableStateOf(imePrefs.getBoolean(ZeroConvertInputMethodService.KEY_BACKSPACE_SWIPE_DELETE, true))
    }
    var isQwertyLongPressSymbols by remember {
        mutableStateOf(imePrefs.getBoolean(ZeroConvertInputMethodService.KEY_QWERTY_LONG_PRESS_SYMBOLS, true))
    }
    var learningMode by remember { mutableStateOf(LearningMode.from(imePrefs.getString(LearningPolicy.KEY, null))) }
    var learningMenuExpanded by remember { mutableStateOf(false) }
    var autoTypoCorrectionStrength by remember {
        mutableStateOf(
            AutoTypoCorrectionStrength.readFrom(
                imePrefs,
                ZeroConvertInputMethodService.KEY_AUTO_TYPO_CORRECTION_STRENGTH,
                ZeroConvertInputMethodService.KEY_AUTO_TYPO_CORRECTION,
            )
        )
    }
    var autoTypoMenuExpanded by remember { mutableStateOf(false) }

    var aiProfile by remember {
        mutableStateOf(imePrefs.getString(ZeroConvertInputMethodService.KEY_AI_PROFILE, "") ?: "")
    }
    var clipboardRetention by remember {
        mutableStateOf(imePrefs.getInt(ZeroConvertInputMethodService.KEY_CLIPBOARD_RETENTION_HOURS, 1))
    }
    var clipboardSuggestionMinutes by remember {
        mutableStateOf(ClipboardSuggestionPolicy.normalizeMinutes(
            imePrefs.getInt(
                ZeroConvertInputMethodService.KEY_CLIPBOARD_SUGGESTION_MINUTES,
                ClipboardSuggestionPolicy.DEFAULT_MINUTES
            )
        ))
    }
    var screenshotCapture by remember {
        mutableStateOf(imePrefs.getBoolean(ZeroConvertInputMethodService.KEY_SCREENSHOT_CAPTURE, true))
    }
    var diagnosticLoggingEnabled by remember {
        mutableStateOf(imePrefs.getBoolean(ZeroConvertInputMethodService.KEY_DIAGNOSTIC_LOGGING, false))
    }
    var diagnosticLogBytes by remember {
        mutableStateOf(com.zeroconvert.ime.engine.WindowsEngine.diagnosticLogSizeBytes(context))
    }
    var translationEnabled by remember {
        mutableStateOf(imePrefs.getBoolean(ZeroConvertInputMethodService.KEY_TRANSLATION_ENABLED, false))
    }
    var translationKeepLoaded by remember {
        mutableStateOf(imePrefs.getBoolean(ZeroConvertInputMethodService.KEY_TRANSLATION_KEEP_LOADED, false))
    }
    var translationTarget by remember {
        mutableStateOf(
            imePrefs.getString(ZeroConvertInputMethodService.KEY_TRANSLATION_TARGET, TranslationText.AUTO)
                ?: TranslationText.AUTO
        )
    }
    var translationModelReady by remember { mutableStateOf(TranslationModelManager.isReady(context)) }
    var translationProgress by remember { mutableStateOf<TranslationModelManager.Progress?>(null) }
    var translationDownloadError by remember { mutableStateOf<String?>(null) }
    var showTranslationDownloadDialog by remember { mutableStateOf(false) }
    var translationDownloadJob by remember { mutableStateOf<Job?>(null) }
    // キャッシュが無い間は辞書が使えない（学習語だけ）ため、ファイルの有無そのものを条件にする。
    // 初回でなくても、端末にデータがあれば表示しない。
    var englishDictionaryReady by remember { mutableStateOf(EnglishDictionaryManager.isReady(context)) }
    var englishDictionaryProgress by remember { mutableStateOf<EnglishDictionaryManager.Progress?>(null) }
    var englishDictionaryError by remember { mutableStateOf<String?>(null) }
    var englishDictionaryJob by remember { mutableStateOf<Job?>(null) }
    // 変換モデルはキャッシュに無い場合だけ取得する。Nano v4.5 IQ4_emb8 は必須で、
    // 無い間はかな漢字変換レベルの候補化が止まるため、英字辞書と同じく初回表示する。
    var mandatoryModelReady by remember {
        mutableStateOf(
            ConversionModelDownloadManager.hasVerified(context, ModelManager.DEFAULT_MODEL_SPEC)
        )
    }
    var mandatoryModelProgress by remember { mutableStateOf<ConversionModelDownloadManager.Progress?>(null) }
    var mandatoryModelError by remember { mutableStateOf<String?>(null) }
    var mandatoryModelJob by remember { mutableStateOf<Job?>(null) }
    // 日本語辞書はAPKに同梱せず、初回起動時に files/dictionary へ取得する。
    var dictionaryReady by remember { mutableStateOf(DictionaryDownloadManager.isReady(context)) }
    var dictionaryProgress by remember { mutableStateOf<DictionaryDownloadManager.Progress?>(null) }
    var dictionaryError by remember { mutableStateOf<String?>(null) }
    var dictionaryJob by remember { mutableStateOf<Job?>(null) }
    var setupDownloadJob by remember { mutableStateOf<Job?>(null) }
    val setupReady = mandatoryModelReady && dictionaryReady && englishDictionaryReady
    // 変換モデル・日本語辞書・英語辞書を1つの確認ダイアログで案内する。
    var showSetupDialog by remember { mutableStateOf(!setupReady) }
    var downloadingModelName by remember { mutableStateOf<String?>(null) }
    var modelDownloadProgress by remember { mutableStateOf<ConversionModelDownloadManager.Progress?>(null) }
    var modelDownloadJob by remember { mutableStateOf<Job?>(null) }
    var modelDownloadError by remember { mutableStateOf<String?>(null) }
    var translationTestInput by remember { mutableStateOf("会議は明日です。") }
    var translationTestResult by remember { mutableStateOf("未実行") }
    var translationTestRunning by remember { mutableStateOf(false) }
    // First launch shows the terms once; the settings screen can reopen them afterwards.
    var showTermsDialog by remember {
        mutableStateOf(!imePrefs.getBoolean(ZeroConvertInputMethodService.KEY_TERMS_ACCEPTED, false))
    }
    var showTermsViewer by remember { mutableStateOf(false) }
    var termsText by remember { mutableStateOf("") }
    var selectedLicense by remember { mutableStateOf<LicenseFullText?>(null) }
    var licenseText by remember { mutableStateOf("") }
    LaunchedEffect(showTermsDialog, showTermsViewer) {
        if ((showTermsDialog || showTermsViewer) && termsText.isBlank()) {
            termsText = runCatching { context.assets.open(UseTerms.ASSET).bufferedReader().use { it.readText() } }.getOrDefault("")
        }
    }
    LaunchedEffect(selectedLicense) {
        val asset = selectedLicense?.asset
        licenseText = if (asset != null) LicenseNotices.readFullText(context, asset) else ""
    }
    val uriHandler = LocalUriHandler.current
    val screenshotPermission = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
        android.Manifest.permission.READ_MEDIA_IMAGES
    } else {
        android.Manifest.permission.READ_EXTERNAL_STORAGE
    }
    val screenshotPermissionLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.RequestPermission()
    ) { granted ->
        if (!granted) {
            android.widget.Toast.makeText(
                context,
                "スクリーンショットの自動保存には写真へのアクセスを許可してください",
                android.widget.Toast.LENGTH_LONG
            ).show()
        }
    }
    var showScreenshotPermissionRationale by remember { mutableStateOf(false) }
    LaunchedEffect(screenshotCapture) {
        if (screenshotCapture && context.checkSelfPermission(screenshotPermission) != PackageManager.PERMISSION_GRANTED) {
            showScreenshotPermissionRationale = true
        }
    }

    var learningCount by remember { mutableStateOf(0) }
    var typoLearningCount by remember { mutableStateOf(0) }
    var englishLearningCount by remember { mutableStateOf(0) }
    var showLearningResetDialog by remember { mutableStateOf(false) }
    LaunchedEffect(context) {
        val loaded = withContext(Dispatchers.IO) {
            // The learned counts live in the shared engine, so settings must wait for
            // the same initialization the IME performs instead of showing a stale zero.
            ZenzNative.init(context)
            listOf(
                KanaKanjiConverter.getLearningCount(context),
                KanaKanjiConverter.getTypoLearningCount(context),
                KanaKanjiConverter.getEnglishLearningCount(context)
            )
        }
        learningCount = loaded[0]
        typoLearningCount = loaded[1]
        englishLearningCount = loaded[2]
    }

    var benchmarkProgress by remember {
        mutableStateOf<BenchmarkProgress?>(null)
    }
    var conversionBenchmarkScope by rememberSaveable { mutableStateOf(ConversionBenchmarkScope.MODEL) }

    var availableModels by remember {
        mutableStateOf<List<ModelInfo>>(emptyList())
    }
    var isImporting by remember { mutableStateOf(false) }
    var directTestResult by remember { mutableStateOf("未実行") }
    LaunchedEffect(context) {
        availableModels = withContext(Dispatchers.IO) {
            ModelManager.getAvailableModels(context)
        }
    }

    val filePickerLauncher = rememberLauncherForActivityResult(
        contract = ActivityResultContracts.OpenDocument()
    ) { uri ->
        if (uri != null) {
            coroutineScope.launch {
                isImporting = true
                val res = ModelManager.importModelFromUri(context, uri)
                res.onSuccess { newModel: ModelInfo ->
                    availableModels = ModelManager.getAvailableModels(context)
                    ModelManager.selectModel(context, newModel)
                    availableModels = ModelManager.getAvailableModels(context)
                    onModelStatusChange("${ZenzNative.currentModelName} — 準備完了")
                }
                isImporting = false
            }
        }
    }

    fun applyTranslationEnabled(on: Boolean) {
        if (!on) {
            translationEnabled = false
            imePrefs.edit()
                .putBoolean(ZeroConvertInputMethodService.KEY_TRANSLATION_ENABLED, false)
                .apply()
            return
        }
        if (translationModelReady || TranslationModelManager.isReady(context)) {
            translationModelReady = true
            translationEnabled = true
            imePrefs.edit()
                .putBoolean(ZeroConvertInputMethodService.KEY_TRANSLATION_ENABLED, true)
                .apply()
        } else if (translationDownloadJob?.isActive != true) {
            showTranslationDownloadDialog = true
        }
    }

    /**
     * 変換モデル→日本語辞書→英語辞書の順に、足りないものだけをまとめて取得する。
     * モデルが揃った直後に変換エンジンを初期化し、辞書は取得後に差し替える
     * （Windowsのサーバー再起動に相当）。英語辞書の抽出は共有エンジンが行うため、
     * 初期化は英語辞書の取得より先に済ませる。
     */
    fun startSetupDownload() {
        if (setupDownloadJob?.isActive == true) return
        mandatoryModelError = null
        dictionaryError = null
        englishDictionaryError = null
        setupDownloadJob = coroutineScope.launch {
            if (!mandatoryModelReady) {
                mandatoryModelProgress = ConversionModelDownloadManager.Progress(0, ModelManager.DEFAULT_MODEL_SPEC.expectedSize)
                val result = ConversionModelDownloadManager.download(context, ModelManager.DEFAULT_MODEL_SPEC) { progress ->
                    coroutineScope.launch(Dispatchers.Main) { mandatoryModelProgress = progress }
                }
                mandatoryModelProgress = null
                result.onSuccess { mandatoryModelReady = true }
                    .onFailure { mandatoryModelError = it.message ?: "ダウンロードに失敗しました" }
                mandatoryModelReady = ConversionModelDownloadManager.hasVerified(context, ModelManager.DEFAULT_MODEL_SPEC)
            }
            // 英語辞書の import（msgpack抽出）は共有エンジンに op を送るため、
            // 辞書の有無に関わらずここでエンジンを ready にしておく。
            if (mandatoryModelReady) {
                val engineReady = withContext(Dispatchers.IO) { ZenzNative.init(context) }
                onModelStatusChange(
                    if (engineReady) "${ZenzNative.currentModelName} — 準備完了"
                    else "エラー: モデルのロードに失敗しました"
                )
                if (!engineReady) mandatoryModelError = "モデルのロードに失敗しました"
            }
            if (!dictionaryReady) {
                dictionaryProgress = DictionaryDownloadManager.Progress(0, DictionaryDownloadManager.EXPECTED_BYTES)
                val result = DictionaryDownloadManager.download(context) { progress ->
                    coroutineScope.launch(Dispatchers.Main) { dictionaryProgress = progress }
                }
                dictionaryProgress = null
                result.onSuccess { dictionaryReady = true }
                    .onFailure { dictionaryError = it.message ?: "ダウンロードに失敗しました" }
                dictionaryReady = DictionaryDownloadManager.isReady(context)
            }
            if (dictionaryReady) {
                withContext(Dispatchers.IO) {
                    com.zeroconvert.ime.engine.WindowsEngine.reloadDictionary()
                    // 誤入力補正の辞書照合（lookupDict）が使う旧LOUDS経路も同じ辞書で読み直す。
                    ZenzNative.refreshDictionary(context)
                    // 読み推定（ReadingCheck）の逆引き辞書も取得済みの辞書から読み直す。
                    com.zeroconvert.ime.assist.ReadingCheck.reload(context)
                }
            }
            if (!englishDictionaryReady) {
                englishDictionaryProgress = EnglishDictionaryManager.Progress(0)
                val result = EnglishDictionaryManager.download(context) { progress ->
                    coroutineScope.launch(Dispatchers.Main) { englishDictionaryProgress = progress }
                }
                englishDictionaryProgress = null
                result.onSuccess {
                    englishDictionaryReady = true
                    EnglishWordDictionary.reload(context)
                }.onFailure { englishDictionaryError = it.message ?: "ダウンロードに失敗しました" }
                englishDictionaryReady = EnglishDictionaryManager.isReady(context)
            }
            if (mandatoryModelReady && dictionaryReady && englishDictionaryReady) {
                availableModels = ModelManager.getAvailableModels(context)
                showSetupDialog = false
                Toast.makeText(context, "必要なデータを準備しました", Toast.LENGTH_SHORT).show()
            }
        }
    }

    fun startModelDownload(spec: ModelManager.BuiltInModelSpec) {
        if (modelDownloadJob?.isActive == true) return
        downloadingModelName = spec.displayName
        modelDownloadError = null
        modelDownloadProgress = ConversionModelDownloadManager.Progress(0, spec.expectedSize)
        modelDownloadJob = coroutineScope.launch {
            val result = ConversionModelDownloadManager.download(context, spec) { progress ->
                coroutineScope.launch(Dispatchers.Main) { modelDownloadProgress = progress }
            }
            downloadingModelName = null
            modelDownloadProgress = null
            result.onSuccess {
                availableModels = ModelManager.getAvailableModels(context)
                if (spec.mandatory) {
                    val ready = withContext(Dispatchers.IO) { ZenzNative.init(context) }
                    onModelStatusChange(if (ready) "${ZenzNative.currentModelName} — 準備完了" else "エラー: モデルのロードに失敗しました")
                }
                Toast.makeText(context, "${spec.displayName} を保存しました", Toast.LENGTH_SHORT).show()
            }.onFailure { error ->
                modelDownloadError = error.message ?: "ダウンロードに失敗しました"
                Toast.makeText(context, "取得に失敗しました: ${error.message}", Toast.LENGTH_LONG).show()
            }
        }
    }

    fun cancelModelDownload() {
        modelDownloadJob?.cancel()
        modelDownloadJob = null
        downloadingModelName = null
        modelDownloadProgress = null
        modelDownloadError = "ダウンロードを中断しました（次回再開できます）"
    }

    fun deleteDownloadedModel(spec: ModelManager.BuiltInModelSpec) {
        if (spec.mandatory) return
        val file = ConversionModelDownloadManager.modelFile(context, spec)
        val wasSelected = availableModels.any { it.isSelected && it.file.absolutePath == file.absolutePath }
        if (file.delete()) {
            ConversionModelDownloadManager.discardPart(context, spec)
            availableModels = ModelManager.getAvailableModels(context)
            if (wasSelected) {
                // 必須モデル（Nano v4.5 IQ4_emb8）の選択へ落とす。
                val mandatoryFile = ConversionModelDownloadManager.modelFile(context, ModelManager.DEFAULT_MODEL_SPEC)
                if (mandatoryFile.isFile) {
                    coroutineScope.launch {
                        val ready = withContext(Dispatchers.IO) { ZenzNative.loadModel(mandatoryFile, ModelManager.DEFAULT_MODEL_SPEC.displayName, context) }
                        if (ready) {
                            context.getSharedPreferences("model_prefs", Context.MODE_PRIVATE).edit()
                                .putString("selected_model_path", mandatoryFile.absolutePath)
                                .putString("selected_model_name", ModelManager.DEFAULT_MODEL_SPEC.displayName)
                                .apply()
                        }
                        availableModels = ModelManager.getAvailableModels(context)
                        onModelStatusChange("${ZenzNative.currentModelName} — 準備完了")
                    }
                } else {
                    context.getSharedPreferences("model_prefs", Context.MODE_PRIVATE).edit()
                        .putString("selected_model_path", mandatoryFile.absolutePath)
                        .putString("selected_model_name", ModelManager.DEFAULT_MODEL_SPEC.displayName)
                        .apply()
                }
            }
            Toast.makeText(context, "${spec.displayName} を削除しました", Toast.LENGTH_SHORT).show()
        } else {
            Toast.makeText(context, "削除できませんでした", Toast.LENGTH_SHORT).show()
        }
    }

    fun startEnglishDictionaryDownload() {
        if (englishDictionaryJob?.isActive == true) return
        englishDictionaryError = null
        englishDictionaryProgress = EnglishDictionaryManager.Progress(0)
        englishDictionaryJob = coroutineScope.launch {
            val result = EnglishDictionaryManager.download(context) { progress ->
                coroutineScope.launch(Dispatchers.Main) { englishDictionaryProgress = progress }
            }
            englishDictionaryProgress = null
            result.onSuccess { words ->
                englishDictionaryError = null
                englishDictionaryReady = EnglishDictionaryManager.isReady(context)
                EnglishWordDictionary.reload(context)
                Toast.makeText(
                    context,
                    if (words > 0) "英語辞書を保存しました（${words}語）" else "英語辞書は既に準備されています",
                    Toast.LENGTH_SHORT
                ).show()
            }.onFailure { error ->
                englishDictionaryError = error.message ?: "ダウンロードに失敗しました"
                englishDictionaryReady = EnglishDictionaryManager.isReady(context)
            }
        }
    }

    fun startTranslationDownload() {
        if (translationDownloadJob?.isActive == true) return
        translationDownloadError = null
        translationProgress = TranslationModelManager.Progress(0)
        translationDownloadJob = coroutineScope.launch {
            val result = TranslationModelManager.download(context) { progress ->
                coroutineScope.launch(Dispatchers.Main) { translationProgress = progress }
            }
            translationProgress = null
            result.onSuccess {
                translationDownloadError = null
                translationModelReady = true
                translationEnabled = true
                imePrefs.edit()
                    .putBoolean(ZeroConvertInputMethodService.KEY_TRANSLATION_ENABLED, true)
                    .apply()
                android.widget.Toast.makeText(context, "翻訳モデルを保存しました", android.widget.Toast.LENGTH_SHORT).show()
            }.onFailure { error ->
                translationDownloadError = error.message ?: "ダウンロードに失敗しました"
                translationModelReady = TranslationModelManager.isReady(context)
                if (!translationModelReady) {
                    translationEnabled = false
                    imePrefs.edit()
                        .putBoolean(ZeroConvertInputMethodService.KEY_TRANSLATION_ENABLED, false)
                        .apply()
                }
            }
        }
    }

    @Composable
    fun SetupSectionContent() {
        SettingsSection("キーボードの準備", palette) {
            SettingsRow(
                title = "キーボードを有効化",
                description = "Androidの設定でZeroCon Keyboardを有効にします。",
                palette = palette
            ) {
                SettingsPrimaryButton(
                    text = "開く",
                    palette = palette,
                    onClick = onEnableKeyboard
                )
            }
            SettingsDivider(palette)
            SettingsRow(
                title = "入力方法を選択",
                description = if (keyboardEnabled) {
                    "現在の入力方法をZeroCon Keyboardに切り替えます。"
                } else {
                    "先にキーボードを有効化してください。"
                },
                palette = palette
            ) {
                SettingsSecondaryButton(
                    text = "選択",
                    palette = palette,
                    onClick = onSelectKeyboard,
                    enabled = keyboardEnabled
                )
            }
        }
        Text(
            text = "キーボードを有効化してZeroCon Keyboardを選択すると、入力テストと各設定が利用できます。",
            color = palette.textMuted,
            fontSize = 12.sp,
            lineHeight = 17.sp
        )
    }

    @Composable
    fun InputTabContent() {
        SettingsSection("入力テスト", palette) {
            Column(
                modifier = Modifier.padding(16.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp)
            ) {
                Text(
                    text = "入力テストエリア",
                    color = palette.textPrimary,
                    fontSize = 14.sp,
                    fontWeight = FontWeight.SemiBold
                )
                OutlinedTextField(
                    value = testText,
                    onValueChange = { testText = it },
                    placeholder = { Text("ここをタップして ZeroCon Keyboard をテスト", color = palette.textMuted) },
                    modifier = Modifier.fillMaxWidth(),
                    textStyle = LocalTextStyle.current.copy(fontSize = 14.sp),
                    colors = settingsTextFieldColors(palette)
                )
            }
        }

        SettingsSection("キーボードの操作", palette) {
            SettingsSwitchRow(
                title = "フリックのみ",
                description = if (isFlickOnly) {
                    "連続タップしても文字が進まず、フリックで各段を入力します。"
                } else {
                    "連続タップで あ→い→う→え→お とトグル入力します。"
                },
                checked = isFlickOnly,
                palette = palette,
                onCheckedChange = { checked ->
                    isFlickOnly = checked
                    imePrefs.edit().putBoolean(ZeroConvertInputMethodService.KEY_FLICK_ONLY, checked).apply()
                }
            )
            SettingsDivider(palette)
            SettingsSwitchRow(
                title = "入力欄に合わせてモードを切替",
                description = "数値・電話・URL・メール等の入力欄では、その入力欄に合ったモードで"
                    + "キーボードを開きます。開いた後に切り替えたモードはそのまま使えます。",
                checked = isFollowInputTypeMode,
                palette = palette,
                onCheckedChange = { checked ->
                    isFollowInputTypeMode = checked
                    imePrefs.edit()
                        .putBoolean(ZeroConvertInputMethodService.KEY_FOLLOW_INPUT_TYPE_MODE, checked)
                        .apply()
                }
            )
            SettingsDivider(palette)
            Column(
                modifier = Modifier.padding(16.dp),
                verticalArrangement = Arrangement.spacedBy(6.dp)
            ) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Text(
                        text = "フリック感度",
                        color = palette.textPrimary,
                        fontSize = 14.sp,
                        fontWeight = FontWeight.Medium
                    )
                    Text(
                        text = "${flickSensitivityDp} dp",
                        color = palette.primaryAccentSoft,
                        fontSize = 13.sp,
                        fontWeight = FontWeight.SemiBold
                    )
                }
                Slider(
                    value = flickSensitivityDp.toFloat(),
                    onValueChange = { value ->
                        flickSensitivityDp = value.toInt().coerceIn(12, 28)
                        imePrefs.edit()
                            .putInt(ZeroConvertInputMethodService.KEY_FLICK_SENSITIVITY_DP, flickSensitivityDp)
                            .apply()
                    },
                    valueRange = 12f..28f,
                    steps = 15,
                    colors = SliderDefaults.colors(
                        thumbColor = palette.primaryAccent,
                        activeTrackColor = palette.primaryAccent,
                        inactiveTrackColor = palette.surfaceElevated
                    )
                )
                Text(
                    text = "値が小さいほど短い指の動きでフリックが反応し、大きいほど誤フリックを抑えます（標準: 18 dp）。",
                    color = palette.textMuted,
                    fontSize = 12.sp
                )
            }
            SettingsDivider(palette)
            SettingsSwitchRow(
                title = "キーの当たり判定を調整",
                description = "QWERTYで次に押しそうなキーの判定範囲を広げ、押しやすくします。",
                checked = isDynamicTouchAssistEnabled,
                palette = palette,
                onCheckedChange = { checked ->
                    isDynamicTouchAssistEnabled = checked
                    imePrefs.edit()
                        .putBoolean(ZeroConvertInputMethodService.KEY_DYNAMIC_TOUCH_ASSIST, checked)
                        .apply()
                }
            )
            SettingsDivider(palette)
            SettingsSwitchRow(
                title = "タッチ位置による候補の重み付け",
                description = "「タイポ補正」がONのとき、日本語（QWERTY・12キー）の押下位置やフリック境界を使って近接キーの補正候補を重み付けします。英語でも押下位置を使って補正候補を並べます。",
                checked = isTouchTypoCorrectionEnabled,
                palette = palette,
                onCheckedChange = { checked ->
                    isTouchTypoCorrectionEnabled = checked
                    imePrefs.edit()
                        .putBoolean(ZeroConvertInputMethodService.KEY_TOUCH_TYPO_CORRECTION, checked)
                        .apply()
                }
            )
        }

        SettingsSection("操作フィードバック", palette) {
            SettingsSwitchRow(
                title = "キー操作バイブレーション",
                description = "キーやボタンに触れた瞬間（押下時のみ）に触覚フィードバックを発生させます。",
                checked = isVibrationEnabled,
                palette = palette,
                onCheckedChange = { checked ->
                    isVibrationEnabled = checked
                    imePrefs.edit().putBoolean(ZeroConvertInputMethodService.KEY_VIBRATION_ENABLED, checked).apply()
                }
            )
            if (isVibrationEnabled) {
                SettingsDivider(palette)
                Column(
                    modifier = Modifier.padding(16.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp)
                ) {
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Text(
                            text = "振動の長さ: ${vibrationDuration}ms",
                            color = palette.textSecondary,
                            fontSize = 13.sp,
                            fontWeight = FontWeight.Medium
                        )
                        SettingsSecondaryButton(
                            text = "テスト",
                            palette = palette,
                            modifier = Modifier.height(32.dp),
                            onClick = {
                                try {
                                    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                                        val vm = context.getSystemService(Context.VIBRATOR_MANAGER_SERVICE) as? android.os.VibratorManager
                                        vm?.defaultVibrator?.vibrate(
                                            android.os.VibrationEffect.createOneShot(
                                                vibrationDuration.toLong(),
                                                android.os.VibrationEffect.DEFAULT_AMPLITUDE
                                            )
                                        )
                                    } else {
                                        @Suppress("DEPRECATION")
                                        val v = context.getSystemService(Context.VIBRATOR_SERVICE) as? android.os.Vibrator
                                        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                                            v?.vibrate(
                                                android.os.VibrationEffect.createOneShot(
                                                    vibrationDuration.toLong(),
                                                    android.os.VibrationEffect.DEFAULT_AMPLITUDE
                                                )
                                            )
                                        } else {
                                            @Suppress("DEPRECATION")
                                            v?.vibrate(vibrationDuration.toLong())
                                        }
                                    }
                                } catch (_: Exception) {
                                }
                            }
                        )
                    }
                    Slider(
                        value = vibrationDuration.toFloat(),
                        onValueChange = { value ->
                            vibrationDuration = value.toInt()
                            imePrefs.edit()
                                .putInt(ZeroConvertInputMethodService.KEY_VIBRATION_DURATION, vibrationDuration)
                                .apply()
                        },
                        valueRange = 5f..50f,
                        steps = 8,
                        colors = SliderDefaults.colors(
                            thumbColor = palette.primaryAccent,
                            activeTrackColor = palette.primaryAccent,
                            inactiveTrackColor = palette.surfaceElevated
                        )
                    )
                }
            }
        }

        SettingsSection("入力方法", palette) {
            SettingsRow(
                title = "キーボードを有効化",
                description = "Androidの設定でZeroCon Keyboardを有効にします。",
                palette = palette
            ) {
                SettingsSecondaryButton(
                    text = "開く",
                    palette = palette,
                    onClick = onEnableKeyboard
                )
            }
            SettingsDivider(palette)
            SettingsRow(
                title = "入力方法を選択",
                description = "現在の入力方法をZeroCon Keyboardに切り替えます。",
                palette = palette
            ) {
                SettingsSecondaryButton(
                    text = "選択",
                    palette = palette,
                    onClick = onSelectKeyboard,
                    enabled = keyboardEnabled
                )
            }
        }
    }

    @Composable
    fun ConversionTabContent() {
        SettingsSection("変換動作", palette) {
            SettingsSwitchRow(
                title = "入力中のリアルタイムAI変換",
                description = if (isRealtimeInline) {
                    "エディタ上の文字をZeroCon AIの推論結果で置換し、上部に原文を表示します。"
                } else {
                    "エディタ上はひらがなを表示し、候補バーから変換を選択します。"
                },
                checked = isRealtimeInline,
                palette = palette,
                onCheckedChange = { checked ->
                    isRealtimeInline = checked
                    imePrefs.edit().putBoolean(ZeroConvertInputMethodService.KEY_REALTIME_INLINE, checked).apply()
                }
            )
            SettingsDivider(palette)
            Column(
                modifier = Modifier.padding(16.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp)
            ) {
                Text(
                    text = "ストリーミング自動確定",
                    color = palette.textPrimary,
                    fontSize = 14.sp,
                    fontWeight = FontWeight.Medium
                )
                Text(
                    text = "入力中に安定した先頭の文節を自動で確定します。変換時の確信度（1位と2位のスコア差）も利用し、迷いがある箇所は保留します。",
                    color = palette.textMuted,
                    fontSize = 12.sp,
                    lineHeight = 17.sp
                )
                Box {
                    SettingsSecondaryButton(
                        text = autoCommitMode.label,
                        palette = palette,
                        modifier = Modifier.fillMaxWidth(),
                        onClick = { autoCommitMenuExpanded = true }
                    )
                    DropdownMenu(
                        expanded = autoCommitMenuExpanded,
                        onDismissRequest = { autoCommitMenuExpanded = false }
                    ) {
                        AutoCommitMode.entries.forEach { preset ->
                            DropdownMenuItem(
                                text = { Text(preset.label) },
                                onClick = {
                                    autoCommitMode = preset
                                    autoCommitMenuExpanded = false
                                    imePrefs.edit()
                                        .putString(
                                            ZeroConvertInputMethodService.KEY_AUTO_COMMIT_MODE,
                                            preset.storageValue
                                        )
                                        .putBoolean(
                                            ZeroConvertInputMethodService.KEY_AUTO_COMMIT_ENABLED,
                                            preset.isEnabled
                                        )
                                        .apply()
                                }
                            )
                        }
                    }
                }
            }
            if (autoCommitMode.isEnabled) {
                SettingsDivider(palette)
                SettingsSwitchRow(
                    title = "自動確定直後のBackspaceで未確定に戻す",
                    description = "自動確定された直後にBackspaceを押した際、確定済みテキストを未確定のひらがなに戻して再変換できるようにします。",
                    checked = isAutoCommitRewind,
                    palette = palette,
                    onCheckedChange = { checked ->
                        isAutoCommitRewind = checked
                        imePrefs.edit()
                            .putBoolean(ZeroConvertInputMethodService.KEY_AUTO_COMMIT_REWIND_ON_BACKSPACE, checked)
                            .apply()
                    }
                )
            }
            SettingsDivider(palette)
            SettingsSwitchRow(
                title = "予測変換（単語・フレーズ）",
                description = "入力中の読みをもとに、続きの単語・フレーズを通常候補に表示します。文の続きの提案は「文の先読み」で設定します。",
                checked = isPredictiveConversion,
                palette = palette,
                onCheckedChange = { checked ->
                    isPredictiveConversion = checked
                    imePrefs.edit().putBoolean(ZeroConvertInputMethodService.KEY_PREDICTIVE_CONVERSION, checked).apply()
                }
            )
            SettingsDivider(palette)
            SettingsSwitchRow(
                title = "確定後の予測変換（次の語句）",
                description = "変換や文字を確定したあとに、続けて入力しやすい助詞や次の語句を候補バーへ表示します。",
                checked = isPostCompositionPrediction,
                palette = palette,
                onCheckedChange = { checked ->
                    isPostCompositionPrediction = checked
                    imePrefs.edit()
                        .putBoolean(ZeroConvertInputMethodService.KEY_POST_COMPOSITION_PREDICTION, checked)
                        .apply()
                }
            )
            SettingsDivider(palette)
            SettingsSwitchRow(
                title = "英字入力のスペースで先頭候補を採用",
                description = if (isEnglishSpaceAdoptsCandidate) {
                    "英字モードでスペースを押すと、変換候補の先頭を確定してからスペースを入力します。"
                } else {
                    "英字モードでスペースを押すと、入力したままの文字を確定してスペースを入力します。"
                },
                checked = isEnglishSpaceAdoptsCandidate,
                palette = palette,
                onCheckedChange = { checked ->
                    isEnglishSpaceAdoptsCandidate = checked
                    imePrefs.edit()
                        .putBoolean(ZeroConvertInputMethodService.KEY_ENGLISH_SPACE_ADOPTS_CANDIDATE, checked)
                        .apply()
                }
            )
            SettingsDivider(palette)
            SettingsSwitchRow(
                title = "スペースを常に半角で入力",
                description = if (isAlwaysHalfwidthSpace) {
                    "入力モードにかかわらず、スペースキーで常に半角スペースを入力します。"
                } else {
                    "日本語モードでは全角スペース、英字・数字モードでは半角スペースを入力します。"
                },
                checked = isAlwaysHalfwidthSpace,
                palette = palette,
                onCheckedChange = { checked ->
                    isAlwaysHalfwidthSpace = checked
                    imePrefs.edit()
                        .putBoolean(ZeroConvertInputMethodService.KEY_ALWAYS_HALFWIDTH_SPACE, checked)
                        .apply()
                }
            )
            SettingsDivider(palette)
            SettingsSwitchRow(
                title = "括弧ペア確定時にカーソルを内側へ移動",
                description = "「」や（）などの括弧ペアを確定したあと、自動で括弧の内側へカーソルを移動します。",
                checked = isBracketCursorInside,
                palette = palette,
                onCheckedChange = { checked ->
                    isBracketCursorInside = checked
                    imePrefs.edit()
                        .putBoolean(ZeroConvertInputMethodService.KEY_BRACKET_CURSOR_INSIDE, checked)
                        .apply()
                }
            )
            SettingsDivider(palette)
            SettingsSwitchRow(
                title = "削除キーの左スワイプでまとめて削除",
                description = "削除キーを左にスワイプして単語や未確定文字を一括削除します（元に戻すで復元できます）。",
                checked = isBackspaceSwipeDelete,
                palette = palette,
                onCheckedChange = { checked ->
                    isBackspaceSwipeDelete = checked
                    imePrefs.edit()
                        .putBoolean(ZeroConvertInputMethodService.KEY_BACKSPACE_SWIPE_DELETE, checked)
                        .apply()
                }
            )
            SettingsDivider(palette)
            SettingsSwitchRow(
                title = "QWERTYキーの長押し・上フリックで記号入力",
                description = "QWERTY配列の全段キーに記号ヒントを表示し、長押しまたは上フリックで記号を入力できます。",
                checked = isQwertyLongPressSymbols,
                palette = palette,
                onCheckedChange = { checked ->
                    isQwertyLongPressSymbols = checked
                    imePrefs.edit()
                        .putBoolean(ZeroConvertInputMethodService.KEY_QWERTY_LONG_PRESS_SYMBOLS, checked)
                        .apply()
                }
            )
        }

        SettingsSection("タイポ補正と先読み", palette) {
            SettingsSwitchRow(
                title = "タイポ補正",
                description = "打鍵の補正規則とZeroCon Modelで誤入力を補正します。通常変換で補正できなかった入力は、モデルによる補正候補を提案します。補正候補はタップで反映できます。",
                checked = isDictionaryTypoCorrection,
                palette = palette,
                onCheckedChange = { checked ->
                    isDictionaryTypoCorrection = checked
                    imePrefs.edit()
                        .putBoolean(ZeroConvertInputMethodService.KEY_DICTIONARY_TYPO_CORRECTION, checked)
                        .apply()
                }
            )
            if (isDictionaryTypoCorrection) {
                SettingsDivider(palette)
                SettingsSwitchRow(
                    title = "英単語補正",
                    description = "日本語モードでそのまま打った英単語や日英混在の入力を英語候補として提案・予測補完します。",
                    checked = isEnglishFallbackCorrection,
                    palette = palette,
                    onCheckedChange = { checked ->
                        isEnglishFallbackCorrection = checked
                        imePrefs.edit()
                            .putBoolean(ZeroConvertInputMethodService.KEY_ENGLISH_FALLBACK_CORRECTION, checked)
                            .apply()
                    }
                )
            }
            SettingsDivider(palette)
            SettingsSwitchRow(
                title = "文の先読み",
                badge = "試験",
                description = "変換結果と文脈をもとに、ZeroCon Modelが文の続きを提案します。候補をタップすると採用・確定します。",
                checked = isAiAssistEnabled,
                palette = palette,
                onCheckedChange = { checked ->
                    isAiAssistEnabled = checked
                    imePrefs.edit()
                        .putBoolean(ZeroConvertInputMethodService.KEY_EXPERIMENTAL_AI_ASSIST, checked)
                        .apply()
                }
            )
            if (isDictionaryTypoCorrection) {
                SettingsDivider(palette)
                Column(
                    modifier = Modifier.padding(16.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp)
                ) {
                    Text(
                        text = "補正候補を自動で反映",
                        color = palette.textPrimary,
                        fontSize = 14.sp,
                        fontWeight = FontWeight.Medium
                    )
                    Text(
                        text = "確信度の高いタイポ補正や学習済みの補正を自動で読みに反映する強さを選びます。直後ならBackspace、打ち進めたあとも確定前なら「戻す」ボタンで補正箇所だけ元に戻せます。",
                        color = palette.textMuted,
                        fontSize = 12.sp,
                        lineHeight = 17.sp
                    )
                    Box {
                        SettingsSecondaryButton(
                            text = autoTypoCorrectionStrength.label,
                            palette = palette,
                            modifier = Modifier.fillMaxWidth(),
                            onClick = { autoTypoMenuExpanded = true }
                        )
                        DropdownMenu(
                            expanded = autoTypoMenuExpanded,
                            onDismissRequest = { autoTypoMenuExpanded = false }
                        ) {
                            AutoTypoCorrectionStrength.entries.forEach { preset ->
                                DropdownMenuItem(
                                    text = { Text(preset.label) },
                                    onClick = {
                                        autoTypoCorrectionStrength = preset
                                        autoTypoMenuExpanded = false
                                        imePrefs.edit()
                                            .putString(
                                                ZeroConvertInputMethodService.KEY_AUTO_TYPO_CORRECTION_STRENGTH,
                                                preset.storageValue
                                            )
                                            .putBoolean(
                                                ZeroConvertInputMethodService.KEY_AUTO_TYPO_CORRECTION,
                                                preset.isEnabled
                                            )
                                            .apply()
                                    }
                                )
                            }
                        }
                    }
                }
            }
        }

        SettingsSection("ZeroCon AI プロファイル", palette) {
            Column(
                modifier = Modifier.padding(16.dp),
                verticalArrangement = Arrangement.spacedBy(6.dp)
            ) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Text(
                        text = "プロファイル",
                        color = palette.textPrimary,
                        fontSize = 14.sp,
                        fontWeight = FontWeight.Medium
                    )
                    Text(
                        text = "${aiProfile.length} / 25",
                        color = palette.textMuted,
                        fontSize = 11.sp
                    )
                }
                Text(
                    text = "専門分野や書き手のペルソナを指定すると、ZeroCon AIが文脈に合わせて同音異義語を優先変換します。",
                    color = palette.textMuted,
                    fontSize = 12.sp,
                    lineHeight = 17.sp
                )
                OutlinedTextField(
                    value = aiProfile,
                    onValueChange = { value ->
                        val capped = value.take(25)
                        aiProfile = capped
                        imePrefs.edit().putString(ZeroConvertInputMethodService.KEY_AI_PROFILE, capped).apply()
                    },
                    placeholder = { Text("例: ソフトウェアエンジニア", color = palette.textMuted, fontSize = 13.sp) },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth(),
                    colors = settingsTextFieldColors(palette)
                )
            }
        }
    }

    @Composable
    fun DataTabContent() {
        SettingsSection("学習と履歴", palette) {
            Column(
                modifier = Modifier.padding(16.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp)
            ) {
                Text(
                    text = "学習と履歴の使用",
                    color = palette.textPrimary,
                    fontSize = 14.sp,
                    fontWeight = FontWeight.Medium
                )
                Text(
                    text = "選択した変換結果を学習し、次回同じ読みを入力した際の候補順位に反映します。",
                    color = palette.textMuted,
                    fontSize = 12.sp,
                    lineHeight = 17.sp
                )
                Box {
                    SettingsSecondaryButton(
                        text = learningMode.label,
                        palette = palette,
                        modifier = Modifier.fillMaxWidth(),
                        onClick = { learningMenuExpanded = true }
                    )
                    DropdownMenu(
                        expanded = learningMenuExpanded,
                        onDismissRequest = { learningMenuExpanded = false }
                    ) {
                        LearningMode.entries.forEach { mode ->
                            DropdownMenuItem(
                                text = { Text(mode.label) },
                                onClick = {
                                    learningMode = mode
                                    learningMenuExpanded = false
                                    imePrefs.edit().putString(LearningPolicy.KEY, mode.storageValue).apply()
                                }
                            )
                        }
                    }
                }
            }
            SettingsDivider(palette)
            SettingsRow(
                title = "英語辞書",
                description = if (englishDictionaryReady) {
                    "単語補完用の辞書（約3万語）が準備されています。"
                } else {
                    "単語補完用の辞書が未取得です。取得すると英字モードで補完候補が出ます。"
                },
                palette = palette
            ) {
                if (!englishDictionaryReady) {
                    SettingsSecondaryButton(
                        text = if (englishDictionaryProgress != null) "取得中…" else "ダウンロード",
                        palette = palette,
                        enabled = englishDictionaryProgress == null,
                        onClick = { startEnglishDictionaryDownload() }
                    )
                }
            }
            val englishDownloading = englishDictionaryProgress
            if (englishDownloading != null) {
                Column(
                    modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 12.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp)
                ) {
                    LinearProgressIndicator(
                        progress = { englishDownloading.fraction },
                        modifier = Modifier.fillMaxWidth(),
                        color = palette.primaryAccent,
                        trackColor = palette.surfaceElevated
                    )
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Text(
                            text = "${englishDownloading.received / 1024} / ${englishDownloading.total / 1024} KB",
                            color = palette.textSecondary,
                            fontSize = 12.sp
                        )
                        TextButton(onClick = {
                            englishDictionaryJob?.cancel()
                            englishDictionaryJob = null
                            englishDictionaryProgress = null
                            englishDictionaryError = "ダウンロードを中断しました（次回再開できます）"
                        }) {
                            Text("中断", fontSize = 12.sp)
                        }
                    }
                }
            }
            englishDictionaryError?.let { message ->
                SettingsNote(text = message, palette = palette)
            }
            SettingsDivider(palette)
            SettingsRow(
                title = "学習データ",
                description = "変換学習 ${learningCount}件 / 補正学習 ${typoLearningCount}件 / 英字学習 ${englishLearningCount}件。候補バーで選択した結果を記憶し、次回同じ読みで優先表示します。",
                palette = palette
            ) {
                SettingsSecondaryButton(
                    text = "学習を削除",
                    palette = palette,
                    onClick = { showLearningResetDialog = true }
                )
            }
            if (showLearningResetDialog) {
                LearningResetDialog(
                    palette = palette,
                    onDismiss = { showLearningResetDialog = false },
                    onConfirm = { conversion, typo, english ->
                        showLearningResetDialog = false
                        coroutineScope.launch {
                            val result = withContext(Dispatchers.IO) {
                                val ok = KanaKanjiConverter.clearAllLearning(context, conversion, typo, english)
                                listOf(
                                    ok,
                                    KanaKanjiConverter.getLearningCount(context),
                                    KanaKanjiConverter.getTypoLearningCount(context),
                                    KanaKanjiConverter.getEnglishLearningCount(context)
                                )
                            }
                            learningCount = result[1] as Int
                            typoLearningCount = result[2] as Int
                            englishLearningCount = result[3] as Int
                            Toast.makeText(
                                context,
                                if (result[0] as Boolean) "学習を削除しました" else "一部の学習を削除できませんでした",
                                Toast.LENGTH_SHORT
                            ).show()
                        }
                    }
                )
            }
        }

        UserDictionarySettings(palette)

        SettingsSection("クリップボード", palette) {
            ClipboardSuggestionDurationSetting(clipboardSuggestionMinutes, palette) { minutes ->
                clipboardSuggestionMinutes = minutes
                imePrefs.edit()
                    .putInt(ZeroConvertInputMethodService.KEY_CLIPBOARD_SUGGESTION_MINUTES, minutes)
                    .apply()
            }
            SettingsDivider(palette)
            Column(
                modifier = Modifier.padding(16.dp),
                verticalArrangement = Arrangement.spacedBy(6.dp)
            ) {
                Text(
                    text = "履歴の保持時間: ${clipboardRetention}時間",
                    color = palette.textSecondary,
                    fontSize = 13.sp,
                    fontWeight = FontWeight.Medium
                )
                Slider(
                    value = clipboardRetention.toFloat(),
                    onValueChange = { value ->
                        clipboardRetention = value.toInt().coerceIn(1, 24)
                        imePrefs.edit()
                            .putInt(ZeroConvertInputMethodService.KEY_CLIPBOARD_RETENTION_HOURS, clipboardRetention)
                            .apply()
                    },
                    valueRange = 1f..24f,
                    steps = 22,
                    colors = SliderDefaults.colors(
                        thumbColor = palette.primaryAccent,
                        activeTrackColor = palette.primaryAccent,
                        inactiveTrackColor = palette.surfaceElevated
                    )
                )
            }
            SettingsDivider(palette)
            SettingsSwitchRow(
                title = "スクリーンショットを自動保存",
                description = "新しいスクリーンショットをクリップボード履歴に自動追加します。",
                checked = screenshotCapture,
                palette = palette,
                onCheckedChange = { checked ->
                    if (checked && context.checkSelfPermission(screenshotPermission) != PackageManager.PERMISSION_GRANTED) {
                        showScreenshotPermissionRationale = true
                    }
                    screenshotCapture = checked
                    imePrefs.edit()
                        .putBoolean(ZeroConvertInputMethodService.KEY_SCREENSHOT_CAPTURE, checked)
                        .apply()
                }
            )
        }
        SettingsSection("診断ログ", palette) {
            SettingsSwitchRow(
                title = "診断ログを記録",
                description = "不具合調査用にエンジン動作ログとクラッシュ直前トレースを端末内へ保存します（パスワード入力時は記録されません）。",
                checked = diagnosticLoggingEnabled,
                palette = palette,
                onCheckedChange = { checked ->
                    diagnosticLoggingEnabled = checked
                    imePrefs.edit()
                        .putBoolean(ZeroConvertInputMethodService.KEY_DIAGNOSTIC_LOGGING, checked)
                        .apply()
                    com.zeroconvert.ime.engine.WindowsEngine.setDiagnosticLoggingEnabled(context, checked)
                    diagnosticLogBytes = com.zeroconvert.ime.engine.WindowsEngine.diagnosticLogSizeBytes(context)
                }
            )
            SettingsDivider(palette)
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 16.dp, vertical = 12.dp),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically
            ) {
                Text(
                    text = if (diagnosticLogBytes == 0L) {
                        "保存済みログ: なし"
                    } else {
                        "保存済みログ: ${"%.1f".format(diagnosticLogBytes / 1024.0)} KB"
                    },
                    color = palette.textSecondary,
                    fontSize = 12.sp
                )
                SettingsSecondaryButton(
                    text = "ログを削除",
                    palette = palette,
                    onClick = {
                        com.zeroconvert.ime.engine.WindowsEngine.clearDiagnosticLogs(context)
                        diagnosticLogBytes = com.zeroconvert.ime.engine.WindowsEngine.diagnosticLogSizeBytes(context)
                    },
                    modifier = Modifier.height(36.dp),
                    enabled = diagnosticLogBytes > 0L
                )
            }
        }
    }

    @Composable
    fun TranslationTabContent() {
        SettingsSection("翻訳入力", palette) {
            SettingsNote(
                text = "日本語入力の未確定文を翻訳し、Enterで訳文を確定します。選択文字列の翻訳・挿入にも対応します。翻訳は端末内で実行され、入力文は送信されません。",
                palette = palette
            )
            SettingsDivider(palette)
            SettingsSwitchRow(
                title = "翻訳機能を有効にする",
                description = if (translationModelReady) {
                    "モデル: ダウンロード済み"
                } else {
                    "モデル: 未ダウンロード"
                },
                checked = translationEnabled,
                palette = palette,
                onCheckedChange = { applyTranslationEnabled(it) }
            )
            if (translationEnabled && !translationModelReady) {
                SettingsNote(
                    text = "翻訳モデルがありません。下のボタンからダウンロードしてください。",
                    palette = palette
                )
            }
            val downloading = translationProgress
            if (downloading != null) {
                SettingsDivider(palette)
                Column(
                    modifier = Modifier.padding(16.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp)
                ) {
                    LinearProgressIndicator(
                        progress = { downloading.fraction },
                        modifier = Modifier.fillMaxWidth(),
                        color = palette.primaryAccent,
                        trackColor = palette.surfaceElevated
                    )
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Text(
                            text = if (downloading.downloaded >= downloading.total) {
                                "保存・検証中…（SHA-256）"
                            } else {
                                "${downloading.downloaded / (1024 * 1024)} / ${downloading.total / (1024 * 1024)} MB"
                            },
                            color = palette.textSecondary,
                            fontSize = 12.sp
                        )
                        TextButton(onClick = {
                            translationDownloadJob?.cancel()
                            translationDownloadJob = null
                            translationProgress = null
                            translationDownloadError = "ダウンロードを中断しました（次回再開できます）"
                        }) {
                            Text("中断", fontSize = 12.sp)
                        }
                    }
                }
            }
            translationDownloadError?.let { message ->
                SettingsNote(text = message, palette = palette)
            }
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 16.dp, vertical = 12.dp),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalAlignment = Alignment.CenterVertically
            ) {
                SettingsPrimaryButton(
                    text = if (translationModelReady) "再ダウンロード" else "モデルをダウンロード",
                    palette = palette,
                    onClick = {
                        if (translationModelReady) {
                            startTranslationDownload()
                        } else {
                            showTranslationDownloadDialog = true
                        }
                    },
                    modifier = Modifier.weight(1f).height(42.dp),
                    enabled = downloading == null
                )
                if (translationModelReady) {
                    SettingsSecondaryButton(
                        text = "削除",
                        palette = palette,
                        onClick = {
                            translationEnabled = false
                            translationModelReady = false
                            translationTestResult = "未実行"
                            imePrefs.edit()
                                .putBoolean(ZeroConvertInputMethodService.KEY_TRANSLATION_ENABLED, false)
                                .apply()
                            coroutineScope.launch(Dispatchers.IO) {
                                TranslationModelManager.delete(context)
                            }
                        },
                        modifier = Modifier.height(42.dp),
                        enabled = !translationEnabled && downloading == null
                    )
                }
            }
            SettingsDivider(palette)
            Column(
                modifier = Modifier.padding(16.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp)
            ) {
                Text(
                    text = "翻訳方向",
                    color = palette.textPrimary,
                    fontSize = 13.sp,
                    fontWeight = FontWeight.Medium
                )
                SettingsSegmented(
                    options = listOf(
                        TranslationText.AUTO to "自動",
                        TranslationText.EN to "英語へ",
                        TranslationText.JA to "日本語へ"
                    ),
                    selected = translationTarget,
                    palette = palette,
                    onSelected = { value ->
                        translationTarget = value
                        imePrefs.edit()
                            .putString(ZeroConvertInputMethodService.KEY_TRANSLATION_TARGET, value)
                            .apply()
                    }
                )
            }
            SettingsDivider(palette)
            SettingsSwitchRow(
                title = "翻訳モデルを常時読み込む",
                description = "OFFでは翻訳モード終了時に約573MBのモデルを解放します。",
                checked = translationKeepLoaded,
                palette = palette,
                onCheckedChange = { enabled ->
                    translationKeepLoaded = enabled
                    imePrefs.edit()
                        .putBoolean(ZeroConvertInputMethodService.KEY_TRANSLATION_KEEP_LOADED, enabled)
                        .apply()
                }
            )
            SettingsDivider(palette)
            Column(
                modifier = Modifier.padding(16.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp)
            ) {
                Text(
                    text = "翻訳テスト",
                    color = palette.textPrimary,
                    fontSize = 13.sp,
                    fontWeight = FontWeight.Medium
                )
                OutlinedTextField(
                    value = translationTestInput,
                    onValueChange = { translationTestInput = it.take(512) },
                    modifier = Modifier.fillMaxWidth(),
                    label = { Text("原文", fontSize = 11.sp) },
                    textStyle = LocalTextStyle.current.copy(fontSize = 13.sp),
                    colors = settingsTextFieldColors(palette)
                )
                SettingsSecondaryButton(
                    text = if (translationTestRunning) "翻訳中…" else "翻訳を実行",
                    palette = palette,
                    enabled = translationModelReady && !translationTestRunning && downloading == null &&
                        translationTestInput.isNotBlank(),
                    modifier = Modifier.fillMaxWidth().height(40.dp),
                    onClick = {
                        if (!translationTestRunning) {
                            translationTestRunning = true
                            translationTestResult = "翻訳中…"
                            coroutineScope.launch {
                                val input = translationTestInput.trim()
                                val result = withContext(Dispatchers.IO) {
                                    val file = TranslationModelManager.modelFile(context)
                                    if (!TranslationModelManager.isReady(context) || !TranslationEngine.load(file)) {
                                        "モデルを読み込めません"
                                    } else {
                                        val target = TranslationText.targetFor(input, translationTarget)
                                        val completion = TranslationEngine.translate(
                                            TranslationText.prompt(input, target),
                                            512,
                                            15_000
                                        )
                                        if (completion.finished && TranslationText.validOutput(completion.text)) {
                                            completion.text.trim()
                                        } else {
                                            "失敗: ${completion.stopReason}"
                                        }
                                    }
                                }
                                if (!translationKeepLoaded) {
                                    withContext(Dispatchers.IO) { TranslationEngine.close() }
                                }
                                translationTestResult = result
                                translationTestRunning = false
                            }
                        }
                    }
                )
                Text(
                    text = "結果: $translationTestResult",
                    color = palette.primaryAccentSoft,
                    fontSize = 12.sp
                )
            }
        }
    }

    @Composable
    fun BenchmarkTabContent() {
        SettingsSection("ZeroCon Model", palette) {
            Column(
                modifier = Modifier.padding(16.dp),
                verticalArrangement = Arrangement.spacedBy(10.dp)
            ) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Column(modifier = Modifier.weight(1f)) {
                        Text(
                            text = "現在のモデル",
                            color = palette.textMuted,
                            fontSize = 11.sp
                        )
                        Text(
                            text = ZenzNative.currentModelName,
                            color = palette.textPrimary,
                            fontSize = 14.sp,
                            fontWeight = FontWeight.SemiBold
                        )
                    }
                    SettingsBadge("使用中", palette)
                }
                availableModels.forEach { model ->
                    SettingsInnerCard(palette) {
                        Column(modifier = Modifier.fillMaxWidth()) {
                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
                                .padding(horizontal = 12.dp, vertical = 10.dp),
                            horizontalArrangement = Arrangement.SpaceBetween,
                            verticalAlignment = Alignment.CenterVertically
                        ) {
                            Column(modifier = Modifier.weight(1f).padding(end = 8.dp)) {
                                Row(
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.spacedBy(6.dp)
                                ) {
                                    Text(
                                        text = model.name,
                                        color = if (model.isSelected) palette.primaryAccentSoft else palette.textPrimary,
                                        fontSize = 13.sp,
                                        fontWeight = if (model.isSelected) FontWeight.SemiBold else FontWeight.Medium
                                    )
                                    if (model.isSelected) {
                                        Icon(
                                            imageVector = Icons.Outlined.Check,
                                            contentDescription = "使用中",
                                            tint = palette.readyEmerald,
                                            modifier = Modifier.size(15.dp)
                                        )
                                    }
                                }
                                Text(
                                    text = when {
                                        model.isDefault && !model.downloaded -> model.sizeMb + " · 未ダウンロード"
                                        model.mandatory -> model.sizeMb + " · 強制"
                                        else -> model.sizeMb
                                    },
                                    color = palette.textMuted,
                                    fontSize = 11.sp
                                )
                            }
                            Row(
                                horizontalArrangement = Arrangement.spacedBy(6.dp),
                                verticalAlignment = Alignment.CenterVertically
                            ) {
                                if (model.isDefault && !model.downloaded) {
                                    val spec = ModelManager.BUILT_IN_MODELS.find { it.displayName == model.name }
                                    SettingsPrimaryButton(
                                        text = if (downloadingModelName == model.name) "取得中…" else "ダウンロード",
                                        palette = palette,
                                        modifier = Modifier.height(32.dp),
                                        enabled = downloadingModelName == null && spec != null,
                                        onClick = {
                                            if (spec != null) startModelDownload(spec)
                                        }
                                    )
                                } else if (!model.isSelected) {
                                    SettingsPrimaryButton(
                                        text = "切替",
                                        palette = palette,
                                        modifier = Modifier.height(32.dp),
                                        onClick = {
                                            coroutineScope.launch {
                                                val switched = ModelManager.selectModel(context, model)
                                                availableModels = ModelManager.getAvailableModels(context)
                                                if (switched) {
                                                    onModelStatusChange("${ZenzNative.currentModelName} — 準備完了")
                                                    Toast.makeText(context, "${model.name} に切り替えました", Toast.LENGTH_SHORT).show()
                                                } else {
                                                    Toast.makeText(context, "モデルの切り替えに失敗しました", Toast.LENGTH_SHORT).show()
                                                }
                                            }
                                        }
                                    )
                                }
                                // 取得済みの任意モデルはキャッシュ削除できる（必須 Nano IQ4 は強制）。
                                val catalogSpec = ModelManager.BUILT_IN_MODELS.find { it.displayName == model.name }
                                if (catalogSpec != null && !catalogSpec.mandatory && model.downloaded) {
                                    IconButton(
                                        onClick = { deleteDownloadedModel(catalogSpec) },
                                        modifier = Modifier.size(32.dp)
                                    ) {
                                        Icon(
                                            imageVector = Icons.Outlined.Delete,
                                            contentDescription = "${model.name}を削除",
                                            tint = palette.textSecondary,
                                            modifier = Modifier.size(18.dp)
                                        )
                                    }
                                }
                                if (!model.isDefault) {
                                    IconButton(
                                        onClick = {
                                            coroutineScope.launch {
                                                val models = withContext(Dispatchers.IO) {
                                                    ModelManager.deleteModel(context, model)
                                                    ModelManager.getAvailableModels(context)
                                                }
                                                availableModels = models
                                                onModelStatusChange("${ZenzNative.currentModelName} — 準備完了")
                                            }
                                        },
                                        modifier = Modifier.size(32.dp)
                                    ) {
                                        Icon(
                                            imageVector = Icons.Outlined.Delete,
                                            contentDescription = "モデルを削除",
                                            tint = palette.textSecondary,
                                            modifier = Modifier.size(18.dp)
                                        )
                                    }
                                }
                            }
                        }
                        val activeProgress = modelDownloadProgress
                        if (activeProgress != null && downloadingModelName == model.name) {
                            Column(
                                modifier = Modifier.fillMaxWidth().padding(start = 12.dp, end = 12.dp, bottom = 10.dp),
                                verticalArrangement = Arrangement.spacedBy(6.dp)
                            ) {
                                LinearProgressIndicator(
                                    progress = { activeProgress.fraction },
                                    modifier = Modifier.fillMaxWidth(),
                                    color = palette.primaryAccent,
                                    trackColor = palette.surfaceElevated
                                )
                                Row(
                                    modifier = Modifier.fillMaxWidth(),
                                    horizontalArrangement = Arrangement.SpaceBetween,
                                    verticalAlignment = Alignment.CenterVertically
                                ) {
                                    Text(
                                        text = "${activeProgress.downloaded / (1024 * 1024)} / ${activeProgress.total / (1024 * 1024)} MB",
                                        color = palette.textSecondary,
                                        fontSize = 11.sp
                                    )
                                    TextButton(onClick = { cancelModelDownload() }) {
                                        Text("中断", fontSize = 12.sp)
                                    }
                                }
                            }
                        }
                        }
                    }
                }
                modelDownloadError?.let { message ->
                    SettingsNote(text = message, palette = palette)
                }
                SettingsSecondaryButton(
                    text = if (isImporting) "モデルをコピー中…" else "GGUFモデルを追加",
                    palette = palette,
                    modifier = Modifier.fillMaxWidth().height(42.dp),
                    enabled = !isImporting,
                    onClick = { filePickerLauncher.launch(arrayOf("*/*")) }
                )
            }
        }

        SettingsSection("単体推論テスト", palette) {
            Column(
                modifier = Modifier.padding(16.dp),
                verticalArrangement = Arrangement.spacedBy(10.dp)
            ) {
                Text(
                    text = "ZeroCon AIがモデル単体で正しく推論できるかを確認します。",
                    color = palette.textMuted,
                    fontSize = 12.sp,
                    lineHeight = 17.sp
                )
                SettingsSecondaryButton(
                    text = "単体推論を実行（ワタシ → ?）",
                    palette = palette,
                    modifier = Modifier.fillMaxWidth().height(40.dp),
                    onClick = {
                        coroutineScope.launch {
                            val (result, elapsed) = withContext(Dispatchers.IO) {
                                val t0 = System.currentTimeMillis()
                                val res = ZenzNative.convert("", "ワタシ", aiProfile)
                                res to (System.currentTimeMillis() - t0)
                            }
                            directTestResult = "「ワタシ」→「$result」 (${elapsed}ms)"
                        }
                    }
                )
                Text(
                    text = "結果: $directTestResult",
                    color = palette.primaryAccentSoft,
                    fontSize = 13.sp
                )
            }
        }

        SettingsSection("評価ベンチマーク", palette) {
            Column(
                modifier = Modifier.padding(16.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp)
            ) {
                Text(
                    text = "端末上で評価データセットを一括推論し、正解率と平均レイテンシを測定します。",
                    color = palette.textMuted,
                    fontSize = 12.sp,
                    lineHeight = 17.sp
                )
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(6.dp)
                ) {
                    Text(
                        text = "評価データセット",
                        color = palette.textPrimary,
                        fontSize = 13.sp,
                        fontWeight = FontWeight.Medium
                    )
                    SettingsBadge("最新", palette)
                }
                Text(
                    text = "${BenchmarkRunner.CONVERSION_DATASET_NAME} / " +
                        "${BenchmarkRunner.TYPO_DATASET_NAME} / " +
                        BenchmarkRunner.PREDICTIVE_DATASET_NAME,
                    color = palette.textSecondary,
                    fontSize = 12.sp,
                    lineHeight = 17.sp
                )
                Text("かな漢字変換の計測範囲", color = palette.textPrimary, fontSize = 13.sp)
                Column(Modifier.selectableGroup()) {
                    listOf(
                        ConversionBenchmarkScope.MODEL,
                        ConversionBenchmarkScope.CANDIDATES,
                        ConversionBenchmarkScope.QUICK,
                    ).forEach { scope ->
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            modifier = Modifier.fillMaxWidth().selectable(
                                selected = conversionBenchmarkScope == scope,
                                enabled = benchmarkProgress?.isRunning != true,
                                role = Role.RadioButton,
                                onClick = { conversionBenchmarkScope = scope },
                            ),
                        ) {
                            RadioButton(
                                selected = conversionBenchmarkScope == scope,
                                onClick = null,
                                enabled = benchmarkProgress?.isRunning != true,
                                modifier = Modifier.padding(10.dp),
                            )
                            Text(scope.label, color = palette.textPrimary, fontSize = 13.sp)
                        }
                    }
                }
                Text(
                    when (conversionBenchmarkScope) {
                        ConversionBenchmarkScope.MODEL -> "読みからモデルで直接生成"
                        ConversionBenchmarkScope.CANDIDATES -> "標準辞書の N-best 追加と候補の順位付けを含む"
                        ConversionBenchmarkScope.QUICK -> "共通候補生成を各問3回測定し、中央値の回の結果を表示（84問）"
                        ConversionBenchmarkScope.TYPO -> "タイポ補正と候補生成"
                    },
                    color = palette.textSecondary, fontSize = 12.sp,
                )
                SettingsPrimaryButton(
                    text = if (benchmarkProgress?.isRunning == true) {
                        "ベンチマーク実行中…"
                    } else {
                        "かな漢字変換ベンチマークを実行"
                    },
                    palette = palette,
                    modifier = Modifier.fillMaxWidth().height(44.dp),
                    enabled = benchmarkProgress?.isRunning != true,
                    onClick = {
                        coroutineScope.launch {
                            BenchmarkRunner.runBenchmark(context, conversionBenchmarkScope) { progress ->
                                benchmarkProgress = progress
                            }
                        }
                    }
                )
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(8.dp)
                ) {
                    SettingsSecondaryButton(
                        text = BenchmarkRunner.TYPO_DATASET_NAME,
                        palette = palette,
                        modifier = Modifier.weight(1f).height(38.dp),
                        enabled = benchmarkProgress?.isRunning != true,
                        onClick = {
                            coroutineScope.launch {
                                BenchmarkRunner.runTypoBenchmark(context) { progress ->
                                    benchmarkProgress = progress
                                }
                            }
                        }
                    )
                    SettingsSecondaryButton(
                        text = BenchmarkRunner.PREDICTIVE_DATASET_NAME,
                        palette = palette,
                        modifier = Modifier.weight(1f).height(38.dp),
                        enabled = benchmarkProgress?.isRunning != true,
                        onClick = {
                            coroutineScope.launch {
                                BenchmarkRunner.runPredictiveBenchmark(context) { progress ->
                                    benchmarkProgress = progress
                                }
                            }
                        }
                    )
                }
                benchmarkProgress?.let { progress ->
                    val fraction = if (progress.total > 0) {
                        progress.current.toFloat() / progress.total
                    } else {
                        0f
                    }
                    val accuracy = if (progress.current > 0) {
                        progress.perfectCount.toFloat() / progress.current * 100f
                    } else {
                        0f
                    }
                    SettingsDivider(palette)
                    if (progress.kind != BenchmarkKind.PREDICTIVE) {
                        Text(progress.conversionScope.label, color = palette.textPrimary, fontSize = 13.sp)
                    }
                    LinearProgressIndicator(
                        progress = { fraction },
                        modifier = Modifier.fillMaxWidth().height(8.dp),
                        color = if (progress.isFinished) palette.readyEmerald else palette.primaryAccent,
                        trackColor = palette.surfaceElevated
                    )
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween
                    ) {
                        Text(
                            text = "進捗: ${progress.current} / ${progress.total} 問（${(fraction * 100).toInt()}%）",
                            color = palette.textPrimary,
                            fontSize = 12.sp
                        )
                        Text(
                            text = "平均: ${String.format("%.1f", progress.avgLatencyMs)} ms/問",
                            color = palette.warningAmber,
                            fontSize = 12.sp,
                            fontWeight = FontWeight.SemiBold
                        )
                    }
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween
                    ) {
                        Text(
                            text = "${if (progress.kind == BenchmarkKind.TYPO) "全体成功率" else "正解率"}: ${String.format("%.1f", accuracy)}%（${progress.perfectCount}/${progress.current}）",
                            color = palette.readyEmerald,
                            fontSize = 13.sp,
                            fontWeight = FontWeight.SemiBold
                        )
                        when (progress.kind) {
                            BenchmarkKind.CONVERSION -> Text(
                                text = "同音異義: ${if (progress.homophoneTotal > 0) String.format("%.1f", progress.homophonePerfect.toFloat() / progress.homophoneTotal * 100f) else "0.0"}%",
                                color = palette.primaryAccentSoft,
                                fontSize = 13.sp,
                                fontWeight = FontWeight.SemiBold
                            )
                            BenchmarkKind.TYPO -> Text(
                                text = "誤補正: ${progress.falsePositiveCount}件",
                                color = if (progress.falsePositiveCount > 0) palette.danger else palette.readyEmerald,
                                fontSize = 13.sp,
                                fontWeight = FontWeight.SemiBold
                            )
                            BenchmarkKind.PREDICTIVE -> Unit
                        }
                    }
                    if (progress.kind == BenchmarkKind.TYPO) {
                        val typoRate = if (progress.typoTotal > 0) {
                            progress.typoCorrect.toFloat() / progress.typoTotal * 100f
                        } else {
                            0f
                        }
                        val cleanRate = if (progress.homophoneTotal > 0) {
                            progress.homophonePerfect.toFloat() / progress.homophoneTotal * 100f
                        } else {
                            0f
                        }
                        Row(
                            modifier = Modifier.fillMaxWidth(),
                            horizontalArrangement = Arrangement.SpaceBetween
                        ) {
                            Text(
                                text = "タイポ補正: ${String.format("%.1f", typoRate)}%（${progress.typoCorrect}/${progress.typoTotal}）",
                                color = palette.textSecondary,
                                fontSize = 12.sp
                            )
                            Text(
                                text = "正常保持: ${String.format("%.1f", cleanRate)}%（${progress.homophonePerfect}/${progress.homophoneTotal}）",
                                color = palette.textSecondary,
                                fontSize = 12.sp
                            )
                        }
                    }
                    if (progress.isFinished && progress.p95Ms > 0.0) {
                        Text(
                            text = "p50: ${String.format("%.1f", progress.p50Ms)} ms / " +
                                "p95: ${String.format("%.1f", progress.p95Ms)} ms / " +
                                "p99: ${String.format("%.1f", progress.p99Ms)} ms",
                            color = palette.textSecondary,
                            fontSize = 12.sp
                        )
                    }
                    if (progress.wallTimeMs > 0.0) {
                        Text(
                            text = "実行時間 ${String.format("%.2f", progress.wallTimeMs / 1000.0)} 秒",
                            color = palette.textSecondary,
                            fontSize = 12.sp
                        )
                    }
                    progress.avgNBestMs?.let { average ->
                        Text("N-best 追加 平均 ${String.format("%.1f", average)} ms/問",
                            color = palette.textSecondary, fontSize = 12.sp)
                    }
                    SettingsInnerCard(palette) {
                        Text(
                            text = progress.lastItemDetail,
                            color = palette.textSecondary,
                            fontSize = 11.sp,
                            modifier = Modifier.padding(8.dp)
                        )
                    }
                }
            }
        }
    }

    @Composable
    fun AppearanceTabContent() {
        AppearanceSettingsTab(
            appThemeMode = appThemeMode,
            onAppThemeModeChange = { mode ->
                appThemeMode = mode
                imePrefs.edit()
                    .putString(ZeroConvertInputMethodService.KEY_APP_THEME_MODE, mode)
                    .apply()
            },
            keyboardThemeId = keyboardThemeId,
            onKeyboardThemeIdChange = { id ->
                keyboardThemeId = id
                imePrefs.edit()
                    .putString(ZeroConvertInputMethodService.KEY_KEYBOARD_THEME_ID, id)
                    .apply()
            },
            appPalette = palette,
            customThemes = customThemes,
            customThemeRevision = customThemeRevision,
            onCreateNewTheme = { baseSpec ->
                val repo = CustomThemeRepository.forContext(context)
                val sanitizedBase = if (
                    baseSpec.background.kind == com.zeroconvert.ime.theme.BackgroundKind.IMAGE &&
                    !baseSpec.isBuiltIn
                ) {
                    baseSpec.copy(
                        background = baseSpec.background.copy(
                            kind = com.zeroconvert.ime.theme.BackgroundKind.SOLID,
                            imageFileName = null
                        )
                    )
                } else {
                    baseSpec
                }
                editorTarget = sanitizedBase.copy(
                    id = repo.generateCustomThemeId(),
                    name = "${sanitizedBase.name} カスタム",
                    category = com.zeroconvert.ime.theme.ThemeCategory.CUSTOM,
                    isBuiltIn = false
                ) to true
            },
            onEditCustomTheme = { spec ->
                editorTarget = spec to false
            },
            onDuplicateTheme = { spec ->
                mainScope.launch {
                    val repo = CustomThemeRepository.forContext(context)
                    val copied = withContext(Dispatchers.IO) {
                        repo.duplicateTheme(spec, "${spec.name} コピー")
                    }
                    ThemeBackgroundCache.clear()
                    customThemeRevision = repo.bumpRevision(imePrefs)
                    keyboardThemeId = copied.id
                    imePrefs.edit()
                        .putString(ZeroConvertInputMethodService.KEY_KEYBOARD_THEME_ID, copied.id)
                        .apply()
                }
            },
            onDeleteCustomTheme = { themeId ->
                mainScope.launch {
                    val repo = CustomThemeRepository.forContext(context)
                    withContext(Dispatchers.IO) {
                        repo.deleteTheme(themeId)
                    }
                    ThemeBackgroundCache.clear()
                    customThemeRevision = repo.bumpRevision(imePrefs)
                    if (keyboardThemeId == themeId) {
                        keyboardThemeId = ZERO_CON_THEME_SYSTEM
                        imePrefs.edit()
                            .putString(ZeroConvertInputMethodService.KEY_KEYBOARD_THEME_ID, ZERO_CON_THEME_SYSTEM)
                            .apply()
                    }
                }
            },
            japaneseLayout = japaneseLayout,
            onJapaneseLayoutChange = { layout ->
                japaneseLayout = layout
                imePrefs.edit()
                    .putString(ZeroConvertInputMethodService.KEY_JAPANESE_LAYOUT, layout)
                    .apply()
            },
            flickLayoutProfile = flickLayoutProfile,
            onFlickLayoutProfileChange = { profile ->
                flickLayoutProfile = profile
                imePrefs.edit()
                    .putString(ZeroConvertInputMethodService.KEY_LAYOUT_PROFILE_FLICK, profile.id)
                    .apply()
            },
            qwertyLayoutProfile = qwertyLayoutProfile,
            onQwertyLayoutProfileChange = { profile ->
                qwertyLayoutProfile = profile
                imePrefs.edit()
                    .putString(ZeroConvertInputMethodService.KEY_LAYOUT_PROFILE_QWERTY, profile.id)
                    .apply()
            },
            isFlickOnly = isFlickOnly,
            isQwertyNumberRow = isQwertyNumberRow,
            onQwertyNumberRowChange = { checked ->
                isQwertyNumberRow = checked
                imePrefs.edit()
                    .putBoolean(ZeroConvertInputMethodService.KEY_QWERTY_NUMBER_ROW, checked)
                    .apply()
            },
            keyboardKeyHeight = keyboardKeyHeight,
            onKeyboardKeyHeightChange = { height ->
                keyboardKeyHeight = height
                imePrefs.edit()
                    .putInt(ZeroConvertInputMethodService.KEY_KEY_HEIGHT_DP, height)
                    .apply()
            },
            keyboardBottomPaddingDp = keyboardBottomPaddingDp,
            onKeyboardBottomPaddingChange = { padding ->
                keyboardBottomPaddingDp = padding
                imePrefs.edit()
                    .putInt(ZeroConvertInputMethodService.KEY_KEYBOARD_BOTTOM_PADDING_DP, padding)
                    .apply()
            },
            oneHandedMode = oneHandedMode,
            onOneHandedModeChange = { mode -> saveOneHandedMode(mode) },
            oneHandedWidthPercent = oneHandedWidthPercent,
            onOneHandedWidthPercentChange = { percent -> saveOneHandedWidthPercent(percent) },
            splitDuplicateKeys = splitDuplicateKeys,
            onSplitDuplicateKeysChange = { checked ->
                splitDuplicateKeys = checked
                imePrefs.edit()
                    .putBoolean(ZeroConvertInputMethodService.KEY_SPLIT_DUPLICATE_KEYS, checked)
                    .apply()
            },
            splitGapPercent = splitGapPercent,
            onSplitGapPercentChange = { splitGapPercent = it },
            onSplitGapPercentCommit = {
                imePrefs.edit()
                    .putInt(ZeroConvertInputMethodService.KEY_SPLIT_GAP_PERCENT, splitGapPercent)
                    .apply()
            },
            isKeyPreviewEnabled = isKeyPreviewEnabled,
            onKeyPreviewEnabledChange = { checked ->
                isKeyPreviewEnabled = checked
                imePrefs.edit()
                    .putBoolean(ZeroConvertInputMethodService.KEY_KEY_PREVIEW_ENABLED, checked)
                    .apply()
            },
            isKeyBordersEnabled = isKeyBordersEnabled,
            onKeyBordersEnabledChange = { checked ->
                isKeyBordersEnabled = checked
                imePrefs.edit()
                    .putBoolean(ZeroConvertInputMethodService.KEY_KEY_BORDERS_ENABLED, checked)
                    .apply()
            },
            isDynamicTouchAssistEnabled = isDynamicTouchAssistEnabled,
            flickSensitivityDp = flickSensitivityDp,
            topBarConfig = topBarConfig,
            onTopBarConfigChange = { updated ->
                val sanitized = updated.sanitize()
                topBarConfig = sanitized
                imePrefs.edit()
                    .putString(ZeroConvertInputMethodService.KEY_TOP_BAR_CONFIG, sanitized.serialize())
                    .apply()
            }
        )
    }

    @Composable
    fun AboutTabContent() {
        SettingsSection("ZeroCon Keyboard", palette) {
            Column(
                modifier = Modifier.padding(16.dp),
                verticalArrangement = Arrangement.spacedBy(10.dp)
            ) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(12.dp)
                ) {
                    ZeroConLogo(size = 44.dp)
                    Column {
                        Text(
                            text = "ZeroCon Keyboard",
                            color = palette.textPrimary,
                            fontSize = 16.sp,
                            fontWeight = FontWeight.SemiBold
                        )
                        Text(
                            text = "バージョン ${BuildConfig.VERSION_NAME}",
                            color = palette.textMuted,
                            fontSize = 12.sp
                        )
                    }
                }
                Text(
                    text = "ZeroCon Model Nano v4.5 によるかな漢字変換と、メインモデル統合のタイポ補正を搭載しています。",
                    color = palette.textMuted,
                    fontSize = 12.sp,
                    lineHeight = 17.sp
                )
            }
            SettingsDivider(palette)
            SettingsRow(
                title = "変換モデル",
                description = "かな漢字変換・タイポ補正・先読みで共用します。",
                palette = palette
            ) {
                Text(
                    text = ZenzNative.currentModelName,
                    color = palette.textSecondary,
                    fontSize = 12.sp,
                    textAlign = TextAlign.End,
                    maxLines = 2
                )
            }
            SettingsDivider(palette)
            SettingsRow(
                title = "推論",
                description = "入力文は端末内で処理されます。",
                palette = palette
            ) {
                Text(
                    text = "オンデバイス",
                    color = palette.textSecondary,
                    fontSize = 12.sp
                )
            }
        }

        SettingsSection("アップデート", palette) {
            val res = updateCheckResult
            val statusText = when {
                updateError != null -> updateError!!
                needsInstallPermission -> "APK の検証が完了しました。「不明なアプリのインストール」を許可するとインストールを開始します。"
                updateChecking -> "新しいバージョンを確認しています…"
                updateDownloading -> {
                    val p = updateProgress
                    when (p?.stage) {
                        UpdateDownloadStage.VERIFYING -> "SHA-256 を検証しています…"
                        UpdateDownloadStage.LAUNCHING -> "インストーラーを起動しています…"
                        else -> {
                            val dlMb = (p?.downloadedBytes ?: 0L) / (1024.0 * 1024.0)
                            val totalBytes = p?.totalBytes
                            val speedSuffix = p?.bytesPerSec?.takeIf { it > 0L }?.let { bps ->
                                if (bps >= 1024L * 1024L) {
                                    " ・ %.1f MB/s".format(bps / (1024.0 * 1024.0))
                                } else {
                                    " ・ %d KB/s".format(bps / 1024L)
                                }
                            }.orEmpty()
                            if (totalBytes != null && totalBytes > 0L) {
                                val totalMb = totalBytes / (1024.0 * 1024.0)
                                val pct = p.percent ?: 0
                                "ダウンロード中 %.1f MB / %.1f MB (%d%%)%s".format(dlMb, totalMb, pct, speedSuffix)
                            } else {
                                "ダウンロード中 %.1f MB%s".format(dlMb, speedSuffix)
                            }
                        }
                    }
                }
                res == null -> "起動時に GitHub Releases から新しいバージョンを確認します。"
                res.updateAvailable -> "新しいバージョン v${res.latestVersion} を利用できます。"
                else -> "最新版（v${res.currentVersion}）を利用中です。"
            }
            Column(
                modifier = Modifier.padding(16.dp),
                verticalArrangement = Arrangement.spacedBy(10.dp)
            ) {
                Text(
                    text = statusText,
                    color = if (updateError != null) androidx.compose.ui.graphics.Color(0xFFDC2626) else palette.textSecondary,
                    fontSize = 12.sp,
                    lineHeight = 18.sp
                )
                if (updateDownloading) {
                    val pct = updateProgress?.percent
                    if (pct != null) {
                        LinearProgressIndicator(
                            progress = { pct.coerceIn(0, 100) / 100f },
                            modifier = Modifier.fillMaxWidth(),
                            color = palette.primaryAccent,
                            trackColor = palette.surfaceElevated
                        )
                    } else {
                        LinearProgressIndicator(
                            modifier = Modifier.fillMaxWidth(),
                            color = palette.primaryAccent,
                            trackColor = palette.surfaceElevated
                        )
                    }
                }
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(8.dp)
                ) {
                    SettingsSecondaryButton(
                        text = if (updateChecking) "確認中…" else "更新を確認",
                        palette = palette,
                        enabled = !updateChecking && !updateDownloading,
                        onClick = { triggerUpdateCheck(allowNotification = false) }
                    )
                    if (needsInstallPermission) {
                        SettingsPrimaryButton(
                            text = "インストール許可を開く",
                            palette = palette,
                            onClick = {
                                context.startActivity(
                                    AppUpdateManager.createUnknownSourcesSettingsIntent(context)
                                )
                            }
                        )
                    } else if (res?.updateAvailable == true && res.apkAsset != null) {
                        SettingsPrimaryButton(
                            text = if (updateDownloading) "更新中…" else "今すぐ更新",
                            palette = palette,
                            enabled = !updateChecking && !updateDownloading,
                            onClick = { triggerUpdateDownloadAndInstall() }
                        )
                    }
                }
                if (res?.releaseUrl?.isNotBlank() == true) {
                    TextButton(
                        onClick = {
                            runCatching {
                                context.startActivity(
                                    Intent(Intent.ACTION_VIEW, android.net.Uri.parse(res.releaseUrl))
                                        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                                )
                            }
                        },
                        contentPadding = PaddingValues(horizontal = 4.dp, vertical = 0.dp)
                    ) {
                        Text("GitHub リリースページを開く", fontSize = 12.sp)
                    }
                }
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU && !notificationPermissionGranted) {
                    SettingsDivider(palette)
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.SpaceBetween
                    ) {
                        Text(
                            text = "新しい版を OS 通知で受け取るには通知の許可が必要です。",
                            color = palette.textMuted,
                            fontSize = 11.sp,
                            modifier = Modifier.weight(1f).padding(end = 8.dp)
                        )
                        TextButton(
                            onClick = {
                                notificationPermissionLauncher.launch(Manifest.permission.POST_NOTIFICATIONS)
                            }
                        ) {
                            Text("通知を許可", fontSize = 12.sp)
                        }
                    }
                }
            }
        }

        // The list is shared with the Windows settings app: licenses/third-party.json.
        val licenseContext = LocalContext.current
        val licenseEntries = remember { LicenseNotices.entries(licenseContext) }
        SettingsSection("オープンソースライセンス", palette) {
            licenseEntries.forEachIndexed { index, entry ->
                if (index > 0) SettingsDivider(palette)
                LicenseRow(
                    title = entry.title,
                    license = listOf(entry.license, entry.description)
                        .filter { it.isNotBlank() }
                        .joinToString(" — "),
                    palette = palette
                )
            }
        }
        SettingsSection("利用規約", palette) {
            SettingsRow(
                title = "利用規約",
                description = "個人・非商業利用に限り無償提供。商用組み込み・再配布は許諾しません。",
                palette = palette
            ) {
                TextButton(onClick = { showTermsViewer = true }) { Text("表示する") }
            }
        }
        val fullTexts = remember { LicenseNotices.fullTexts(licenseContext) }
        SettingsSection("ライセンス全文", palette) {
            fullTexts.forEachIndexed { index, item ->
                if (index > 0) SettingsDivider(palette)
                SettingsRow(
                    title = item.title,
                    description = item.asset,
                    palette = palette
                ) {
                    TextButton(onClick = { selectedLicense = item }) { Text("表示する") }
                }
            }
        }
    }

    val colorScheme = remember(palette) { palette.toColorScheme() }
    val typography = remember { zeroConTypography() }
    MaterialTheme(
        colorScheme = colorScheme,
        typography = typography
    ) {
        val activeEditor = editorTarget
        if (activeEditor != null) {
            val (initialSpec, isNewTheme) = activeEditor
            ThemeEditorScreen(
                initialSpec = initialSpec,
                isNewTheme = isNewTheme,
                appPalette = palette,
                initialLayoutName = japaneseLayout,
                keyboardKeyHeight = keyboardKeyHeight,
                isQwertyNumberRow = isQwertyNumberRow,
                isFlickOnly = isFlickOnly,
                isKeyBordersEnabled = isKeyBordersEnabled,
                onCancel = { editorTarget = null },
                onSave = { savedSpec, sourceBytes, renderedBytes, clearImages ->
                    mainScope.launch {
                        val repo = CustomThemeRepository.forContext(context)
                        val persisted = withContext(Dispatchers.IO) {
                            repo.saveTheme(
                                spec = savedSpec,
                                sourceImageBytes = sourceBytes,
                                renderedImageBytes = renderedBytes,
                                clearImages = clearImages
                            )
                        }
                        ThemeBackgroundCache.clear()
                        customThemeRevision = repo.bumpRevision(imePrefs)
                        keyboardThemeId = persisted.id
                        imePrefs.edit()
                            .putString(ZeroConvertInputMethodService.KEY_KEYBOARD_THEME_ID, persisted.id)
                            .apply()
                        editorTarget = null
                    }
                },
                onDelete = if (!isNewTheme) {
                    { deleteId ->
                        mainScope.launch {
                            val repo = CustomThemeRepository.forContext(context)
                            withContext(Dispatchers.IO) {
                                repo.deleteTheme(deleteId)
                            }
                            ThemeBackgroundCache.clear()
                            customThemeRevision = repo.bumpRevision(imePrefs)
                            if (keyboardThemeId == deleteId) {
                                keyboardThemeId = ZERO_CON_THEME_SYSTEM
                                imePrefs.edit()
                                    .putString(
                                        ZeroConvertInputMethodService.KEY_KEYBOARD_THEME_ID,
                                        ZERO_CON_THEME_SYSTEM
                                    )
                                    .apply()
                            }
                            editorTarget = null
                        }
                    }
                } else {
                    null
                }
            )
        } else if (!setupReady) {
            // 「後で」を選んだ場合もここに留まる。使えるのはダウンロードボタンだけ。
            SetupRequiredContent(
                palette = palette,
                mandatoryModelReady = mandatoryModelReady,
                dictionaryReady = dictionaryReady,
                englishDictionaryReady = englishDictionaryReady,
                modelProgress = mandatoryModelProgress,
                dictionaryProgress = dictionaryProgress,
                englishProgress = englishDictionaryProgress,
                modelError = mandatoryModelError,
                dictionaryError = dictionaryError,
                englishError = englishDictionaryError,
                downloading = setupDownloadJob?.isActive == true,
                onDownload = { startSetupDownload() }
            )
        } else {
        Column(
            modifier = Modifier
                .fillMaxSize()
                .background(palette.canvas)
        ) {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(start = 20.dp, end = 20.dp, top = 12.dp, bottom = 6.dp)
            ) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(12.dp)
                ) {
                    ZeroConLogo(size = 36.dp)
                    Column(modifier = Modifier.weight(1f)) {
                        Text(
                            text = "ZeroCon Keyboard",
                            color = palette.textPrimary,
                            fontSize = 18.sp,
                            fontWeight = FontWeight.Bold,
                            letterSpacing = (-0.3).sp
                        )
                        Text(
                            text = "ZeroCon AI 搭載 — オンデバイス日本語入力",
                            color = palette.textSecondary,
                            fontSize = 11.sp,
                            lineHeight = 14.sp
                        )
                    }
                }
            }
            SettingsLoadingBar(
                loading = modelStatus.contains("ロード中"),
                status = modelStatus,
                palette = palette
            )

            if (keyboardSelected) {
                val initialTabPage = remember { selectedTabIndex.coerceIn(SettingsTabs.indices) }
                val pagerState = rememberPagerState(
                    initialPage = initialTabPage,
                    pageCount = { SettingsTabs.size }
                )
                LaunchedEffect(pagerState) {
                    snapshotFlow { pagerState.settledPage }
                        .distinctUntilChanged()
                        .collect { page ->
                            selectedTabIndex = page
                        }
                }
                LaunchedEffect(requestedTabId) {
                    val tabId = requestedTabId ?: return@LaunchedEffect
                    val idx = SettingsTabs.indexOfFirst { it.id == tabId }
                    if (idx >= 0) {
                        selectedTabIndex = idx
                        pagerState.scrollToPage(idx)
                    }
                    onRequestedTabConsumed()
                }
                SettingsSyncedTabBar(
                    pagerState = pagerState,
                    palette = palette,
                    badgedTabIds = if (updateCheckResult?.updateAvailable == true) setOf("about") else emptySet()
                )
                HorizontalPager(
                    state = pagerState,
                    modifier = Modifier
                        .weight(1f)
                        .fillMaxWidth(),
                    verticalAlignment = Alignment.Top,
                    flingBehavior = PagerDefaults.flingBehavior(
                        state = pagerState,
                        pagerSnapDistance = PagerSnapDistance.atMost(1),
                        snapAnimationSpec = spring(stiffness = Spring.StiffnessMedium),
                        snapPositionalThreshold = 0.25f
                    ),
                    beyondBoundsPageCount = 1,
                    key = { page -> SettingsTabs[page].id }
                ) { page ->
                    val pageScrollState = rememberScrollState()
                    Column(
                        modifier = Modifier
                            .fillMaxSize()
                            .verticalScroll(pageScrollState)
                            .padding(horizontal = 20.dp, vertical = 14.dp),
                        verticalArrangement = Arrangement.spacedBy(16.dp)
                    ) {
                        when (SettingsTabs[page].id) {
                            "input" -> InputTabContent()
                            "appearance" -> AppearanceTabContent()
                            "conversion" -> ConversionTabContent()
                            "data" -> DataTabContent()
                            "translation" -> TranslationTabContent()
                            "benchmark" -> BenchmarkTabContent()
                            "about" -> AboutTabContent()
                        }
                        Spacer(modifier = Modifier.height(16.dp))
                    }
                }
            } else {
                Column(
                    modifier = Modifier
                        .weight(1f)
                        .verticalScroll(scrollState)
                        .padding(horizontal = 20.dp, vertical = 16.dp),
                    verticalArrangement = Arrangement.spacedBy(20.dp)
                ) {
                    SetupSectionContent()
                    Spacer(modifier = Modifier.height(20.dp))
                }
            }
        }

        if (showScreenshotPermissionRationale) {
            AlertDialog(
                onDismissRequest = { showScreenshotPermissionRationale = false },
                title = { Text("写真へのアクセスを許可") },
                text = {
                    Text(
                        "スクリーンショットをキーボードのクリップボード履歴へ自動保存するため、写真と動画へのアクセスが必要です。保存対象はスクリーンショットだけです。"
                    )
                },
                confirmButton = {
                    TextButton(onClick = {
                        showScreenshotPermissionRationale = false
                        screenshotPermissionLauncher.launch(screenshotPermission)
                    }) { Text("許可する") }
                },
                dismissButton = {
                    TextButton(onClick = { showScreenshotPermissionRationale = false }) { Text("後で") }
                }
            )
        }

        if (showTermsDialog) {
            UseTermsDialog(
                palette = palette,
                text = termsText,
                onAgree = {
                    imePrefs.edit()
                        .putBoolean(ZeroConvertInputMethodService.KEY_TERMS_ACCEPTED, true)
                        .apply()
                    showTermsDialog = false
                }
            )
        }

        if (showTermsViewer) {
            UseTermsDialog(
                palette = palette,
                text = termsText,
                onAgree = { showTermsViewer = false },
                onDismiss = { showTermsViewer = false }
            )
        }

        if (selectedLicense != null) {
            UseTermsDialog(
                palette = palette,
                title = selectedLicense?.title ?: "ライセンス全文",
                text = licenseText,
                onAgree = { selectedLicense = null },
                onDismiss = { selectedLicense = null }
            )
        }

        if (showTranslationDownloadDialog) {
            AlertDialog(
                onDismissRequest = { showTranslationDownloadDialog = false },
                title = { Text("翻訳モデルをダウンロード") },
                text = {
                    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        Text(
                            text = "PLaMo 3 Translate 0.8B Q4_K_M（約547MB）をHugging Faceからダウンロードします。",
                            fontSize = 13.sp
                        )
                        Text(
                            text = "モバイル回線では通信量に注意してください。モデルはPLaMo Community Licenseで提供されます。読み込み中は数百MBのメモリを使用します。",
                            fontSize = 12.sp
                        )
                        TextButton(onClick = {
                            uriHandler.openUri(TranslationModelManager.LICENSE_URL)
                        }) {
                            Text("PLaMo Community License を開く", fontSize = 12.sp)
                        }
                    }
                },
                confirmButton = {
                    TextButton(onClick = {
                        showTranslationDownloadDialog = false
                        startTranslationDownload()
                    }) {
                        Text("同意してダウンロード")
                    }
                },
                dismissButton = {
                    TextButton(onClick = { showTranslationDownloadDialog = false }) {
                        Text("キャンセル")
                    }
                }
            )
        }

        if (showSetupDialog) {
            SetupConfirmDialog(
                palette = palette,
                mandatoryModelReady = mandatoryModelReady,
                dictionaryReady = dictionaryReady,
                englishDictionaryReady = englishDictionaryReady,
                onDownload = {
                    showSetupDialog = false
                    startSetupDownload()
                },
                onLater = { showSetupDialog = false }
            )
        }
        }
    }
}


@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun SettingsSyncedTabBar(
    pagerState: PagerState,
    palette: ZeroConPalette,
    badgedTabIds: Set<String> = emptySet()
) {
    val scope = rememberCoroutineScope()
    var pendingTabTarget by remember { mutableStateOf<Int?>(null) }
    val activeTabIndex by remember(pagerState) {
        derivedStateOf {
            (pendingTabTarget ?: pagerState.currentPage).coerceIn(SettingsTabs.indices)
        }
    }
    SettingsTabBar(
        tabs = SettingsTabs,
        currentIndex = activeTabIndex,
        palette = palette,
        badgedTabIds = badgedTabIds,
        onSelected = { index ->
            val target = index.coerceIn(SettingsTabs.indices)
            if (target != activeTabIndex) {
                pendingTabTarget = target
                scope.launch {
                    try {
                        pagerState.animateScrollToPage(
                            page = target,
                            animationSpec = tween(
                                durationMillis = settingsTabTransitionDurationMillis(
                                    fromPage = pagerState.currentPage,
                                    toPage = target
                                ),
                                easing = FastOutSlowInEasing
                            )
                        )
                    } finally {
                        if (pendingTabTarget == target) {
                            pendingTabTarget = null
                        }
                    }
                }
            }
        }
    )
}

@Composable
internal fun SplitKeyboardGapSetting(
    gapPercent: Int,
    duplicateMiddleKeys: Boolean,
    keyHeight: Dp,
    showNumberRow: Boolean,
    keyBordersEnabled: Boolean,
    palette: ZeroConPalette,
    keyboardTheme: KeyboardThemeSpec = KeyboardThemeCatalog.defaultDark,
    backgroundImage: ImageBitmap? = null,
    onValueChange: (Int) -> Unit,
    onValueChangeFinished: () -> Unit
) {
    val kbPalette = remember(keyboardTheme) { keyboardTheme.toZeroConPalette() }
    val title = stringResource(R.string.split_keyboard_gap)
    val previewLabel = stringResource(R.string.split_keyboard_preview)
    Column(Modifier.padding(16.dp)) {
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
            Text(title, color = palette.textPrimary, fontSize = 14.sp, fontWeight = FontWeight.Medium)
            Text(stringResource(R.string.split_keyboard_gap_percent, gapPercent), color = palette.primaryAccentSoft, fontSize = 13.sp)
        }
        Slider(
            value = gapPercent.toFloat(),
            onValueChange = { onValueChange(it.roundToInt()) },
            onValueChangeFinished = onValueChangeFinished,
            modifier = Modifier.semantics { contentDescription = title },
            valueRange = QwertySplitLayout.MIN_GAP_PERCENT.toFloat()..QwertySplitLayout.MAX_GAP_PERCENT.toFloat(),
            steps = QwertySplitLayout.MAX_GAP_PERCENT - QwertySplitLayout.MIN_GAP_PERCENT - 1,
            colors = SliderDefaults.colors(
                thumbColor = palette.primaryAccent,
                activeTrackColor = palette.primaryAccent,
                inactiveTrackColor = palette.surfaceElevated
            )
        )
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
            Text(stringResource(R.string.split_keyboard_toward_center), color = palette.textSecondary, fontSize = 12.sp)
            Text(stringResource(R.string.split_keyboard_toward_edges), color = palette.textSecondary, fontSize = 12.sp)
        }
        Text(previewLabel, Modifier.padding(top = 12.dp, bottom = 4.dp), color = palette.textSecondary, fontSize = 12.sp)
        val keyboardWidth = maxOf(LocalConfiguration.current.screenWidthDp.toFloat(), QwertySplitLayout.MIN_WIDTH_DP).dp
        val keyboardHeight = keyboardContentHeight(keyHeight, if (showNumberRow) 5 else 4)
        Layout(
            modifier = Modifier.fillMaxWidth().clip(RoundedCornerShape(8.dp))
                .keyboardThemeBackground(keyboardTheme.background, backgroundImage)
                .clearAndSetSemantics { contentDescription = previewLabel },
            content = {
                CompositionLocalProvider(
                    LocalZeroConPalette provides kbPalette,
                    LocalKeyboardTheme provides keyboardTheme,
                    LocalKeyboardKeyHeight provides keyHeight,
                    LocalKeyBordersEnabled provides keyBordersEnabled,
                    LocalKeyPreviewEnabled provides false
                ) {
                    JapaneseQwertyLayout(
                        isShifted = false,
                        keyBgColor = kbPalette.keyNormal,
                        actionKeyBg = kbPalette.keyModifier,
                        textColor = kbPalette.textPrimary,
                        palette = kbPalette,
                        onKeyPress = {},
                        onShiftToggle = {},
                        onDelete = {},
                        onSpace = {},
                        onEnter = {},
                        onSwitchMode = {},
                        onOpenEmoji = {},
                        onCursorLeft = {},
                        onCursorRight = {},
                        showNumberRow = showNumberRow,
                        splitGap = QwertySplitLayout.gapDp(keyboardWidth.value, gapPercent).dp,
                        duplicateMiddleKeys = duplicateMiddleKeys
                    )
                }
            }
        ) { measurables, constraints ->
            val widthPx = keyboardWidth.roundToPx()
            val heightPx = keyboardHeight.roundToPx()
            val scale = (constraints.maxWidth.toFloat() / widthPx).coerceAtMost(1f)
            val keyboard = measurables.single().measure(Constraints.fixed(widthPx, heightPx))
            val previewWidth = (widthPx * scale).roundToInt()
            layout(constraints.maxWidth, (heightPx * scale).roundToInt()) {
                keyboard.placeRelativeWithLayer((constraints.maxWidth - previewWidth) / 2, 0) {
                    scaleX = scale
                    scaleY = scale
                    transformOrigin = TransformOrigin(0f, 0f)
                }
            }
        }
    }
}

/** 初回起動で必要なデータ（変換モデル・日本語辞書・英語辞書）の一覧。 */
private data class SetupRequirement(
    val label: String,
    val detail: String,
    val ready: Boolean,
    val progress: Float?,
    val error: String?
)

private fun setupRequirements(
    mandatoryModelReady: Boolean,
    dictionaryReady: Boolean,
    englishDictionaryReady: Boolean,
    modelProgress: ConversionModelDownloadManager.Progress?,
    dictionaryProgress: DictionaryDownloadManager.Progress?,
    englishProgress: EnglishDictionaryManager.Progress?,
    modelError: String?,
    dictionaryError: String?,
    englishError: String?
): List<SetupRequirement> = listOf(
    SetupRequirement(
        label = "変換モデル（ZeroCon Model Nano v4.5）",
        detail = "約15.6MB · 文脈に応じた漢字選択に使います",
        ready = mandatoryModelReady,
        progress = modelProgress?.fraction,
        error = modelError
    ),
    SetupRequirement(
        label = "日本語辞書",
        detail = "約22.3MB · azooKey標準辞書と固有名詞などの追加辞書",
        ready = dictionaryReady,
        progress = dictionaryProgress?.fraction,
        error = dictionaryError
    ),
    SetupRequirement(
        label = "英語辞書",
        detail = "約1.4MB · 英字入力の単語補完に使います",
        ready = englishDictionaryReady,
        progress = englishProgress?.fraction,
        error = englishError
    )
)

/**
 * 未取得データがある間の全画面表示。確認ダイアログで「後で」を選ぶと
 * この画面だけが残り、使えるのはダウンロードボタンだけになる。
 */
@Composable
private fun SetupRequiredContent(
    palette: ZeroConPalette,
    mandatoryModelReady: Boolean,
    dictionaryReady: Boolean,
    englishDictionaryReady: Boolean,
    modelProgress: ConversionModelDownloadManager.Progress?,
    dictionaryProgress: DictionaryDownloadManager.Progress?,
    englishProgress: EnglishDictionaryManager.Progress?,
    modelError: String?,
    dictionaryError: String?,
    englishError: String?,
    downloading: Boolean,
    onDownload: () -> Unit
) {
    val requirements = setupRequirements(
        mandatoryModelReady, dictionaryReady, englishDictionaryReady,
        modelProgress, dictionaryProgress, englishProgress,
        modelError, dictionaryError, englishError
    )
    Column(
        modifier = Modifier
            .fillMaxSize()
            .background(palette.canvas)
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 20.dp, vertical = 28.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp)
    ) {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(12.dp)
        ) {
            ZeroConLogo(size = 44.dp)
            Column {
                Text("必要データの準備", color = palette.textPrimary, fontSize = 20.sp, fontWeight = FontWeight.Bold)
                Text(
                    "ダウンロードが終わるまで設定と入力は使えません。",
                    color = palette.textSecondary,
                    fontSize = 12.sp,
                    lineHeight = 16.sp
                )
            }
        }
        SettingsSection("ダウンロードするデータ", palette) {
            requirements.forEachIndexed { index, requirement ->
                if (index > 0) SettingsDivider(palette)
                Column(
                    modifier = Modifier.fillMaxWidth().padding(16.dp),
                    verticalArrangement = Arrangement.spacedBy(6.dp)
                ) {
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Text(
                            text = requirement.label,
                            color = palette.textPrimary,
                            fontSize = 14.sp,
                            fontWeight = FontWeight.Medium,
                            modifier = Modifier.weight(1f)
                        )
                        Text(
                            text = if (requirement.ready) "準備済み"
                            else if (requirement.progress != null) "ダウンロード中"
                            else "未取得",
                            color = if (requirement.ready) palette.readyEmerald else palette.textMuted,
                            fontSize = 11.sp
                        )
                    }
                    Text(requirement.detail, color = palette.textMuted, fontSize = 11.sp)
                    requirement.progress?.let { fraction ->
                        LinearProgressIndicator(
                            progress = { fraction },
                            modifier = Modifier.fillMaxWidth(),
                            color = palette.primaryAccent,
                            trackColor = palette.surfaceElevated
                        )
                    }
                    requirement.error?.let { message ->
                        Text("取得に失敗しました: $message", color = MaterialTheme.colorScheme.error, fontSize = 11.sp)
                    }
                }
            }
        }
        SettingsPrimaryButton(
            text = if (downloading) "必要データをダウンロード中です…" else "ダウンロードする",
            palette = palette,
            modifier = Modifier.fillMaxWidth(),
            enabled = !downloading,
            onClick = onDownload
        )
    }
}

/** 変換モデル・日本語辞書・英語辞書をまとめて案内する唯一の確認ダイアログ。 */
@Composable
private fun SetupConfirmDialog(
    palette: ZeroConPalette,
    mandatoryModelReady: Boolean,
    dictionaryReady: Boolean,
    englishDictionaryReady: Boolean,
    onDownload: () -> Unit,
    onLater: () -> Unit
) {
    val requirements = setupRequirements(
        mandatoryModelReady, dictionaryReady, englishDictionaryReady,
        null, null, null, null, null, null
    ).filter { !it.ready }
    AlertDialog(
        onDismissRequest = onLater,
        title = { Text("必要データを準備します") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(
                    "変換モデル・日本語辞書・英語辞書はアプリに含まれていません。初回起動時にまとめてダウンロードします（サイズとSHA-256を検証）。",
                    fontSize = 13.sp
                )
                requirements.forEach { requirement ->
                    Text("・${requirement.label}（${requirement.detail.substringBefore(" ·")}）", fontSize = 12.sp)
                }
                Text(
                    "「あとで」を選ぶとダウンロードボタンだけの画面になり、準備が終わるまで設定と入力は使えません。",
                    fontSize = 12.sp
                )
            }
        },
        confirmButton = {
            TextButton(onClick = onDownload) { Text("ダウンロードする") }
        },
        dismissButton = {
            TextButton(onClick = onLater) { Text("あとで") }
        }
    )
}

@Composable
private fun UseTermsDialog(
    palette: ZeroConPalette,
    text: String,
    onAgree: () -> Unit,
    onDismiss: (() -> Unit)? = null,
    title: String = "利用規約"
) {
    AlertDialog(
        onDismissRequest = { onDismiss?.invoke() /* first launch must choose before continuing */ },
        title = { Text(title, color = palette.textPrimary) },
        text = {
            LazyColumn(modifier = Modifier.height(360.dp)) {
                item {
                    Text(
                        text = text.ifBlank { UseTerms.BUNDLED_FALLBACK },
                        color = palette.textSecondary,
                        fontSize = 12.sp,
                        lineHeight = 17.sp
                    )
                }
            }
        },
        confirmButton = {
            if (onDismiss != null) {
                TextButton(onClick = onDismiss) { Text("閉じる") }
            } else {
                TextButton(onClick = onAgree) { Text("同意して使う", color = palette.textPrimary, fontWeight = FontWeight.SemiBold) }
            }
        }
    )
}

@Composable
private fun LearningResetDialog(
    palette: ZeroConPalette,
    onDismiss: () -> Unit,
    onConfirm: (conversion: Boolean, typo: Boolean, english: Boolean) -> Unit
) {
    var conversion by remember { mutableStateOf(true) }
    var typo by remember { mutableStateOf(true) }
    var english by remember { mutableStateOf(true) }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("学習データを削除") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(
                    "削除する学習を選んでください。ユーザー辞書と設定は削除されません。",
                    color = palette.textMuted,
                    fontSize = 12.sp,
                    lineHeight = 17.sp
                )
                LearningScopeRow("変換学習", "選んだ変換結果と読みの対応", conversion, palette) { conversion = it }
                LearningScopeRow("補正学習", "誤入力の学習履歴", typo, palette) { typo = it }
                LearningScopeRow("英字学習", "英字モードで入力・選択した単語の学習履歴", english, palette) { english = it }
            }
        },
        confirmButton = {
            TextButton(
                enabled = conversion || typo || english,
                onClick = { onConfirm(conversion, typo, english) }
            ) { Text("削除") }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) { Text("キャンセル") }
        }
    )
}

@Composable
private fun LearningScopeRow(
    title: String,
    description: String,
    checked: Boolean,
    palette: ZeroConPalette,
    onChange: (Boolean) -> Unit
) {
    Row(
        modifier = Modifier.fillMaxWidth(),
        verticalAlignment = Alignment.CenterVertically
    ) {
        Checkbox(checked = checked, onCheckedChange = onChange)
        Column(Modifier.weight(1f)) {
            Text(title, color = palette.textPrimary, fontSize = 13.sp, fontWeight = FontWeight.Medium)
            Text(description, color = palette.textMuted, fontSize = 11.sp)
        }
    }
}

@Composable
private fun LicenseRow(
    title: String,
    license: String,
    palette: ZeroConPalette
) {
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 16.dp, vertical = 12.dp),
        verticalArrangement = Arrangement.spacedBy(2.dp)
    ) {
        Text(
            text = title,
            color = palette.textPrimary,
            fontSize = 13.sp,
            fontWeight = FontWeight.Medium
        )
        Text(
            text = license,
            color = palette.textMuted,
            fontSize = 12.sp,
            lineHeight = 17.sp
        )
    }
}
