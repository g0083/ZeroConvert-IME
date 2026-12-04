package com.zeroconvert.ime

import android.app.Activity
import android.app.Instrumentation
import android.os.Bundle
import com.zeroconvert.ime.azookey.input.ComposingText
import com.zeroconvert.ime.azookey.input.InputPiece
import com.zeroconvert.ime.azookey.input.InputStyle
import com.zeroconvert.ime.engine.NativeComposingBuffer
import java.util.Locale

/**
 * On-device ARM64 A/B verification comparing:
 * - BEFORE: Legacy pure-Kotlin DefaultRomanToKana / ComposingText element expansion
 * - AFTER (Native): Unified Rust ComposingBuffer over zero-JSON primitive JNI
 * - AFTER (Hybrid): Production ComposingText backed by NativeComposingBuffer fast-path
 */
internal class ComposingBufferAbRegression(private val instrumentation: Instrumentation) {

    private data class Step(
        val kind: String,
        val text: String = "",
        val style: InputStyle = InputStyle.ROMAN2KANA,
        val count: Int = 0,
    )

    private data class Scenario(
        val name: String,
        val steps: List<Step>,
    )

    private fun styleToNative(style: InputStyle): Int = when (style) {
        InputStyle.ROMAN2KANA -> NativeComposingBuffer.STYLE_ROMAN2KANA
        InputStyle.DIRECT -> NativeComposingBuffer.STYLE_DIRECT
        InputStyle.FROZEN -> NativeComposingBuffer.STYLE_FROZEN
    }

    /**
     * Simulates legacy pre-unification Kotlin ComposingText (pure DefaultRomanToKana,
     * without NativeComposingBuffer and without the automatic terminal-n + DIRECT separator).
     */
    private fun runLegacyKotlin(steps: List<Step>): Pair<String, Int> {
        val text = ComposingText()
        // Disable nativeBuffer via reflection so we measure pure legacy Kotlin path.
        val nbField = ComposingText::class.java.getDeclaredField("nativeBuffer")
        nbField.isAccessible = true
        (nbField.get(text) as? NativeComposingBuffer)?.close()
        nbField.set(text, null)

        for (step in steps) {
            when (step.kind) {
                "type" -> {
                    for (ch in step.text) {
                        // Legacy insertAtCursorPosition(elements) without terminal-n + DIRECT separator rule
                        text.insertAtCursorPosition(listOf(ComposingText.InputElement(ch, step.style)))
                    }
                }
                "move" -> text.moveCursorFromCursorPosition(step.count)
                "bs" -> repeat(step.count) { text.deleteBackwardFromCursorPosition(1) }
                "del" -> repeat(step.count) { text.deleteForwardFromCursorPosition(1) }
            }
        }
        return text.convertTarget to text.convertTargetCursorPosition
    }

    private fun runNativeRust(steps: List<Step>): Pair<String, Int> {
        val buf = checkNotNull(NativeComposingBuffer.createOrNull()) {
            "NativeComposingBuffer unavailable on device"
        }
        buf.use { nb ->
            for (step in steps) {
                when (step.kind) {
                    "type" -> {
                        val st = styleToNative(step.style)
                        for (ch in step.text) {
                            nb.insertChar(ch.code, st)
                        }
                    }
                    "move" -> nb.moveCursor(step.count)
                    "bs" -> repeat(step.count) { nb.deleteBackward(1) }
                    "del" -> repeat(step.count) { nb.deleteForward(1) }
                }
            }
            return nb.convertTarget() to nb.cursorUtf16()
        }
    }

    private fun runProductionComposingText(steps: List<Step>): Pair<String, Int> {
        val text = ComposingText()
        for (step in steps) {
            when (step.kind) {
                "type" -> {
                    for (ch in step.text) {
                        text.insertAtCursorPosition(ch.toString(), step.style)
                    }
                }
                "move" -> text.moveCursorFromCursorPosition(step.count)
                "bs" -> repeat(step.count) { text.deleteBackwardFromCursorPosition(1) }
                "del" -> repeat(step.count) { text.deleteForwardFromCursorPosition(1) }
            }
        }
        return text.convertTarget to text.convertTargetCursorPosition
    }

