package com.zeroconvert.ime

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.ExperimentalAnimationApi
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.Image
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.grid.rememberLazyGridState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.automirrored.filled.Backspace
import androidx.compose.material.icons.automirrored.filled.KeyboardArrowLeft
import androidx.compose.material.icons.automirrored.filled.KeyboardArrowRight
import androidx.compose.material.icons.automirrored.filled.KeyboardReturn
import androidx.compose.material.icons.automirrored.filled.Undo
import androidx.compose.material.icons.filled.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.waitForUpOrCancellation
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.changedToDown
import androidx.compose.ui.input.pointer.pointerInput
import com.zeroconvert.ime.assist.AiAssistAdoption
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.zIndex
import kotlin.math.roundToInt
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.graphics.vector.rememberVectorPainter
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalViewConfiguration
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.zeroconvert.ime.layout.KeyAction
import com.zeroconvert.ime.layout.KeyboardLayoutProfile
import com.zeroconvert.ime.layout.LayoutActionCallbacks
import com.zeroconvert.ime.layout.LayoutGridRenderer
import com.zeroconvert.ime.layout.QwertyLayoutPresets
import com.zeroconvert.ime.theme.keyboardThemeBackground
import com.zeroconvert.ime.theme.rememberResolvedKeyboardSkin
import com.zeroconvert.ime.theme.textShadowOrNull
import com.zeroconvert.ime.theme.toComposeColor
import com.zeroconvert.ime.theme.toZeroConPalette
import com.zeroconvert.ime.translation.TranslationText
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

enum class KeyboardMode(val label: String, internal val shortLabel: String) {
    JAPANESE("日本語", "かな"),
    ENGLISH("英語", "英字"),
    NUMERIC("数字", "数字");

    internal fun afterSwitch(direction: FlickDirection): KeyboardMode = when (direction) {
        FlickDirection.CENTER, FlickDirection.RIGHT -> entries[(ordinal + 1) % entries.size]
        FlickDirection.UP -> entries[(ordinal + entries.size - 1) % entries.size]
        FlickDirection.LEFT, FlickDirection.DOWN -> this
    }
}

enum class KeyboardTab {
    MAIN,
    CLIPBOARD,
    EMOJI,
    SYMBOLS
}

internal enum class KeyboardPlacementMode(val label: Int) {
    STANDARD(R.string.keyboard_placement_standard),
    FLOATING(R.string.keyboard_placement_floating),
    ONE_HANDED(R.string.keyboard_placement_one_handed),
    SPLIT(R.string.keyboard_placement_split);

    fun toggle(current: KeyboardPlacementMode): KeyboardPlacementMode = if (this == current) STANDARD else this
}

@Composable
private fun KeyboardPlacementMode.iconPainter() = when (this) {
    KeyboardPlacementMode.STANDARD -> rememberVectorPainter(Icons.Default.Keyboard)
    KeyboardPlacementMode.FLOATING -> rememberVectorPainter(Icons.Default.PictureInPictureAlt)
    KeyboardPlacementMode.ONE_HANDED -> rememberVectorPainter(Icons.Default.Smartphone)
    KeyboardPlacementMode.SPLIT -> painterResource(R.drawable.ic_keyboard_split)
}

val LocalKeyboardKeyHeight = staticCompositionLocalOf { 46.dp }

@Composable
fun KeyboardRootView(
    imeService: ZeroConvertInputMethodService,
    currentSurface: String? = null,
    @Suppress("UNUSED_PARAMETER") predictedCandidate: String? = null,
    candidates: List<Candidate>? = null,
    clipboardHistory: List<ClipboardEntry>? = null,
    @Suppress("UNUSED_PARAMETER") isRealtimeInline: Boolean? = null,
    aiAssistResult: com.zeroconvert.ime.assist.AiAssistResult? = null,
    onAdoptAiAssist: () -> Unit = {},
    themeMode: String = "system",
    customThemeRevision: Long = 0L,
    @Suppress("UNUSED_PARAMETER") onToggleRealtimeInline: () -> Unit = {},
    onCommitText: (String) -> Unit,
    onDeleteChar: () -> Unit,
    onEnter: () -> Unit,
    onClearInput: () -> Unit,
    onClipboardPaste: (ClipboardEntry, Boolean) -> Unit = { _, _ -> },
    isFloating: Boolean = false
) {
    // A new input view (another app, or the clipboard editor activity) starts on the keys, so
    // a panel left open in the previous session cannot hide them.
    val inputViewEpoch = imeService.inputViewEpochState.value
    val privateMode = imeService.isPrivateMode
    var activeTab by remember(inputViewEpoch, privateMode) { mutableStateOf(KeyboardTab.MAIN) }
    val clipboardEditSession = imeService.clipboardEditSessionState.value
    LaunchedEffect(clipboardEditSession) {
        if (clipboardEditSession != null && activeTab == KeyboardTab.CLIPBOARD) {
            activeTab = KeyboardTab.MAIN
        }
    }
    // The service owns the mode so onStartInputView can seed it from the editor's inputType.
    val keyboardMode = imeService.keyboardModeState.value
    var shiftState by remember { mutableStateOf(KeyboardShiftState()) }
    val isShifted = shiftState.isShifted
    val doubleTapTimeoutMillis = LocalViewConfiguration.current.doubleTapTimeoutMillis
    val onShiftToggle: () -> Unit = {
        shiftState = shiftState.tap(android.os.SystemClock.uptimeMillis(), doubleTapTimeoutMillis)
    }
    var isCandidatesExpanded by remember { mutableStateOf(false) }

    val resolvedSkin = rememberResolvedKeyboardSkin(themeMode, customThemeRevision)
    val keyboardTheme = resolvedSkin.spec
    val backgroundImage = resolvedSkin.backgroundImage
    val palette = remember(keyboardTheme) { keyboardTheme.toZeroConPalette() }
    val keyBgColor = palette.keyNormal
    val actionKeyBg = palette.keyModifier
    val accentColor = palette.primaryAccent
    val textColor = palette.textPrimary

    // Only QWERTY grows a fifth row. Floating layouts fit their rows to the same panel height.
    val isQwertyMain = activeTab == KeyboardTab.MAIN &&
        keyboardMode != KeyboardMode.NUMERIC &&
        imeService.japaneseLayoutState.value == JapaneseInputLayout.QWERTY
    val showsQwertyNumberRow = imeService.isQwertyNumberRowState.value && isQwertyMain
    val keyRowCount = if (showsQwertyNumberRow) 5 else 4
    val bottomPaddingDp = if (isFloating) 0.dp else imeService.keyboardBottomPaddingDpState.value.dp
    val backspaceSwipeCallbacks = remember(imeService, imeService.isBackspaceSwipeDeleteState.value) {
        if (imeService.isBackspaceSwipeDeleteState.value) {
            BackspaceSwipeDeleteCallbacks(
                onStart = { imeService.beginBackspaceSwipeDelete() },
                onStep = { steps -> imeService.updateBackspaceSwipeDelete(steps) },
                onCommit = { steps -> imeService.commitBackspaceSwipeDelete(steps) },
                onCancel = { imeService.cancelBackspaceSwipeDelete() }
            )
        } else {
            null
        }
    }
    ProvideKeyboardErgonomicsLocals(
        palette = palette,
        onKeyPressHaptic = { imeService.vibrateOnKeyPress() },
        keyPreviewEnabled = imeService.isKeyPreviewEnabledState.value,
        flickThresholdDp = imeService.flickSensitivityDpState.value.dp,
        keyBordersEnabled = imeService.isKeyBordersEnabledState.value,
        dynamicTouchAssistEnabled = imeService.isDynamicTouchAssistEnabledState.value,
        qwertyLongPressSymbolsEnabled = imeService.isQwertyLongPressSymbolsState.value,
        backspaceSwipeDelete = backspaceSwipeCallbacks,
        onCommitQuickSymbol = { text -> imeService.commitQuickSymbol(text) },
        keyboardTheme = keyboardTheme
    ) {
        Column(modifier = Modifier.fillMaxWidth().then(if (isFloating) Modifier.fillMaxHeight() else Modifier)) {
            if (clipboardEditSession != null) {
                Box(
                    modifier = Modifier
                        .fillMaxWidth()
                        .onSizeChanged { imeService.setClipboardEditOverlayHeightPx(it.height) }
                        .padding(horizontal = 12.dp, vertical = 8.dp)
                ) {
                    DisposableEffect(Unit) {
                        onDispose { imeService.setClipboardEditOverlayHeightPx(0) }
                    }
                    ClipboardEditCard(
                        session = clipboardEditSession,
                        palette = palette,
                        isFloating = isFloating,
                        onSave = {
                            imeService.saveClipboardEdit()
                            activeTab = KeyboardTab.CLIPBOARD
                        },
                        onCancel = {
                            imeService.cancelClipboardEdit()
                            activeTab = KeyboardTab.CLIPBOARD
                        }
                    )
                }
            }
            BoxWithConstraints(Modifier.then(if (isFloating) Modifier.weight(1f).fillMaxWidth() else Modifier)) {
            val dockedWidthDp = if (isFloating) LocalConfiguration.current.screenWidthDp.toFloat() else maxWidth.value
            val canSplit = isQwertyMain && QwertySplitLayout.supportsWidth(dockedWidthDp)
            val isSplit = canSplit && !isFloating && imeService.isSplitKeyboardEnabledState.value
            val splitGap = if (isSplit) {
                QwertySplitLayout.gapDp(dockedWidthDp, imeService.splitGapPercentState.intValue).dp
            } else {
                0.dp
            }
            val oneHandedMode = if (isFloating || isSplit) OneHandedMode.OFF else imeService.oneHandedModeState.value
            val oneHandedWidthPercent = imeService.oneHandedWidthPercentState.intValue
            val placementMode = when {
                isFloating -> KeyboardPlacementMode.FLOATING
                isSplit -> KeyboardPlacementMode.SPLIT
                oneHandedMode != OneHandedMode.OFF -> KeyboardPlacementMode.ONE_HANDED
                else -> KeyboardPlacementMode.STANDARD
            }
            val topBarConfig = imeService.topBarConfigState.value
            var quickMenuMode by remember(imeService.inputViewEpochState.value) {
                mutableStateOf(KeyboardOverlayMenuMode.NONE)
            }
            LaunchedEffect(activeTab) {
                if (activeTab != KeyboardTab.MAIN) quickMenuMode = KeyboardOverlayMenuMode.NONE
            }
            // The keys, reading bar, and candidate bar share the available height.
            val keyHeight = if (isFloating) {
                (maxHeight - KeyboardContentExtraHeight).coerceAtLeast(1.dp) / (keyRowCount + 1.6f)
            } else {
                imeService.keyboardKeyHeightState.value.dp
            }
            CompositionLocalProvider(LocalKeyboardKeyHeight provides keyHeight) {
            val topCornerRadius = 10.dp
            val isPanelTab = activeTab == KeyboardTab.EMOJI ||
                activeTab == KeyboardTab.SYMBOLS ||
                activeTab == KeyboardTab.CLIPBOARD
            val row2BgColor = keyboardTheme.bars.backgroundColor.toComposeColor().copy(
                alpha = if (keyboardTheme.background.applyToBars) keyboardTheme.bars.backgroundAlpha else 1f
            )

            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .background(Color.Transparent)
            ) {
            if (!isFloating) {
                KeyboardDockedTopHeadroom(
                    imeService = imeService,
                    isPanelTab = isPanelTab,
                    currentSurfaceOverride = currentSurface,
                    candidatesOverride = candidates,
                    aiAssistResultOverride = aiAssistResult,
                    keyboardMode = keyboardMode,
                    palette = palette,
                    actionKeyBg = actionKeyBg,
                    accentColor = accentColor,
                    row2BgColor = row2BgColor,
                    topCornerRadius = topCornerRadius,
                    isCandidatesExpanded = isCandidatesExpanded,
                    onAdoptAiAssist = onAdoptAiAssist,
                    onToggleCandidatesExpanded = { isCandidatesExpanded = !isCandidatesExpanded },
                    onCollapseCandidates = { isCandidatesExpanded = false }
                )
            } else {
                KeyboardFloatingTranslationHeader(
                    imeService = imeService,
                    isPanelTab = isPanelTab,
                    currentSurfaceOverride = currentSurface,
                    candidatesOverride = candidates,
                    palette = palette
                )
            }
            Box(modifier = Modifier.fillMaxWidth()) {
                if (!isFloating) {
                    KeyboardBodyTopCornerSeam(
                        imeService = imeService,
                        isPanelTab = isPanelTab,
                        candidatesOverride = candidates,
                        row2BgColor = row2BgColor,
                        height = topCornerRadius
                    )
                }
                Box(
                    modifier = Modifier
                        .matchParentSize()
                        .then(
                            if (isFloating) Modifier
                            else Modifier.clip(RoundedCornerShape(topStart = topCornerRadius, topEnd = topCornerRadius))
                        )
                        .keyboardThemeBackground(keyboardTheme.background, backgroundImage)
                )
                Column(
                    modifier = Modifier
                        .fillMaxWidth()
                        .then(if (isFloating) Modifier else Modifier.navigationBarsPadding())
                ) {
                if (!isPanelTab) {
                    if (isFloating) {
                        KeyboardFloatingCandidateRow2(
                            imeService = imeService,
                            currentSurfaceOverride = currentSurface,
                            candidatesOverride = candidates,
                            aiAssistResultOverride = aiAssistResult,
                            keyboardMode = keyboardMode,
                            palette = palette,
                            actionKeyBg = actionKeyBg,
                            accentColor = accentColor,
                            isCandidatesExpanded = isCandidatesExpanded,
                            onAdoptAiAssist = onAdoptAiAssist,
                            onToggleCandidatesExpanded = { isCandidatesExpanded = !isCandidatesExpanded },
                            onCollapseCandidates = { isCandidatesExpanded = false }
                        )
                    }
                KeyboardBaseRow1Bar(
                    imeService = imeService,
                    currentSurfaceOverride = currentSurface,
                    clipboardHistoryOverride = clipboardHistory,
                    aiAssistResultOverride = aiAssistResult,
                    activeTab = activeTab,
                    onActiveTabChange = { activeTab = it },
                    keyboardMode = keyboardMode,
                    placementMode = placementMode,
                    palette = palette,
                    actionKeyBg = actionKeyBg,
                    accentColor = accentColor,
                    textColor = textColor,
                    onAdoptAiAssist = onAdoptAiAssist,
                    onClipboardPaste = onClipboardPaste,
                    topBarConfig = topBarConfig,
                    isCandidatesExpanded = isCandidatesExpanded,
                    quickMenuMode = quickMenuMode,
                    onToggleQuickMenu = { mode ->
                        quickMenuMode = if (quickMenuMode == mode) KeyboardOverlayMenuMode.NONE else mode
                    },
                    onDismissQuickMenu = { quickMenuMode = KeyboardOverlayMenuMode.NONE }
                )
            }

            val onLongPressSpace: () -> Unit = {
                imeService.showInputMethodPicker()
            }

            val onSwitchMode: (FlickDirection) -> Unit = { direction ->
                when (direction) {
                    FlickDirection.CENTER, FlickDirection.UP, FlickDirection.RIGHT -> {
                        // The service owns pending input; this frame can be older than the last key.
                        imeService.beforeKeyboardModeChange()
                        val currentMode = imeService.keyboardModeState.value
                        imeService.keyboardModeState.value = currentMode.afterSwitch(direction)
                        activeTab = KeyboardTab.MAIN
                    }
                    FlickDirection.LEFT, FlickDirection.DOWN -> Unit
                }
            }

            val onToggleJpEn: () -> Unit = {
                imeService.beforeKeyboardModeChange()
                imeService.keyboardModeState.value =
                    if (imeService.keyboardModeState.value == KeyboardMode.ENGLISH) {
                        KeyboardMode.JAPANESE
                    } else {
                        KeyboardMode.ENGLISH
                    }
                activeTab = KeyboardTab.MAIN
            }

            // --- 2. Main Content (Tab Switch) ---
            val contentExtraHeight = if (
                activeTab == KeyboardTab.EMOJI || activeTab == KeyboardTab.SYMBOLS ||
                activeTab == KeyboardTab.CLIPBOARD
            ) {
                KeyboardBarHeight
            } else {
                0.dp
            }
            val isCandidatesPanelExpanded by remember(imeService, candidates, activeTab) {
                derivedStateOf {
                    isCandidatesExpanded &&
                        activeTab == KeyboardTab.MAIN &&
                        (candidates ?: imeService.candidatesList).isNotEmpty()
                }
            }
            val isOneHandedLayout = oneHandedMode != OneHandedMode.OFF && !isCandidatesPanelExpanded
            val contentAreaBlock: @Composable () -> Unit = {
                KeyboardContentArea(
                    keyHeight = keyHeight,
                    expanded = isCandidatesPanelExpanded,
                    rowCount = keyRowCount,
                    // The emoji, symbol, and clipboard tabs hide the reading and candidate bars, so
                    // their height belongs to the panel instead of leaving an empty band.
                    extraHeight = contentExtraHeight,
                    expandedContent = {
                        ExpandedCandidatePanel(
                            candidates = candidates ?: imeService.candidatesList,
                            palette = palette,
                            onSelect = { item ->
                                imeService.selectCandidate(item)
                                isCandidatesExpanded = false
                            }
                        )
                    },
                    keyboardContent = {
                    val isComposing by remember(imeService, currentSurface) {
                        derivedStateOf {
                            (currentSurface ?: imeService.currentComposingSurface.value).isNotEmpty() ||
                                (imeService.translationState.value.active &&
                                    imeService.translationCommittedDisplayState.value.isNotEmpty())
                        }
                    }
                    // One action for every Enter key this frame draws. While text is composing the
                    // key confirms it, so the layout keeps its arrow (or 確定) instead of the label.
                    val enterKeyAction = EnterKeyAction.forEditor(
                        imeService.enterKeyImeOptionsState.intValue,
                        isComposing = isComposing
                    )
                    CompositionLocalProvider(LocalEnterKeyAction provides enterKeyAction) {
                    AnimatedContent(
                        targetState = activeTab,
                        transitionSpec = {
                            fadeIn(tween(80, easing = FastOutSlowInEasing)) togetherWith
                                fadeOut(tween(55, easing = FastOutSlowInEasing))
                        },
                        label = "KeyboardTabTransition"
                    ) { tab ->
                    when (tab) {
                    KeyboardTab.MAIN -> {
                        when (keyboardMode) {
                            KeyboardMode.JAPANESE -> {
                                val layout = imeService.japaneseLayoutState.value
                                if (layout == JapaneseInputLayout.FLICK_12KEY) {
                                    Japanese12KeyFlickLayout(
                                        keyBgColor = keyBgColor,
                                        actionKeyBg = actionKeyBg,
                                        textColor = textColor,
                                        palette = palette,
                                        rowHeight = keyboardRowHeight(keyHeight, rowCount = 4, targetRowCount = keyRowCount),
                                        isFlickOnly = imeService.isFlickOnlyState.value,
                                        onKanaInput = { kana ->
                                            imeService.handleKana(kana)
                                        },
                                        onKanaInputWithBias = { kana, bias ->
                                            imeService.handleKana(kana, bias)
                                        },
                                        onReplaceLastKana = { nextKana ->
                                            imeService.replaceLastKana(nextKana)
                                        },
                                        onReplaceLastKanaWithBias = { nextKana, bias ->
                                            imeService.replaceLastKana(nextKana, bias)
                                        },
                                        onToggleDakuten = {
                                            imeService.handleDakutenToggle()
                                        },
                                        onKanaModifier = { kind ->
                                            imeService.handleKanaModifier(kind)
                                        },
                                        onDelete = onDeleteChar,
                                        onUndo = { imeService.handleUndo() },
                                        onSpace = {
                                            imeService.handleSpace()
                                        },
                                        onLongPressSpace = onLongPressSpace,
                                        onEnter = onEnter,
                                        onSwitchMode = onSwitchMode,
                                        onOpenSymbols = { activeTab = KeyboardTab.SYMBOLS },
                                        onOpenEmoji = { activeTab = KeyboardTab.EMOJI },
                                        onCursorLeft = { imeService.handleCursorLeft() },
                                        onCursorRight = { imeService.handleCursorRight() },
                                        onToggleJpEn = onToggleJpEn,
                                        onOpenClipboard = { activeTab = KeyboardTab.CLIPBOARD },
                                        layoutProfile = imeService.flickLayoutProfileState.value
                                    )
                                } else {
                                    JapaneseQwertyLayout(
                                        isShifted = isShifted,
                                        isShiftLocked = shiftState.isLocked,
                                        keyBgColor = keyBgColor,
                                        actionKeyBg = actionKeyBg,
                                        textColor = textColor,
                                        palette = palette,
                                        onKeyPress = { ch ->
                                            imeService.handleChar(shiftState.characterFor(ch))
                                            shiftState = shiftState.afterCharacter()
                                        },
                                        onKeyPressLiteral = { ch, touchBias ->
                                            imeService.handleChar(ch, touchBias)
                                            shiftState = shiftState.afterCharacter()
                                        },
                                        onShiftToggle = onShiftToggle,
                                        onDelete = onDeleteChar,
                                        onSpace = {
                                            imeService.handleSpace()
                                            shiftState = shiftState.afterCharacter()
                                        },
                                        onLongPressSpace = onLongPressSpace,
                                        onEnter = onEnter,
                                        onSwitchMode = onSwitchMode,
                                        onOpenEmoji = { activeTab = KeyboardTab.EMOJI },
                                        isComposing = isComposing,
                                        onCursorLeft = { imeService.handleCursorLeft() },
                                        onCursorRight = { imeService.handleCursorRight() },
                                        showNumberRow = imeService.isQwertyNumberRowState.value,
                                        splitGap = splitGap,
                                        duplicateMiddleKeys = imeService.splitDuplicateKeysState.value,
                                        onKeyPressWithBias = { ch, touchBias ->
                                            imeService.handleChar(shiftState.characterFor(ch), touchBias)
                                            shiftState = shiftState.afterCharacter()
                                        },
                                        nextKeyWeightsProvider = {
                                            imeService.nextKeyWeightsForCurrentInput(KeyboardMode.JAPANESE)
                                        },
                                        onToggleJpEn = onToggleJpEn,
                                        onOpenSymbols = { activeTab = KeyboardTab.SYMBOLS },
                                        layoutProfile = imeService.qwertyLayoutProfileState.value
                                    )
                                }
                            }
                            KeyboardMode.ENGLISH -> {
                                val layout = imeService.japaneseLayoutState.value
                                if (layout == JapaneseInputLayout.FLICK_12KEY) {
                                    English12KeyFlickLayout(
                                        keyBgColor = keyBgColor,
                                        actionKeyBg = actionKeyBg,
                                        textColor = textColor,
                                        palette = palette,
                                        rowHeight = keyboardRowHeight(keyHeight, rowCount = 4, targetRowCount = keyRowCount),
                                        isFlickOnly = imeService.isFlickOnlyState.value,
                                        onCommitText = { text ->
                                            imeService.handleEnglishText(text)
                                        },
                                        onCommitTextWithBias = { text, bias ->
                                            imeService.handleEnglishText(text, bias)
                                        },
                                        onReplaceLastCommittedText = { text, len ->
                                            imeService.replaceLastCommittedText(text, len)
                                        },
                                        onReplaceLastCommittedTextWithBias = { text, len, bias ->
                                            imeService.replaceLastCommittedText(text, len, bias)
                                        },
                                        onToggleLastCharCase = {
                                            imeService.toggleLastCharCase()
                                        },
                                        isLastCharLetter = {
                                            imeService.isLastCharLetter()
                                        },
                                        onDelete = onDeleteChar,
                                        onUndo = { imeService.handleUndo() },
                                        onSpace = { imeService.handleEnglishSpace() },
                                        onLongPressSpace = onLongPressSpace,
                                        onEnter = onEnter,
                                        onSwitchMode = onSwitchMode,
                                        onOpenSymbols = { activeTab = KeyboardTab.SYMBOLS },
                                        onOpenEmoji = { activeTab = KeyboardTab.EMOJI },
                                        onCursorLeft = { imeService.handleCursorLeft() },
                                        onCursorRight = { imeService.handleCursorRight() },
                                        onToggleJpEn = onToggleJpEn,
                                        onOpenClipboard = { activeTab = KeyboardTab.CLIPBOARD },
                                        layoutProfile = imeService.flickLayoutProfileState.value
                                    )
                                } else {
                                    EnglishQwertyLayout(
                                        isShifted = isShifted,
                                        isShiftLocked = shiftState.isLocked,
                                        keyBgColor = keyBgColor,
                                        actionKeyBg = actionKeyBg,
                                        textColor = textColor,
                                        palette = palette,
                                        onCommitChar = { ch ->
                                            imeService.handleEnglishChar(shiftState.characterFor(ch))
                                            shiftState = shiftState.afterCharacter()
                                        },
                                        onCommitLiteralChar = { ch, touchBias ->
                                            imeService.handleEnglishChar(ch, touchBias)
                                            shiftState = shiftState.afterCharacter()
                                        },
                                        onShiftToggle = onShiftToggle,
                                        onDelete = onDeleteChar,
                                        onSpace = {
                                            imeService.handleEnglishSpace()
                                            shiftState = shiftState.afterCharacter()
                                        },
                                        onLongPressSpace = onLongPressSpace,
                                        onEnter = onEnter,
                                        onSwitchMode = onSwitchMode,
                                        onOpenEmoji = { activeTab = KeyboardTab.EMOJI },
                                        isComposing = isComposing,
                                        onCursorLeft = { imeService.handleCursorLeft() },
                                        onCursorRight = { imeService.handleCursorRight() },
                                        showNumberRow = imeService.isQwertyNumberRowState.value,
                                        splitGap = splitGap,
                                        duplicateMiddleKeys = imeService.splitDuplicateKeysState.value,
                                        onCommitCharWithBias = { ch, touchBias ->
                                            imeService.handleEnglishChar(shiftState.characterFor(ch), touchBias)
                                            shiftState = shiftState.afterCharacter()
                                        },
                                        nextKeyWeightsProvider = {
                                            imeService.nextKeyWeightsForCurrentInput(KeyboardMode.ENGLISH)
                                        },
                                        onToggleJpEn = onToggleJpEn,
                                        onOpenSymbols = { activeTab = KeyboardTab.SYMBOLS },
                                        layoutProfile = imeService.qwertyLayoutProfileState.value
                                    )
                                }
                            }
                            KeyboardMode.NUMERIC -> {
                                FlickNumericPadLayout(
                                    keyBgColor = keyBgColor,
                                    actionKeyBg = actionKeyBg,
                                    textColor = textColor,
                                    palette = palette,
                                    rowHeight = keyboardRowHeight(keyHeight, rowCount = 4, targetRowCount = keyRowCount),
                                    isFlickOnly = imeService.isFlickOnlyState.value,
                                    onCommitText = { text ->
                                        imeService.handleNumericText(text)
                                    },
                                    onReplaceLastCommittedText = { text, len ->
                                        imeService.replaceLastNumericText(text, len)
                                    },
                                    onDelete = onDeleteChar,
                                    onUndo = { imeService.handleUndo() },
                                    onSpace = { imeService.handleSpace() },
                                    onLongPressSpace = onLongPressSpace,
                                    onEnter = onEnter,
                                    onSwitchMode = onSwitchMode,
                                    onOpenSymbols = { activeTab = KeyboardTab.SYMBOLS },
                                    onOpenEmoji = { activeTab = KeyboardTab.EMOJI },
                                    onCursorLeft = { imeService.handleCursorLeft() },
                                    onCursorRight = { imeService.handleCursorRight() },
                                    onToggleJpEn = onToggleJpEn,
                                    onOpenClipboard = { activeTab = KeyboardTab.CLIPBOARD },
                                    layoutProfile = if (imeService.japaneseLayoutState.value == JapaneseInputLayout.QWERTY) {
                                        imeService.qwertyLayoutProfileState.value
                                    } else {
                                        imeService.flickLayoutProfileState.value
                                    },
                                    keepModeSwitchAtBottomLeft = imeService.japaneseLayoutState.value == JapaneseInputLayout.QWERTY
                                )
                            }
                        }
                    }
                    KeyboardTab.CLIPBOARD -> {
                        ClipboardPanel(
                            history = clipboardHistory ?: imeService.clipboardHistory,
                            textColor = textColor,
                            itemBgColor = keyBgColor,
                            actionKeyBg = actionKeyBg,
                            onSelect = { entry ->
                                onClipboardPaste(entry, false)
                                activeTab = KeyboardTab.MAIN
                            },
                            onTogglePin = { entry -> imeService.toggleClipboardPin(entry) },
                            onDelete = { entry -> imeService.removeClipboardEntry(entry) },
                            onEdit = { entry ->
                                imeService.beginClipboardEdit(entry)
                                activeTab = KeyboardTab.MAIN
                            },
                            onClearAll = { imeService.clearClipboardHistory(true) },
                            retentionHours = imeService.clipboardRetentionHoursState.value,
                            onRetentionChange = { imeService.setClipboardRetentionHours(it) },
                            onBackToQwerty = {
                                activeTab = KeyboardTab.MAIN
                            },
                            backOnRight = topBarConfig.clipboardBackOnRight(),
                            palette = palette
                        )
                    }
                    KeyboardTab.EMOJI -> {
                        EmojiPanel(
                            categories = imeService.emojiCategoriesState.value,
                            recent = if (privateMode) emptyList() else imeService.recentEmojiState.value,
                            actionKeyBg = actionKeyBg,
                            keyBgColor = keyBgColor,
                            textColor = textColor,
                            palette = palette,
                            onSelect = { emoji -> imeService.commitEmoji(emoji) },
                            onBackToQwerty = {
                                activeTab = KeyboardTab.MAIN
                            },
                            onDelete = onDeleteChar,
                            onSpace = {
                                imeService.handleSpace()
                            },
                            onLongPressSpace = onLongPressSpace,
                            onEnter = onEnter,
                            onCursorLeft = {
                                imeService.handleCursorLeft()
                            },
                            onCursorRight = {
                                imeService.handleCursorRight()
                            },
                            onOpenSymbols = { activeTab = KeyboardTab.SYMBOLS },
                            mode = keyboardMode,
                            onModeFlick = onSwitchMode,
                            backOnLeft = topBarConfig.emojiBackOnLeft()
                        )
                    }
                    KeyboardTab.SYMBOLS -> {
                        SymbolsPanel(
                            recent = if (privateMode) emptyList() else imeService.recentSymbolState.value,
                            keyBgColor = keyBgColor,
                            actionKeyBg = actionKeyBg,
                            textColor = textColor,
                            palette = palette,
                            onSelect = { sym ->
                                imeService.recordRecentSymbol(sym)
                                onCommitText(sym)
                            },
                            onBackToQwerty = {
                                activeTab = KeyboardTab.MAIN
                            },
                            mode = keyboardMode,
                            onModeFlick = onSwitchMode,
                            onOpenEmoji = { activeTab = KeyboardTab.EMOJI },
                            onDelete = onDeleteChar,
                            onSpace = {
                                imeService.handleSpace()
                            },
                            onLongPressSpace = onLongPressSpace,
                            onEnter = onEnter,
                            onCursorLeft = {
                                imeService.handleCursorLeft()
                            },
                            onCursorRight = {
                                imeService.handleCursorRight()
                            },
                            backOnLeft = topBarConfig.emojiBackOnLeft()
                        )
                    }
                    }
                    }
                }
                }
                )
            }
            if (isOneHandedLayout) {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(keyboardContentHeight(keyHeight, keyRowCount) + contentExtraHeight)
                ) {
                    val keyboardWeight = OneHandedLayout.keyboardWeight(oneHandedWidthPercent)
                    val railWeight = OneHandedLayout.railWeight(oneHandedWidthPercent)
                    if (oneHandedMode == OneHandedMode.RIGHT) {
                        OneHandedSideRail(
                            modifier = Modifier.weight(railWeight).fillMaxHeight(),
                            actionKeyBg = actionKeyBg,
                            textColor = textColor,
                            palette = palette,
                            isLeftAligned = false,
                            onFlipSide = { imeService.setOneHandedMode(OneHandedMode.LEFT) },
                            onExitOneHanded = { imeService.setOneHandedMode(OneHandedMode.OFF) }
                        )
                        Box(modifier = Modifier.weight(keyboardWeight).fillMaxHeight()) {
                            contentAreaBlock()
                        }
                    } else {
                        Box(modifier = Modifier.weight(keyboardWeight).fillMaxHeight()) {
                            contentAreaBlock()
                        }
                        OneHandedSideRail(
                            modifier = Modifier.weight(railWeight).fillMaxHeight(),
                            actionKeyBg = actionKeyBg,
                            textColor = textColor,
                            palette = palette,
                            isLeftAligned = true,
                            onFlipSide = { imeService.setOneHandedMode(OneHandedMode.RIGHT) },
                            onExitOneHanded = { imeService.setOneHandedMode(OneHandedMode.OFF) }
                        )
                    }
                }
            } else {
                contentAreaBlock()
            }
            if (bottomPaddingDp > 0.dp) {
                Spacer(
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(bottomPaddingDp)
                )
            }
            }
            }
            }
            var lastQuickMenuMode by remember { mutableStateOf(KeyboardOverlayMenuMode.QUICK_MENU) }
            if (quickMenuMode != KeyboardOverlayMenuMode.NONE) {
                lastQuickMenuMode = quickMenuMode
            }
            val topSlotHeight = KeyboardBarHeight + 56.dp
            val menuTopOffset = (if (isFloating) 0.dp else topSlotHeight) + KeyboardBarHeight + 2.dp
            KeyboardPlacementMenuOverlay(
                visible = quickMenuMode != KeyboardOverlayMenuMode.NONE,
                topOffset = menuTopOffset,
                activeMode = placementMode,
                canSplit = canSplit,
                palette = palette,
                showFullMenu = lastQuickMenuMode == KeyboardOverlayMenuMode.QUICK_MENU,
                currentLayout = imeService.japaneseLayoutState.value,
                privateMode = privateMode,
                onToggleLayout = {
                    val next = if (imeService.japaneseLayoutState.value == JapaneseInputLayout.FLICK_12KEY) {
                        JapaneseInputLayout.QWERTY
                    } else {
                        JapaneseInputLayout.FLICK_12KEY
                    }
                    imeService.setJapaneseLayout(next)
                    quickMenuMode = KeyboardOverlayMenuMode.NONE
                },
                onOpenSettings = {
                    quickMenuMode = KeyboardOverlayMenuMode.NONE
                    imeService.openSettings()
                },
                onSelect = { mode ->
                    quickMenuMode = KeyboardOverlayMenuMode.NONE
                    imeService.setKeyboardPlacementMode(mode)
                },
                onDismiss = { quickMenuMode = KeyboardOverlayMenuMode.NONE }
            )
            }
            }
        }
    }
}

