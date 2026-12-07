package com.zeroconvert.ime

/** Owns editor preview/caret coordinates separately from the kana reading cursor. */
internal class ComposingEditorState {
    interface Editor {
        fun beginBatch()
        fun composing(text: String): Boolean
        fun selectionEnd(): Int?
        fun select(position: Int): Boolean
        fun endBatch()
    }

    private data class Selection(val position: Int, val start: Int, val end: Int) {
        fun matches(position: Int, reportedStart: Int, reportedEnd: Int): Boolean {
            if (this.position != position) return false
            // Editor callbacks can combine our new caret with a previous
            // composing end, or omit the range altogether. The requested caret
            // and, when present, the composing origin identify our operation.
            // UNKNOWN_ORIGIN accepts any origin because the absolute start was
            // not known when the write happened.
            return (reportedStart == -1 && reportedEnd == -1) ||
                (start == UNKNOWN_ORIGIN && reportedEnd >= reportedStart) ||
                (reportedStart == start && reportedEnd >= reportedStart)
        }
    }
    data class PreviewCursor(val preview: String, val cursor: Int)
    private val pendingSelections = ArrayDeque<Selection>()
    private var currentSelection: Selection? = null
    private var startHint: Int? = null
    val composingStartHint: Int? get() = startHint
    var hasObservedComposingRange: Boolean = false
        private set
    var preview: String = ""
        private set
    var cursor: Int = 0
        private set
    @Volatile
    var previewCursor: PreviewCursor = PreviewCursor("", 0)
        private set

    fun recordPreview(text: String, expectTailCursor: Boolean = false) {
        preview = text
        cursor = text.length
        previewCursor = PreviewCursor(text, text.length)
        currentSelection = null
        if (text.isEmpty()) {
            startHint = null
            hasObservedComposingRange = false
            return
        }
        if (!expectTailCursor) return
        // A write that leaves the caret at the end still makes the editor report
        // a selection change for the caret this IME just placed. Record it as an
        // expectation; otherwise the callback looks external and the caller
        // finishes the composition, committing whatever kana the editor holds.
        // Only accepted writes may claim this: a refused write must leave the
        // caret unowned so the caller can recover.
        expectTailCursor(text.length)
    }

    private fun expectTailCursor(offset: Int) {
        val start = startHint
        val selection = Selection(
            position = start?.plus(offset) ?: offset,
            start = start ?: UNKNOWN_ORIGIN,
            end = start?.plus(preview.length) ?: UNKNOWN_ORIGIN
        )
        currentSelection = selection
        pendingSelections.addLast(selection)
        while (pendingSelections.size > MAX_PENDING_SELECTIONS) pendingSelections.removeFirst()
    }

    fun observeRange(start: Int, end: Int) {
        if (preview.isNotEmpty() && start >= 0 && end >= start) {
            hasObservedComposingRange = true
            if (end - start == preview.length) startHint = start
        }
    }

    /**
     * Resolves an externally reported caret into an offset within [previewText],
     * or returns null when the editor has cleared or mismatched the composing span
     * or placed the caret outside it.
     */
    fun resolveExternalCaretOffset(
        previewText: String,
        absoluteCaret: Int,
        candidatesStart: Int,
        candidatesEnd: Int
    ): Int? {
        if (previewText.isEmpty()) return null
        if (candidatesStart >= 0 && candidatesEnd >= candidatesStart) {
            if (candidatesEnd - candidatesStart != previewText.length) return null
            val offset = absoluteCaret - candidatesStart
            return offset.takeIf { it in 0..previewText.length }
        }
        if (hasObservedComposingRange) return null
        val hint = startHint ?: return null
        val offset = absoluteCaret - hint
        return offset.takeIf { it in 0..previewText.length }
    }

    /**
     * Only editors that have never reported a composing span (and have no known origin)
     * may fall back to ExtractedText when candidatesStart/candidatesEnd are -1.
     */
    fun canFallbackToExtractedText(candidatesStart: Int, candidatesEnd: Int): Boolean =
        candidatesStart < 0 && candidatesEnd < 0 && !hasObservedComposingRange && startHint == null

