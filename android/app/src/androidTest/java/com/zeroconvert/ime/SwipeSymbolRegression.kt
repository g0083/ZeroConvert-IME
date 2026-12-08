package com.zeroconvert.ime

import android.app.Activity
import android.app.Instrumentation
import android.content.Context
import android.content.Intent
import android.os.Bundle
import android.os.SystemClock
import android.view.MotionEvent
import android.view.accessibility.AccessibilityNodeInfo
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.InputMethodManager
import com.zeroconvert.ime.assist.ModelCorrector
import com.zeroconvert.ime.azookey.input.ComposingText
import com.zeroconvert.ime.azookey.input.InputStyle

/** On-device regression for Android QWERTY swipe-symbol composing and typo correction. */
class SwipeSymbolRegression(private val instrumentation: Instrumentation) {
    private fun <T> onUi(action: () -> T): T {
        var result: T? = null
        var failure: Throwable? = null
        instrumentation.runOnMainSync { try { result = action() } catch (error: Throwable) { failure = error } }
        failure?.let { throw it }
        @Suppress("UNCHECKED_CAST") return result as T
    }

    private fun node(label: String): AccessibilityNodeInfo? {
        if (android.os.Build.VERSION.SDK_INT >= 33) instrumentation.uiAutomation.clearCache()
        fun matches(node: AccessibilityNodeInfo): Boolean {
            val text = node.text?.toString()
            val description = node.contentDescription?.toString()
            return text == label || description == label ||
                text?.startsWith("$label、") == true || description?.startsWith("$label、") == true
        }
        fun visit(node: AccessibilityNodeInfo): AccessibilityNodeInfo? {
            if (matches(node)) return node
            for (i in 0 until node.childCount) node.getChild(i)?.let { visit(it)?.let { found -> return found } }
            return null
        }
        return instrumentation.uiAutomation.windows.asSequence().mapNotNull { it.root }.mapNotNull { visit(it) }.firstOrNull()
    }

    private fun collectLabels(prefix: String): List<String> {
        if (android.os.Build.VERSION.SDK_INT >= 33) instrumentation.uiAutomation.clearCache()
        val out = ArrayList<String>()
        fun visit(node: AccessibilityNodeInfo) {
            val d = node.contentDescription?.toString()
            val t = node.text?.toString()
            if (d != null && d.startsWith(prefix)) out.add(d)
            if (t != null && t.startsWith(prefix)) out.add(t)
            for (i in 0 until node.childCount) node.getChild(i)?.let { visit(it) }
        }
        instrumentation.uiAutomation.windows.asSequence().mapNotNull { it.root }.forEach { visit(it) }
        return out.distinct()
    }

    private fun waitFor(message: String, timeoutMs: Long = 5000, condition: () -> Boolean) {
        val deadline = SystemClock.uptimeMillis() + timeoutMs
        while (!condition()) {
            check(SystemClock.uptimeMillis() < deadline) { message }
            SystemClock.sleep(50)
        }
    }

    private fun runShell(cmd: String) {
        instrumentation.uiAutomation.executeShellCommand(cmd).use { pfd ->
            android.os.ParcelFileDescriptor.AutoCloseInputStream(pfd).readBytes()
        }
    }

    private fun tapKey(label: String) {
        var target: AccessibilityNodeInfo? = null
        waitFor("Missing key: $label") { target = node(label); target != null }
        val bounds = android.graphics.Rect().also { checkNotNull(target).getBoundsInScreen(it) }
        val cx = bounds.exactCenterX().toInt()
        val cy = bounds.exactCenterY().toInt()
        runShell("input tap $cx $cy")
        instrumentation.waitForIdleSync()
        SystemClock.sleep(80)
    }

    private fun upFlickKey(label: String, dragDp: Float = 64f) {
        var target: AccessibilityNodeInfo? = null
        waitFor("Missing key for up-flick: $label") { target = node(label); target != null }
        val bounds = android.graphics.Rect().also { checkNotNull(target).getBoundsInScreen(it) }
        val density = instrumentation.targetContext.resources.displayMetrics.density
        val cx = bounds.exactCenterX().toInt()
        val startY = bounds.exactCenterY().toInt()
        val endY = (bounds.exactCenterY() - dragDp * density).toInt()
        runShell("input swipe $cx $startY $cx $endY 140")
        instrumentation.waitForIdleSync()
        SystemClock.sleep(100)
    }

