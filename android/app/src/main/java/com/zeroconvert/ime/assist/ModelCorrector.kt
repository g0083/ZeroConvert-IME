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
        englishFallbackEnabled: Boolean = true,
    ): AiAssistResult? {
        val allowTrailingEnglish = englishFallbackEnabled &&
            com.zeroconvert.ime.engine.isQwertyEngineMode(inputMode) &&
            input.length >= 2
        if (input.hasPendingRomaji() && !allowTrailingEnglish) return null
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
            englishFallbackEnabled,
        )
    }
}