    /** Adopts a caret the editor reported inside the current preview. */
    fun adoptCursor(offset: Int): Boolean {
        if (offset !in 0..preview.length) return false
        val safeOffset = snapBoundary(preview, offset)
        cursor = safeOffset
        previewCursor = PreviewCursor(preview, safeOffset)
        return true
    }

    private fun expect(position: Int, start: Int, end: Int) {
        val selection = Selection(position, start, end)
        currentSelection = selection
        pendingSelections.addLast(selection)
        while (pendingSelections.size > 16) pendingSelections.removeFirst()
    }

    fun ownsSelection(selectionStart: Int, selectionEnd: Int, composingStart: Int, composingEnd: Int): Boolean {
        if (selectionStart != selectionEnd) return false
        val index = pendingSelections.indexOfFirst { it.matches(selectionStart, composingStart, composingEnd) }
        if (index >= 0) {
            repeat(index + 1) { pendingSelections.removeFirst() }
            return true
        }
        return currentSelection?.matches(selectionStart, composingStart, composingEnd) == true
    }

    fun matchesPreview(text: String, cursorOffset: Int): Boolean =
        text.isNotEmpty() && preview == text && cursor == cursorOffset

    fun write(editor: Editor, text: String, cursorOffset: Int): Boolean {
        if (!isBoundary(text, cursorOffset)) return false
        if (cursorOffset == text.length) {
            if (!editor.composing(text)) return false
            recordPreview(text, expectTailCursor = true)
            return true
        }
        editor.beginBatch()
        try {
            if (!editor.composing(text)) return false
            recordPreview(text)
            val start = startHint
                ?: editor.selectionEnd()?.let { it - text.length }?.takeIf { it >= 0 }
                ?: return false
            startHint = start
            // Some editors report the temporary end position before the explicit caret update.
            expect(start + text.length, start, start + text.length)
            if (!editor.select(start + cursorOffset)) return false
            cursor = cursorOffset
            previewCursor = PreviewCursor(text, cursorOffset)
            expect(start + cursorOffset, start, start + text.length)
            return true
        } finally { editor.endBatch() }
    }

    /** Commit may be followed immediately by a new composing suffix in the same batch. */
    fun finishComposition() {
        recordPreview("")
    }

    fun clear() {
        finishComposition()
        pendingSelections.clear()
    }

    companion object {
        fun absoluteSelectionEnd(startOffset: Int, selectionStart: Int, selectionEnd: Int): Int? {
            if (startOffset < 0 || selectionStart < 0 || selectionStart != selectionEnd) return null
            return (startOffset.toLong() + selectionEnd).takeIf { it <= Int.MAX_VALUE }?.toInt()
        }

        fun isBoundary(text: String, offset: Int): Boolean = offset in 0..text.length &&
            !(offset > 0 && offset < text.length && text[offset - 1].isHighSurrogate() && text[offset].isLowSurrogate())

        fun snapBoundary(text: String, offset: Int, preferForward: Boolean = false): Int {
            val clamped = offset.coerceIn(0, text.length)
            if (isBoundary(text, clamped)) return clamped
            return if (preferForward) clamped + 1 else clamped - 1
        }

        fun moveByCodePoint(text: String, cursor: Int, direction: Int): Int {
            require(direction == -1 || direction == 1)
            val safeCursor = snapBoundary(text, cursor, preferForward = direction < 0)
            return if ((direction < 0 && safeCursor == 0) || (direction > 0 && safeCursor == text.length)) safeCursor
                else text.offsetByCodePoints(safeCursor, direction)
        }

        /** Marks an expectation whose absolute composing origin is not known yet. */
        private const val UNKNOWN_ORIGIN = Int.MIN_VALUE

        /** Autorepeat moves every 50 ms; keep more than one tick of history. */
        private const val MAX_PENDING_SELECTIONS = 64
    }
}