    fun run(): Pair<Int, Bundle> {
        val report = StringBuilder()
        var tests = 0
        var failures = 0
        fun test(name: String, action: () -> Unit) {
            tests++
            try { action(); report.append("PASS $name\n") }
            catch (failure: Throwable) { failures++; report.append("FAIL $name: ${failure.message}\n") }
        }

        val context = instrumentation.targetContext
        KanaKanjiConverter.ensureInitialized(context)
        check(ZenzNative.init(context)) { "Native engine initialization failed" }
        // Wait for async reverse-v2.bin preload to complete on the native scorer thread.
        SystemClock.sleep(2500)

        // 1. Direct native engine test via ModelCorrector
        val nativeCases = listOf(
            Triple("ohaypu", "4:o=0.85", "おはよう"),
            Triple("oh@you", "2:a=1.00", "おはよう"),
            Triple("arig@tou", "4:a=1.00", "ありがとう"),
            Triple("kon!nichiha", "3:n=1.00", "こんにちは"),
            Triple("su?imasenn", "2:m=1.00", "すみません"),
            Triple("o#ushi", "1:s=1.00", "おすし"),
            Triple("ari&atou", "3:g=1.00", "ありがとう"),
        )
        val baseSession = ZenzNative.assistSession()
        val loggingSession = object : com.zeroconvert.ime.assist.AssistInference {
            override val revision: Long get() = baseSession.revision
            override fun complete(
                model: com.zeroconvert.ime.assist.AssistModel,
                prompt: String,
                maxTokens: Int,
                timeoutMs: Int
            ): com.zeroconvert.ime.assist.ModelCompletion {
                val res = baseSession.complete(model, prompt, maxTokens, timeoutMs)
                report.append("    [complete] model=$model prompt=$prompt -> text=${res.text} stop=${res.stopReason}\n")
                return res
            }
        }
        val corrector = ModelCorrector(loggingSession)
        for ((raw, hints, expected) in nativeCases) {
            test("native_swipe_sym_$raw") {
                val composing = ComposingText().apply {
                    raw.forEach { ch ->
                        val effective = PanelTextCommit.punctuationForReading(ch) ?: ch
                        insertAtCursorPosition(effective.toString(), InputStyle.ROMAN2KANA)
                    }
                }
                val surface = composing.convertTarget
                val result = corrector.suggest(
                    context = "",
                    input = surface,
                    baseline = surface,
                    rawInput = raw,
                    touchHints = hints,
                    inputMode = "qwerty_swipe_sym",
                    autoCorrectionStrength = "standard"
                )
                report.append("  [native] raw=$raw surface=$surface hints=$hints -> result=${result?.text} auto=${result?.autoApply}\n")
                check(result != null && result.text == expected) {
                    "raw=$raw surface=$surface hints=$hints expected=$expected got=${result?.text} auto=${result?.autoApply}"
                }
            }
        }

        // 2. Real UI up-flick test on PortTestActivity
        val prefs = context.getSharedPreferences(ZeroConvertInputMethodService.PREFS_SETTINGS, Context.MODE_PRIVATE)
        val keys = listOf(
            ZeroConvertInputMethodService.KEY_JAPANESE_LAYOUT,
            ZeroConvertInputMethodService.KEY_REALTIME_INLINE,
            ZeroConvertInputMethodService.KEY_DICTIONARY_TYPO_CORRECTION,
            ZeroConvertInputMethodService.KEY_TOUCH_TYPO_CORRECTION,
            ZeroConvertInputMethodService.KEY_QWERTY_LONG_PRESS_SYMBOLS,
            ZeroConvertInputMethodService.KEY_AUTO_TYPO_CORRECTION,
            ZeroConvertInputMethodService.KEY_AUTO_COMMIT_ENABLED,
        )
        val saved = prefs.all.filterKeys { it in keys }
        var activity: PortTestActivity? = null
        try {
            val info = instrumentation.uiAutomation.serviceInfo
            info.flags = info.flags or android.accessibilityservice.AccessibilityServiceInfo.FLAG_RETRIEVE_INTERACTIVE_WINDOWS
            instrumentation.uiAutomation.serviceInfo = info
            onUi {
                prefs.edit()
                    .putString(ZeroConvertInputMethodService.KEY_JAPANESE_LAYOUT, JapaneseInputLayout.QWERTY.name)
                    .putBoolean(ZeroConvertInputMethodService.KEY_REALTIME_INLINE, false)
                    .putBoolean(ZeroConvertInputMethodService.KEY_DICTIONARY_TYPO_CORRECTION, true)
                    .putBoolean(ZeroConvertInputMethodService.KEY_TOUCH_TYPO_CORRECTION, true)
                    .putBoolean(ZeroConvertInputMethodService.KEY_QWERTY_LONG_PRESS_SYMBOLS, true)
                    .putBoolean(ZeroConvertInputMethodService.KEY_AUTO_TYPO_CORRECTION, true)
                    .putBoolean(ZeroConvertInputMethodService.KEY_AUTO_COMMIT_ENABLED, false)
                    .apply()
            }
            activity = instrumentation.startActivitySync(
                Intent(context, PortTestActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            ) as PortTestActivity
            val editor = activity
            onUi {
                editor.field.showSoftInputOnFocus = true
                editor.field.requestFocus()
                (context.getSystemService(Context.INPUT_METHOD_SERVICE) as InputMethodManager)
                    .showSoftInput(editor.field, InputMethodManager.SHOW_IMPLICIT)
            }
            waitFor("QWERTY keyboard unavailable") {
                node("aを入力") != null || node("入力モード:日本語") != null || node("入力モード:英語") != null || node("入力モード:数字") != null
            }
            repeat(3) {
                if (node("aを入力") == null) {
                    val modeLabel = when {
                        node("入力モード:英語") != null -> "入力モード:英語"
                        node("入力モード:数字") != null -> "入力モード:数字"
                        else -> null
                    }
                    if (modeLabel != null) {
                        tapKey(modeLabel)
                        SystemClock.sleep(150)
                    }
                }
            }
            if (node("aを入力") == null) {
                val allLabels = collectLabels("")
                report.append("  [debug-labels] ${allLabels.take(40)}\n")
            }
            waitFor("Japanese QWERTY unavailable") {
                node("aを入力") != null
            }

            data class UiCase(val name: String, val prefix: String, val flickKey: Char, val suffix: String, val expectedSymbol: Char, val expectedReading: String)
            val uiCases = listOf(
                UiCase("at_ohayou", "oh", 'a', "you", '@', "おはよう"),
                UiCase("qmark_sumimasen", "su", 'm', "imasenn", '？', "すみません"),
                UiCase("bang_konnichiha", "kon", 'n', "ichiha", '！', "こんにちは"),
                UiCase("hash_osushi", "o", 's', "ushi", '#', "おすし"),
            )
            for (c in uiCases) {
                test("ui_swipe_sym_${c.name}") {
                    onUi {
                        editor.field.setText("")
                        (context.getSystemService(Context.INPUT_METHOD_SERVICE) as InputMethodManager).restartInput(editor.field)
                    }
                    SystemClock.sleep(150)
                    c.prefix.forEach { tapKey("${it}を入力") }
                    upFlickKey("${c.flickKey}を入力")
                    val midText = onUi { editor.field.text.toString() }
                    val midCompStart = onUi { BaseInputConnection.getComposingSpanStart(editor.field.text) }
                    val midCompEnd = onUi { BaseInputConnection.getComposingSpanEnd(editor.field.text) }
                    report.append("  [ui-mid] ${c.name}: text='$midText' comp=[$midCompStart,$midCompEnd]\n")
                    check(midCompStart == 0 && midCompEnd == midText.length) {
                        "Committed on swipe symbol! midText='$midText' comp=[$midCompStart,$midCompEnd]"
                    }
                    check(midText.contains(c.expectedSymbol)) {
                        "Expected symbol '${c.expectedSymbol}' not inserted! midText='$midText'"
                    }
                    c.suffix.forEach { tapKey("${it}を入力") }
                    SystemClock.sleep(1200)
                    val endText = onUi { editor.field.text.toString() }
                    val endCompStart = onUi { BaseInputConnection.getComposingSpanStart(editor.field.text) }
                    val cands = collectLabels("変換候補 ")
                    report.append("  [ui-end] ${c.name}: text='$endText' compStart=$endCompStart cands=${cands.take(5)}\n")
                    check(endCompStart == 0) { "Composition lost after suffix! endText='$endText' compStart=$endCompStart" }
                    check(endText == c.expectedReading || cands.any { it.contains(c.expectedReading) }) {
                        "Correction did not trigger! endText='$endText' cands=${cands.take(6)}"
                    }
                }
            }
        } catch (setupError: Throwable) {
            failures++
            report.append("FAIL ui_setup: ${setupError.message}\n")
        } finally {
            onUi {
                prefs.edit().apply {
                    keys.forEach { key ->
                        when (val value = saved[key]) {
                            is String -> putString(key, value)
                            is Boolean -> putBoolean(key, value)
                            else -> remove(key)
                        }
                    }
                }.apply()
                activity?.field?.setText("")
                activity?.finish()
            }
        }
        return (if (failures == 0) Activity.RESULT_OK else Activity.RESULT_CANCELED) to Bundle().apply {
            putInt("tests", tests)
            putInt("failures", failures)
            putString("stream", "\n$report\nTests: $tests, failures: $failures\n")
        }
    }
}