private enum class KeyboardOverlayMenuMode {
    NONE,
    QUICK_MENU,
    PLACEMENT_ONLY
}

private enum class Row1CenterMode {
    SELECTION_ACTIONS,
    READING_AND_ASSIST,
    CLIPBOARD_SUGGESTIONS,
    IDLE_ACTIONS
}

@Composable
private fun KeyboardDockedTopHeadroom(
    imeService: ZeroConvertInputMethodService,
    isPanelTab: Boolean,
    currentSurfaceOverride: String?,
    candidatesOverride: List<Candidate>?,
    aiAssistResultOverride: com.zeroconvert.ime.assist.AiAssistResult?,
    keyboardMode: KeyboardMode,
    palette: ZeroConPalette,
    actionKeyBg: Color,
    accentColor: Color,
    row2BgColor: Color,
    topCornerRadius: Dp,
    isCandidatesExpanded: Boolean,
    onAdoptAiAssist: () -> Unit,
    onToggleCandidatesExpanded: () -> Unit,
    onCollapseCandidates: () -> Unit
) {
    val currentSurfaceResolved = currentSurfaceOverride ?: imeService.currentComposingSurface.value
    val candidatesResolved = candidatesOverride ?: imeService.candidatesList
    val translation = imeService.translationState.value
    val selectionTranslation = imeService.selectionTranslationState.value
    val selectionCount = imeService.selectedCharacterCountState.value
    val postCompositionPending = imeService.isPostCompositionPredictionPendingState.value
    val showRow2 = !isPanelTab &&
        (candidatesResolved.isNotEmpty() || postCompositionPending || selectionTranslation != null || selectionCount != null)
    val showTranslationTrapezoid = !isPanelTab && translation.active
    val trapezoidMinHeight = (KeyboardBarHeight * 0.62f).coerceAtLeast(26.dp)
    val trapezoidMaxHeight = 56.dp
    val topSlotHeight = KeyboardBarHeight + trapezoidMaxHeight
    val density = LocalDensity.current
    val row2HeightPx = with(density) { KeyboardBarHeight.roundToPx() }
    val trapezoidMinHeightPx = with(density) { trapezoidMinHeight.roundToPx() }
    val trapezoidMaxHeightPx = with(density) { trapezoidMaxHeight.roundToPx() }
    var trapezoidMeasuredHeightPx by remember { mutableStateOf(trapezoidMinHeightPx) }
    val topSlotHeightPx = row2HeightPx + trapezoidMaxHeightPx

    val row2ProgressState = animateFloatAsState(
        targetValue = if (showRow2) 1f else 0f,
        animationSpec = tween(
            durationMillis = if (showRow2) 95 else 75,
            easing = FastOutSlowInEasing
        ),
        label = "Row2SlideProgress"
    )
    val trapezoidProgressState = animateFloatAsState(
        targetValue = if (showTranslationTrapezoid) 1f else 0f,
        animationSpec = tween(
            durationMillis = if (showTranslationTrapezoid) 100 else 75,
            easing = FastOutSlowInEasing
        ),
        label = "TrapezoidSlideProgress"
    )

    val showRow2Layer by remember(showRow2) {
        derivedStateOf { showRow2 || row2ProgressState.value > 0.01f }
    }
    val showTrapezoidLayer by remember(showTranslationTrapezoid) {
        derivedStateOf { showTranslationTrapezoid || trapezoidProgressState.value > 0.01f }
    }

    LaunchedEffect(candidatesResolved.isEmpty()) {
        if (candidatesResolved.isEmpty()) onCollapseCandidates()
    }

    val activeTrapezoidPx = trapezoidMeasuredHeightPx.coerceIn(trapezoidMinHeightPx, trapezoidMaxHeightPx)
    val visibleTopOffsetPx = when {
        isPanelTab -> topSlotHeightPx
        showRow2 && showTranslationTrapezoid -> (topSlotHeightPx - row2HeightPx - activeTrapezoidPx).coerceAtLeast(0)
        showRow2 -> trapezoidMaxHeightPx
        showTranslationTrapezoid -> (topSlotHeightPx - activeTrapezoidPx).coerceAtLeast(0)
        else -> topSlotHeightPx
    }
    LaunchedEffect(visibleTopOffsetPx) {
        imeService.updateDockedVisibleTopOffsetPx(visibleTopOffsetPx)
    }

    // Fixed-height transparent headroom so opening/closing Row 2 or the translation
    // trapezoid never resizes the Android IME window frame-by-frame (zero vertical jitter).
    Box(
        modifier = Modifier
            .fillMaxWidth()
            .height(topSlotHeight)
            .clipToBounds(),
        contentAlignment = Alignment.BottomCenter
    ) {
        if (showTrapezoidLayer) {
            val committedJa = imeService.translationCommittedDisplayState.value
            val livePreviewJa = if (currentSurfaceResolved.isNotEmpty()) {
                candidatesResolved.firstOrNull()?.text?.takeIf { it.isNotEmpty() } ?: currentSurfaceResolved
            } else {
                ""
            }
            Box(
                modifier = Modifier
                    .fillMaxWidth()
                    .onSizeChanged { trapezoidMeasuredHeightPx = it.height }
                    .graphicsLayer {
                        val rp = row2ProgressState.value
                        val tp = trapezoidProgressState.value
                        translationY = -row2HeightPx * rp + activeTrapezoidPx * (1f - tp)
                        alpha = tp.coerceIn(0f, 1f)
                    }
            ) {
                TranslationTrapezoidBar(
                    japaneseText = committedJa + livePreviewJa,
                    translationState = translation,
                    palette = palette,
                    onClose = { imeService.exitTranslationMode(revert = true) }
                )
            }
        }
        if (showRow2Layer) {
            Box(
                modifier = Modifier
                    .fillMaxWidth()
                    .graphicsLayer {
                        val rp = row2ProgressState.value
                        translationY = row2HeightPx * (1f - rp)
                        alpha = (rp * 1.15f).coerceIn(0f, 1f)
                    }
                    .clip(RoundedCornerShape(topStart = topCornerRadius, topEnd = topCornerRadius))
                    .background(row2BgColor)
            ) {
                KeyboardCandidateRow2Bar(
                    imeService = imeService,
                    currentSurface = currentSurfaceResolved,
                    candidates = candidatesResolved,
                    selectionTranslation = selectionTranslation,
                    selectionCount = selectionCount,
                    aiAssistResultOverride = aiAssistResultOverride,
                    keyboardMode = keyboardMode,
                    palette = palette,
                    actionKeyBg = actionKeyBg,
                    accentColor = accentColor,
                    isCandidatesExpanded = isCandidatesExpanded,
                    onAdoptAiAssist = onAdoptAiAssist,
                    onToggleCandidatesExpanded = onToggleCandidatesExpanded
                )
            }
        }
    }
}

@Composable
private fun KeyboardBodyTopCornerSeam(
    imeService: ZeroConvertInputMethodService,
    isPanelTab: Boolean,
    candidatesOverride: List<Candidate>?,
    row2BgColor: Color,
    height: Dp
) {
    val showRow2 by remember(imeService, isPanelTab, candidatesOverride) {
        derivedStateOf {
            !isPanelTab &&
                ((candidatesOverride ?: imeService.candidatesList).isNotEmpty() ||
                    imeService.isPostCompositionPredictionPendingState.value ||
                    imeService.selectionTranslationState.value != null ||
                    imeService.selectedCharacterCountState.value != null)
        }
    }
    val seamAlphaState = animateFloatAsState(
        targetValue = if (showRow2) 1f else 0f,
        animationSpec = tween(
            durationMillis = if (showRow2) 95 else 75,
            easing = FastOutSlowInEasing
        ),
        label = "BodyCornerSeamAlpha"
    )
    Box(
        modifier = Modifier
            .fillMaxWidth()
            .height(height)
            .graphicsLayer { alpha = seamAlphaState.value.coerceIn(0f, 1f) }
            .background(row2BgColor)
    )
}

@Composable
private fun KeyboardFloatingTranslationHeader(
    imeService: ZeroConvertInputMethodService,
    isPanelTab: Boolean,
    currentSurfaceOverride: String?,
    candidatesOverride: List<Candidate>?,
    palette: ZeroConPalette
) {
    val translation = imeService.translationState.value
    if (isPanelTab || !translation.active) return
    val currentSurfaceResolved = currentSurfaceOverride ?: imeService.currentComposingSurface.value
    val candidatesResolved = candidatesOverride ?: imeService.candidatesList
    val committedJa = imeService.translationCommittedDisplayState.value
    val livePreviewJa = if (currentSurfaceResolved.isNotEmpty()) {
        candidatesResolved.firstOrNull()?.text?.takeIf { it.isNotEmpty() } ?: currentSurfaceResolved
    } else {
        ""
    }
    TranslationTrapezoidBar(
        japaneseText = committedJa + livePreviewJa,
        translationState = translation,
        palette = palette,
        onClose = { imeService.exitTranslationMode(revert = true) }
    )
}

@Composable
private fun KeyboardFloatingCandidateRow2(
    imeService: ZeroConvertInputMethodService,
    currentSurfaceOverride: String?,
    candidatesOverride: List<Candidate>?,
    aiAssistResultOverride: com.zeroconvert.ime.assist.AiAssistResult?,
    keyboardMode: KeyboardMode,
    palette: ZeroConPalette,
    actionKeyBg: Color,
    accentColor: Color,
    isCandidatesExpanded: Boolean,
    onAdoptAiAssist: () -> Unit,
    onToggleCandidatesExpanded: () -> Unit,
    onCollapseCandidates: () -> Unit
) {
    val currentSurfaceResolved = currentSurfaceOverride ?: imeService.currentComposingSurface.value
    val candidatesResolved = candidatesOverride ?: imeService.candidatesList
    val selectionTranslation = imeService.selectionTranslationState.value
    val selectionCount = imeService.selectedCharacterCountState.value
    val postCompositionPending = imeService.isPostCompositionPredictionPendingState.value
    LaunchedEffect(candidatesResolved.isEmpty()) {
        if (candidatesResolved.isEmpty()) onCollapseCandidates()
    }
    if (candidatesResolved.isEmpty() && !postCompositionPending && selectionTranslation == null && selectionCount == null) return
    KeyboardCandidateRow2Bar(
        imeService = imeService,
        currentSurface = currentSurfaceResolved,
        candidates = candidatesResolved,
        selectionTranslation = selectionTranslation,
        selectionCount = selectionCount,
        aiAssistResultOverride = aiAssistResultOverride,
        keyboardMode = keyboardMode,
        palette = palette,
        actionKeyBg = actionKeyBg,
        accentColor = accentColor,
        isCandidatesExpanded = isCandidatesExpanded,
        onAdoptAiAssist = onAdoptAiAssist,
        onToggleCandidatesExpanded = onToggleCandidatesExpanded
    )
}

@Composable
private fun TranslationTrapezoidBar(
    japaneseText: String,
    translationState: TranslationUiState,
    palette: ZeroConPalette,
    onClose: () -> Unit
) {
    val keyboardTheme = LocalKeyboardTheme.current
    val barBg = keyboardTheme.bars.backgroundColor.toComposeColor().copy(
        alpha = if (keyboardTheme.background.applyToBars) keyboardTheme.bars.backgroundAlpha else 1f
    )
    val borderColor = palette.borderSubtle.copy(alpha = 0.65f)
    val trapezoidMinHeight = (KeyboardBarHeight * 0.62f).coerceAtLeast(26.dp)
    val trapezoidMaxHeight = 56.dp
    val bottomInsetDp = 14.dp
    val topInsetDp = 24.dp
    val cornerRadiusDp = 8.dp
    val trapezoidPath = remember { Path() }
    val borderPath = remember { Path() }
    val scrollState = rememberScrollState()
    val fadeTop by remember(scrollState) { derivedStateOf { scrollState.canScrollBackward } }
    val fadeBottom by remember(scrollState) { derivedStateOf { scrollState.canScrollForward } }

    LaunchedEffect(japaneseText) {
        if (japaneseText.isNotEmpty()) {
            val maxScroll = scrollState.maxValue
            if (scrollState.value != maxScroll) {
                scrollState.scrollTo(maxScroll)
            }
        }
    }

    Box(
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = trapezoidMinHeight, max = trapezoidMaxHeight)
            .drawBehind {
                val w = size.width
                val h = size.height
                if (w <= 0f || h <= 0f) return@drawBehind
                val bInset = bottomInsetDp.toPx().coerceAtMost(w * 0.2f)
                val tInset = topInsetDp.toPx().coerceAtMost(w * 0.3f)
                val r = cornerRadiusDp.toPx().coerceAtMost(h * 0.45f)

                trapezoidPath.reset()
                trapezoidPath.moveTo(bInset, h)
                trapezoidPath.lineTo(tInset - (tInset - bInset) * (r / h).coerceIn(0f, 0.5f), r)
                trapezoidPath.quadraticBezierTo(tInset, 0f, tInset + r, 0f)
                trapezoidPath.lineTo(w - tInset - r, 0f)
                trapezoidPath.quadraticBezierTo(w - tInset, 0f, w - tInset + (tInset - bInset) * (r / h).coerceIn(0f, 0.5f), r)
                trapezoidPath.lineTo(w - bInset, h)
                trapezoidPath.close()

                drawPath(path = trapezoidPath, color = barBg)

                borderPath.reset()
                borderPath.moveTo(bInset, h)
                borderPath.lineTo(tInset - (tInset - bInset) * (r / h).coerceIn(0f, 0.5f), r)
                borderPath.quadraticBezierTo(tInset, 0f, tInset + r, 0f)
                borderPath.lineTo(w - tInset - r, 0f)
                borderPath.quadraticBezierTo(w - tInset, 0f, w - tInset + (tInset - bInset) * (r / h).coerceIn(0f, 0.5f), r)
                borderPath.lineTo(w - bInset, h)
                drawPath(path = borderPath, color = borderColor, style = Stroke(width = 0.8.dp.toPx()))
            }
            .padding(horizontal = topInsetDp + 6.dp, vertical = 4.dp),
        contentAlignment = Alignment.Center
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically
        ) {
            Icon(
                imageVector = Icons.Default.Translate,
                contentDescription = "翻訳モード",
                tint = palette.primaryAccent,
                modifier = Modifier.size(15.dp)
            )
            Spacer(modifier = Modifier.width(6.dp))
            Box(
                modifier = Modifier
                    .weight(1f)
                    .fadingVerticalEdges(
                        fadeTop = fadeTop,
                        fadeBottom = fadeBottom
                    )
                    .verticalScroll(scrollState),
                contentAlignment = Alignment.Center
            ) {
                val hasJapanese = japaneseText.isNotEmpty()
                val displayText = when {
                    hasJapanese -> japaneseText
                    translationState.status == TranslationStatus.LOADING ->
                        translationState.message ?: "翻訳モデルを読み込み中..."
                    translationState.status == TranslationStatus.ERROR ->
                        translationState.message ?: "翻訳に失敗しました"
                    translationState.status == TranslationStatus.TRANSLATING -> "翻訳中..."
                    else -> "翻訳モード（入力を開始）"
                }
                Text(
                    text = displayText,
                    color = when {
                        hasJapanese -> palette.textPrimary
                        translationState.status == TranslationStatus.ERROR -> palette.warningAmber
                        translationState.status == TranslationStatus.LOADING -> palette.primaryAccentSoft
                        else -> palette.textMuted
                    },
                    fontSize = 12.sp,
                    lineHeight = 15.sp,
                    fontWeight = if (hasJapanese) FontWeight.Medium else FontWeight.Normal,
                    maxLines = if (hasJapanese) Int.MAX_VALUE else 1,
                    softWrap = hasJapanese,
                    overflow = if (hasJapanese) TextOverflow.Clip else TextOverflow.Ellipsis,
                    textAlign = if (hasJapanese) TextAlign.Start else TextAlign.Center,
                    modifier = Modifier.fillMaxWidth()
                )
            }
            Spacer(modifier = Modifier.width(6.dp))
            Box(
                modifier = Modifier
                    .size(26.dp)
                    .clip(RoundedCornerShape(6.dp))
                    .semantics {
                        role = Role.Button
                        contentDescription = "翻訳モードを終了"
                    }
                    .pointerDownHaptic()
                    .clickable(onClick = onClose),
                contentAlignment = Alignment.Center
            ) {
                Icon(
                    imageVector = Icons.Default.Close,
                    contentDescription = null,
                    tint = palette.textSecondary,
                    modifier = Modifier.size(15.dp)
                )
            }
        }
    }
}