    private fun percentileUs(sortedNs: List<Long>, p: Double): Double {
        if (sortedNs.isEmpty()) return 0.0
        val idx = ((sortedNs.size - 1) * p).toInt().coerceIn(0, sortedNs.size - 1)
        return sortedNs[idx] / 1000.0
    }

    fun run(): Pair<Int, Bundle> {
        val report = StringBuilder()
        var failures = 0

        val available = NativeComposingBuffer.isAvailable
        report.appendLine("native_available=$available")
        if (!available) {
            val bundle = Bundle().apply { putString(Instrumentation.REPORT_KEY_STREAMRESULT, report.toString()) }
            return Activity.RESULT_CANCELED to bundle
        }

        val scenarios = listOf(
            Scenario("basic_sentence", listOf(Step("type", "kyouhaiitenkidesu", InputStyle.ROMAN2KANA))),
            Scenario("long_sentence", listOf(Step("type", "watasihanihongowonyuuryokusimasu", InputStyle.ROMAN2KANA))),
            Scenario("terminal_n_single_direct", listOf(
                Step("type", "an", InputStyle.ROMAN2KANA),
                Step("type", "A", InputStyle.DIRECT),
            )),
            Scenario("terminal_n_double_direct", listOf(
                Step("type", "ann", InputStyle.ROMAN2KANA),
                Step("type", "A", InputStyle.DIRECT),
                Step("type", "wosaiyousuru", InputStyle.ROMAN2KANA),
            )),
            Scenario("terminal_n_single_long", listOf(
                Step("type", "an", InputStyle.ROMAN2KANA),
                Step("type", "A", InputStyle.DIRECT),
                Step("type", "wosaiyousuru", InputStyle.ROMAN2KANA),
            )),
            Scenario("consecutive_uppercase", listOf(
                Step("type", "ann", InputStyle.ROMAN2KANA),
                Step("type", "ABC", InputStyle.DIRECT),
                Step("type", "no", InputStyle.ROMAN2KANA),
            )),
            Scenario("mid_cursor_insert", listOf(
                Step("type", "nihongo", InputStyle.ROMAN2KANA),
                Step("move", count = -2),
                Step("type", "X", InputStyle.DIRECT),
            )),
            Scenario("mid_cursor_backspace", listOf(
                Step("type", "nihongo", InputStyle.ROMAN2KANA),
                Step("move", count = -2),
                Step("bs", count = 1),
            )),
            Scenario("mid_cursor_delete", listOf(
                Step("type", "nihongo", InputStyle.ROMAN2KANA),
                Step("move", count = -2),
                Step("del", count = 1),
            )),
            Scenario("repeated_backspace", listOf(
                Step("type", "kyouhaiitenkidesu", InputStyle.ROMAN2KANA),
                Step("bs", count = 5),
            )),
            Scenario("rapid_burst", listOf(
                Step("type", "aiueokakikukekosasisuseso", InputStyle.ROMAN2KANA),
            )),
        )

        var legacyExactMatches = 0
        var rustProdMatches = 0
        for (sc in scenarios) {
            val (legacyOut, legacyCur) = runLegacyKotlin(sc.steps)
            val (rustOut, rustCur) = runNativeRust(sc.steps)
            val (prodOut, prodCur) = runProductionComposingText(sc.steps)
            val rustVsProd = (rustOut == prodOut && rustCur == prodCur)
            val legacyVsProd = (legacyOut == prodOut && legacyCur == prodCur)
            if (rustVsProd) rustProdMatches++ else failures++
            if (legacyVsProd) legacyExactMatches++
            report.appendLine(
                String.format(
                    Locale.US,
                    "CASE %-26s | legacy=%s(%d) | rust=%s(%d) | prod=%s(%d) | legacy==prod:%s | rust==prod:%s",
                    sc.name, legacyOut, legacyCur, rustOut, rustCur, prodOut, prodCur, legacyVsProd, rustVsProd
                )
            )
        }

        // Native Rust differential revert & chained refinement checks on ARM64
        NativeComposingBuffer.createOrNull()!!.use { nb ->
            nb.insertStr("uresui", NativeComposingBuffer.STYLE_ROMAN2KANA)
            val snap1 = nb.applyCorrection("うれしい", null, false)!!
            nb.insertChar('A'.code, NativeComposingBuffer.STYLE_DIRECT)
            nb.insertStr("koto", NativeComposingBuffer.STYLE_ROMAN2KANA)
            val revOk = nb.revertCorrection(snap1, true)
            val revOut = nb.convertTarget()
            snap1.close()
            val ok = revOk && revOut == "うれすいAこと"
            if (!ok) failures++
            report.appendLine("CASE typo_differential_revert   | ok=$ok out=$revOut")
        }
        NativeComposingBuffer.createOrNull()!!.use { nb ->
            nb.insertStr("konniti", NativeComposingBuffer.STYLE_ROMAN2KANA)
            val s1 = nb.applyCorrection("こんにち", null, false)!!
            nb.insertStr("ha", NativeComposingBuffer.STYLE_ROMAN2KANA)
            val s2 = nb.applyCorrection("こんばんは", s1, true)!!
            val revOk = nb.revertCorrection(s2, false)
            val revOut = nb.convertTarget()
            s1.close()
            s2.close()
            val ok = revOk && revOut == "こんいちは"
            if (!ok) failures++
            report.appendLine("CASE chained_second_revert      | ok=$ok out=$revOut")
        }

        // Warmed per-keystroke latency benchmark on ARM64 (200 iterations x 32 keys = 6,400 keystrokes)
        val benchText = "watasihanihongowonyuuryokusimasu"
        val iterations = 200
        val warmup = 20

        // 1. Legacy Kotlin
        val nbField = ComposingText::class.java.getDeclaredField("nativeBuffer")
        nbField.isAccessible = true
        val legacyTimes = ArrayList<Long>(iterations * benchText.length)
        run {
            val t = ComposingText()
            (nbField.get(t) as? NativeComposingBuffer)?.close()
            nbField.set(t, null)
            repeat(warmup + iterations) { iter ->
                t.stopComposition()
                for (ch in benchText) {
                    val t0 = System.nanoTime()
                    t.insertAtCursorPosition(listOf(ComposingText.InputElement(ch, InputStyle.ROMAN2KANA)))
                    val dt = System.nanoTime() - t0
                    if (iter >= warmup) legacyTimes.add(dt)
                }
            }
        }

        // 2. Native Rust Primitive JNI
        val rustTimes = ArrayList<Long>(iterations * benchText.length)
        NativeComposingBuffer.createOrNull()!!.use { nb ->
            repeat(warmup + iterations) { iter ->
                nb.clear()
                for (ch in benchText) {
                    val t0 = System.nanoTime()
                    nb.insertChar(ch.code, NativeComposingBuffer.STYLE_ROMAN2KANA)
                    val dt = System.nanoTime() - t0
                    if (iter >= warmup) rustTimes.add(dt)
                }
            }
        }

        // 3. Production ComposingText (with NativeComposingBuffer fast-path)
        val prodTimes = ArrayList<Long>(iterations * benchText.length)
        run {
            val t = ComposingText()
            repeat(warmup + iterations) { iter ->
                t.stopComposition()
                for (ch in benchText) {
                    val t0 = System.nanoTime()
                    t.insertAtCursorPosition(ch.toString(), InputStyle.ROMAN2KANA)
                    val dt = System.nanoTime() - t0
                    if (iter >= warmup) prodTimes.add(dt)
                }
            }
        }

        fun summarize(label: String, samples: MutableList<Long>): String {
            samples.sort()
            val meanUs = samples.average() / 1000.0
            val p50Us = percentileUs(samples, 0.50)
            val p95Us = percentileUs(samples, 0.95)
            val p99Us = percentileUs(samples, 0.99)
            return String.format(
                Locale.US,
                "LATENCY %-22s | n=%d | mean=%.2fus p50=%.2fus p95=%.2fus p99=%.2fus",
                label, samples.size, meanUs, p50Us, p95Us, p99Us
            )
        }

        report.appendLine(summarize("legacy_kotlin", legacyTimes))
        report.appendLine(summarize("rust_primitive_jni", rustTimes))
        report.appendLine(summarize("prod_composing_text", prodTimes))
        report.appendLine(
            "SUMMARY: scenarios=${scenarios.size} legacy_exact=$legacyExactMatches rust_prod_match=$rustProdMatches failures=$failures"
        )

        val bundle = Bundle().apply {
            putString(Instrumentation.REPORT_KEY_STREAMRESULT, "\n" + report.toString())
        }
        return (if (failures == 0) Activity.RESULT_OK else Activity.RESULT_CANCELED) to bundle
    }
}
