package com.zeroconvert.ime.assist

import com.zeroconvert.ime.engine.WindowsEngine

class ModelCorrector(private val inference: AssistInference) {
    fun suggest(
        context: String,
        input: String,
        baseline: String,
        baselineReading: String = "",
        rawInput: String = "",
        touchHints: String = "",
        inputMode: String = "",
        autoCorrectionStrength: String = "standard",
        originReading: String = "",
        originRaw: String = "",
        originTouchHints: String = "",
        appliedPrefix: String = "",
    ): AiAssistResult? {
        if (input.hasPendingRomaji()) return null
        return WindowsEngine.assist(
            "correction",
            context,
            input,
            baseline,
            inference,
            baselineReading,
            rawInput,
            touchHints,
            inputMode,
            autoCorrectionStrength,
            originReading,
            originRaw,
            originTouchHints,
            appliedPrefix,
        )
    }
}