@Composable
private fun KeyboardCandidateRow2Bar(
    imeService: ZeroConvertInputMethodService,
    currentSurface: String,
    candidates: List<Candidate>,
    selectionTranslation: SelectionTranslationState?,
    selectionCount: SelectionCharacterCount? = null,
    aiAssistResultOverride: com.zeroconvert.ime.assist.AiAssistResult? = null,
    keyboardMode: KeyboardMode = KeyboardMode.JAPANESE,
    palette: ZeroConPalette,
    actionKeyBg: Color,
    accentColor: Color,
    isCandidatesExpanded: Boolean,
    onAdoptAiAssist: () -> Unit = {},
    onToggleCandidatesExpanded: () -> Unit
) {
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .height(KeyboardBarHeight)
    ) {
        Box(
            modifier = Modifier
                .fillMaxWidth()
                .weight(1f)
        ) {
            if (selectionTranslation != null) {
                SelectionTranslationStatusBar(
                    state = selectionTranslation,
                    palette = palette,
                    onInsert = { imeService.commitSelectionTranslation() },
                    onCopy = { imeService.copySelectionTranslation() },
                    onClose = { imeService.dismissSelectionTranslation() }
                )
            } else if (candidates.isEmpty() && selectionCount != null) {
                SelectionActionsRow2Bar(
                    imeService = imeService,
                    palette = palette,
                    actionKeyBg = actionKeyBg
                )
            } else {
                Row(
                    modifier = Modifier
                        .fillMaxSize()
                        .padding(horizontal = 7.dp),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    AnimatedContent(
                        targetState = isCandidatesExpanded,
                        transitionSpec = {
                            fadeIn(tween(75, easing = FastOutSlowInEasing)) togetherWith
                                fadeOut(tween(55, easing = FastOutSlowInEasing))
                        },
                        modifier = Modifier
                            .weight(1f)
                            .fillMaxHeight(),
                        label = "Row2ExpandedContent"
                    ) { expanded ->
                        if (expanded) {
                            val currentCursor = imeService.currentComposingCursor.value
                            val aiAssistResult = aiAssistResultOverride ?: imeService.aiAssistResultState.value
                            val aiAssistAdoption = imeService.aiAssistAdoptionState.value
                            val appliedCorrectionDisplay = imeService.appliedCorrectionDisplayState.value
                            val translation = imeService.translationState.value
                            ReadingAndAssistContentRow(
                                reading = currentSurface,
                                assist = aiAssistResult.takeIf { keyboardMode != KeyboardMode.ENGLISH },
                                correctionApplied = aiAssistAdoption != AiAssistAdoption.None,
                                palette = palette,
                                onAdopt = onAdoptAiAssist,
                                onUndo = { imeService.revertAiAssist() },
                                cursor = currentCursor,
                                onCommitReading = if (translation.active || aiAssistAdoption == AiAssistAdoption.Automatic) {
                                    null
                                } else {
                                    ({ imeService.commitReadingAsIs() })
                                },
                                onConfirmAppliedCorrection = if (aiAssistAdoption == AiAssistAdoption.Automatic) {
                                    ({ imeService.confirmAppliedTypoCorrection() })
                                } else {
                                    null
                                },
                                appliedCorrection = appliedCorrectionDisplay
                            )
                        } else {
                            HorizontalCandidateStrip(
                                reading = currentSurface,
                                candidates = candidates,
                                palette = palette,
                                onSelect = { imeService.selectCandidate(it) },
                                onForget = { imeService.forgetCandidateLearning(it) },
                                modifier = Modifier.fillMaxSize()
                            )
                        }
                    }
                    if (candidates.isNotEmpty()) {
                        Surface(
                            shape = RoundedCornerShape(8.dp),
                            color = if (isCandidatesExpanded) accentColor.copy(alpha = 0.18f) else actionKeyBg.copy(alpha = 0.50f),
                            modifier = Modifier
                                .padding(start = 4.dp)
                                .height(28.dp)
                                .semantics(mergeDescendants = true) {
                                    role = Role.Button
                                    contentDescription = if (isCandidatesExpanded) "候補一覧を閉じる" else "候補一覧を開く"
                                }
                                .pointerDownHaptic()
                                .clickable { onToggleCandidatesExpanded() }
                        ) {
                            Row(
                                verticalAlignment = Alignment.CenterVertically,
                                modifier = Modifier.padding(horizontal = 8.dp)
                            ) {
                                Icon(
                                    imageVector = if (isCandidatesExpanded) Icons.Default.ExpandLess else Icons.Default.ExpandMore,
                                    contentDescription = null,
                                    tint = if (isCandidatesExpanded) accentColor else palette.primaryAccentSoft,
                                    modifier = Modifier.size(16.dp)
                                )
                                Spacer(modifier = Modifier.width(2.dp))
                                Text(
                                    text = if (isCandidatesExpanded) "閉じる" else "一覧",
                                    color = if (isCandidatesExpanded) accentColor else palette.textSecondary,
                                    fontSize = 11.sp,
                                    fontWeight = FontWeight.SemiBold,
                                    maxLines = 1,
                                    softWrap = false
                                )
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun SelectionActionsRow2Bar(
    imeService: ZeroConvertInputMethodService,
    palette: ZeroConPalette,
    actionKeyBg: Color
) {
    val privateMode = imeService.isPrivateMode
    val canReconvert = imeService.canReconvertSelection()
    val canTranslate = !privateMode && imeService.translationEnabledState.value
    val scrollState = rememberScrollState()
    val fadeLeft by remember(scrollState) { derivedStateOf { scrollState.canScrollBackward } }
    val fadeRight by remember(scrollState) { derivedStateOf { scrollState.canScrollForward } }

    BoxWithConstraints(modifier = Modifier.fillMaxSize()) {
        Row(
            modifier = Modifier
                .fillMaxSize()
                .fadingHorizontalEdges(fadeLeft = fadeLeft, fadeRight = fadeRight)
                .horizontalScroll(scrollState)
                .widthIn(min = maxWidth)
                .padding(horizontal = 6.dp),
            horizontalArrangement = Arrangement.spacedBy(4.dp, Alignment.CenterHorizontally),
            verticalAlignment = Alignment.CenterVertically
        ) {
            SelectionActionChip(
                label = "切り取り",
                palette = palette,
                actionKeyBg = actionKeyBg,
                onClick = { imeService.cutSelectedText() }
            )
            SelectionActionChip(
                label = "コピー",
                palette = palette,
                actionKeyBg = actionKeyBg,
                onClick = { imeService.copySelectedText() }
            )
            SelectionActionChip(
                label = "貼り付け",
                palette = palette,
                actionKeyBg = actionKeyBg,
                onClick = { imeService.pasteLatestClipboard() }
            )
            SelectionActionChip(
                label = "全選択",
                palette = palette,
                actionKeyBg = actionKeyBg,
                onClick = { imeService.selectAllText() }
            )
            if (canReconvert) {
                SelectionActionChip(
                    label = "再変換",
                    palette = palette,
                    actionKeyBg = actionKeyBg,
                    onClick = { imeService.reconvertSelection() }
                )
            }
            if (canTranslate) {
                SelectionActionChip(
                    label = "翻訳",
                    palette = palette,
                    actionKeyBg = actionKeyBg,
                    onClick = { imeService.translateSelectedText() }
                )
            }
        }
    }
}

@Composable
private fun SelectionActionChip(
    label: String,
    palette: ZeroConPalette,
    actionKeyBg: Color,
    onClick: () -> Unit
) {
    Box(
        modifier = Modifier
            .height(28.dp)
            .clip(RoundedCornerShape(8.dp))
            .background(actionKeyBg.copy(alpha = 0.50f))
            .semantics(mergeDescendants = true) { role = Role.Button }
            .pointerDownHaptic()
            .clickable(onClick = onClick)
            .padding(horizontal = 8.dp),
        contentAlignment = Alignment.Center
    ) {
        Text(
            text = label,
            color = palette.textPrimary,
            fontSize = 12.sp,
            fontWeight = FontWeight.Medium,
            maxLines = 1,
            softWrap = false
        )
    }
}

@Composable
private fun KeyboardBaseRow1Bar(
    imeService: ZeroConvertInputMethodService,
    currentSurfaceOverride: String?,
    currentCursorOverride: Int? = null,
    clipboardHistoryOverride: List<ClipboardEntry>?,
    aiAssistResultOverride: com.zeroconvert.ime.assist.AiAssistResult?,
    activeTab: KeyboardTab,
    onActiveTabChange: (KeyboardTab) -> Unit,
    keyboardMode: KeyboardMode,
    placementMode: KeyboardPlacementMode,
    palette: ZeroConPalette,
    actionKeyBg: Color,
    accentColor: Color,
    textColor: Color,
    onAdoptAiAssist: () -> Unit,
    onClipboardPaste: (ClipboardEntry, Boolean) -> Unit,
    topBarConfig: TopBarConfig = TopBarConfig.DEFAULT,
    isCandidatesExpanded: Boolean = false,
    quickMenuMode: KeyboardOverlayMenuMode = KeyboardOverlayMenuMode.NONE,
    onToggleQuickMenu: (KeyboardOverlayMenuMode) -> Unit = {},
    onDismissQuickMenu: () -> Unit = {}
) {
    val currentSurface = currentSurfaceOverride ?: imeService.currentComposingSurface.value
    val currentCursor = when {
        currentCursorOverride != null -> currentCursorOverride
        currentSurfaceOverride != null -> currentSurfaceOverride.length
        else -> imeService.currentComposingCursor.value
    }
    val privateMode = imeService.isPrivateMode
    val clipboardHistory = clipboardHistoryOverride ?: imeService.clipboardHistory
    val aiAssistResult = aiAssistResultOverride ?: imeService.aiAssistResultState.value
    val aiAssistAdoption = imeService.aiAssistAdoptionState.value
    val appliedCorrectionDisplay = imeService.appliedCorrectionDisplayState.value
    val selectionCount = imeService.selectedCharacterCountState.value
    val translation = imeService.translationState.value
    val selectionTranslation = imeService.selectionTranslationState.value

    val suggestions = rememberClipboardSuggestions(
        history = clipboardHistory,
        minutes = imeService.clipboardSuggestionMinutesState.value,
        dismissedIds = imeService.dismissedClipboardSuggestionIds.value,
        enabled = !privateMode && !translation.active && selectionTranslation == null && currentSurface.isEmpty()
    )

    val centerMode = when {
        selectionCount != null -> Row1CenterMode.SELECTION_ACTIONS
        currentSurface.isNotEmpty() && !isCandidatesExpanded -> Row1CenterMode.READING_AND_ASSIST
        suggestions.isNotEmpty() && !isCandidatesExpanded -> Row1CenterMode.CLIPBOARD_SUGGESTIONS
        else -> Row1CenterMode.IDLE_ACTIONS
    }

    LaunchedEffect(centerMode) {
        if (centerMode != Row1CenterMode.IDLE_ACTIONS &&
            topBarConfig.topLeft != TopBarAction.MENU &&
            topBarConfig.topLeft != TopBarAction.PLACEMENT &&
            topBarConfig.topRight != TopBarAction.MENU &&
            topBarConfig.topRight != TopBarAction.PLACEMENT
        ) {
            onDismissQuickMenu()
        }
    }

    val executeTopBarAction: (TopBarAction) -> Unit = { action ->
        when (action) {
            TopBarAction.CLIPBOARD -> if (!privateMode) {
                onActiveTabChange(if (activeTab == KeyboardTab.CLIPBOARD) KeyboardTab.MAIN else KeyboardTab.CLIPBOARD)
            }
            TopBarAction.EMOJI -> onActiveTabChange(
                if (activeTab == KeyboardTab.EMOJI) KeyboardTab.MAIN else KeyboardTab.EMOJI
            )
            TopBarAction.SYMBOLS -> onActiveTabChange(
                if (activeTab == KeyboardTab.SYMBOLS) KeyboardTab.MAIN else KeyboardTab.SYMBOLS
            )
            TopBarAction.MENU -> onToggleQuickMenu(KeyboardOverlayMenuMode.QUICK_MENU)
            TopBarAction.SETTINGS -> imeService.openSettings()
            TopBarAction.SWITCH_LAYOUT -> {
                val next = if (imeService.japaneseLayoutState.value == JapaneseInputLayout.FLICK_12KEY) {
                    JapaneseInputLayout.QWERTY
                } else {
                    JapaneseInputLayout.FLICK_12KEY
                }
                imeService.setJapaneseLayout(next)
            }
            TopBarAction.PLACEMENT -> onToggleQuickMenu(KeyboardOverlayMenuMode.PLACEMENT_ONLY)
            TopBarAction.SELECT_ALL -> imeService.selectAllText()
            TopBarAction.COPY -> imeService.copySelectedText()
            TopBarAction.PASTE -> imeService.pasteLatestClipboard()
            TopBarAction.TRANSLATE -> if (!privateMode && imeService.translationEnabledState.value) {
                imeService.toggleTranslationMode()
            }
            TopBarAction.RECONVERT -> if (imeService.canReconvertSelection()) {
                imeService.reconvertSelection()
            }
            TopBarAction.NONE -> Unit
        }
    }

    val isActionVisible: (TopBarAction) -> Boolean = { action ->
        when (action) {
            TopBarAction.NONE -> false
            TopBarAction.CLIPBOARD -> !privateMode
            TopBarAction.TRANSLATE -> !privateMode && imeService.translationEnabledState.value
            TopBarAction.RECONVERT -> imeService.canReconvertSelection()
            else -> true
        }
    }

    val leftVisible = isActionVisible(topBarConfig.topLeft)
    val rightVisible = isActionVisible(topBarConfig.topRight)
    val tabWidthDp = 52.dp

    Row(
        modifier = Modifier
            .fillMaxWidth()
            .height(KeyboardBarHeight),
        verticalAlignment = Alignment.CenterVertically
    ) {
        if (leftVisible) {
            Box(
                modifier = Modifier
                    .width(tabWidthDp)
                    .fillMaxHeight()
                    .padding(horizontal = 7.dp),
                contentAlignment = Alignment.Center
            ) {
                TopBarActionButton(
                    action = topBarConfig.topLeft,
                    visible = true,
                    isAnchor = true,
                    activeTab = activeTab,
                    placementMode = placementMode,
                    quickMenuMode = quickMenuMode,
                    currentLayout = imeService.japaneseLayoutState.value,
                    translationModelReady = imeService.translationModelReadyState.value,
                    translationActive = translation.active,
                    palette = palette,
                    actionKeyBg = actionKeyBg,
                    accentColor = accentColor,
                    onClick = { executeTopBarAction(topBarConfig.topLeft) }
                )
            }
        }

        Box(
            modifier = Modifier
                .weight(1f)
                .fillMaxHeight()
                .padding(horizontal = 4.dp),
            contentAlignment = Alignment.CenterStart
        ) {
            AnimatedContent(
                targetState = centerMode,
                transitionSpec = {
                    (fadeIn(tween(75, easing = FastOutSlowInEasing)) +
                        slideInVertically(tween(75, easing = FastOutSlowInEasing)) { it / 6 }) togetherWith
                        (fadeOut(tween(55, easing = FastOutSlowInEasing)) +
                            slideOutVertically(tween(55, easing = FastOutSlowInEasing)) { -it / 6 })
                },
                label = "Row1CenterContent"
            ) { mode ->
                when (mode) {
                    Row1CenterMode.SELECTION_ACTIONS -> {
                        if (selectionCount != null) {
                            SelectionCountLabel(
                                count = selectionCount,
                                palette = palette,
                                modifier = Modifier.fillMaxSize(),
                                contentAlignment = Alignment.Center
                            )
                        } else {
                            Spacer(modifier = Modifier.fillMaxSize())
                        }
                    }
                    Row1CenterMode.READING_AND_ASSIST -> {
                        ReadingAndAssistContentRow(
                            reading = currentSurface,
                            assist = aiAssistResult.takeIf { keyboardMode != KeyboardMode.ENGLISH },
                            correctionApplied = aiAssistAdoption != AiAssistAdoption.None,
                            palette = palette,
                            onAdopt = onAdoptAiAssist,
                            onUndo = { imeService.revertAiAssist() },
                            cursor = currentCursor,
                            onCommitReading = if (translation.active || aiAssistAdoption == AiAssistAdoption.Automatic) {
                                null
                            } else {
                                ({ imeService.commitReadingAsIs() })
                            },
                            onConfirmAppliedCorrection = if (aiAssistAdoption == AiAssistAdoption.Automatic) {
                                ({ imeService.confirmAppliedTypoCorrection() })
                            } else {
                                null
                            },
                            appliedCorrection = appliedCorrectionDisplay
                        )
                    }
                    Row1CenterMode.CLIPBOARD_SUGGESTIONS -> {
                        Row(
                            modifier = Modifier.fillMaxSize(),
                            verticalAlignment = Alignment.CenterVertically
                        ) {
                            ClipboardSuggestionStrip(
                                suggestions = suggestions,
                                chipColor = actionKeyBg.copy(alpha = 0.9f),
                                textColor = textColor,
                                palette = palette,
                                onSelect = { entry -> onClipboardPaste(entry, true) },
                                modifier = Modifier
                                    .weight(1f)
                                    .fillMaxHeight()
                            )
                            Box(
                                modifier = Modifier
                                    .padding(start = 2.dp)
                                    .size(28.dp)
                                    .clip(RoundedCornerShape(8.dp))
                                    .semantics {
                                        role = Role.Button
                                        contentDescription = "クリップボード候補を閉じる"
                                    }
                                    .pointerDownHaptic()
                                    .clickable { imeService.dismissClipboardSuggestions(suggestions) },
                                contentAlignment = Alignment.Center
                            ) {
                                Icon(
                                    imageVector = Icons.Default.Close,
                                    contentDescription = null,
                                    tint = palette.textSecondary,
                                    modifier = Modifier.size(16.dp)
                                )
                            }
                        }
                    }
                    Row1CenterMode.IDLE_ACTIONS -> {
                        Row(
                            modifier = Modifier.fillMaxSize(),
                            horizontalArrangement = Arrangement.spacedBy(4.dp, Alignment.End),
                            verticalAlignment = Alignment.CenterVertically
                        ) {
                            if (imeService.canReconvertSelection() &&
                                TopBarAction.RECONVERT !in topBarConfig.bottomActions
                            ) {
                                Text(
                                    "再変換",
                                    color = palette.primaryAccentSoft,
                                    fontSize = 12.sp,
                                    modifier = Modifier
                                        .pointerDownHaptic()
                                        .clickable { imeService.reconvertSelection() }
                                        .padding(horizontal = 6.dp)
                                )
                            }
                            for (action in topBarConfig.bottomActions) {
                                if (isActionVisible(action)) {
                                    TopBarActionButton(
                                        action = action,
                                        visible = true,
                                        isAnchor = false,
                                        activeTab = activeTab,
                                        placementMode = placementMode,
                                        quickMenuMode = quickMenuMode,
                                        currentLayout = imeService.japaneseLayoutState.value,
                                        translationModelReady = imeService.translationModelReadyState.value,
                                        translationActive = translation.active,
                                        palette = palette,
                                        actionKeyBg = actionKeyBg,
                                        accentColor = accentColor,
                                        onClick = { executeTopBarAction(action) }
                                    )
                                }
                            }
                        }
                    }
                }
            }
        }

        if (rightVisible) {
            Box(
                modifier = Modifier
                    .width(tabWidthDp)
                    .fillMaxHeight()
                    .padding(horizontal = 7.dp),
                contentAlignment = Alignment.Center
            ) {
                TopBarActionButton(
                    action = topBarConfig.topRight,
                    visible = true,
                    isAnchor = true,
                    activeTab = activeTab,
                    placementMode = placementMode,
                    quickMenuMode = quickMenuMode,
                    currentLayout = imeService.japaneseLayoutState.value,
                    translationModelReady = imeService.translationModelReadyState.value,
                    translationActive = translation.active,
                    palette = palette,
                    actionKeyBg = actionKeyBg,
                    accentColor = accentColor,
                    onClick = { executeTopBarAction(topBarConfig.topRight) }
                )
            }
        }
    }
}

@Composable
private fun TopBarActionButton(
    action: TopBarAction,
    visible: Boolean,
    isAnchor: Boolean,
    activeTab: KeyboardTab,
    placementMode: KeyboardPlacementMode,
    quickMenuMode: KeyboardOverlayMenuMode,
    currentLayout: JapaneseInputLayout,
    translationModelReady: Boolean,
    translationActive: Boolean = false,
    palette: ZeroConPalette,
    actionKeyBg: Color,
    accentColor: Color,
    onClick: () -> Unit
) {
    if (!visible) {
        if (isAnchor) {
            Spacer(modifier = Modifier.size(38.dp, 30.dp))
        }
        return
    }
    val shape = RoundedCornerShape(8.dp)
    val isActive = when (action) {
        TopBarAction.CLIPBOARD -> activeTab == KeyboardTab.CLIPBOARD
        TopBarAction.EMOJI -> activeTab == KeyboardTab.EMOJI
        TopBarAction.SYMBOLS -> activeTab == KeyboardTab.SYMBOLS
        TopBarAction.MENU -> quickMenuMode == KeyboardOverlayMenuMode.QUICK_MENU ||
            placementMode != KeyboardPlacementMode.STANDARD
        TopBarAction.PLACEMENT -> quickMenuMode == KeyboardOverlayMenuMode.PLACEMENT_ONLY ||
            placementMode != KeyboardPlacementMode.STANDARD
        TopBarAction.TRANSLATE -> translationActive
        else -> false
    }
    val bgColor = when {
        isActive -> palette.primaryAccent.copy(alpha = 0.18f)
        !isAnchor && (action == TopBarAction.SELECT_ALL || action == TopBarAction.COPY ||
            action == TopBarAction.PASTE || action == TopBarAction.RECONVERT ||
            action == TopBarAction.SWITCH_LAYOUT) -> actionKeyBg.copy(alpha = 0.50f)
        else -> Color.Transparent
    }
    val iconTint = when {
        isActive -> palette.primaryAccent
        action == TopBarAction.TRANSLATE -> if (translationModelReady) accentColor else palette.textMuted
        else -> palette.textSecondary
    }
    val sizeModifier = if (isAnchor) {
        Modifier.size(38.dp, 30.dp)
    } else if (action == TopBarAction.SELECT_ALL || action == TopBarAction.COPY ||
        action == TopBarAction.PASTE || action == TopBarAction.RECONVERT ||
        action == TopBarAction.SWITCH_LAYOUT
    ) {
        Modifier.height(28.dp).padding(horizontal = 0.dp)
    } else {
        Modifier.size(36.dp, 28.dp)
    }

    Box(
        modifier = sizeModifier
            .clip(shape)
            .background(bgColor)
            .semantics(mergeDescendants = true) {
                role = Role.Button
                contentDescription = action.label
            }
            .pointerDownHaptic()
            .clickable(onClick = onClick)
            .then(
                if (!isAnchor && (action == TopBarAction.SELECT_ALL || action == TopBarAction.COPY ||
                        action == TopBarAction.PASTE || action == TopBarAction.RECONVERT ||
                        action == TopBarAction.SWITCH_LAYOUT)
                ) {
                    Modifier.padding(horizontal = 8.dp)
                } else {
                    Modifier
                }
            ),
        contentAlignment = Alignment.Center
    ) {
        when (action) {
            TopBarAction.CLIPBOARD -> Icon(
                painter = painterResource(R.drawable.ic_clipboard),
                contentDescription = null,
                tint = iconTint,
                modifier = Modifier.size(19.dp)
            )
            TopBarAction.EMOJI -> Icon(
                imageVector = Icons.Default.Mood,
                contentDescription = null,
                tint = iconTint,
                modifier = Modifier.size(19.dp)
            )
            TopBarAction.SYMBOLS -> Text(
                text = "!?#",
                color = iconTint,
                fontSize = 12.sp,
                fontWeight = FontWeight.SemiBold,
                maxLines = 1,
                softWrap = false
            )
            TopBarAction.MENU -> Icon(
                imageVector = Icons.Default.Menu,
                contentDescription = null,
                tint = iconTint,
                modifier = Modifier.size(19.dp)
            )
            TopBarAction.SETTINGS -> Icon(
                imageVector = Icons.Default.Settings,
                contentDescription = null,
                tint = iconTint,
                modifier = Modifier.size(18.dp)
            )
            TopBarAction.SWITCH_LAYOUT -> {
                if (isAnchor) {
                    Icon(
                        imageVector = Icons.Default.Sync,
                        contentDescription = null,
                        tint = iconTint,
                        modifier = Modifier.size(18.dp)
                    )
                } else {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Icon(
                            imageVector = Icons.Default.Sync,
                            contentDescription = null,
                            tint = palette.primaryAccentSoft,
                            modifier = Modifier.size(14.dp)
                        )
                        Spacer(modifier = Modifier.width(3.dp))
                        Text(
                            text = if (currentLayout == JapaneseInputLayout.FLICK_12KEY) "QWERTY" else "12キー",
                            color = palette.textSecondary,
                            fontSize = 11.sp,
                            fontWeight = FontWeight.SemiBold,
                            maxLines = 1,
                            softWrap = false
                        )
                    }
                }
            }
            TopBarAction.PLACEMENT -> Icon(
                painter = placementMode.iconPainter(),
                contentDescription = null,
                tint = iconTint,
                modifier = Modifier.size(19.dp)
            )
            TopBarAction.SELECT_ALL -> {
                if (isAnchor) {
                    Icon(
                        imageVector = Icons.Default.SelectAll,
                        contentDescription = null,
                        tint = iconTint,
                        modifier = Modifier.size(19.dp)
                    )
                } else {
                    Text(
                        text = "全選択",
                        color = palette.textPrimary,
                        fontSize = 11.sp,
                        fontWeight = FontWeight.Medium,
                        maxLines = 1,
                        softWrap = false
                    )
                }
            }
            TopBarAction.COPY -> {
                if (isAnchor) {
                    Icon(
                        imageVector = Icons.Default.ContentCopy,
                        contentDescription = null,
                        tint = iconTint,
                        modifier = Modifier.size(18.dp)
                    )
                } else {
                    Text(
                        text = "コピー",
                        color = palette.textPrimary,
                        fontSize = 11.sp,
                        fontWeight = FontWeight.Medium,
                        maxLines = 1,
                        softWrap = false
                    )
                }
            }
            TopBarAction.PASTE -> {
                if (isAnchor) {
                    Icon(
                        imageVector = Icons.Default.ContentPaste,
                        contentDescription = null,
                        tint = iconTint,
                        modifier = Modifier.size(18.dp)
                    )
                } else {
                    Text(
                        text = "貼付",
                        color = palette.textPrimary,
                        fontSize = 11.sp,
                        fontWeight = FontWeight.Medium,
                        maxLines = 1,
                        softWrap = false
                    )
                }
            }
            TopBarAction.TRANSLATE -> Icon(
                imageVector = Icons.Default.Translate,
                contentDescription = null,
                tint = iconTint,
                modifier = Modifier.size(19.dp)
            )
            TopBarAction.RECONVERT -> {
                if (isAnchor) {
                    Icon(
                        imageVector = Icons.Default.Refresh,
                        contentDescription = null,
                        tint = iconTint,
                        modifier = Modifier.size(18.dp)
                    )
                } else {
                    Text(
                        text = "再変換",
                        color = palette.primaryAccentSoft,
                        fontSize = 11.sp,
                        fontWeight = FontWeight.Medium,
                        maxLines = 1,
                        softWrap = false
                    )
                }
            }
            TopBarAction.NONE -> Unit
        }
    }
}

@OptIn(ExperimentalAnimationApi::class)
@Composable
private fun BoxScope.KeyboardPlacementMenuOverlay(
    visible: Boolean,
    topOffset: Dp,
    activeMode: KeyboardPlacementMode,
    canSplit: Boolean,
    palette: ZeroConPalette,
    showFullMenu: Boolean = true,
    currentLayout: JapaneseInputLayout = JapaneseInputLayout.FLICK_12KEY,
    privateMode: Boolean = false,
    onToggleLayout: () -> Unit = {},
    onOpenSettings: () -> Unit = {},
    onSelect: (KeyboardPlacementMode) -> Unit,
    onDismiss: () -> Unit
) {
    val returnToStandard = stringResource(R.string.keyboard_placement_return_to_standard)
    AnimatedVisibility(
        visible = visible,
        enter = fadeIn(tween(70, easing = FastOutSlowInEasing)),
        exit = fadeOut(tween(55, easing = FastOutSlowInEasing)),
        modifier = Modifier
            .matchParentSize()
            .zIndex(98f)
    ) {
        Box(
            modifier = Modifier
                .fillMaxSize()
                .clickable(
                    interactionSource = remember { MutableInteractionSource() },
                    indication = null,
                    onClick = onDismiss
                )
        ) {
            Surface(
                shape = RoundedCornerShape(12.dp),
                color = palette.surface,
                shadowElevation = 8.dp,
                border = BorderStroke(1.dp, palette.borderSubtle),
                modifier = Modifier
                    .align(Alignment.TopEnd)
                    .padding(top = topOffset, end = 8.dp, bottom = 6.dp)
                    .widthIn(min = 216.dp, max = 272.dp)
                    .animateEnterExit(
                        enter = scaleIn(
                            animationSpec = tween(85, easing = FastOutSlowInEasing),
                            initialScale = 0.92f,
                            transformOrigin = TransformOrigin(0.95f, 0f)
                        ),
                        exit = scaleOut(
                            animationSpec = tween(60, easing = FastOutSlowInEasing),
                            targetScale = 0.94f,
                            transformOrigin = TransformOrigin(0.95f, 0f)
                        )
                    )
                    .clickable(
                        interactionSource = remember { MutableInteractionSource() },
                        indication = null,
                        onClick = {}
                    )
            ) {
                Column(
                    modifier = Modifier
                        .verticalScroll(rememberScrollState())
                        .padding(vertical = 3.dp)
                ) {
                    if (showFullMenu) {
                        val nextLayoutLabel = if (currentLayout == JapaneseInputLayout.FLICK_12KEY) "QWERTY に切替" else "12キー に切替"
                        val currentLayoutLabel = if (currentLayout == JapaneseInputLayout.FLICK_12KEY) "現在: 12キー" else "現在: QWERTY"
                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
                                .pointerDownHaptic()
                                .clickable(role = Role.Button, onClick = onToggleLayout)
                                .padding(horizontal = 12.dp, vertical = 7.dp),
                            verticalAlignment = Alignment.CenterVertically
                        ) {
                            Icon(
                                imageVector = Icons.Default.Sync,
                                contentDescription = null,
                                tint = palette.primaryAccentSoft,
                                modifier = Modifier.size(19.dp)
                            )
                            Spacer(modifier = Modifier.width(10.dp))
                            Column(modifier = Modifier.weight(1f)) {
                                Text(
                                    text = nextLayoutLabel,
                                    color = palette.textPrimary,
                                    fontSize = 13.5.sp,
                                    maxLines = 1
                                )
                                Text(
                                    text = currentLayoutLabel,
                                    color = palette.textMuted,
                                    fontSize = 10.5.sp,
                                    maxLines = 1
                                )
                            }
                        }
                        HorizontalDivider(color = palette.borderSubtle.copy(alpha = 0.6f))
                    }
                    for (mode in listOf(KeyboardPlacementMode.FLOATING, KeyboardPlacementMode.ONE_HANDED, KeyboardPlacementMode.SPLIT)) {
                        val selected = mode == activeMode
                        val enabled = mode != KeyboardPlacementMode.SPLIT || canSplit
                        val textColor = if (enabled) palette.textPrimary else palette.textMuted
                        val iconTint = when {
                            !enabled -> palette.textMuted
                            selected -> palette.primaryAccent
                            else -> palette.textSecondary
                        }
                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
                                .semantics {
                                    this.selected = selected
                                    if (selected) onClick(label = returnToStandard, action = null)
                                }
                                .clickable(enabled = enabled, role = Role.Button) {
                                    onSelect(mode.toggle(activeMode))
                                }
                                .padding(horizontal = 12.dp, vertical = 7.dp),
                            verticalAlignment = Alignment.CenterVertically
                        ) {
                            Icon(
                                painter = mode.iconPainter(),
                                contentDescription = null,
                                tint = iconTint,
                                modifier = Modifier.size(19.dp)
                            )
                            Spacer(modifier = Modifier.width(10.dp))
                            Column(modifier = Modifier.weight(1f)) {
                                Text(
                                    text = stringResource(mode.label),
                                    color = textColor,
                                    fontSize = 13.5.sp,
                                    maxLines = 1
                                )
                                if (!enabled) {
                                    Text(
                                        text = stringResource(R.string.keyboard_placement_split_requirement),
                                        color = palette.textMuted,
                                        fontSize = 10.5.sp
                                    )
                                }
                            }
                            if (selected) {
                                Spacer(modifier = Modifier.width(8.dp))
                                Text(
                                    text = returnToStandard,
                                    color = palette.primaryAccent,
                                    fontSize = 11.5.sp,
                                    fontWeight = FontWeight.SemiBold,
                                    maxLines = 1
                                )
                            }
                        }
                    }
                    if (showFullMenu) {
                        HorizontalDivider(color = palette.borderSubtle.copy(alpha = 0.6f))
                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
                                .pointerDownHaptic()
                                .clickable(role = Role.Button, onClick = onOpenSettings)
                                .padding(horizontal = 12.dp, vertical = 7.dp),
                            verticalAlignment = Alignment.CenterVertically
                        ) {
                            Icon(
                                imageVector = Icons.Default.Settings,
                                contentDescription = null,
                                tint = palette.textSecondary,
                                modifier = Modifier.size(19.dp)
                            )
                            Spacer(modifier = Modifier.width(10.dp))
                            Text(
                                text = if (privateMode) {
                                    "${stringResource(R.string.private_mode_active)} / 設定"
                                } else {
                                    "ZeroCon AI 設定"
                                },
                                color = palette.textPrimary,
                                fontSize = 13.5.sp,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis
                            )
                        }
                    }
                }
            }
        }
    }
}

@Composable
fun OneHandedSideRail(
    modifier: Modifier,
    actionKeyBg: Color,
    textColor: Color,
    palette: ZeroConPalette,
    isLeftAligned: Boolean,
    onFlipSide: () -> Unit,
    onExitOneHanded: () -> Unit
) {
    BoxWithConstraints(modifier) {
        // A one-handed keyboard near 95% leaves only a narrow strip for the rail, so the
        // buttons drop their labels and tighten their padding to stay inside it.
        val compact = maxWidth < 48.dp
        val iconSize = if (compact) 14.dp else 18.dp
        val swapIconSize = if (compact) 14.dp else 20.dp
        val horizontalPadding = if (compact) 1.dp else 4.dp
        val verticalPadding = if (compact) 3.dp else 6.dp
        Column(
            modifier = Modifier
                .fillMaxSize()
                .padding(horizontal = horizontalPadding, vertical = verticalPadding),
            verticalArrangement = Arrangement.spacedBy(if (compact) 4.dp else 8.dp)
        ) {
            KeyCapFrame(
                modifier = Modifier
                    .fillMaxWidth()
                    .weight(1f)
                    .semantics(mergeDescendants = true) {
                        role = Role.Button
                        contentDescription = "全幅に戻す"
                    }
                    .pointerDownHaptic()
                    .clickable(onClick = onExitOneHanded),
                visualPadding = PaddingValues(0.dp),
                baseColor = actionKeyBg,
                isPressed = false,
                isModifier = true,
                palette = palette
            ) {
                Column(
                    horizontalAlignment = Alignment.CenterHorizontally,
                    verticalArrangement = Arrangement.spacedBy(2.dp)
                ) {
                    Icon(
                        imageVector = Icons.Default.OpenInFull,
                        contentDescription = null,
                        tint = textColor,
                        modifier = Modifier.size(iconSize)
                    )
                    if (!compact) {
                        Text(
                            text = "全幅",
                            color = textColor,
                            fontSize = 10.sp,
                            fontWeight = FontWeight.Medium,
                            maxLines = 1
                        )
                    }
                }
            }
            KeyCapFrame(
                modifier = Modifier
                    .fillMaxWidth()
                    .weight(1f)
                    .semantics(mergeDescendants = true) {
                        role = Role.Button
                        contentDescription = if (isLeftAligned) "右寄せに切り替え" else "左寄せに切り替え"
                    }
                    .pointerDownHaptic()
                    .clickable(onClick = onFlipSide),
                visualPadding = PaddingValues(0.dp),
                baseColor = actionKeyBg,
                isPressed = false,
                isModifier = true,
                palette = palette
            ) {
                Column(
                    horizontalAlignment = Alignment.CenterHorizontally,
                    verticalArrangement = Arrangement.spacedBy(2.dp)
                ) {
                    Icon(
                        imageVector = Icons.Default.SwapHoriz,
                        contentDescription = null,
                        tint = palette.primaryAccentSoft,
                        modifier = Modifier.size(swapIconSize)
                    )
                    if (!compact) {
                        Text(
                            text = if (isLeftAligned) "右へ" else "左へ",
                            color = textColor,
                            fontSize = 10.sp,
                            fontWeight = FontWeight.Medium,
                            maxLines = 1
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun TranslationStatusBar(
    state: TranslationUiState,
    palette: ZeroConPalette,
    onCommit: () -> Unit,
    onClose: () -> Unit
) {
    val text = when (state.status) {
        TranslationStatus.READY -> "${TranslationText.targetLabel(state.target)}: ${state.output}"
        TranslationStatus.LOADING -> state.message ?: "翻訳モデルを読み込み中…"
        TranslationStatus.TRANSLATING -> "翻訳中… ${state.source}"
        TranslationStatus.ERROR -> state.message ?: "翻訳に失敗しました"
        TranslationStatus.IDLE -> if (state.source.isEmpty()) "翻訳モード: 入力を開始" else "翻訳待ち"
    }
    val color = when (state.status) {
        TranslationStatus.READY -> palette.textPrimary
        TranslationStatus.ERROR -> palette.textSecondary
        else -> palette.primaryAccentSoft
    }
    Row(
        modifier = Modifier.fillMaxSize().padding(start = 8.dp, end = 4.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        Text(
            text = text,
            color = color,
            fontSize = 12.sp,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f)
        )
        if (state.status == TranslationStatus.READY) {
            Text(
                text = "確定",
                color = palette.primaryAccentSoft,
                fontSize = 12.sp,
                fontWeight = FontWeight.Bold,
                modifier = Modifier.pointerDownHaptic().clickable(onClick = onCommit).padding(horizontal = 8.dp)
            )
        }
        Text(
            text = "×",
            color = palette.textSecondary,
            fontSize = 18.sp,
            modifier = Modifier.pointerDownHaptic().clickable(onClick = onClose).padding(horizontal = 8.dp)
        )
    }
}

@Composable
private fun SelectionTranslationStatusBar(
    state: SelectionTranslationState,
    palette: ZeroConPalette,
    onInsert: () -> Unit,
    onCopy: () -> Unit,
    onClose: () -> Unit
) {
    val text = when (state.status) {
        TranslationStatus.READY -> "${TranslationText.targetLabel(state.target)}: ${state.output}"
        TranslationStatus.LOADING -> "翻訳モデルを読み込み中…"
        TranslationStatus.TRANSLATING -> "選択範囲を翻訳中…"
        TranslationStatus.ERROR -> state.message ?: "翻訳に失敗しました"
        TranslationStatus.IDLE -> "選択翻訳"
    }
    val color = when (state.status) {
        TranslationStatus.READY -> palette.textPrimary
        TranslationStatus.ERROR -> palette.textSecondary
        else -> palette.primaryAccentSoft
    }
    Row(
        modifier = Modifier.fillMaxSize().padding(start = 8.dp, end = 4.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        Text(
            text = text,
            color = color,
            fontSize = 12.sp,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f)
        )
        if (state.status == TranslationStatus.READY) {
            Text(
                text = "挿入",
                color = palette.primaryAccentSoft,
                fontSize = 12.sp,
                fontWeight = FontWeight.Bold,
                modifier = Modifier.pointerDownHaptic().clickable(onClick = onInsert).padding(horizontal = 7.dp)
            )
            Text(
                text = "コピー",
                color = palette.textSecondary,
                fontSize = 12.sp,
                modifier = Modifier.pointerDownHaptic().clickable(onClick = onCopy).padding(horizontal = 7.dp)
            )
        }
        Text(
            text = "×",
            color = palette.textSecondary,
            fontSize = 18.sp,
            modifier = Modifier.pointerDownHaptic().clickable(onClick = onClose).padding(horizontal = 8.dp)
        )
    }
}

@Composable
fun ShiftKeyButton(
    isShifted: Boolean,
    isLocked: Boolean,
    bgColor: Color,
    modifier: Modifier = Modifier,
    visualPadding: PaddingValues = PaddingValues(horizontal = 2.5.dp, vertical = 2.dp),
    palette: ZeroConPalette = LocalZeroConPalette.current,
    fillAvailableHeight: Boolean = false,
    onBeforePress: () -> Unit = {},
    onClick: () -> Unit
) {
    val activeBg = when {
        isLocked -> palette.primaryAccent
        isShifted -> lerp(bgColor, palette.primaryAccent, if (palette.isDark) 0.44f else 0.28f)
        else -> bgColor
    }
    val tint = when {
        isLocked -> palette.onAccent
        isShifted -> palette.textPrimary
        else -> palette.textSecondary
    }
    val heightModifier = if (fillAvailableHeight) Modifier.fillMaxHeight() else Modifier.height(LocalKeyboardKeyHeight.current)
    KeyboardActionKey(
        modifier = modifier
            .then(heightModifier)
            .semantics {
                stateDescription = when {
                    isLocked -> "大文字固定"
                    isShifted -> "次の1文字だけ大文字"
                    else -> "小文字"
                }
            },
        visualPadding = visualPadding,
        baseColor = activeBg,
        isAccent = isLocked,
        isModifier = !isLocked,
        onBeforePress = onBeforePress,
        onClick = onClick
    ) {
        Icon(
            imageVector = if (isLocked) Icons.Default.KeyboardCapslock else Icons.Default.ArrowUpward,
            contentDescription = "Shift",
            tint = tint,
            modifier = Modifier.size(24.dp)
        )
    }
}

@Composable
fun RepeatingIconButton(
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    initialDelayMs: Long = 350L,
    repeatIntervalMs: Long = 50L,
    visualPadding: PaddingValues? = null,
    cornerRadius: Dp? = null,
    baseColor: Color? = null,
    isModifier: Boolean = true,
    palette: ZeroConPalette = LocalZeroConPalette.current,
    onBeforePress: () -> Unit = {},
    hapticOnPress: Boolean = true,
    enableSwipeDelete: Boolean = false,
    contentDescription: String? = null,
    content: @Composable () -> Unit
) {
    val currentOnClick by rememberUpdatedState(onClick)
    val currentOnBeforePress by rememberUpdatedState(onBeforePress)
    val haptic by rememberUpdatedState(LocalOnKeyPressHaptic.current)
    val swipeDeleteCallbacks by rememberUpdatedState(if (enableSwipeDelete) LocalBackspaceSwipeDelete.current else null)
    val bordersEnabled = LocalKeyBordersEnabled.current
    val coroutineScope = rememberCoroutineScope()
    val density = LocalDensity.current
    var isPressed by remember { mutableStateOf(false) }

    val useSwipeDelete = enableSwipeDelete && swipeDeleteCallbacks != null

    DisposableEffect(isPressed, useSwipeDelete) {
        var job: Job? = null
        if (isPressed && !useSwipeDelete) {
            job = coroutineScope.launch {
                currentOnClick()
                delay(initialDelayMs)
                var repeatCount = 0
                while (isActive) {
                    currentOnClick()
                    delay(computeRepeatIntervalMs(repeatCount, repeatIntervalMs))
                    repeatCount++
                }
            }
        }
        onDispose {
            job?.cancel()
        }
    }

    val gestureAndSemanticsModifier = modifier
        .semantics(mergeDescendants = true) {
            role = Role.Button
            if (contentDescription != null) {
                this.contentDescription = contentDescription
            }
            onClick {
                currentOnBeforePress()
                currentOnClick()
                true
            }
        }
        .pointerInput(hapticOnPress, useSwipeDelete) {
            val forgivenessPx = with(density) { 12.dp.toPx() }
            val activationPx = with(density) { 24.dp.toPx() }
            val stepPx = with(density) { 18.dp.toPx() }
            awaitEachGesture {
                val down = awaitFirstDown(requireUnconsumed = false)
                down.consume()
                currentOnBeforePress()
                if (hapticOnPress) haptic()
                isPressed = true
                if (!useSwipeDelete) {
                    try {
                        awaitPointerReleaseInBounds(
                            pointerId = down.id,
                            widthPx = size.width.toFloat(),
                            heightPx = size.height.toFloat(),
                            slopForgivenessPx = forgivenessPx
                        )
                    } finally {
                        isPressed = false
                    }
                } else {
                    val callbacks = swipeDeleteCallbacks
                    val tracker = BackspaceSwipeDeleteTracker(
                        originX = down.position.x,
                        activationThresholdPx = activationPx,
                        stepPx = stepPx
                    )
                    var repeatStarted = false
                    var swipeStarted = false
                    val repeatJob = coroutineScope.launch {
                        delay(initialDelayMs)
                        if (!tracker.isActive) {
                            repeatStarted = true
                            currentOnClick()
                            var repeatCount = 0
                            while (isActive && !tracker.isActive) {
                                delay(computeRepeatIntervalMs(repeatCount, repeatIntervalMs))
                                if (!tracker.isActive) {
                                    currentOnClick()
                                    repeatCount++
                                }
                            }
                        }
                    }
                    var releasedNormally = false
                    try {
                        while (true) {
                            val event = awaitPointerEvent()
                            val change = event.changes.firstOrNull { it.id == down.id } ?: break
                            if (!change.pressed) {
                                releasedNormally = !change.isConsumed
                                change.consume()
                                break
                            }
                            if (!repeatStarted && callbacks != null) {
                                val nextSteps = tracker.move(change.position.x)
                                if (nextSteps != null) {
                                    if (!swipeStarted) {
                                        swipeStarted = true
                                        repeatJob.cancel()
                                        callbacks.onStart()
                                    }
                                    callbacks.onStep(nextSteps)
                                }
                                if (tracker.isActive) {
                                    change.consume()
                                }
                            }
                        }
                    } finally {
                        repeatJob.cancel()
                        isPressed = false
                    }
                    if (swipeStarted && callbacks != null) {
                        if (releasedNormally) {
                            callbacks.onCommit(tracker.steps)
                        } else {
                            callbacks.onCancel()
                        }
                    } else if (!repeatStarted && releasedNormally) {
                        currentOnClick()
                    }
                }
            }
        }

    if (baseColor != null) {
        KeyCapFrame(
            modifier = gestureAndSemanticsModifier,
            visualPadding = visualPadding ?: PaddingValues(0.dp),
            cornerRadius = cornerRadius,
            baseColor = baseColor,
            isPressed = isPressed,
            isModifier = isModifier,
            bordersEnabled = bordersEnabled,
            palette = palette
        ) {
            content()
        }
    } else {
        Box(
            modifier = gestureAndSemanticsModifier,
            contentAlignment = Alignment.Center
        ) {
            content()
        }
    }
}

@Composable
fun Aa1Button(
    mode: KeyboardMode,
    modifier: Modifier = Modifier,
    actionKeyBg: Color,
    fillAvailableHeight: Boolean = false,
    matchEnterStyle: Boolean = false,
    visualPadding: PaddingValues? = null,
    palette: ZeroConPalette = LocalZeroConPalette.current,
    onBeforePress: () -> Unit = {},
    onSwitchMode: (FlickDirection) -> Unit
) {
    val activeColor = palette.textPrimary
    val dimColor = palette.textMuted.copy(alpha = 0.72f)
    val resolvedPadding = visualPadding ?: if (fillAvailableHeight) {
        PaddingValues(horizontal = 3.dp, vertical = 2.5.dp)
    } else {
        PaddingValues(horizontal = 2.5.dp, vertical = 2.dp)
    }
    val heightModifier = if (fillAvailableHeight) Modifier.fillMaxHeight() else Modifier.height(LocalKeyboardKeyHeight.current)
    val resolvedCornerRadius = if (matchEnterStyle) {
        LocalKeyboardTheme.current.keySurface.enterCornerRadiusDp.dp
    } else {
        null
    }
    ModeSwitchActionKey(
        mode = mode,
        modifier = modifier.then(heightModifier),
        visualPadding = resolvedPadding,
        cornerRadius = resolvedCornerRadius,
        baseColor = actionKeyBg,
        palette = palette,
        contentDescription = "入力モード:" + mode.label,
        onBeforePress = onBeforePress,
        onFlick = onSwitchMode,
        onClick = { onSwitchMode(FlickDirection.CENTER) }
    ) {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.Center
        ) {
            Text(
                text = "あ",
                color = if (mode == KeyboardMode.JAPANESE) activeColor else dimColor,
                fontSize = 16.sp,
                fontWeight = if (mode == KeyboardMode.JAPANESE) FontWeight.Bold else FontWeight.Normal
            )
            Text(
                text = "a",
                color = if (mode == KeyboardMode.ENGLISH) activeColor else dimColor,
                fontSize = 14.sp,
                fontWeight = if (mode == KeyboardMode.ENGLISH) FontWeight.Bold else FontWeight.Normal
            )
            Text(
                text = "1",
                color = if (mode == KeyboardMode.NUMERIC) activeColor else dimColor,
                fontSize = 14.sp,
                fontWeight = if (mode == KeyboardMode.NUMERIC) FontWeight.Bold else FontWeight.Normal
            )
        }
    }
}

internal data class QwertyCharKeySpec(
    val id: String,
    val normalChar: Char,
    val shiftedChar: Char,
    val normalUpFlickChar: Char? = null,
    val shiftedUpFlickChar: Char? = null,
    val keyWeight: Float = 1f,
    val baseColor: Color,
    val fontSize: androidx.compose.ui.unit.TextUnit = 18.sp,
    val visualStartSpacerWeight: Float = 0f,
    val visualEndSpacerWeight: Float = 0f
) {
    fun charFor(shifted: Boolean): Char = if (shifted) shiftedChar else normalChar
    fun upFlickFor(shifted: Boolean): Char? = if (shifted) shiftedUpFlickChar else normalUpFlickChar
}

@Stable
internal class QwertyTouchHost(
    val tracker: QwertyTouchTracker = QwertyTouchTracker()
) {
    var rootCoordinates by mutableStateOf<LayoutCoordinates?>(null)
    var visualState by mutableStateOf(tracker.visualState)
    val specsById = HashMap<String, QwertyCharKeySpec>()
    val supportsUpFlickById = HashMap<String, Boolean>()
    val hitCoordsById = HashMap<String, LayoutCoordinates>()
    val visualCoordsById = HashMap<String, LayoutCoordinates>()
    val hitRects = HashMap<String, KeyRect>()
    val visualRects = mutableStateMapOf<String, KeyRect>()
    val longPressJobs = HashMap<Long, Job>()
    private data class QwertyTargetMeta(val rect: KeyRect, val supportsUpFlick: Boolean, val primaryChar: Char?)
    private val targetMetaById = HashMap<String, QwertyTargetMeta>()

    fun registerHitCoords(spec: QwertyCharKeySpec, supportsUpFlick: Boolean, coords: LayoutCoordinates) {
        specsById[spec.id] = spec
        supportsUpFlickById[spec.id] = supportsUpFlick
        hitCoordsById[spec.id] = coords
        recomputeTarget(spec.id)
    }

    fun registerVisualCoords(specId: String, coords: LayoutCoordinates) {
        visualCoordsById[specId] = coords
        recomputeVisualRect(specId)
    }

    fun unregister(specId: String) {
        specsById.remove(specId)
        supportsUpFlickById.remove(specId)
        hitCoordsById.remove(specId)
        visualCoordsById.remove(specId)
        hitRects.remove(specId)
        targetMetaById.remove(specId)
        visualRects.remove(specId)
        tracker.removeTarget(specId)
    }

    fun recomputeAll() {
        for (id in hitCoordsById.keys.toList()) {
            recomputeTarget(id)
        }
        for (id in visualCoordsById.keys.toList()) {
            recomputeVisualRect(id)
        }
    }

    private fun recomputeTarget(specId: String) {
        val root = rootCoordinates ?: return
        val coords = hitCoordsById[specId] ?: return
        if (!root.isAttached || !coords.isAttached) return
        val tl = try { root.localPositionOf(coords, Offset.Zero) } catch (_: IllegalStateException) { return }
        val rect = KeyRect(tl.x, tl.y, tl.x + coords.size.width, tl.y + coords.size.height)
        val supportsFlick = supportsUpFlickById[specId] == true
        val primary = specsById[specId]?.normalChar
        val meta = QwertyTargetMeta(rect, supportsFlick, primary)
        if (targetMetaById[specId] == meta) return
        targetMetaById[specId] = meta
        hitRects[specId] = rect
        tracker.upsertTarget(
            QwertyKeyTarget(
                id = specId,
                hitRect = rect,
                supportsUpFlick = supportsFlick,
                primaryChar = primary
            )
        )
    }

    private fun recomputeVisualRect(specId: String) {
        val root = rootCoordinates ?: return
        val coords = visualCoordsById[specId] ?: return
        if (!root.isAttached || !coords.isAttached) return
        val tl = try { root.localPositionOf(coords, Offset.Zero) } catch (_: IllegalStateException) { return }
        val rect = KeyRect(tl.x, tl.y, tl.x + coords.size.width, tl.y + coords.size.height)
        if (visualRects[specId] != rect) {
            visualRects[specId] = rect
        }
    }

    fun cancelLongPressJob(pointerId: Long) {
        longPressJobs.remove(pointerId)?.cancel()
    }

    fun cancelAllLongPressJobs() {
        for (job in longPressJobs.values) {
            job.cancel()
        }
        longPressJobs.clear()
    }

    fun clearAndCancelAll() {
        cancelAllLongPressJobs()
        tracker.reset()
        visualState = tracker.visualState
    }

    fun flushAll(
        onCommitChar: (Char) -> Unit,
        onCommitWithBias: ((Char, TouchKeyBias?) -> Unit)? = null,
        onCommitLiteralChar: ((Char, TouchKeyBias?) -> Unit)? = null
    ) {
        val commits = tracker.flushAllPending()
        if (commits.isNotEmpty()) {
            cancelAllLongPressJobs()
            for (commit in commits) {
                dispatchCommit(commit, onCommitChar, onCommitWithBias, onCommitLiteralChar)
            }
            visualState = tracker.visualState
        }
    }

    fun dispatchCommit(
        commit: QwertyTouchEffect.CommitKey,
        onCommitChar: (Char) -> Unit,
        onCommitWithBias: ((Char, TouchKeyBias?) -> Unit)? = null,
        onCommitLiteralChar: ((Char, TouchKeyBias?) -> Unit)? = null
    ) {
        val spec = specsById[commit.keyId] ?: return
        val shifted = commit.shiftState.isShifted
        val isSecondary = commit.upFlick || commit.longPress
        val secondaryChar = if (isSecondary) spec.upFlickFor(shifted) else null
        val ch = secondaryChar ?: spec.charFor(shifted)
        val swipeBias = if (secondaryChar != null) {
            val originKey = spec.normalChar.lowercaseChar()
            if (originKey in 'a'..'z') {
                TouchKeyBias(typedChar = ch, nearbyChars = listOf(originKey to 1.0f))
            } else {
                null
            }
        } else {
            null
        }
        when {
            secondaryChar != null && onCommitLiteralChar != null -> onCommitLiteralChar(ch, swipeBias)
            secondaryChar != null && onCommitWithBias != null -> onCommitWithBias(ch, swipeBias)
            onCommitWithBias != null && !isSecondary -> onCommitWithBias(ch, commit.touchBias)
            else -> onCommitChar(ch)
        }
    }
}

@Composable
private fun RowScope.QwertyCharacterKeySlot(
    spec: QwertyCharKeySpec,
    isShifted: Boolean,
    supportsUpFlick: Boolean,
    visualPadding: PaddingValues,
    textColor: Color,
    palette: ZeroConPalette,
    host: QwertyTouchHost,
    onAccessibleCommit: (Char) -> Unit
) {
    val displayChar = spec.charFor(isShifted)
    val upFlickChar = if (supportsUpFlick) spec.upFlickFor(isShifted) else null
    val displayText = displayChar.toString()
    val upFlickLabel = upFlickChar?.toString()
    val currentDisplayChar by rememberUpdatedState(displayChar)
    val isPressed = spec.id in host.visualState.pressedKeyIds

    DisposableEffect(spec.id) {
        onDispose { host.unregister(spec.id) }
    }

    val outerSemanticsModifier = Modifier
        .weight(spec.keyWeight)
        .fillMaxHeight()
        .onGloballyPositioned { coords ->
            host.registerHitCoords(spec, supportsUpFlick, coords)
        }
        .semantics(mergeDescendants = true) {
            role = Role.Button
            contentDescription = if (upFlickLabel != null) {
                "${displayText}を入力、上フリックで${upFlickLabel}を入力"
            } else {
                "${displayText}を入力"
            }
            onClick {
                onAccessibleCommit(currentDisplayChar)
                true
            }
        }

    val typography = LocalKeyboardTheme.current.typography
    val textShadow = typography.textShadowOrNull()
    val isModifierSlot = spec.baseColor == palette.keyModifier
    val keyCapContent: @Composable BoxScope.() -> Unit = {
        Text(
            text = displayText,
            color = textColor,
            fontSize = spec.fontSize * typography.labelScale,
            fontWeight = FontWeight.Medium,
            textAlign = TextAlign.Center,
            style = androidx.compose.ui.text.TextStyle(shadow = textShadow)
        )
        if (upFlickLabel != null) {
            Text(
                text = upFlickLabel,
                color = typography.hintTextColor.toComposeColor().copy(alpha = 0.72f),
                fontSize = 9.sp,
                fontWeight = FontWeight.Normal,
                modifier = Modifier.align(Alignment.TopEnd).padding(top = 1.dp, end = 3.dp)
            )
        }
    }

    if (spec.visualStartSpacerWeight > 0f || spec.visualEndSpacerWeight > 0f) {
        // Staggered rows (like English QWERTY Row 2) absorb side margins into the edge keys' hitboxes
        // while indenting only the inner visual keycap, eliminating dead side zones without losing alignment.
        Box(modifier = outerSemanticsModifier) {
            Row(modifier = Modifier.fillMaxSize()) {
                if (spec.visualStartSpacerWeight > 0f) {
                    Spacer(modifier = Modifier.weight(spec.visualStartSpacerWeight).fillMaxHeight())
                }
                KeyCapFrame(
                    modifier = Modifier
                        .weight(1f)
                        .fillMaxHeight()
                        .onGloballyPositioned { coords -> host.registerVisualCoords(spec.id, coords) },
                    visualPadding = visualPadding,
                    baseColor = spec.baseColor,
                    isPressed = isPressed,
                    isModifier = isModifierSlot,
                    palette = palette,
                    content = keyCapContent
                )
                if (spec.visualEndSpacerWeight > 0f) {
                    Spacer(modifier = Modifier.weight(spec.visualEndSpacerWeight).fillMaxHeight())
                }
            }
        }
    } else {
        KeyCapFrame(
            modifier = outerSemanticsModifier.onGloballyPositioned { coords ->
                host.registerVisualCoords(spec.id, coords)
            },
            visualPadding = visualPadding,
            baseColor = spec.baseColor,
            isPressed = isPressed,
            isModifier = isModifierSlot,
            palette = palette,
            content = keyCapContent
        )
    }
}

@Composable
private fun QwertyRow(
    modifier: Modifier,
    splitGap: Dp,
    duplicateWidth: Dp = 0.dp,
    duplicate: @Composable RowScope.() -> Unit = {},
    left: @Composable RowScope.() -> Unit,
    right: @Composable RowScope.() -> Unit
) {
    Row(modifier) {
        left()
        if (splitGap > 0.dp) {
            // Measure all original keys as one weighted row, with a fixed cut between the halves.
            Row(Modifier.width(splitGap).fillMaxHeight()) {
                Spacer(
                    Modifier.weight(1f).fillMaxHeight().pointerInput(Unit) {
                        awaitPointerEventScope {
                            while (true) awaitPointerEvent().changes.forEach { it.consume() }
                        }
                    }
                )
                if (duplicateWidth > 0.dp) {
                    Row(Modifier.width(duplicateWidth).fillMaxHeight(), content = duplicate)
                }
            }
        }
        right()
    }
}

@Composable
private fun QwertyCharacterRow(
    modifier: Modifier,
    splitGap: Dp,
    keyCount: Int,
    duplicateWidth: Dp = 0.dp,
    leading: @Composable RowScope.() -> Unit = {},
    trailing: @Composable RowScope.() -> Unit = {},
    character: @Composable RowScope.(index: Int, rightHalf: Boolean) -> Unit
) {
    val splitIndex = QwertySplitLayout.cutAfter(keyCount)
    QwertyRow(
        modifier = modifier,
        splitGap = splitGap,
        duplicateWidth = duplicateWidth,
        duplicate = { character(splitIndex - 1, true) },
        left = {
            leading()
            val endIndex = if (splitGap > 0.dp) splitIndex else keyCount
            for (index in 0 until endIndex) key(index) { character(index, false) }
        },
        right = {
            if (splitGap > 0.dp) {
                for (index in splitIndex until keyCount) {
                    key(index) { character(index, true) }
                }
            }
            trailing()
        }
    )
}

@Suppress("UNUSED_PARAMETER")
@Composable
private fun SharedQwertyLayout(
    isJapanese: Boolean,
    isShifted: Boolean,
    isShiftLocked: Boolean,
    keyBgColor: Color,
    actionKeyBg: Color,
    textColor: Color,
    palette: ZeroConPalette,
    onCommitChar: (Char) -> Unit,
    onShiftToggle: () -> Unit,
    onDelete: () -> Unit,
    onSpace: () -> Unit,
    onLongPressSpace: () -> Unit,
    onEnter: () -> Unit,
    onSwitchMode: (FlickDirection) -> Unit,
    onOpenEmoji: () -> Unit,
    isComposing: Boolean,
    onCursorLeft: () -> Unit,
    onCursorRight: () -> Unit,
    showNumberRow: Boolean,
    splitGap: Dp,
    duplicateMiddleKeys: Boolean,
    nextKeyWeights: Map<Char, Float> = emptyMap(),
    onCommitCharWithBias: ((Char, TouchKeyBias?) -> Unit)? = null,
    onCommitLiteralChar: ((Char, TouchKeyBias?) -> Unit)? = null,
    nextKeyWeightsProvider: (() -> Map<Char, Float>)? = null,
    onToggleJpEn: () -> Unit = {},
    onOpenSymbols: () -> Unit = {},
    layoutProfile: KeyboardLayoutProfile = KeyboardLayoutProfile.ZEROCON
) {
    val qwertySpec = remember(layoutProfile, isJapanese) {
        QwertyLayoutPresets.specFor(layoutProfile, isJapanese)
    }
    val row0Normal = qwertySpec.numberRowNormal
    val row0Shift = qwertySpec.numberRowShift
    val row1 = qwertySpec.row1
    val row2 = qwertySpec.row2
    val row2Staggered = qwertySpec.row2Staggered
    val row3 = qwertySpec.row3

    val isSplit = splitGap > 0.dp
    val duplicateMiddle = isSplit && duplicateMiddleKeys
    val host = remember { QwertyTouchHost() }
    val density = LocalDensity.current
    val scope = rememberCoroutineScope()
    val longPressTimeoutMillis = LocalViewConfiguration.current.longPressTimeoutMillis

    val currentIsShifted by rememberUpdatedState(isShifted)
    val currentIsShiftLocked by rememberUpdatedState(isShiftLocked)
    val currentShowNumberRow by rememberUpdatedState(showNumberRow)
    val currentOnCommitChar by rememberUpdatedState(onCommitChar)
    val currentOnCommitWithBias by rememberUpdatedState(onCommitCharWithBias)
    val currentOnCommitLiteralChar by rememberUpdatedState(onCommitLiteralChar)
    val currentThresholdDp by rememberUpdatedState(LocalFlickThresholdDp.current)
    val currentHaptic by rememberUpdatedState(LocalOnKeyPressHaptic.current)
    val currentDynamicTouchAssistEnabled by rememberUpdatedState(LocalDynamicTouchAssistEnabled.current)
    val currentNextKeyWeights by rememberUpdatedState(nextKeyWeights)
    val currentNextKeyWeightsProvider by rememberUpdatedState(nextKeyWeightsProvider)
    val keyPreviewEnabled = LocalKeyPreviewEnabled.current
    val qwertyLongPressSymbolsEnabled = LocalQwertyLongPressSymbolsEnabled.current
    val commitQuickSymbol = LocalCommitQuickSymbol.current
    var periodPopupState by remember(isJapanese) { mutableStateOf<PeriodPopupOverlayState?>(null) }

    DisposableEffect(host) {
        onDispose { host.clearAndCancelAll() }
    }

    val flushBeforeAction = { host.flushAll(currentOnCommitChar, currentOnCommitWithBias, currentOnCommitLiteralChar) }

    val keySurface = LocalKeyboardTheme.current.keySurface
    val spaceBaseColor = keySurface.spaceKeyFill.toComposeColor()
    fun qwertyRowPadding(
        isTopVisible: Boolean,
        isBottom: Boolean,
        isFirst: Boolean,
        isLast: Boolean
    ): PaddingValues = keyRowVisualPadding(
        isFirstInRow = isFirst,
        isLastInRow = isLast,
        baseHorizontal = keySurface.horizontalGapDp.dp,
        // Keep edge keycaps as wide as their neighbours; the full slot remains tappable.
        edgeExtraHorizontal = 0.dp,
        top = if (isTopVisible) 5.5.dp else keySurface.verticalGapDp.dp,
        bottom = if (isBottom) 7.5.dp else keySurface.verticalGapDp.dp
    )

    fun startLongPressIfNeeded(pointerId: Long, keyId: String) {
        host.cancelLongPressJob(pointerId)
        val spec = host.specsById[keyId] ?: return
        val supportsUpFlick = host.supportsUpFlickById[keyId] == true && spec.normalUpFlickChar != null
        if (!supportsUpFlick) return
        host.longPressJobs[pointerId] = scope.launch {
            delay(longPressTimeoutMillis)
            host.tracker.onLongPressTimeout(pointerId)
            host.visualState = host.tracker.visualState
        }
    }

    BoxWithConstraints(
        modifier = Modifier
            .fillMaxSize()
            .onGloballyPositioned { coords ->
                host.rootCoordinates = coords
                host.recomputeAll()
            }
            .pointerInput(splitGap, duplicateMiddle) {
                try {
                    awaitPointerEventScope {
                        while (true) {
                            val event = awaitPointerEvent(PointerEventPass.Main)
                            val thresholdPx = with(density) { currentThresholdDp.toPx() }
                            val maxSnapPx = with(density) { 18.dp.toPx() }
                            val shiftSnapshot = KeyboardShiftState(
                                mode = when {
                                    currentIsShiftLocked -> KeyboardShiftMode.LOCKED
                                    currentIsShifted -> KeyboardShiftMode.ONCE
                                    else -> KeyboardShiftMode.OFF
                                }
                            )

                            for (change in event.changes) {
                                val pointerId = change.id.value
                                if (change.changedToDown() && !change.isConsumed) {
                                    change.consume()
                                    val activeWeights = if (currentDynamicTouchAssistEnabled) {
                                        currentNextKeyWeightsProvider?.invoke() ?: currentNextKeyWeights
                                    } else {
                                        emptyMap()
                                    }
                                    val maxExpandPx = if (activeWeights.isEmpty()) 0f else with(density) { 7.dp.toPx() }
                                    val effects = host.tracker.onPointerDown(
                                        pointerId = pointerId,
                                        x = change.position.x,
                                        y = change.position.y,
                                        shiftState = shiftSnapshot,
                                        maxSnapDistancePx = maxSnapPx,
                                        nextCharWeights = activeWeights,
                                        maxExpandPx = maxExpandPx
                                    )
                                    for (effect in effects) {
                                        when (effect) {
                                            is QwertyTouchEffect.CommitKey -> {
                                                host.cancelAllLongPressJobs()
                                                host.dispatchCommit(effect, currentOnCommitChar, currentOnCommitWithBias, currentOnCommitLiteralChar)
                                            }
                                            is QwertyTouchEffect.HapticTick -> currentHaptic()
                                        }
                                    }
                                    host.visualState = host.tracker.visualState
                                    val preview = host.visualState.previews[pointerId]
                                    if (preview != null) {
                                        startLongPressIfNeeded(pointerId, preview.keyId)
                                    }
                                } else if (host.tracker.isTrackingPointer(pointerId)) {
                                    if (!change.pressed) {
                                        host.cancelLongPressJob(pointerId)
                                        if (!change.isConsumed) {
                                            change.consume()
                                            val effects = host.tracker.onPointerUp(pointerId)
                                            for (effect in effects) {
                                                if (effect is QwertyTouchEffect.CommitKey) {
                                                    host.dispatchCommit(effect, currentOnCommitChar, currentOnCommitWithBias, currentOnCommitLiteralChar)
                                                }
                                            }
                                        } else {
                                            host.tracker.onPointerCancel(pointerId)
                                        }
                                        host.visualState = host.tracker.visualState
                                    } else {
                                        change.consume()
                                        val beforeKeyId = host.visualState.previews[pointerId]?.keyId
                                        host.tracker.onPointerMove(
                                            pointerId = pointerId,
                                            x = change.position.x,
                                            y = change.position.y,
                                            thresholdPx = thresholdPx
                                        )
                                        val afterPreview = host.visualState.previews[pointerId]
                                        if (afterPreview != null && afterPreview.keyId != beforeKeyId) {
                                            startLongPressIfNeeded(pointerId, afterPreview.keyId)
                                        } else if (afterPreview?.guideExpanded == true) {
                                            host.cancelLongPressJob(pointerId)
                                        }
                                        host.visualState = host.tracker.visualState
                                    }
                                }
                            }
                        }
                    }
                } finally {
                    host.clearAndCancelAll()
                }
            }
    ) {
        val splitSpacing = QwertySplitLayout.spacing(
            constraints.maxWidth, with(density) { splitGap.roundToPx() }, duplicateMiddle
        )
        val cutWidth = with(density) { splitSpacing.cutWidthPx.toDp() }
        val homeDuplicateWidth = with(density) {
            if (duplicateMiddle && row2Staggered) splitSpacing.keyWidthPx(QwertySplitLayout.HOME_ROW_WEIGHT).toDp() else 0.dp
        }
        val bottomDuplicateWidth = with(density) {
            if (duplicateMiddle) splitSpacing.keyWidthPx(QwertySplitLayout.BOTTOM_LETTER_ROW_WEIGHT).toDp() else 0.dp
        }
        Column(modifier = Modifier.fillMaxSize()) {
            val rowModifier = Modifier.fillMaxWidth().weight(1f)
            // Row 0: Numbers / Shift Symbols
            if (showNumberRow) {
                QwertyCharacterRow(rowModifier, cutWidth, row0Normal.size) { i, _ ->
                    val spec = QwertyCharKeySpec(
                        id = "r0_$i",
                        normalChar = row0Normal[i],
                        shiftedChar = row0Shift[i],
                        baseColor = keyBgColor
                    )
                    QwertyCharacterKeySlot(
                        spec = spec,
                        isShifted = isShifted,
                        supportsUpFlick = false,
                        visualPadding = qwertyRowPadding(true, false, i == 0, i == row0Normal.lastIndex),
                        textColor = textColor,
                        palette = palette,
                        host = host,
                        onAccessibleCommit = currentOnCommitChar
                    )
                }
            }

            // Row 1: q - p
            QwertyCharacterRow(rowModifier, cutWidth, row1.size) { i, _ ->
                val ch = row1[i]
                val secNormal = QwertySymbolHints.secondarySymbolFor(
                    key = ch,
                    isJapanese = isJapanese,
                    showNumberRow = showNumberRow,
                    longPressSymbolsEnabled = qwertyLongPressSymbolsEnabled,
                    shifted = false
                )
                val secShifted = QwertySymbolHints.secondarySymbolFor(
                    key = ch,
                    isJapanese = isJapanese,
                    showNumberRow = showNumberRow,
                    longPressSymbolsEnabled = qwertyLongPressSymbolsEnabled,
                    shifted = true
                )
                val spec = QwertyCharKeySpec(
                    id = "r1_$ch",
                    normalChar = ch,
                    shiftedChar = ch.uppercaseChar(),
                    normalUpFlickChar = secNormal,
                    shiftedUpFlickChar = secShifted,
                    baseColor = keyBgColor
                )
                QwertyCharacterKeySlot(
                    spec = spec,
                    isShifted = isShifted,
                    supportsUpFlick = secNormal != null,
                    visualPadding = qwertyRowPadding(!showNumberRow, false, i == 0, i == row1.lastIndex),
                    textColor = textColor,
                    palette = palette,
                    host = host,
                    onAccessibleCommit = currentOnCommitChar
                )
            }

            // Row 2
            QwertyCharacterRow(rowModifier, cutWidth, row2.size, homeDuplicateWidth) { i, rightHalf ->
                val ch = row2[i]
                val isStaggerLeft = row2Staggered && i == 0
                val isStaggerRight = row2Staggered && i == row2.lastIndex
                val secRow2 = QwertySymbolHints.secondarySymbolFor(
                    key = ch,
                    isJapanese = isJapanese,
                    showNumberRow = showNumberRow,
                    longPressSymbolsEnabled = qwertyLongPressSymbolsEnabled
                )
                val spec = QwertyCharKeySpec(
                    id = "r2_${ch}_$rightHalf",
                    normalChar = ch,
                    shiftedChar = if (ch == 'ー') 'ー' else ch.uppercaseChar(),
                    normalUpFlickChar = secRow2,
                    shiftedUpFlickChar = secRow2,
                    keyWeight = if (isStaggerLeft || isStaggerRight) 1.5f else 1f,
                    baseColor = keyBgColor,
                    visualStartSpacerWeight = if (isStaggerLeft) 0.5f else 0f,
                    visualEndSpacerWeight = if (isStaggerRight) 0.5f else 0f
                )
                val visualPad = if (isStaggerLeft || isStaggerRight) {
                    qwertyRowPadding(false, false, isFirst = false, isLast = false)
                } else {
                    qwertyRowPadding(false, false, i == 0, i == row2.lastIndex)
                }
                QwertyCharacterKeySlot(
                    spec = spec,
                    isShifted = isShifted,
                    supportsUpFlick = secRow2 != null,
                    visualPadding = visualPad,
                    textColor = textColor,
                    palette = palette,
                    host = host,
                    onAccessibleCommit = currentOnCommitChar
                )
            }

            // Row 3: Shift + z-m + Backspace
            QwertyCharacterRow(
                modifier = rowModifier,
                splitGap = cutWidth,
                keyCount = row3.size,
                duplicateWidth = bottomDuplicateWidth,
                leading = {
                    ShiftKeyButton(
                        isShifted = isShifted,
                        isLocked = isShiftLocked,
                        bgColor = actionKeyBg,
                        modifier = Modifier.weight(QwertySplitLayout.MODIFIER_WEIGHT),
                        visualPadding = qwertyRowPadding(false, false, isFirst = true, isLast = false),
                        palette = palette,
                        fillAvailableHeight = true,
                        onBeforePress = flushBeforeAction,
                        onClick = onShiftToggle
                    )
                },
                trailing = {
                    RepeatingIconButton(
                        onClick = onDelete,
                        modifier = Modifier.weight(QwertySplitLayout.MODIFIER_WEIGHT).fillMaxHeight(),
                        visualPadding = qwertyRowPadding(false, false, isFirst = false, isLast = true),
                        baseColor = actionKeyBg,
                        isModifier = true,
                        palette = palette,
                        onBeforePress = flushBeforeAction,
                        hapticOnPress = false,
                        enableSwipeDelete = true
                    ) {
                        Icon(
                            imageVector = Icons.AutoMirrored.Filled.Backspace,
                            contentDescription = "Backspace",
                            tint = textColor,
                            modifier = Modifier.size(21.dp)
                        )
                    }
                }
            ) { i, rightHalf ->
                val ch = row3[i]
                val secRow3 = QwertySymbolHints.secondarySymbolFor(
                    key = ch,
                    isJapanese = isJapanese,
                    showNumberRow = showNumberRow,
                    longPressSymbolsEnabled = qwertyLongPressSymbolsEnabled
                )
                val spec = QwertyCharKeySpec(
                    id = "r3_${ch}_$rightHalf",
                    normalChar = ch,
                    shiftedChar = ch.uppercaseChar(),
                    normalUpFlickChar = secRow3,
                    shiftedUpFlickChar = secRow3,
                    baseColor = keyBgColor
                )
                QwertyCharacterKeySlot(
                    spec = spec,
                    isShifted = isShifted,
                    supportsUpFlick = secRow3 != null,
                    visualPadding = qwertyRowPadding(false, false, isFirst = false, isLast = false),
                    textColor = textColor,
                    palette = palette,
                    host = host,
                    onAccessibleCommit = currentOnCommitChar
                )
            }

            // Row 4 (declarative from QwertyLayoutPresets)
            val bottomCallbacks = LayoutActionCallbacks(
                onDelete = onDelete,
                onCursorLeft = onCursorLeft,
                onCursorRight = onCursorRight,
                onOpenEmoji = onOpenEmoji,
                onOpenSymbols = onOpenSymbols,
                onToggleJpEn = onToggleJpEn,
                onSpace = onSpace,
                onLongPressSpace = onLongPressSpace,
                onSwitchMode = onSwitchMode,
                onEnter = onEnter,
                onShowImePicker = onLongPressSpace,
                onBeforeAction = flushBeforeAction
            )
            val spaceKey: @Composable RowScope.() -> Unit = {
                KeyboardActionKey(
                    modifier = Modifier.weight(if (isSplit) qwertySpec.splitSpaceWeight else qwertySpec.spaceWeight).fillMaxHeight(),
                    visualPadding = qwertyRowPadding(false, true, isFirst = false, isLast = false),
                    baseColor = spaceBaseColor,
                    isModifier = false,
                    contentDescription = if (isSplit) stringResource(R.string.space_key) else qwertySpec.spaceLabel,
                    onBeforePress = flushBeforeAction,
                    onClick = onSpace,
                    onLongClick = onLongPressSpace,
                    onHorizontalStep = { step -> if (step < 0) onCursorLeft() else onCursorRight() }
                ) {
                    if (isSplit) Icon(
                        imageVector = Icons.Default.SpaceBar,
                        contentDescription = null,
                        tint = textColor,
                        modifier = Modifier.size(22.dp)
                    ) else Text(
                        text = qwertySpec.spaceLabel,
                        color = textColor,
                        fontSize = 15.sp,
                        fontWeight = FontWeight.Medium,
                        textAlign = TextAlign.Center
                    )
                }
            }
            QwertyRow(
                modifier = rowModifier,
                splitGap = cutWidth,
                left = {
                    qwertySpec.bottomLeft.forEachIndexed { idx, slot ->
                        val pad = qwertyRowPadding(false, true, isFirst = idx == 0, isLast = false)
                        val action = slot.action
                        if (action is KeyAction.CommitChar) {
                            QwertyCharacterKeySlot(
                                spec = QwertyCharKeySpec(
                                    id = slot.id,
                                    normalChar = action.normal,
                                    shiftedChar = action.shifted,
                                    baseColor = actionKeyBg,
                                    keyWeight = slot.weight
                                ),
                                isShifted = isShifted,
                                supportsUpFlick = false,
                                visualPadding = pad,
                                textColor = textColor,
                                palette = palette,
                                host = host,
                                onAccessibleCommit = currentOnCommitChar
                            )
                        } else {
                            LayoutGridRenderer.QwertyBottomActionKey(
                                slot = slot,
                                isJapanese = isJapanese,
                                modifier = Modifier.weight(slot.weight),
                                visualPadding = pad,
                                actionKeyBg = actionKeyBg,
                                textColor = textColor,
                                palette = palette,
                                callbacks = bottomCallbacks
                            )
                        }
                    }
                    spaceKey()
                },
                right = {
                    if (isSplit) spaceKey()
                    qwertySpec.bottomRight.forEachIndexed { idx, slot ->
                        val pad = qwertyRowPadding(
                            false,
                            true,
                            isFirst = false,
                            isLast = idx == qwertySpec.bottomRight.lastIndex
                        )
                        val action = slot.action
                        if (action is KeyAction.CommitChar && slot.id == "r4_period") {
                            QwertyPeriodPopupKey(
                                primaryChar = if (isShifted) action.shifted else action.normal,
                                popupSymbols = QwertySymbolHints.periodPopupSymbols(isJapanese),
                                modifier = Modifier.weight(slot.weight).fillMaxHeight(),
                                visualPadding = pad,
                                baseColor = actionKeyBg,
                                textColor = textColor,
                                palette = palette,
                                getRootCoords = { host.rootCoordinates },
                                onBeforePress = flushBeforeAction,
                                onTapCommit = { currentOnCommitChar(if (isShifted) action.shifted else action.normal) },
                                onPopupCommit = { selected ->
                                    if (selected.length == 1 && commitQuickSymbol == null) {
                                        currentOnCommitChar(selected[0])
                                    } else if (commitQuickSymbol != null) {
                                        commitQuickSymbol(selected)
                                    } else {
                                        selected.forEach { currentOnCommitChar(it) }
                                    }
                                },
                                onPopupStateChange = { periodPopupState = it }
                            )
                        } else if (action is KeyAction.CommitChar) {
                            QwertyCharacterKeySlot(
                                spec = QwertyCharKeySpec(
                                    id = slot.id,
                                    normalChar = action.normal,
                                    shiftedChar = action.shifted,
                                    baseColor = actionKeyBg,
                                    keyWeight = slot.weight
                                ),
                                isShifted = isShifted,
                                supportsUpFlick = false,
                                visualPadding = pad,
                                textColor = textColor,
                                palette = palette,
                                host = host,
                                onAccessibleCommit = currentOnCommitChar
                            )
                        } else {
                            LayoutGridRenderer.QwertyBottomActionKey(
                                slot = slot,
                                isJapanese = isJapanese,
                                modifier = Modifier.weight(slot.weight),
                                visualPadding = pad,
                                actionKeyBg = actionKeyBg,
                                textColor = textColor,
                                palette = palette,
                                callbacks = bottomCallbacks
                            )
                        }
                    }
                }
            )
        }

        // Floating unified key preview / up-flick overlay rendered inside the IME Box
        // so edge keys stay directly above the pressed key without overflowing window bounds.
        val rootWidthPx = host.rootCoordinates?.size?.width?.toFloat() ?: 0f
        val rootHeightPx = host.rootCoordinates?.size?.height?.toFloat() ?: 0f
        for (preview in host.visualState.previews.values) {
            val spec = host.specsById[preview.keyId] ?: continue
            val rect = host.visualRects[preview.keyId] ?: host.hitRects[preview.keyId] ?: continue
            val charLabel = spec.charFor(preview.isShifted).toString()
            val upLabel = if (host.supportsUpFlickById[preview.keyId] == true) {
                spec.upFlickFor(preview.isShifted)?.toString()
            } else {
                null
            }
            if (keyPreviewEnabled || (preview.guideExpanded && upLabel != null)) {
                QwertyKeyPreviewBubble(
                    label = charLabel,
                    targetRect = rect,
                    rootWidthPx = rootWidthPx,
                    rootHeightPx = rootHeightPx,
                    palette = palette,
                    upLabel = upLabel,
                    flickDirection = preview.flickDirection,
                    isLongPressSelected = preview.guideExpanded && preview.flickDirection == FlickDirection.CENTER
                )
            }
        }

        periodPopupState?.let { popup ->
            QwertyPeriodSymbolPopupOverlay(
                state = popup,
                rootWidthPx = rootWidthPx,
                rootHeightPx = rootHeightPx,
                palette = palette
            )
        }
    }
}

private data class PeriodPopupOverlayState(
    val symbols: List<String>,
    val selectedIndex: Int,
    val anchorRect: KeyRect
)

@Composable
private fun QwertyPeriodPopupKey(
    primaryChar: Char,
    popupSymbols: List<String>,
    modifier: Modifier,
    visualPadding: PaddingValues,
    baseColor: Color,
    textColor: Color,
    palette: ZeroConPalette,
    getRootCoords: () -> LayoutCoordinates?,
    onBeforePress: () -> Unit,
    onTapCommit: () -> Unit,
    onPopupCommit: (String) -> Unit,
    onPopupStateChange: (PeriodPopupOverlayState?) -> Unit
) {
    val currentOnTapCommit by rememberUpdatedState(onTapCommit)
    val currentOnPopupCommit by rememberUpdatedState(onPopupCommit)
    val currentOnBeforePress by rememberUpdatedState(onBeforePress)
    val currentGetRootCoords by rememberUpdatedState(getRootCoords)
    val currentPopupSymbols by rememberUpdatedState(popupSymbols)
    val currentOnPopupStateChange by rememberUpdatedState(onPopupStateChange)
    val haptic by rememberUpdatedState(LocalOnKeyPressHaptic.current)
    val bordersEnabled = LocalKeyBordersEnabled.current
    val longPressTimeoutMs = LocalViewConfiguration.current.longPressTimeoutMillis
    val scope = rememberCoroutineScope()
    val density = LocalDensity.current
    var isPressed by remember { mutableStateOf(false) }
    var keyCoords by remember { mutableStateOf<LayoutCoordinates?>(null) }

    val typography = LocalKeyboardTheme.current.typography
    val textShadow = typography.textShadowOrNull()

    KeyCapFrame(
        modifier = modifier
            .onGloballyPositioned { keyCoords = it }
            .semantics(mergeDescendants = true) {
                role = Role.Button
                contentDescription = "${primaryChar}を入力、長押しで記号一覧"
                onClick {
                    currentOnBeforePress()
                    currentOnTapCommit()
                    true
                }
            }
            .pointerInput(Unit) {
                val cellWidthPx = with(density) { 36.dp.toPx() }
                val forgivenessPx = with(density) { 12.dp.toPx() }
                awaitEachGesture {
                    val down = awaitFirstDown(requireUnconsumed = false)
                    down.consume()
                    currentOnBeforePress()
                    haptic()
                    isPressed = true

                    val symbols = currentPopupSymbols
                    var popupActive = false
                    var selectedIndex = 0
                    var anchorRect = KeyRect(0f, 0f, size.width.toFloat(), size.height.toFloat())
                    val root = currentGetRootCoords()
                    val selfCoords = keyCoords
                    if (root != null && selfCoords != null && root.isAttached && selfCoords.isAttached) {
                        val posInRoot = root.localPositionOf(selfCoords, Offset.Zero)
                        anchorRect = KeyRect(
                            left = posInRoot.x,
                            top = posInRoot.y,
                            right = posInRoot.x + selfCoords.size.width,
                            bottom = posInRoot.y + selfCoords.size.height
                        )
                    }
                    val rootWidthPx = root?.size?.width?.toFloat() ?: 0f
                    val popupWidthPx = (symbols.size * cellWidthPx + with(density) { 12.dp.toPx() })
                    val marginPx = with(density) { 4.dp.toPx() }
                    val popupLeftPx = if (rootWidthPx > 0f) {
                        (anchorRect.centerX - popupWidthPx / 2f)
                            .coerceIn(marginPx, (rootWidthPx - popupWidthPx - marginPx).coerceAtLeast(marginPx))
                    } else {
                        anchorRect.left
                    }

                    val longPressJob = scope.launch {
                        delay(longPressTimeoutMs)
                        if (symbols.isNotEmpty()) {
                            popupActive = true
                            selectedIndex = 0
                            haptic()
                            currentOnPopupStateChange(
                                PeriodPopupOverlayState(
                                    symbols = symbols,
                                    selectedIndex = selectedIndex,
                                    anchorRect = anchorRect
                                )
                            )
                        }
                    }

                    var releasedNormally = false
                    var releasedInside = true
                    try {
                        while (true) {
                            val event = awaitPointerEvent()
                            val change = event.changes.firstOrNull { it.id == down.id } ?: break
                            if (!change.pressed) {
                                releasedNormally = !change.isConsumed
                                val pos = change.position
                                releasedInside = pos.x >= -forgivenessPx && pos.x <= size.width + forgivenessPx &&
                                    pos.y >= -forgivenessPx && pos.y <= size.height + forgivenessPx
                                change.consume()
                                break
                            }
                            if (popupActive && symbols.isNotEmpty()) {
                                val pointerRootX = anchorRect.left + change.position.x
                                val relX = pointerRootX - popupLeftPx - with(density) { 6.dp.toPx() }
                                val nextIdx = (relX / cellWidthPx).toInt().coerceIn(0, symbols.lastIndex)
                                if (nextIdx != selectedIndex) {
                                    selectedIndex = nextIdx
                                    haptic()
                                    currentOnPopupStateChange(
                                        PeriodPopupOverlayState(
                                            symbols = symbols,
                                            selectedIndex = selectedIndex,
                                            anchorRect = anchorRect
                                        )
                                    )
                                }
                                change.consume()
                            }
                        }
                    } finally {
                        longPressJob.cancel()
                        isPressed = false
                        currentOnPopupStateChange(null)
                    }

                    if (releasedNormally) {
                        if (popupActive && symbols.isNotEmpty()) {
                            currentOnPopupCommit(symbols[selectedIndex.coerceIn(0, symbols.lastIndex)])
                        } else if (releasedInside) {
                            currentOnTapCommit()
                        }
                    }
                }
            },
        visualPadding = visualPadding,
        baseColor = baseColor,
        isPressed = isPressed,
        isModifier = true,
        bordersEnabled = bordersEnabled,
        palette = palette
    ) {
        Text(
            text = primaryChar.toString(),
            color = textColor,
            fontSize = 20.sp * typography.labelScale,
            fontWeight = FontWeight.Medium,
            textAlign = TextAlign.Center,
            style = androidx.compose.ui.text.TextStyle(shadow = textShadow)
        )
        Text(
            text = "…",
            color = typography.hintTextColor.toComposeColor().copy(alpha = 0.65f),
            fontSize = 8.sp,
            modifier = Modifier.align(Alignment.TopEnd).padding(top = 1.dp, end = 3.dp)
        )
    }
}

@Composable
private fun QwertyPeriodSymbolPopupOverlay(
    state: PeriodPopupOverlayState,
    rootWidthPx: Float,
    rootHeightPx: Float,
    palette: ZeroConPalette
) {
    val density = LocalDensity.current
    val cellWidthDp = 36.dp
    val popupHeightDp = 44.dp
    val horizontalPadDp = 6.dp
    val popupWidthDp = cellWidthDp * state.symbols.size + horizontalPadDp * 2
    val popupWidthPx = with(density) { popupWidthDp.toPx() }
    val popupHeightPx = with(density) { popupHeightDp.toPx() }
    val gapPx = with(density) { 8.dp.toPx() }
    val marginPx = with(density) { 4.dp.toPx() }

    val leftPx = if (rootWidthPx > 0f) {
        (state.anchorRect.centerX - popupWidthPx / 2f)
            .coerceIn(marginPx, (rootWidthPx - popupWidthPx - marginPx).coerceAtLeast(marginPx))
    } else {
        state.anchorRect.left
    }
    val topPx = (state.anchorRect.top - popupHeightPx - gapPx)
        .coerceIn(marginPx, (rootHeightPx - popupHeightPx - marginPx).coerceAtLeast(marginPx))

    val popupStyle = LocalKeyboardTheme.current.popup
    val popupBg = popupStyle.backgroundColor.toComposeColor()
    val popupAccent = popupStyle.accentColor.toComposeColor()
    val popupText = popupStyle.textColor.toComposeColor()
    val popupOnAccent = popupStyle.onAccentColor.toComposeColor()
    val popupBorder = popupStyle.borderColor.toComposeColor()
    val shape = RoundedCornerShape(popupStyle.cornerRadiusDp.dp)

    Box(
        modifier = Modifier
            .fillMaxSize()
            .zIndex(99f)
    ) {
        Row(
            modifier = Modifier
                .offset { IntOffset(leftPx.roundToInt(), topPx.roundToInt()) }
                .height(popupHeightDp)
                .shadow(elevation = 8.dp, shape = shape, clip = false)
                .clip(shape)
                .background(popupBg)
                .border(1.dp, popupBorder.copy(alpha = 0.8f), shape)
                .padding(horizontal = horizontalPadDp, vertical = 4.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            state.symbols.forEachIndexed { idx, sym ->
                val isSelected = idx == state.selectedIndex
                Box(
                    modifier = Modifier
                        .width(cellWidthDp)
                        .fillMaxHeight()
                        .clip(RoundedCornerShape(7.dp))
                        .background(if (isSelected) popupAccent else Color.Transparent),
                    contentAlignment = Alignment.Center
                ) {
                    Text(
                        text = sym,
                        color = if (isSelected) popupOnAccent else popupText,
                        fontSize = if (sym.length > 1) 14.sp else 17.sp,
                        fontWeight = if (isSelected) FontWeight.Bold else FontWeight.Medium,
                        maxLines = 1
                    )
                }
            }
        }
    }
}

@Composable
fun JapaneseQwertyLayout(
    isShifted: Boolean,
    keyBgColor: Color,
    actionKeyBg: Color,
    textColor: Color,
    palette: ZeroConPalette,
    onKeyPress: (Char) -> Unit,
    onShiftToggle: () -> Unit,
    onDelete: () -> Unit,
    onSpace: () -> Unit,
    onLongPressSpace: () -> Unit = {},
    onEnter: () -> Unit,
    onSwitchMode: (FlickDirection) -> Unit,
    onOpenEmoji: () -> Unit,
    isComposing: Boolean = false,
    onCursorLeft: () -> Unit,
    onCursorRight: () -> Unit,
    isShiftLocked: Boolean = false,
    showNumberRow: Boolean = true,
    nextKeyWeights: Map<Char, Float> = emptyMap(),
    onKeyPressWithBias: ((Char, TouchKeyBias?) -> Unit)? = null,
    onKeyPressLiteral: ((Char, TouchKeyBias?) -> Unit)? = null,
    nextKeyWeightsProvider: (() -> Map<Char, Float>)? = null,
    splitGap: Dp = 0.dp,
    duplicateMiddleKeys: Boolean = QwertySplitLayout.DEFAULT_DUPLICATE_MIDDLE_KEYS,
    onToggleJpEn: () -> Unit = {},
    onOpenSymbols: () -> Unit = {},
    layoutProfile: KeyboardLayoutProfile = KeyboardLayoutProfile.ZEROCON
) {
    SharedQwertyLayout(
        isJapanese = true,
        isShifted = isShifted,
        isShiftLocked = isShiftLocked,
        keyBgColor = keyBgColor,
        actionKeyBg = actionKeyBg,
        textColor = textColor,
        palette = palette,
        onCommitChar = onKeyPress,
        onShiftToggle = onShiftToggle,
        onDelete = onDelete,
        onSpace = onSpace,
        onLongPressSpace = onLongPressSpace,
        onEnter = onEnter,
        onSwitchMode = onSwitchMode,
        onOpenEmoji = onOpenEmoji,
        isComposing = isComposing,
        onCursorLeft = onCursorLeft,
        onCursorRight = onCursorRight,
        showNumberRow = showNumberRow,
        splitGap = splitGap,
        duplicateMiddleKeys = duplicateMiddleKeys,
        nextKeyWeights = nextKeyWeights,
        onCommitCharWithBias = onKeyPressWithBias,
        onCommitLiteralChar = onKeyPressLiteral,
        nextKeyWeightsProvider = nextKeyWeightsProvider,
        onToggleJpEn = onToggleJpEn,
        onOpenSymbols = onOpenSymbols,
        layoutProfile = layoutProfile
    )
}

@Composable
fun EnglishQwertyLayout(
    isShifted: Boolean,
    keyBgColor: Color,
    actionKeyBg: Color,
    textColor: Color,
    palette: ZeroConPalette,
    onCommitChar: (Char) -> Unit,
    onShiftToggle: () -> Unit,
    onDelete: () -> Unit,
    onSpace: () -> Unit,
    onLongPressSpace: () -> Unit = {},
    onEnter: () -> Unit,
    onSwitchMode: (FlickDirection) -> Unit,
    onOpenEmoji: () -> Unit,
    isComposing: Boolean = false,
    onCursorLeft: () -> Unit,
    onCursorRight: () -> Unit,
    isShiftLocked: Boolean = false,
    showNumberRow: Boolean = true,
    nextKeyWeights: Map<Char, Float> = emptyMap(),
    onCommitCharWithBias: ((Char, TouchKeyBias?) -> Unit)? = null,
    onCommitLiteralChar: ((Char, TouchKeyBias?) -> Unit)? = null,
    nextKeyWeightsProvider: (() -> Map<Char, Float>)? = null,
    splitGap: Dp = 0.dp,
    duplicateMiddleKeys: Boolean = QwertySplitLayout.DEFAULT_DUPLICATE_MIDDLE_KEYS,
    onToggleJpEn: () -> Unit = {},
    onOpenSymbols: () -> Unit = {},
    layoutProfile: KeyboardLayoutProfile = KeyboardLayoutProfile.ZEROCON
) {
    SharedQwertyLayout(
        isJapanese = false,
        isShifted = isShifted,
        isShiftLocked = isShiftLocked,
        keyBgColor = keyBgColor,
        actionKeyBg = actionKeyBg,
        textColor = textColor,
        palette = palette,
        onCommitChar = onCommitChar,
        onShiftToggle = onShiftToggle,
        onDelete = onDelete,
        onSpace = onSpace,
        onLongPressSpace = onLongPressSpace,
        onEnter = onEnter,
        onSwitchMode = onSwitchMode,
        onOpenEmoji = onOpenEmoji,
        isComposing = isComposing,
        onCursorLeft = onCursorLeft,
        onCursorRight = onCursorRight,
        showNumberRow = showNumberRow,
        splitGap = splitGap,
        duplicateMiddleKeys = duplicateMiddleKeys,
        nextKeyWeights = nextKeyWeights,
        onCommitCharWithBias = onCommitCharWithBias,
        onCommitLiteralChar = onCommitLiteralChar,
        nextKeyWeightsProvider = nextKeyWeightsProvider,
        onToggleJpEn = onToggleJpEn,
        onOpenSymbols = onOpenSymbols,
        layoutProfile = layoutProfile
    )
}

@Composable
fun NumericPadLayout(
    keyBgColor: Color,
    actionKeyBg: Color,
    textColor: Color,
    onCommitText: (String) -> Unit,
    onDelete: () -> Unit,
    onUndo: () -> Unit = onDelete,
    onEnter: () -> Unit,
    onSwitchMode: (FlickDirection) -> Unit,
    onOpenSymbols: () -> Unit,
    onCursorLeft: () -> Unit,
    onCursorRight: () -> Unit
) {
    val palette = LocalZeroConPalette.current
    val keySurface = LocalKeyboardTheme.current.keySurface
    fun padFor(rowIdx: Int, first: Boolean, last: Boolean): PaddingValues = keyRowVisualPadding(
        isFirstInRow = first,
        isLastInRow = last,
        baseHorizontal = keySurface.horizontalGapDp.dp,
        edgeExtraHorizontal = 3.dp,
        top = if (rowIdx == 0) 5.5.dp else keySurface.verticalGapDp.dp,
        bottom = if (rowIdx == 3) 7.5.dp else keySurface.verticalGapDp.dp
    )

    Column(modifier = Modifier.fillMaxSize()) {
        // Row 0: [ ↶ ] [ 1 (☆♪→) ] [ 2 (¥$€) ] [ 3 (%°#) ] [ ⌫ ]
        Row(modifier = Modifier.fillMaxWidth().weight(1f)) {
            KeyboardActionKey(
                modifier = Modifier.weight(1.1f).fillMaxHeight(),
                visualPadding = padFor(0, first = true, last = false),
                baseColor = actionKeyBg,
                isModifier = true,
                palette = palette,
                contentDescription = "元に戻す",
                onClick = onUndo
            ) {
                Icon(imageVector = Icons.AutoMirrored.Filled.Undo, contentDescription = null, tint = textColor, modifier = Modifier.size(22.dp))
            }
            NumericKeyButton("1", "☆♪→", Modifier.weight(1.1f), padFor(0, false, false), keyBgColor, textColor, palette = palette) { onCommitText("1") }
            NumericKeyButton("2", "¥$€", Modifier.weight(1.1f), padFor(0, false, false), keyBgColor, textColor, palette = palette) { onCommitText("2") }
            NumericKeyButton("3", "%°#", Modifier.weight(1.1f), padFor(0, false, false), keyBgColor, textColor, palette = palette) { onCommitText("3") }
            RepeatingIconButton(
                onClick = onDelete,
                modifier = Modifier.weight(1.1f).fillMaxHeight(),
                visualPadding = padFor(0, first = false, last = true),
                baseColor = actionKeyBg,
                isModifier = true,
                palette = palette,
                hapticOnPress = false
            ) {
                Icon(imageVector = Icons.AutoMirrored.Filled.Backspace, contentDescription = "Backspace", tint = textColor, modifier = Modifier.size(21.dp))
            }
        }

        // Row 1: [ ◀ ] [ 4 (○*・) ] [ 5 (+×÷) ] [ 6 (<=>) ] [ ▶ ]
        Row(modifier = Modifier.fillMaxWidth().weight(1f)) {
            RepeatingIconButton(
                onClick = onCursorLeft,
                modifier = Modifier.weight(1.1f).fillMaxHeight(),
                visualPadding = padFor(1, first = true, last = false),
                baseColor = actionKeyBg,
                isModifier = true,
                palette = palette,
                initialDelayMs = 300L,
                repeatIntervalMs = 50L,
                hapticOnPress = false,
                contentDescription = "◀"
            ) {
                Icon(imageVector = Icons.AutoMirrored.Filled.KeyboardArrowLeft, contentDescription = null, tint = textColor, modifier = Modifier.size(20.dp))
            }
            NumericKeyButton("4", "○*・", Modifier.weight(1.1f), padFor(1, false, false), keyBgColor, textColor, palette = palette) { onCommitText("4") }
            NumericKeyButton("5", "+×÷", Modifier.weight(1.1f), padFor(1, false, false), keyBgColor, textColor, palette = palette) { onCommitText("5") }
            NumericKeyButton("6", "<=>", Modifier.weight(1.1f), padFor(1, false, false), keyBgColor, textColor, palette = palette) { onCommitText("6") }
            RepeatingIconButton(
                onClick = onCursorRight,
                modifier = Modifier.weight(1.1f).fillMaxHeight(),
                visualPadding = padFor(1, first = false, last = true),
                baseColor = actionKeyBg,
                isModifier = true,
                palette = palette,
                initialDelayMs = 300L,
                repeatIntervalMs = 50L,
                hapticOnPress = false,
                contentDescription = "▶"
            ) {
                Icon(imageVector = Icons.AutoMirrored.Filled.KeyboardArrowRight, contentDescription = null, tint = textColor, modifier = Modifier.size(20.dp))
            }
        }

        // Row 2: [ !?# ] [ 7 (「」:) ] [ 8 (〒々〆) ] [ 9 (^\\) ] [ ␣ ]
        Row(modifier = Modifier.fillMaxWidth().weight(1f)) {
            KeyboardActionKey(
                modifier = Modifier.weight(1.1f).fillMaxHeight(),
                visualPadding = padFor(2, first = true, last = false),
                baseColor = actionKeyBg,
                isModifier = true,
                onClick = onOpenSymbols
            ) {
                Text(text = "!?#", color = textColor, fontSize = 16.sp, fontWeight = FontWeight.Medium)
            }
            NumericKeyButton("7", "「」:", Modifier.weight(1.1f), padFor(2, false, false), keyBgColor, textColor, palette = palette) { onCommitText("7") }
            NumericKeyButton("8", "〒々〆", Modifier.weight(1.1f), padFor(2, false, false), keyBgColor, textColor, palette = palette) { onCommitText("8") }
            NumericKeyButton("9", "^\\", Modifier.weight(1.1f), padFor(2, false, false), keyBgColor, textColor, palette = palette) { onCommitText("9") }
            KeyboardActionKey(
                modifier = Modifier.weight(1.1f).fillMaxHeight(),
                visualPadding = padFor(2, first = false, last = true),
                baseColor = actionKeyBg,
                isModifier = false,
                contentDescription = "空白",
                onClick = { onCommitText(" ") }
            ) {
                Icon(imageVector = Icons.Default.SpaceBar, contentDescription = null, tint = textColor, modifier = Modifier.size(22.dp))
            }
        }

        // Row 3: [ あa1 ] [ ()[] ] [ 0 (~...@) ] [ .,-/ ] [ ↩ ]
        Row(modifier = Modifier.fillMaxWidth().weight(1f)) {
            Aa1Button(
                mode = KeyboardMode.NUMERIC,
                modifier = Modifier.weight(1.1f),
                actionKeyBg = actionKeyBg,
                fillAvailableHeight = true,
                visualPadding = padFor(3, first = true, last = false),
                palette = palette,
                onSwitchMode = onSwitchMode
            )
            KeyboardActionKey(
                modifier = Modifier.weight(1.1f).fillMaxHeight(),
                visualPadding = padFor(3, first = false, last = false),
                baseColor = keyBgColor,
                isModifier = false,
                onClick = { onCommitText("()") }
            ) {
                Text(text = "()[]", color = textColor, fontSize = 18.sp, fontWeight = FontWeight.Normal)
            }
            NumericKeyButton("0", "~...@ ", Modifier.weight(1.1f), padFor(3, false, false), keyBgColor, textColor, palette = palette) { onCommitText("0") }
            KeyboardActionKey(
                modifier = Modifier.weight(1.1f).fillMaxHeight(),
                visualPadding = padFor(3, first = false, last = false),
                baseColor = keyBgColor,
                isModifier = false,
                onClick = { onCommitText(".") }
            ) {
                Text(text = ".,-/", color = textColor, fontSize = 18.sp, fontWeight = FontWeight.Normal)
            }
            KeyboardActionKey(
                modifier = Modifier.weight(1.1f).fillMaxHeight(),
                visualPadding = padFor(3, first = false, last = true),
                baseColor = palette.primaryAccent,
                isAccent = true,
                onClick = onEnter
            ) {
                Icon(imageVector = Icons.AutoMirrored.Filled.KeyboardReturn, contentDescription = "Enter", tint = palette.onAccent, modifier = Modifier.size(22.dp))
            }
        }
    }
}

@Composable
fun NumericKeyButton(
    mainText: String,
    subText: String = "",
    modifier: Modifier = Modifier,
    visualPadding: PaddingValues = PaddingValues(horizontal = 2.5.dp, vertical = 2.dp),
    bgColor: Color,
    textColor: Color,
    subTextColor: Color = LocalZeroConPalette.current.textMuted,
    palette: ZeroConPalette = LocalZeroConPalette.current,
    onClick: () -> Unit
) {
    KeyboardActionKey(
        modifier = modifier.fillMaxHeight(),
        visualPadding = visualPadding,
        baseColor = bgColor,
        isModifier = false,
        palette = palette,
        onClick = onClick
    ) {
        Column(
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.Center
        ) {
            Text(
                text = mainText,
                color = textColor,
                fontSize = 20.sp,
                fontWeight = FontWeight.Medium
            )
            if (subText.isNotEmpty()) {
                Text(
                    text = subText,
                    color = subTextColor,
                    fontSize = 10.sp,
                    fontWeight = FontWeight.Normal
                )
            }
        }
    }
}

@Suppress("UNUSED_PARAMETER")
@Composable
fun KeyButton(
    text: String,
    modifier: Modifier = Modifier,
    bgColor: Color,
    textColor: Color,
    fontSize: androidx.compose.ui.unit.TextUnit = 18.sp,
    visualPadding: PaddingValues = PaddingValues(0.dp),
    fillAvailableHeight: Boolean = false,
    palette: ZeroConPalette = LocalZeroConPalette.current,
    onClick: () -> Unit,
    onLongClick: (() -> Unit)? = null,
    onHorizontalStep: ((Int) -> Unit)? = null,
    upFlickLabel: String? = null,
    onUpFlick: (() -> Unit)? = null,
    getRootCoords: () -> LayoutCoordinates? = { null },
    onFlickGuide: ((ActiveFlickPopupState?) -> Unit)? = null
) {
    val currentOnClick by rememberUpdatedState(onClick)
    val currentOnLongClick by rememberUpdatedState(onLongClick)
    val currentOnHorizontalStep by rememberUpdatedState(onHorizontalStep)
    val currentOnUpFlick by rememberUpdatedState(onUpFlick)
    val currentGetRootCoords by rememberUpdatedState(getRootCoords)
    val currentOnFlickGuide by rememberUpdatedState(onFlickGuide)
    val currentText by rememberUpdatedState(text)
    val currentUpFlickLabel by rememberUpdatedState(upFlickLabel)
    val haptic by rememberUpdatedState(LocalOnKeyPressHaptic.current)
    val thresholdDp by rememberUpdatedState(LocalFlickThresholdDp.current)

    var cellCoordinates by remember { mutableStateOf<LayoutCoordinates?>(null) }
    var isPressed by remember { mutableStateOf(false) }
    val density = LocalDensity.current
    val longPressTimeoutMillis = LocalViewConfiguration.current.longPressTimeoutMillis
    val scope = rememberCoroutineScope()

    val heightModifier = if (fillAvailableHeight) Modifier.fillMaxHeight() else Modifier.height(LocalKeyboardKeyHeight.current)
    KeyCapFrame(
        modifier = modifier
            .then(heightModifier)
            .onGloballyPositioned { cellCoordinates = it }
            .semantics(mergeDescendants = true) {
                role = Role.Button
                contentDescription = if (upFlickLabel != null) {
                    "${text}を入力、上フリックで${upFlickLabel}を入力"
                } else {
                    "${text}を入力"
                }
                onClick { currentOnClick(); true }
            }
            .then(
                when {
                    currentOnUpFlick != null -> Modifier.pointerInput(Unit) {
                        awaitEachGesture {
                            val down = awaitFirstDown(requireUnconsumed = false)
                            down.consume()
                            haptic()
                            isPressed = true
                            val start = down.position
                            var direction = FlickDirection.CENTER
                            var guideShown = false
                            val upFlick = currentOnUpFlick
                            val guideDef = FlickKeyDef(
                                label = currentText,
                                center = currentText,
                                up = currentUpFlickLabel.orEmpty()
                            )

                            val rootCoords = currentGetRootCoords()
                            val myCoords = cellCoordinates
                            val centerInRoot = if (rootCoords != null && myCoords != null &&
                                rootCoords.isAttached && myCoords.isAttached
                            ) {
                                rootCoords.localPositionOf(
                                    myCoords,
                                    Offset(myCoords.size.width / 2f, myCoords.size.height / 2f)
                                )
                            } else {
                                Offset.Zero
                            }
                            val rootWidthPx = rootCoords?.size?.width?.toFloat() ?: 0f
                            val rootHeightPx = rootCoords?.size?.height?.toFloat() ?: 0f
                            val showGuide = { dir: FlickDirection ->
                                guideShown = true
                                currentOnFlickGuide?.invoke(
                                    ActiveFlickPopupState(guideDef, centerInRoot, dir, rootWidthPx, rootHeightPx)
                                )
                            }

                            val longPressJob = scope.launch {
                                delay(longPressTimeoutMillis)
                                if (direction == FlickDirection.CENTER) showGuide(FlickDirection.CENTER)
                            }
                            try {
                                while (true) {
                                    val event = awaitPointerEvent()
                                    val change = event.changes.firstOrNull { it.id == down.id } ?: break
                                    if (!change.pressed) {
                                        change.consume()
                                        if (direction == FlickDirection.UP) {
                                            upFlick?.invoke()
                                        } else {
                                            currentOnClick()
                                        }
                                        break
                                    }
                                    change.consume()
                                    val thresholdPx = with(density) { thresholdDp.toPx() }
                                    val newDirection = calculateQwertyUpFlickDirection(
                                        dx = change.position.x - start.x,
                                        dy = change.position.y - start.y,
                                        thresholdPx = thresholdPx,
                                        currentDirection = direction
                                    )
                                    if (newDirection != direction) {
                                        direction = newDirection
                                        showGuide(direction)
                                    }
                                }
                            } finally {
                                longPressJob.cancel()
                                isPressed = false
                                if (guideShown) currentOnFlickGuide?.invoke(null)
                            }
                        }
                    }
                    else -> Modifier.pointerInput(Unit) {
                        val forgivenessPx = with(density) { 12.dp.toPx() }
                        awaitEachGesture {
                            val down = awaitFirstDown(requireUnconsumed = false)
                            down.consume()
                            haptic()
                            isPressed = true
                            var longPressTriggered = false
                            var longPressJob: Job? = null
                            val longHandler = currentOnLongClick
                            if (longHandler != null) {
                                longPressJob = scope.launch {
                                    delay(longPressTimeoutMillis)
                                    longPressTriggered = true
                                    longHandler()
                                }
                            }
                            // Space keys drag the cursor one character per step; long press still switches IME.
                            val dragTracker = if (currentOnHorizontalStep != null) {
                                spaceCursorDragTracker(
                                    originX = down.position.x,
                                    onStep = { step -> if (!longPressTriggered) currentOnHorizontalStep?.invoke(step) },
                                    onDragStart = { longPressJob?.cancel() }
                                )
                            } else {
                                null
                            }
                            val releasedInside = try {
                                awaitPointerReleaseInBounds(
                                    pointerId = down.id,
                                    widthPx = size.width.toFloat(),
                                    heightPx = size.height.toFloat(),
                                    slopForgivenessPx = forgivenessPx,
                                    horizontalDrag = dragTracker
                                )
                            } finally {
                                longPressJob?.cancel()
                                isPressed = false
                            }
                            if (releasedInside && !longPressTriggered) {
                                currentOnClick()
                            }
                        }
                    }
                }
            ),
        visualPadding = visualPadding,
        baseColor = bgColor,
        isPressed = isPressed,
        isModifier = bgColor == palette.keyModifier,
        palette = palette
    ) {
        val textShadow = LocalKeyboardTheme.current.typography.textShadowOrNull()
        Text(
            text = text,
            color = textColor,
            fontSize = fontSize,
            fontWeight = FontWeight.Medium,
            textAlign = TextAlign.Center,
            style = androidx.compose.ui.text.TextStyle(shadow = textShadow)
        )
        if (upFlickLabel != null) {
            Text(
                text = upFlickLabel,
                color = textColor.copy(alpha = 0.45f),
                fontSize = 9.sp,
                fontWeight = FontWeight.Normal,
                modifier = Modifier.align(Alignment.TopEnd).padding(top = 1.dp, end = 3.dp)
            )
        }
    }
}

internal val PanelCategoryRowHeight: Dp = 34.dp

@Composable
private fun PanelHeaderActionButton(
    actionKeyBg: Color,
    contentDescription: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    content: @Composable BoxScope.() -> Unit
) {
    Box(
        modifier = modifier
            .height(30.dp)
            .widthIn(min = 38.dp)
            .clip(RoundedCornerShape(8.dp))
            .background(actionKeyBg.copy(alpha = 0.72f))
            .pointerDownHaptic()
            .clickable(onClick = onClick)
            .padding(horizontal = 10.dp)
            .semantics {
                role = Role.Button
                this.contentDescription = contentDescription
            },
        contentAlignment = Alignment.Center,
        content = content
    )
}

@Composable
private fun PanelBottomControlBar(
    actionKeyBg: Color,
    textColor: Color,
    palette: ZeroConPalette,
    mode: KeyboardMode,
    onModeFlick: ((FlickDirection) -> Unit)?,
    onBackToKeyboard: () -> Unit,
    onCursorLeft: () -> Unit,
    onCursorRight: () -> Unit,
    onSpace: () -> Unit,
    onLongPressSpace: () -> Unit,
    onDelete: () -> Unit,
    onEnter: () -> Unit
) {
    val keySurface = LocalKeyboardTheme.current.keySurface
    val barPadding = PaddingValues(horizontal = keySurface.horizontalGapDp.dp, vertical = 2.dp)
    val enterAction = LocalEnterKeyAction.current
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .height(LocalKeyboardKeyHeight.current)
    ) {
        if (onModeFlick != null) {
            ModeSwitchActionKey(
                mode = mode,
                modifier = Modifier.weight(1.15f).fillMaxHeight(),
                visualPadding = barPadding,
                baseColor = actionKeyBg,
                palette = palette,
                contentDescription = "入力モード:" + mode.label,
                onFlick = onModeFlick,
                onClick = onBackToKeyboard
            ) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text("あ", color = palette.textPrimary, fontSize = 16.sp, fontWeight = FontWeight.Bold)
                    Text("a1", color = palette.textMuted.copy(alpha = 0.72f), fontSize = 12.sp, fontWeight = FontWeight.Normal)
                }
            }
        } else {
            KeyboardActionKey(
                modifier = Modifier.weight(1.15f).fillMaxHeight(),
                visualPadding = barPadding,
                baseColor = actionKeyBg,
                isModifier = true,
                palette = palette,
                contentDescription = "かなキーボードに戻る",
                onClick = onBackToKeyboard
            ) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text("あ", color = palette.textPrimary, fontSize = 16.sp, fontWeight = FontWeight.Bold)
                    Text("a1", color = palette.textMuted.copy(alpha = 0.72f), fontSize = 12.sp, fontWeight = FontWeight.Normal)
                }
            }
        }

        RepeatingIconButton(
            onClick = onCursorLeft,
            modifier = Modifier.weight(0.85f).fillMaxHeight(),
            visualPadding = barPadding,
            baseColor = actionKeyBg,
            isModifier = true,
            palette = palette,
            initialDelayMs = 300L,
            repeatIntervalMs = 50L,
            hapticOnPress = false,
            contentDescription = "◀"
        ) {
            Icon(
                imageVector = Icons.AutoMirrored.Filled.KeyboardArrowLeft,
                contentDescription = null,
                tint = textColor,
                modifier = Modifier.size(20.dp)
            )
        }

        KeyboardActionKey(
            modifier = Modifier.weight(2.35f).fillMaxHeight(),
            visualPadding = barPadding,
            baseColor = keySurface.spaceKeyFill.toComposeColor(),
            isModifier = false,
            palette = palette,
            contentDescription = "Spaceを入力",
            onClick = onSpace,
            onLongClick = onLongPressSpace,
            onHorizontalStep = { step -> if (step < 0) onCursorLeft() else onCursorRight() }
        ) {
            Icon(
                imageVector = Icons.Default.SpaceBar,
                contentDescription = null,
                tint = textColor,
                modifier = Modifier.size(22.dp)
            )
        }

        RepeatingIconButton(
            onClick = onCursorRight,
            modifier = Modifier.weight(0.85f).fillMaxHeight(),
            visualPadding = barPadding,
            baseColor = actionKeyBg,
            isModifier = true,
            palette = palette,
            initialDelayMs = 300L,
            repeatIntervalMs = 50L,
            hapticOnPress = false,
            contentDescription = "▶"
        ) {
            Icon(
                imageVector = Icons.AutoMirrored.Filled.KeyboardArrowRight,
                contentDescription = null,
                tint = textColor,
                modifier = Modifier.size(20.dp)
            )
        }

        RepeatingIconButton(
            onClick = onDelete,
            modifier = Modifier.weight(1.15f).fillMaxHeight(),
            visualPadding = barPadding,
            baseColor = actionKeyBg,
            isModifier = true,
            palette = palette,
            hapticOnPress = false,
            enableSwipeDelete = true
        ) {
            Icon(
                imageVector = Icons.AutoMirrored.Filled.Backspace,
                contentDescription = "Backspace",
                tint = textColor,
                modifier = Modifier.size(21.dp)
            )
        }

        KeyboardActionKey(
            modifier = Modifier.weight(1.35f).fillMaxHeight(),
            visualPadding = barPadding,
            baseColor = palette.primaryAccent,
            isAccent = true,
            palette = palette,
            contentDescription = enterAction?.label ?: "改行",
            onClick = onEnter
        ) {
            if (enterAction != null) {
                Text(
                    text = enterAction.label,
                    color = palette.onAccent,
                    fontSize = 13.sp,
                    fontWeight = FontWeight.Medium,
                    maxLines = 1
                )
            } else {
                Icon(
                    imageVector = Icons.AutoMirrored.Filled.KeyboardReturn,
                    contentDescription = null,
                    tint = palette.onAccent,
                    modifier = Modifier.size(22.dp)
                )
            }
        }
    }
}

/** Clipboard header: clear-all action, title, and uniform back button. */
@Composable
private fun ClipboardToolbarActions(
    textColor: Color,
    actionKeyBg: Color,
    onBackToQwerty: () -> Unit,
    onClearAll: () -> Unit,
    backOnRight: Boolean = false
) {
    val buttonShape = RoundedCornerShape(8.dp)
    val buttonBg = actionKeyBg.copy(alpha = 0.72f)
    val backButton: @Composable () -> Unit = {
        PanelHeaderActionButton(
            actionKeyBg = actionKeyBg,
            contentDescription = "キーボードに戻る",
            onClick = onBackToQwerty
        ) {
            Icon(
                imageVector = Icons.AutoMirrored.Filled.ArrowBack,
                contentDescription = null,
                tint = textColor,
                modifier = Modifier.size(18.dp)
            )
        }
    }
    val clearButton: @Composable () -> Unit = {
        Box(
            modifier = Modifier
                .height(30.dp)
                .clip(buttonShape)
                .background(buttonBg)
                .semantics {
                    role = Role.Button
                    this.contentDescription = "クリップボードの履歴をすべて削除"
                }
                .pointerDownHaptic()
                .clickable(onClick = onClearAll)
                .padding(horizontal = 10.dp),
            contentAlignment = Alignment.Center
        ) {
            Text(
                text = "すべて削除",
                color = textColor,
                fontSize = 11.5.sp,
                fontWeight = FontWeight.Medium,
                maxLines = 1,
                softWrap = false,
                overflow = TextOverflow.Ellipsis
            )
        }
    }
    Row(
        modifier = Modifier
            .fillMaxSize()
            .padding(horizontal = 4.dp),
        horizontalArrangement = Arrangement.spacedBy(6.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        if (!backOnRight) {
            backButton()
        } else {
            clearButton()
        }
        Row(
            modifier = Modifier.weight(1f).padding(horizontal = 6.dp),
            horizontalArrangement = Arrangement.Center,
            verticalAlignment = Alignment.CenterVertically
        ) {
            Icon(
                painter = painterResource(R.drawable.ic_clipboard),
                contentDescription = null,
                tint = textColor.copy(alpha = 0.72f),
                modifier = Modifier.size(16.dp)
            )
            Spacer(modifier = Modifier.width(5.dp))
            Text(
                text = "履歴",
                color = textColor.copy(alpha = 0.85f),
                fontSize = 12.5.sp,
                fontWeight = FontWeight.SemiBold,
                maxLines = 1
            )
        }
        if (!backOnRight) {
            clearButton()
        } else {
            backButton()
        }
    }
}

@Composable
fun ClipboardPanel(
    history: List<ClipboardEntry>,
    textColor: Color,
    itemBgColor: Color,
    actionKeyBg: Color,
    onSelect: (ClipboardEntry) -> Unit,
    onTogglePin: (ClipboardEntry) -> Unit = {},
    onDelete: (ClipboardEntry) -> Unit = {},
    onEdit: (ClipboardEntry) -> Unit = {},
    onClearAll: () -> Unit = {},
    @Suppress("UNUSED_PARAMETER") retentionHours: Int = 1,
    @Suppress("UNUSED_PARAMETER") onRetentionChange: (Int) -> Unit = {},
    onBackToQwerty: () -> Unit,
    backOnRight: Boolean = false,
    palette: ZeroConPalette = LocalZeroConPalette.current
) {
    Column(modifier = Modifier.fillMaxSize().padding(top = 4.dp, bottom = 4.dp, start = 3.dp, end = 3.dp)) {
        Box(modifier = Modifier.fillMaxWidth().height(KeyboardBarHeight)) {
            ClipboardToolbarActions(
                textColor = textColor,
                actionKeyBg = actionKeyBg,
                onBackToQwerty = onBackToQwerty,
                onClearAll = onClearAll,
                backOnRight = backOnRight
            )
        }
        Box(modifier = Modifier.weight(1f).fillMaxWidth()) {
            if (history.isEmpty()) {
                Box(modifier = Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                    Text(text = "クリップボードの履歴はありません", color = palette.textMuted, fontSize = 14.sp)
                }
            } else {
                val pinned = history.filter { it.pinned }
                val recent = history.filter { !it.pinned }
                LazyColumn(
                    modifier = Modifier.fillMaxSize().padding(horizontal = 4.dp),
                    verticalArrangement = Arrangement.spacedBy(4.dp)
                ) {
                    if (pinned.isNotEmpty()) {
                        items(pinned, key = { it.id }) { item ->
                            ClipboardRow(
                                item = item,
                                textColor = textColor,
                                itemBgColor = itemBgColor,
                                actionKeyBg = actionKeyBg,
                                onSelect = onSelect,
                                onTogglePin = onTogglePin,
                                onDelete = onDelete,
                                onEdit = onEdit
                            )
                        }
                    }
                    if (recent.isNotEmpty()) {
                        item {
                            Text(text = "最近", color = palette.textMuted, fontSize = 12.sp, fontWeight = FontWeight.SemiBold, modifier = Modifier.padding(4.dp))
                        }
                        items(recent, key = { it.id }) { item ->
                            ClipboardRow(
                                item = item,
                                textColor = textColor,
                                itemBgColor = itemBgColor,
                                actionKeyBg = actionKeyBg,
                                onSelect = onSelect,
                                onTogglePin = onTogglePin,
                                onDelete = onDelete,
                                onEdit = onEdit
                            )
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun ClipboardRow(
    item: ClipboardEntry,
    textColor: Color,
    itemBgColor: Color,
    actionKeyBg: Color,
    onSelect: (ClipboardEntry) -> Unit,
    onTogglePin: (ClipboardEntry) -> Unit,
    onDelete: (ClipboardEntry) -> Unit,
    onEdit: (ClipboardEntry) -> Unit
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(8.dp))
            .background(itemBgColor)
            .clickable { onSelect(item) }
            .padding(horizontal = 8.dp, vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        if (item.isImage) {
            ClipboardImageThumbnail(
                uri = item.imageUri!!,
                contentDescription = "Image",
                modifier = Modifier.size(40.dp)
            )
        } else {
            Icon(
                painter = painterResource(R.drawable.ic_clipboard),
                contentDescription = "Clipboard",
                tint = if (item.pinned) Color(0xFFFBBF24) else textColor,
                modifier = Modifier.size(18.dp)
            )
        }
        Spacer(modifier = Modifier.width(6.dp))
        Text(
            text = item.preview,
            color = textColor,
            fontSize = 14.sp,
            maxLines = 2,
            modifier = Modifier.weight(1f)
        )
        if (item.entityType != null) {
            Spacer(modifier = Modifier.width(4.dp))
            Surface(shape = RoundedCornerShape(4.dp), color = actionKeyBg) {
                Text(text = item.entityType!!, color = Color(0xFF818CF8), fontSize = 10.sp, modifier = Modifier.padding(horizontal = 4.dp, vertical = 2.dp))
            }
        }
        Spacer(modifier = Modifier.width(8.dp))
        Box(
            modifier = Modifier
                .clip(RoundedCornerShape(4.dp))
                .clickable { onTogglePin(item) }
                .padding(4.dp)
        ) {
            Icon(
                imageVector = Icons.Default.PushPin,
                contentDescription = "Pin",
                tint = if (item.pinned) Color(0xFFFBBF24) else Color(0xFF94A3B8),
                modifier = Modifier.size(18.dp)
            )
        }
        if (!item.isImage) {
            Box(
                modifier = Modifier
                    .clip(RoundedCornerShape(4.dp))
                    .clickable { onEdit(item) }
                    .padding(4.dp)
            ) {
                Icon(imageVector = Icons.Default.Edit, contentDescription = "Edit", tint = Color(0xFF94A3B8), modifier = Modifier.size(18.dp))
            }
        }
        Box(
            modifier = Modifier
                .clip(RoundedCornerShape(4.dp))
                .clickable { onDelete(item) }
                .padding(4.dp)
        ) {
            Icon(imageVector = Icons.Default.Delete, contentDescription = "Delete", tint = Color(0xFF94A3B8), modifier = Modifier.size(18.dp))
        }
    }
}

@Composable
fun ClipboardImageThumbnail(
    uri: android.net.Uri,
    contentDescription: String,
    modifier: Modifier = Modifier
) {
    val context = LocalContext.current
    val bitmap by produceState<android.graphics.Bitmap?>(initialValue = null, uri) {
        value = withContext(Dispatchers.IO) {
            try {
                val resolver = context.contentResolver
                val bounds = android.graphics.BitmapFactory.Options().apply { inJustDecodeBounds = true }
                resolver.openInputStream(uri)?.use { android.graphics.BitmapFactory.decodeStream(it, null, bounds) }
                val sample = if (bounds.outWidth > 0) {
                    var s = 1
                    while (bounds.outWidth / (s * 2) >= 96) s *= 2
                    s
                } else {
                    1
                }
                val opts = android.graphics.BitmapFactory.Options().apply { inSampleSize = sample }
                resolver.openInputStream(uri)?.use { android.graphics.BitmapFactory.decodeStream(it, null, opts) }
            } catch (e: Exception) {
                null
            }
        }
    }
    if (bitmap != null) {
        Image(
            bitmap = bitmap!!.asImageBitmap(),
            contentDescription = contentDescription,
            contentScale = androidx.compose.ui.layout.ContentScale.Crop,
            modifier = modifier.clip(RoundedCornerShape(4.dp))
        )
    } else {
        Box(
            modifier = modifier
                .clip(RoundedCornerShape(4.dp))
                .background(Color(0xFF334155)),
            contentAlignment = Alignment.Center
        ) {
            Icon(
                imageVector = Icons.Default.Image,
                contentDescription = contentDescription,
                tint = Color(0xFF94A3B8),
                modifier = Modifier.size(18.dp)
            )
        }
    }
}

@Composable
fun EmojiPanel(
    categories: List<EmojiCategory>,
    recent: List<String>,
    actionKeyBg: Color,
    keyBgColor: Color,
    textColor: Color,
    palette: ZeroConPalette,
    onSelect: (String) -> Unit,
    onBackToQwerty: () -> Unit,
    onDelete: () -> Unit,
    onSpace: () -> Unit,
    onLongPressSpace: () -> Unit = {},
    onEnter: () -> Unit,
    onCursorLeft: () -> Unit = {},
    onCursorRight: () -> Unit = {},
    onOpenSymbols: (() -> Unit)? = null,
    mode: KeyboardMode = KeyboardMode.JAPANESE,
    onModeFlick: ((FlickDirection) -> Unit)? = null,
    backOnLeft: Boolean = false
) {
    // "recent" is a synthetic first tab, matching Gboard's most-used row.
    val tabs = remember(categories, recent) {
        buildList {
            if (recent.isNotEmpty()) add(EmojiCatalog.RECENT_CATEGORY_ID)
            addAll(categories.map { it.id })
        }
    }
    var selectedTabId by remember { mutableStateOf(tabs.firstOrNull() ?: "") }
    var query by remember { mutableStateOf("") }
    var tonePicker by remember { mutableStateOf<EmojiEntry?>(null) }

    LaunchedEffect(tabs) {
        if (selectedTabId !in tabs) selectedTabId = tabs.firstOrNull() ?: ""
    }

    val recentEntries = remember(recent, categories) { EmojiCatalog.recentEntries(recent, categories) }
    val searchResults = remember(query, categories) { EmojiCatalog.search(categories, query) }
    val visibleEntries = when {
        query.isNotBlank() -> searchResults
        selectedTabId == EmojiCatalog.RECENT_CATEGORY_ID -> recentEntries
        else -> categories.firstOrNull { it.id == selectedTabId }?.entries ?: emptyList()
    }
    val gridState = rememberLazyGridState()
    // A new category or query must start at the top; keeping the old offset hides the
    // first emoji of the newly selected category.
    LaunchedEffect(selectedTabId, query) { gridState.scrollToItem(0) }

    Column(modifier = Modifier.fillMaxSize().padding(top = 4.dp, bottom = 4.dp, start = 3.dp, end = 3.dp)) {
        // 1. Unified Header Row (height == KeyboardBarHeight)
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .height(KeyboardBarHeight)
                .padding(horizontal = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp)
        ) {
            if (backOnLeft) {
                PanelHeaderActionButton(
                    actionKeyBg = actionKeyBg,
                    contentDescription = "キーボードに戻る",
                    onClick = onBackToQwerty
                ) {
                    Icon(
                        imageVector = Icons.AutoMirrored.Filled.ArrowBack,
                        contentDescription = null,
                        tint = textColor,
                        modifier = Modifier.size(18.dp)
                    )
                }
            }
            Row(
                modifier = Modifier
                    .weight(1f)
                    .height(30.dp)
                    .clip(RoundedCornerShape(8.dp))
                    .background(keyBgColor.copy(alpha = LocalKeyboardTheme.current.keySurface.keyFillAlpha))
                    .padding(horizontal = 8.dp),
                verticalAlignment = Alignment.CenterVertically
            ) {
                Icon(
                    imageVector = Icons.Default.Search,
                    contentDescription = null,
                    tint = palette.textMuted,
                    modifier = Modifier.size(16.dp)
                )
                Spacer(modifier = Modifier.width(6.dp))
                BasicTextField(
                    value = query,
                    onValueChange = { query = it },
                    singleLine = true,
                    textStyle = androidx.compose.ui.text.TextStyle(color = textColor, fontSize = 13.5.sp),
                    cursorBrush = androidx.compose.ui.graphics.SolidColor(palette.primaryAccent),
                    modifier = Modifier
                        .weight(1f)
                        .semantics { contentDescription = "絵文字検索フィールド" },
                    decorationBox = { inner ->
                        if (query.isEmpty()) {
                            Text("絵文字を検索", color = palette.textMuted, fontSize = 13.5.sp)
                        }
                        inner()
                    }
                )
                if (query.isNotEmpty()) {
                    Text(
                        text = "×",
                        color = palette.textSecondary,
                        fontSize = 16.sp,
                        modifier = Modifier
                            .clickable { query = "" }
                            .padding(horizontal = 6.dp)
                            .semantics { contentDescription = "検索をクリア" }
                    )
                }
            }
            if (onOpenSymbols != null) {
                PanelHeaderActionButton(
                    actionKeyBg = actionKeyBg,
                    contentDescription = "記号パネルに切り替え",
                    onClick = onOpenSymbols
                ) {
                    Text(
                        text = "!?#",
                        color = textColor,
                        fontSize = 13.sp,
                        fontWeight = FontWeight.SemiBold
                    )
                }
            }
            if (!backOnLeft) {
                PanelHeaderActionButton(
                    actionKeyBg = actionKeyBg,
                    contentDescription = "キーボードに戻る",
                    onClick = onBackToQwerty
                ) {
                    Icon(
                        imageVector = Icons.AutoMirrored.Filled.ArrowBack,
                        contentDescription = null,
                        tint = textColor,
                        modifier = Modifier.size(18.dp)
                    )
                }
            }
        }

        // 2. Category tabs (hidden while searching so results get the full height).
        if (query.isBlank()) {
            // Every category shares the row width, so all tabs stay on screen and
            // reachable without scrolling, as in Gboard.
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .height(PanelCategoryRowHeight)
                    .padding(horizontal = 4.dp, vertical = 2.dp)
                    .semantics { contentDescription = "絵文字カテゴリ" },
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(3.dp)
            ) {
                tabs.forEach { tabId ->
                    val isSelected = tabId == selectedTabId
                    Box(
                        modifier = Modifier
                            .weight(1f)
                            .fillMaxHeight()
                            .clip(RoundedCornerShape(8.dp))
                            .background(if (isSelected) palette.primaryAccent else actionKeyBg.copy(alpha = 0.72f))
                            .clickable { selectedTabId = tabId }
                            .semantics {
                                contentDescription = EmojiCatalog.labelFor(tabId)
                                stateDescription = if (isSelected) "選択中" else "未選択"
                            },
                        contentAlignment = Alignment.Center
                    ) {
                        Text(
                            text = EmojiCatalog.iconFor(tabId),
                            fontSize = 15.sp,
                            color = if (isSelected) palette.onAccent else textColor
                        )
                    }
                }
            }
        }

        // 3. Emoji grid.
        Box(modifier = Modifier.weight(1f).fillMaxWidth()) {
            if (visibleEntries.isEmpty()) {
                Box(modifier = Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                    Text(
                        text = if (query.isNotBlank()) "「$query」に一致する絵文字はありません" else "絵文字がありません",
                        color = palette.textMuted,
                        fontSize = 13.sp
                    )
                }
            } else {
                LazyVerticalGrid(
                    state = gridState,
                    columns = GridCells.Fixed(8),
                    modifier = Modifier.fillMaxSize().padding(horizontal = 2.dp),
                    verticalArrangement = Arrangement.spacedBy(2.dp),
                    horizontalArrangement = Arrangement.spacedBy(2.dp)
                ) {
                    items(visibleEntries, key = { it.emoji }) { entry ->
                        EmojiCell(
                            entry = entry,
                            textColor = textColor,
                            onSelect = onSelect,
                            onLongPress = { tonePicker = entry }
                        )
                    }
                }
            }
        }

        // 4. Skin-tone picker for the long-pressed emoji.
        tonePicker?.let { entry ->
            EmojiTonePicker(
                entry = entry,
                palette = palette,
                onSelect = { emoji ->
                    onSelect(emoji)
                    tonePicker = null
                },
                onDismiss = { tonePicker = null }
            )
        }

        // 5. Unified bottom control row matching main keyboard height and theme.
        PanelBottomControlBar(
            actionKeyBg = actionKeyBg,
            textColor = textColor,
            palette = palette,
            mode = mode,
            onModeFlick = onModeFlick,
            onBackToKeyboard = onBackToQwerty,
            onCursorLeft = onCursorLeft,
            onCursorRight = onCursorRight,
            onSpace = onSpace,
            onLongPressSpace = onLongPressSpace,
            onDelete = onDelete,
            onEnter = onEnter
        )
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun EmojiCell(
    entry: EmojiEntry,
    textColor: Color,
    onSelect: (String) -> Unit,
    onLongPress: () -> Unit
) {
    val currentOnSelect by rememberUpdatedState(onSelect)
    val currentOnLongPress by rememberUpdatedState(onLongPress)
    Box(
        modifier = Modifier
            .fillMaxWidth()
            .aspectRatio(1f)
            .clip(RoundedCornerShape(6.dp))
            // combinedClickable publishes click and long-click actions to accessibility,
            // so the cell works for screen readers and for the UI regression tests.
            .combinedClickable(
                onClick = { currentOnSelect(entry.emoji) },
                onLongClick = if (entry.hasSkinTones) ({ currentOnLongPress() }) else null
            )
            .semantics {
                contentDescription = entry.keywords.firstOrNull()?.let { "${it} ${entry.emoji}" } ?: entry.emoji
            },
        contentAlignment = Alignment.Center
    ) {
        Text(text = entry.emoji, fontSize = 22.sp, color = textColor)
        if (entry.hasSkinTones) {
            // A small corner dot marks emoji that offer skin tones on long press.
            Box(
                modifier = Modifier
                    .align(Alignment.BottomEnd)
                    .padding(3.dp)
                    .size(4.dp)
                    .clip(RoundedCornerShape(2.dp))
                    .background(Color(0xFF94A3B8))
            )
        }
    }
}

@Composable
private fun EmojiTonePicker(
    entry: EmojiEntry,
    palette: ZeroConPalette,
    onSelect: (String) -> Unit,
    onDismiss: () -> Unit
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .height(44.dp)
            .padding(horizontal = 4.dp, vertical = 2.dp)
            .clip(RoundedCornerShape(8.dp))
            .background(palette.surfaceElevated)
            .padding(horizontal = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(4.dp)
    ) {
        Text(
            text = "肌の色",
            color = palette.textSecondary,
            fontSize = 11.sp,
            modifier = Modifier.padding(end = 2.dp)
        )
        (listOf(entry.emoji) + entry.skinTones).forEach { emoji ->
            Box(
                modifier = Modifier
                    .weight(1f)
                    .fillMaxHeight()
                    .clip(RoundedCornerShape(6.dp))
                    .clickable { onSelect(emoji) }
                    .semantics { contentDescription = emoji },
                contentAlignment = Alignment.Center
            ) {
                Text(text = emoji, fontSize = 20.sp)
            }
        }
        Text(
            text = "×",
            color = palette.textSecondary,
            fontSize = 16.sp,
            modifier = Modifier
                .clickable(onClick = onDismiss)
                .padding(horizontal = 6.dp)
                .semantics { contentDescription = "肌の色の選択を閉じる" }
        )
    }
}

data class SymbolCategory(
    val title: String,
    val symbols: List<String>
)

val symbolCategories = listOf(
    SymbolCategory(
        title = "1?#",
        symbols = listOf(
            "1", "2", "3", "4", "5", "6", "7", "8", "9", "0",
            "！", "？", "～", "…", "・", "ー", "@", "#", "$", "%",
            "&", "*", "-", "+", "=", "/", "\\", "_", ":", ";",
            "\"", "'", "`", "~", "|", "^", "<", ">", ",", "."
        )
    ),
    SymbolCategory(
        title = "( )",
        symbols = listOf(
            "「", "」", "『", "』", "（", "）", "【", "】", "［", "］",
            "｛", "｝", "〈", "〉", "《", "》", "〔", "〕", "“", "”",
            "‘", "’", "«", "»", "(", ")", "[", "]", "{", "}"
        )
    ),
    SymbolCategory(
        title = "→",
        symbols = listOf(
            "→", "←", "↑", "↓", "⇒", "⇐", "⇑", "⇓", "⇔", "↔",
            "↕", "↗", "↘", "↖", "↙", "➔", "▶", "◀", "▲", "▼",
            "▷", "◁", "△", "▽", "↩", "↪", "↻", "↺", "⇄", "⇆"
        )
    ),
    SymbolCategory(
        title = "+ -",
        symbols = listOf(
            "＋", "－", "×", "÷", "±", "＝", "≠", "＜", "＞", "≦",
            "≧", "∞", "‰", "％", "°", "℃", "℉", "√", "∠", "∟",
            "⊥", "∂", "∇", "≡", "≒", "≪", "≫", "∽", "∝", "∴",
            "∵", "∈", "∋", "⊆", "⊇", "⊂", "⊃", "∪", "∩", "∀"
        )
    ),
    SymbolCategory(
        title = "①",
        symbols = listOf(
            "①", "②", "③", "④", "⑤", "⑥", "⑦", "⑧", "⑨", "⑩",
            "⑪", "⑫", "⑬", "⑭", "⑮", "⑯", "⑰", "⑱", "⑲", "⑳",
            "❶", "❷", "❸", "❹", "❺", "❻", "❼", "❽", "❾", "❿",
            "Ⅰ", "Ⅱ", "Ⅲ", "Ⅳ", "Ⅴ", "Ⅵ", "Ⅶ", "Ⅷ", "Ⅸ", "Ⅹ",
            "ⅰ", "ⅱ", "ⅲ", "ⅳ", "ⅴ", "ⅵ", "ⅶ", "ⅷ", "ⅸ", "ⅹ"
        )
    ),
    SymbolCategory(
        title = "◇",
        symbols = listOf(
            "○", "●", "◎", "◇", "◆", "□", "■", "△", "▲", "▽",
            "▼", "☆", "★", "♪", "♬", "♭", "♯", "※", "〒", "〆",
            "々", "〇", "♠", "♥", "♦", "♣", "♤", "♡", "♢", "♧",
            "☀", "☁", "☂", "☃", "☎", "✉", "✓", "✔", "✕", "✖"
        )
    ),
    SymbolCategory(
        title = "[全]",
        symbols = listOf(
            "！", "？", "＠", "＃", "＄", "％", "＆", "＊", "（", "）",
            "－", "＋", "＝", "；", "：", "／", "＼", "｜", "～", "＾",
            "＿", "＜", "＞", "［", "］", "｛", "｝", "”", "’", "‘",
            "１", "２", "３", "４", "５", "６", "７", "８", "９", "０"
        )
    ),
    SymbolCategory(
        title = "￥",
        symbols = listOf(
            "￥", "$", "€", "£", "¢", "₩", "₽", "฿", "₺", "₫",
            "元", "円", "銭", "㎝", "㎞", "㎜", "㎎", "㎏", "㏄", "㎖",
            "㎗", "㎘", "㎡", "㎥", "㏘", "㏂", "№", "℡", "㌍", "㌘"
        )
    )
)

@Composable
fun SymbolsPanel(
    recent: List<String> = emptyList(),
    keyBgColor: Color,
    actionKeyBg: Color,
    textColor: Color,
    palette: ZeroConPalette,
    onSelect: (String) -> Unit,
    onBackToQwerty: () -> Unit,
    onDelete: () -> Unit,
    onSpace: () -> Unit,
    onLongPressSpace: () -> Unit = {},
    onEnter: () -> Unit,
    onCursorLeft: () -> Unit,
    onCursorRight: () -> Unit,
    mode: KeyboardMode = KeyboardMode.JAPANESE,
    onModeFlick: ((FlickDirection) -> Unit)? = null,
    onOpenEmoji: (() -> Unit)? = null,
    backOnLeft: Boolean = false
) {
    val allCategories = remember(recent) {
        if (recent.isNotEmpty()) {
            listOf(SymbolCategory(title = RecentSymbolHistory.RECENT_CATEGORY_TITLE, symbols = recent)) + symbolCategories
        } else {
            symbolCategories
        }
    }
    var selectedCategoryTitle by remember { mutableStateOf(allCategories.first().title) }
    val selectedCategory = allCategories.firstOrNull { it.title == selectedCategoryTitle } ?: allCategories.first()
    val currentSymbols = selectedCategory.symbols
    val keySurface = LocalKeyboardTheme.current.keySurface
    val symbolCornerRadius = keySurface.cornerRadiusDp.coerceAtMost(8f).dp

    Column(
        modifier = Modifier.fillMaxSize().padding(top = 4.dp, bottom = 4.dp, start = 3.dp, end = 3.dp),
        verticalArrangement = Arrangement.SpaceBetween
    ) {
        // 1. Unified Header Row (matches EmojiPanel height and right-side button positions)
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .height(KeyboardBarHeight)
                .padding(horizontal = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp)
        ) {
            if (backOnLeft) {
                PanelHeaderActionButton(
                    actionKeyBg = actionKeyBg,
                    contentDescription = "キーボードに戻る",
                    onClick = onBackToQwerty
                ) {
                    Icon(
                        imageVector = Icons.AutoMirrored.Filled.ArrowBack,
                        contentDescription = null,
                        tint = textColor,
                        modifier = Modifier.size(18.dp)
                    )
                }
            }
            Row(
                modifier = Modifier
                    .weight(1f)
                    .height(30.dp)
                    .padding(horizontal = 6.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp)
            ) {
                Text(
                    text = "記号",
                    color = textColor,
                    fontSize = 13.sp,
                    fontWeight = FontWeight.SemiBold
                )
                Text(
                    text = selectedCategory.title,
                    color = palette.textMuted,
                    fontSize = 11.5.sp,
                    maxLines = 1
                )
            }
            if (onOpenEmoji != null) {
                PanelHeaderActionButton(
                    actionKeyBg = actionKeyBg,
                    contentDescription = "絵文字パネルに切り替え",
                    onClick = onOpenEmoji
                ) {
                    Icon(
                        imageVector = Icons.Default.Mood,
                        contentDescription = null,
                        tint = textColor,
                        modifier = Modifier.size(18.dp)
                    )
                }
            }
            if (!backOnLeft) {
                PanelHeaderActionButton(
                    actionKeyBg = actionKeyBg,
                    contentDescription = "キーボードに戻る",
                    onClick = onBackToQwerty
                ) {
                    Icon(
                        imageVector = Icons.AutoMirrored.Filled.ArrowBack,
                        contentDescription = null,
                        tint = textColor,
                        modifier = Modifier.size(18.dp)
                    )
                }
            }
        }

        // 2. Category Bar (identical height & chip shape to EmojiPanel)
        LazyRow(
            modifier = Modifier
                .fillMaxWidth()
                .height(PanelCategoryRowHeight)
                .padding(horizontal = 4.dp, vertical = 2.dp),
            horizontalArrangement = Arrangement.spacedBy(4.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            items(allCategories.size) { idx ->
                val cat = allCategories[idx]
                val isSelected = (cat.title == selectedCategory.title)
                Box(
                    modifier = Modifier
                        .fillMaxHeight()
                        .clip(RoundedCornerShape(8.dp))
                        .background(if (isSelected) palette.primaryAccent else actionKeyBg.copy(alpha = 0.72f))
                        .clickable { selectedCategoryTitle = cat.title }
                        .padding(horizontal = 12.dp),
                    contentAlignment = Alignment.Center
                ) {
                    Text(
                        text = cat.title,
                        color = if (isSelected) palette.onAccent else textColor,
                        fontSize = 12.5.sp,
                        fontWeight = if (isSelected) FontWeight.Bold else FontWeight.Medium
                    )
                }
            }
        }

        // 3. Symbols Grid
        LazyVerticalGrid(
            columns = GridCells.Fixed(10),
            modifier = Modifier
                .fillMaxWidth()
                .weight(1f)
                .padding(horizontal = 2.dp, vertical = 2.dp),
            verticalArrangement = Arrangement.spacedBy(3.dp),
            horizontalArrangement = Arrangement.spacedBy(2.dp)
        ) {
            items(currentSymbols) { sym ->
                Box(
                    modifier = Modifier
                        .height(38.dp)
                        .clip(RoundedCornerShape(symbolCornerRadius))
                        .background(keyBgColor.copy(alpha = keySurface.keyFillAlpha))
                        .clickable { onSelect(sym) },
                    contentAlignment = Alignment.Center
                ) {
                    Text(text = sym, color = textColor, fontSize = 16.sp, fontWeight = FontWeight.Medium)
                }
            }
        }

        // 4. Unified bottom control row
        PanelBottomControlBar(
            actionKeyBg = actionKeyBg,
            textColor = textColor,
            palette = palette,
            mode = mode,
            onModeFlick = onModeFlick,
            onBackToKeyboard = onBackToQwerty,
            onCursorLeft = onCursorLeft,
            onCursorRight = onCursorRight,
            onSpace = {
                val fullwidthSpace = SymbolsPanelPolicy.spaceCommitText(selectedCategory.title)
                if (fullwidthSpace != null) {
                    onSelect(fullwidthSpace)
                } else {
                    onSpace()
                }
            },
            onLongPressSpace = onLongPressSpace,
            onDelete = onDelete,
            onEnter = onEnter
        )
    }
}
