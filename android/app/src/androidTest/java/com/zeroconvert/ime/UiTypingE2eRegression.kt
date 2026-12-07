package com.zeroconvert.ime

import android.accessibilityservice.AccessibilityServiceInfo
import android.app.Activity
import android.app.Instrumentation
import android.content.Context
import android.content.Intent
import android.graphics.Rect
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.accessibility.AccessibilityNodeInfo
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.InputMethodManager
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicReference

/**
 * Reusable on-device E2E UI typing regression that operates the real on-screen
 * ZeroConvert IME keyboard via UiAutomation (accessibility clicks + MotionEvent taps)
 * and verifies committed text in a real EditText (PortTestActivity).
 *
 * Driven by a shared JSON corpus (default `/data/local/tmp/e2e-typing-corpus.json`,
 * with built-in fallback cases when the file is absent).
 */
internal class UiTypingE2eRegression(
    private val instrumentation: Instrumentation,
    private val arguments: Bundle?,
) {
    private val uiAutomation = instrumentation.uiAutomation
    private val targetContext = instrumentation.targetContext

    private fun <T> onUi(action: () -> T): T {
        val value = AtomicReference<T>()
        val error = AtomicReference<Throwable?>()
        val finished = CountDownLatch(1)
        val pending = AtomicBoolean(true)
        Handler(Looper.getMainLooper()).post {
            if (pending.get()) {
                try {
                    value.set(action())
                } catch (failure: Throwable) {
                    error.set(failure)
                } finally {
                    finished.countDown()
                }
            }
        }
        if (!finished.await(5, TimeUnit.SECONDS)) {
            pending.set(false)
            error("Main thread did not complete UI action within 5 seconds")
        }
        error.get()?.let { throw it }
        return value.get()
    }

    private fun findNode(matches: (AccessibilityNodeInfo) -> Boolean): AccessibilityNodeInfo? {
        if (Build.VERSION.SDK_INT >= 33) uiAutomation.clearCache()
        fun visit(node: AccessibilityNodeInfo, depth: Int): AccessibilityNodeInfo? {
            if (matches(node)) return node
            if (depth >= 32) return null
            for (index in 0 until minOf(node.childCount, 256)) {
                node.getChild(index)?.let { child ->
                    visit(child, depth + 1)?.let { return it }
                }
            }
            return null
        }
        for (window in uiAutomation.windows) {
            window.root?.let { visit(it, 0)?.let { found -> return found } }
        }
        return null
    }

    private fun findText(text: String): AccessibilityNodeInfo? = findNode {
        val label = it.text?.toString()
        val description = it.contentDescription?.toString()
        label == text ||
            description == text ||
            label?.startsWith("$text、") == true ||
            description?.startsWith("$text、") == true
    }

    private fun clickText(text: String, timeoutMs: Long = 2500): Boolean {
        val deadline = SystemClock.uptimeMillis() + timeoutMs
        do {
            var node = findText(text)
            repeat(8) {
                val current = node ?: return@repeat
                if (current.isClickable && current.performAction(AccessibilityNodeInfo.ACTION_CLICK)) {
                    return true
                }
                node = current.parent
            }
            SystemClock.sleep(40)
        } while (SystemClock.uptimeMillis() < deadline)
        return false
    }

    private fun touchKey(label: String, timeoutMs: Long = 2500): Boolean {
        val deadline = SystemClock.uptimeMillis() + timeoutMs
        var target: AccessibilityNodeInfo? = null
        while (SystemClock.uptimeMillis() < deadline) {
            target = findText(label)
            if (target != null) break
            SystemClock.sleep(40)
        }
        val node = target ?: return false
        val bounds = Rect().also { node.getBoundsInScreen(it) }
        val downTime = SystemClock.uptimeMillis()
        fun inject(action: Int): Boolean {
            val event = MotionEvent.obtain(
                downTime,
                SystemClock.uptimeMillis(),
                action,
                bounds.exactCenterX(),
                bounds.exactCenterY(),
                0,
            )
            return try {
                uiAutomation.injectInputEvent(event, true)
            } finally {
                event.recycle()
            }
        }
        if (!inject(MotionEvent.ACTION_DOWN)) return false
        SystemClock.sleep(30)
        val ok = inject(MotionEvent.ACTION_UP)
        instrumentation.waitForIdleSync()
        return ok
    }

    private fun injectHardwareKey(keyCode: Int): Boolean {
        val now = SystemClock.uptimeMillis()
        val down = KeyEvent(now, now, KeyEvent.ACTION_DOWN, keyCode, 0)
        val up = KeyEvent(now, now + 20, KeyEvent.ACTION_UP, keyCode, 0)
        val okDown = uiAutomation.injectInputEvent(down, true)
        val okUp = uiAutomation.injectInputEvent(up, true)
        return okDown && okUp
    }

    private fun pressBackspace(): Boolean =
        clickText("Backspace", 800) ||
            touchKey("Backspace", 800) ||
            clickText("削除", 400) ||
            injectHardwareKey(KeyEvent.KEYCODE_DEL)

    private fun pressCursorLeft(): Boolean =
        clickText("◀", 400) ||
            touchKey("◀", 400) ||
            injectHardwareKey(KeyEvent.KEYCODE_DPAD_LEFT)

    private fun pressCursorRight(): Boolean =
        clickText("▶", 400) ||
            touchKey("▶", 400) ||
            injectHardwareKey(KeyEvent.KEYCODE_DPAD_RIGHT)

    private fun waitUntil(message: String, timeoutMs: Long = 10_000, condition: () -> Boolean) {
        val deadline = SystemClock.uptimeMillis() + timeoutMs
        while (SystemClock.uptimeMillis() < deadline) {
            if (condition()) return
            SystemClock.sleep(60)
        }
        error(message)
    }

    private fun typeOnScreenKey(ch: Char, delayMs: Long) {
        val ok = when (ch) {
            ',' -> touchKey("、を入力") || clickText("、を入力")
            '.' -> touchKey("。を入力") || clickText("。を入力")
            '-' -> touchKey("ーを入力") || clickText("ーを入力") || clickText("-を入力")
            ' ' -> clickText("空白") || clickText("スペース") || clickText("変換")
            in 'a'..'z' -> clickText("${ch}を入力")
            in 'A'..'Z' -> clickText("${ch.lowercaseChar()}を入力")
            else -> clickText("${ch}を入力")
        }
        check(ok) { "On-screen key not found or could not be tapped: '$ch' (keyboard may have crashed or dismissed)" }
        if (delayMs > 0) SystemClock.sleep(delayMs)
    }

    private fun loadCorpusCases(): List<JSONObject> {
        val corpusPath = arguments?.getString("corpusPath") ?: "/data/local/tmp/e2e-typing-corpus.json"
        val file = File(corpusPath)
        val root = if (file.exists()) {
            JSONObject(file.readText(Charsets.UTF_8))
        } else {
            JSONObject(DEFAULT_CORPUS_JSON)
        }
        val array = root.getJSONArray("cases")
        val filter = arguments?.getString("caseFilter").orEmpty()
        val list = ArrayList<JSONObject>(array.length())
        for (i in 0 until array.length()) {
            val item = array.getJSONObject(i)
            if (filter.isEmpty() || item.optString("name").contains(filter)) {
                list.add(item)
            }
        }
        return list
    }

    fun run(): Pair<Int, Bundle> {
        val report = StringBuilder()
        val resultArray = JSONArray()
        var failures = 0
        val repeatCount = arguments?.getString("repeat")?.toIntOrNull()?.coerceAtLeast(1) ?: 1
        val defaultDelayMs = arguments?.getString("keyDelayMs")?.toLongOrNull()?.coerceAtLeast(0L) ?: 20L
        val speedProfile = arguments?.getString("speedProfile")?.takeIf { it.isNotBlank() } ?: "human"
        val seed = arguments?.getString("seed")?.toLongOrNull() ?: 20261206L
        val disableLearning = arguments?.getString("disableLearning") == "true"
        val profilesToRun = if (speedProfile == "all") {
            listOf("burst", "human", "mid_flight_cancel")
        } else {
            listOf(speedProfile)
        }
        val rng = java.util.Random(seed)
        val cases = loadCorpusCases()

        val info = uiAutomation.serviceInfo
        info.flags = info.flags or AccessibilityServiceInfo.FLAG_RETRIEVE_INTERACTIVE_WINDOWS
        uiAutomation.serviceInfo = info

        var activity: PortTestActivity? = null
        val monitor = instrumentation.addMonitor(PortTestActivity::class.java.name, null, false)
        try {
            targetContext.startActivity(
                Intent(targetContext, PortTestActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            )
            activity = monitor.waitForActivityWithTimeout(10_000) as? PortTestActivity
        } finally {
            instrumentation.removeMonitor(monitor)
        }
        val testActivity = checkNotNull(activity) {
            "PortTestActivity did not launch; keep the device unlocked"
        }

        val prefs = targetContext.getSharedPreferences(ZeroConvertInputMethodService.PREFS_SETTINGS, Context.MODE_PRIVATE)
        val layoutKey = ZeroConvertInputMethodService.KEY_JAPANESE_LAYOUT
        val hadLayout = prefs.contains(layoutKey)
        val savedLayout = prefs.getString(layoutKey, JapaneseInputLayout.FLICK_12KEY.name)
        val hadLearningMode = prefs.contains(LearningPolicy.KEY)
        val savedLearningMode = prefs.getString(LearningPolicy.KEY, null)
        val savedPolicyMode = LearningPolicy.mode

        val field = testActivity.field
        val imm = targetContext.getSystemService(Context.INPUT_METHOD_SERVICE) as InputMethodManager

        try {
            waitUntil("Test editor has no window focus") { onUi { field.hasWindowFocus() } }
            android.os.ParcelFileDescriptor.AutoCloseInputStream(
                uiAutomation.executeShellCommand("ime set ${targetContext.packageName}/.ZeroConvertInputMethodService")
            ).use { it.readBytes() }
            SystemClock.sleep(400)
            onUi {
                prefs.edit().apply {
                    putString(layoutKey, JapaneseInputLayout.QWERTY.name)
                    if (disableLearning) {
                        putString(LearningPolicy.KEY, LearningMode.DISABLED.storageValue)
                    }
                }.commit()
                if (disableLearning) {
                    LearningPolicy.mode = LearningMode.DISABLED
                }
                field.showSoftInputOnFocus = true
                field.requestFocus()
                imm.showSoftInput(field, InputMethodManager.SHOW_IMPLICIT)
            }
            waitUntil("ZeroConvert IME keyboard did not appear", timeoutMs = 15_000) {
                findText("aを入力") != null || findText("あを入力") != null || findText("QWERTY") != null
            }

            // Ensure Japanese QWERTY mode
            repeat(2) {
                if (findText("入力モード:日本語") == null) {
                    clickText("入力モード:英語", 200) || clickText("入力モード:数字", 200)
                }
            }
            if (findText("QWERTY") != null) clickText("QWERTY", 1000)
            waitUntil("Japanese QWERTY keys did not appear", timeoutMs = 10_000) {
                findText("aを入力") != null && findText("tを入力") != null
            }

            fun nextKeyDelayMs(profile: String, baseDelayMs: Long, charIndex: Int): Long = when (profile) {
                "burst" -> 8L + rng.nextInt(9)
                "human" -> {
                    val pauseEvery = 7 + rng.nextInt(6)
                    if (charIndex > 0 && charIndex % pauseEvery == 0) {
                        140L + rng.nextInt(131)
                    } else {
                        40L + rng.nextInt(61)
                    }
                }
                "mid_flight_cancel" -> 150L + rng.nextInt(91)
                else -> baseDelayMs
            }

            for (round in 1..repeatCount) {
                for (activeProfile in profilesToRun) {
                    for (caseObj in cases) {
                        val name = caseObj.getString("name")
                        val minLen = caseObj.optInt("min_length", 1)
                        val baseDelayMs = caseObj.optLong("key_delay_ms", defaultDelayMs)
                        val steps = caseObj.getJSONArray("steps")
                        val expectedTokens = caseObj.optJSONArray("must_contain_any")
                        val enableTranslation = caseObj.optBoolean("enable_translation", false)
                        val allowAsyncEditor = caseObj.optBoolean("allow_async_editor", enableTranslation)
                        val prevTranslationEnabled = prefs.getBoolean(ZeroConvertInputMethodService.KEY_TRANSLATION_ENABLED, false)
                        if (enableTranslation && !prevTranslationEnabled) {
                            onUi { prefs.edit().putBoolean(ZeroConvertInputMethodService.KEY_TRANSLATION_ENABLED, true).apply() }
                            SystemClock.sleep(300)
                        }
                        val caseErrors = mutableListOf<String>()
                        val started = SystemClock.elapsedRealtime()
                        var keyCount = 0
                        var typedIndex = 0

                        onUi {
                            field.setText("")
                            imm.restartInput(field)
                        }
                        SystemClock.sleep(150)

                        try {
                            // Confirm keyboard is still alive before starting case
                            waitUntil("Keyboard disappeared before case $name", timeoutMs = 5_000) {
                                findText("aを入力") != null
                            }
                            var peakLen = 0
                            for (i in 0 until steps.length()) {
                                val step = steps.getJSONObject(i)
                                when (val op = step.getString("op")) {
                                    "type" -> {
                                        val text = step.getString("text")
                                        for (ch in text) {
                                            val d = nextKeyDelayMs(activeProfile, baseDelayMs, typedIndex)
                                            typeOnScreenKey(ch, d)
                                            keyCount++
                                            typedIndex++
                                        }
                                        val curLen = onUi { field.text.length }
                                        if (curLen > peakLen) peakLen = curLen
                                        if (!allowAsyncEditor && text.length >= 6 && curLen == 0) {
                                            caseErrors.add("editor text dropped to 0 chars after typing '${text.take(12)}'")
                                        }
                                    }
                                    "click" -> {
                                        val target = step.getString("text")
                                        val timeout = step.optLong("timeout_ms", 2500L)
                                        if (target == "翻訳") {
                                            clickText("クリップボード候補を閉じる", 250)
                                        }
                                        val clicked = clickText(target, timeout)
                                        if (!clicked) {
                                            val labels = mutableListOf<String>()
                                            findNode { n ->
                                                val t = n.text?.toString()
                                                val d = n.contentDescription?.toString()
                                                if (!t.isNullOrEmpty()) labels.add("T:$t")
                                                if (!d.isNullOrEmpty()) labels.add("D:$d")
                                                false
                                            }
                                            error("Target '$target' missing during $name; visible=${labels.distinct().take(40)}")
                                        }
                                        keyCount++
                                        SystemClock.sleep(step.optLong("after_ms", 200L))
                                    }
                                    "wait_for_text" -> {
                                        val timeout = step.optLong("timeout_ms", 15_000L)
                                        val minWaitLen = step.optInt("min_length", 1)
                                        val deadline = SystemClock.uptimeMillis() + timeout
                                        var latest = ""
                                        while (SystemClock.uptimeMillis() < deadline) {
                                            latest = onUi { field.text.toString() }
                                            if (latest.trim().length >= minWaitLen) break
                                            SystemClock.sleep(150)
                                        }
                                        if (latest.trim().length < minWaitLen) {
                                            caseErrors.add("wait_for_text timed out (len=${latest.length}, text='$latest')")
                                        }
                                    }
                                    "backspace" -> {
                                        val count = step.optInt("count", 1)
                                        repeat(count) {
                                            check(pressBackspace()) { "Backspace key missing during $name" }
                                            keyCount++
                                            val bsDelay = if (activeProfile == "mid_flight_cancel") (140L + rng.nextInt(71)) else 50L
                                            SystemClock.sleep(bsDelay)
                                        }
                                    }
                                    "left" -> {
                                        val count = step.optInt("count", 1)
                                        repeat(count) {
                                            check(pressCursorLeft()) { "Cursor left key missing during $name" }
                                            keyCount++
                                            SystemClock.sleep(50)
                                        }
                                    }
                                    "right" -> {
                                        val count = step.optInt("count", 1)
                                        repeat(count) {
                                            check(pressCursorRight()) { "Cursor right key missing during $name" }
                                            keyCount++
                                            SystemClock.sleep(50)
                                        }
                                    }
                                    "wait" -> {
                                        SystemClock.sleep(step.optLong("ms", 200L))
                                    }
                                    "commit" -> {
                                        val committed = clickText("確定", 800) || clickText("Enter", 800)
                                        check(committed) { "Commit/Enter key missing during $name" }
                                        keyCount++
                                        SystemClock.sleep(200)
                                    }
                                    else -> caseErrors.add("unknown op: $op")
                                }
                            }

                            // Wait for final text to settle
                            SystemClock.sleep(250)
                            val (finalText, composingStart) = onUi {
                                val t = field.text
                                t.toString() to BaseInputConnection.getComposingSpanStart(t)
                            }

                            if (finalText.isBlank()) {
                                caseErrors.add("final editor text is empty (peakLen=$peakLen)")
                            }
                            if (finalText.length < minLen) {
                                caseErrors.add("final length ${finalText.length} < min_length $minLen (possible text loss; text='$finalText')")
                            }
                            if (composingStart != -1) {
                                caseErrors.add("composition remained uncommitted at index $composingStart")
                            }
                            if (expectedTokens != null && expectedTokens.length() > 0) {
                                var matched = false
                                for (t in 0 until expectedTokens.length()) {
                                    if (finalText.contains(expectedTokens.getString(t))) {
                                        matched = true
                                        break
                                    }
                                }
                                if (!matched) {
                                    caseErrors.add("output did not contain any expected token")
                                }
                            }

                            val elapsed = SystemClock.elapsedRealtime() - started
                            val passed = caseErrors.isEmpty()
                            if (!passed) failures++
                            val preview = if (finalText.length > 50) finalText.take(50) + "..." else finalText
                            val line = "[${if (passed) "PASS" else "FAIL"}] r$round [$activeProfile] $name | keys=$keyCount len=${finalText.length} ${elapsed}ms | $preview"
                            report.appendLine(line)
                            for (err in caseErrors) report.appendLine("       ERR: $err")
                            instrumentation.sendStatus(0, Bundle().apply { putString("stream", "$line\n") })

                            resultArray.put(
                                JSONObject()
                                    .put("round", round)
                                    .put("speed_profile", activeProfile)
                                    .put("name", name)
                                    .put("passed", passed)
                                    .put("keys", keyCount)
                                    .put("length", finalText.length)
                                    .put("elapsed_ms", elapsed)
                                    .put("output", finalText)
                                    .put("errors", JSONArray(caseErrors))
                            )
                        } catch (t: Throwable) {
                            failures++
                            val elapsed = SystemClock.elapsedRealtime() - started
                            val line = "[FAIL] r$round [$activeProfile] $name | EXCEPTION ${t.javaClass.simpleName}: ${t.message}"
                            report.appendLine(line)
                            instrumentation.sendStatus(0, Bundle().apply { putString("stream", "$line\n") })
                            resultArray.put(
                                JSONObject()
                                    .put("round", round)
                                    .put("speed_profile", activeProfile)
                                    .put("name", name)
                                    .put("passed", false)
                                    .put("keys", keyCount)
                                    .put("elapsed_ms", elapsed)
                                    .put("errors", JSONArray(listOf("${t.javaClass.simpleName}: ${t.message}")))
                            )
                        }
                    }
                }
            }
        } finally {
            onUi {
                prefs.edit().apply {
                    if (hadLayout) putString(layoutKey, savedLayout) else remove(layoutKey)
                    if (disableLearning) {
                        if (hadLearningMode) putString(LearningPolicy.KEY, savedLearningMode) else remove(LearningPolicy.KEY)
                    }
                }.commit()
                if (disableLearning) {
                    LearningPolicy.mode = savedPolicyMode
                }
                field.setText("")
                imm.restartInput(field)
            }
        }

        val summaryJson = JSONObject()
            .put("platform", "android")
            .put("speed_profile", speedProfile)
            .put("seed", seed)
            .put("repeat", repeatCount)
            .put("disable_learning", disableLearning)
            .put("total_cases", resultArray.length())
            .put("failures", failures)
            .put("results", resultArray)
        val outPath = arguments?.getString("outPath")
        if (!outPath.isNullOrBlank()) {
            runCatching { File(outPath).writeText(summaryJson.toString(2), Charsets.UTF_8) }
        }
        report.appendLine("SUMMARY: total=${resultArray.length()} failures=$failures")
        val bundle = Bundle().apply { putString(Instrumentation.REPORT_KEY_STREAMRESULT, report.toString()) }
        return (if (failures == 0) Activity.RESULT_OK else Activity.RESULT_CANCELED) to bundle
    }

    companion object {
        private const val DEFAULT_CORPUS_JSON = """
        {
          "version": 1,
          "cases": [
            {
              "name": "builtin_long_japanese",
              "min_length": 20,
              "must_contain_any": ["日本語", "にほんご", "入力", "にゅうりょく"],
              "steps": [
                { "op": "type", "text": "nihongononagaibunshouwogamenjoukarajissaininyuuryokushimasu." },
                { "op": "wait", "ms": 400 },
                { "op": "commit" }
              ]
            },
            {
              "name": "builtin_typo_and_continue",
              "min_length": 12,
              "must_contain_any": ["しゅてん", "酒呑", "終点", "出展", "どうじ", "童子", "物語", "ものがたり"],
              "steps": [
                { "op": "type", "text": "shutenn" },
                { "op": "wait", "ms": 500 },
                { "op": "type", "text": "doujinomonogatari" },
                { "op": "wait", "ms": 400 },
                { "op": "commit" }
              ]
            }
          ]
        }
        """
    }
}
