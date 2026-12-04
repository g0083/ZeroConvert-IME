package com.zeroconvert.ime.assist

import com.zeroconvert.ime.engine.WindowsEngine

class ModelPredictor(private val inference: AssistInference) {
    fun suggest(
        context: String,
        reading: String,
        surface: String,
        baselineReading: String = "",
    ): AiAssistResult? {
        if (reading.hasPendingRomaji()) return null
        return WindowsEngine.assist(
            "prediction",
            context,
            reading,
            surface,
            inference,
            baselineReading,
        )
    }
}
