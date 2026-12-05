package com.zeroconvert.ime.azookey.input

import kotlin.math.max
import com.zeroconvert.ime.ComposingEditorState
import com.zeroconvert.ime.engine.NativeComposingBuffer
import kotlin.math.min

/**
 * azooKey's ComposingText ported to Kotlin.
 *
 * Manages:
 * - `input`: user raw input sequence (e.g. ['k', 'y', 'o', 'u'])
 * - `convertTarget`: converted kana/surface sequence (e.g. "きょう")
 * - `convertTargetCursorPosition`: cursor position within convertTarget
 *
 * Designed to preserve independent segment boundaries so that cursor movement,
 * backspace deletion, and long input never break or drop text.
 */
class ComposingText(
    var convertTargetCursorPosition: Int = 0,
    val input: MutableList<InputElement> = mutableListOf(),
    var convertTarget: String = ""
) {

    data class InputElement(
        var piece: InputPiece,
        var inputStyle: InputStyle
    ) {
        constructor(char: Char, inputStyle: InputStyle) : this(InputPiece.CharPiece(char), inputStyle)
    }

    private data class IndexPair(
        val inputIndex: Int,
        val surfaceIndex: Int
    )

    internal data class ConvertTargetElement(
        val string: MutableList<Char>,
        val inputStyle: InputStyle,
        val cachedTable: InputTable?
    )

    val isEmpty: Boolean get() = convertTarget.isEmpty()
    val isAtEndIndex: Boolean get() = convertTarget.length == convertTargetCursorPosition
    val isAtStartIndex: Boolean get() = convertTargetCursorPosition == 0

    val convertTargetBeforeCursor: String get() = convertTarget.take(convertTargetCursorPosition)

    private var nativeBuffer: NativeComposingBuffer? = NativeComposingBuffer.createOrNull()
    private var nativeSynced: Boolean = true

    init {
        if (input.isNotEmpty() || convertTarget.isNotEmpty()) {
            resyncNativeFromElements()
        }
    }

    private fun styleToNative(style: InputStyle): Int = when (style) {
        InputStyle.ROMAN2KANA -> NativeComposingBuffer.STYLE_ROMAN2KANA
        InputStyle.DIRECT -> NativeComposingBuffer.STYLE_DIRECT
        InputStyle.FROZEN -> NativeComposingBuffer.STYLE_FROZEN
    }

    private fun resyncNativeFromElements() {
        val nb = nativeBuffer ?: return
        nb.clear()
        // Batch contiguous same-style CharPiece runs via insertStr so UTF-16 surrogate pairs
        // stay intact as valid UTF-8 and JNI overhead is minimized.
        val chunk = StringBuilder()
        var chunkStyle: InputStyle? = null
        fun flushChunk() {
            val st = chunkStyle ?: return
            if (chunk.isNotEmpty()) {
                nb.insertStr(chunk.toString(), styleToNative(st))
                chunk.setLength(0)
            }
            chunkStyle = null
        }
        var hasExplicitSeparator = false
        for (elem in input) {
            when (val p = elem.piece) {
                is InputPiece.CharPiece -> {
                    if (chunkStyle != elem.inputStyle) {
                        flushChunk()
                        chunkStyle = elem.inputStyle
                    }
                    chunk.append(p.char)
                }
                is InputPiece.CompositionSeparator -> {
                    flushChunk()
                    hasExplicitSeparator = true
                }
            }
        }
        flushChunk()
        nb.setCursorUtf16(convertTargetCursorPosition)
        // Guard against any separator-induced divergence between Kotlin elements and nativeBuffer:
        // only keep native fast-path active when target and cursor match exactly.
        nativeSynced = !hasExplicitSeparator ||
            (nb.convertTarget() == convertTarget && nb.cursorUtf16() == convertTargetCursorPosition)
    }

    fun replaceElements(newElements: List<InputElement>, newCursorUtf16: Int) {
        input.clear()
        input.addAll(newElements.map { it.copy() })
        convertTarget = getConvertTarget(input)
        convertTargetCursorPosition = ComposingEditorState.snapBoundary(
            convertTarget,
            newCursorUtf16.coerceIn(0, convertTarget.length),
            preferForward = false,
        )
        resyncNativeFromElements()
    }

    companion object {
        private fun commonPrefixLength(a: CharSequence, b: CharSequence): Int {
            var i = 0
            val len = min(a.length, b.length)
            while (i < len && a[i] == b[i]) {
                i++
            }
            return i
        }

        private fun updateConvertTargetElements(
            currentElements: MutableList<ConvertTargetElement>,
            newElement: InputElement
        ): Int {
            if (currentElements.isEmpty()) {
                if (newElement.piece is InputPiece.CompositionSeparator) return 0
                val table = when (newElement.inputStyle) {
                    InputStyle.DIRECT, InputStyle.FROZEN -> null
                    InputStyle.ROMAN2KANA -> DefaultRomanToKana.table
                }
                val s = mutableListOf<Char>()
                if (table != null) {
                    table.apply(s, newElement.piece)
                } else {
                    when (val p = newElement.piece) {
                        is InputPiece.CharPiece -> s.add(p.char)
                        is InputPiece.CompositionSeparator -> {}
                    }
                }
                currentElements.add(ConvertTargetElement(s, newElement.inputStyle, table))
                return 0
            }

            val lastIndex = currentElements.size - 1
            val last = currentElements[lastIndex]
            if (last.inputStyle == newElement.inputStyle) {
                val table = last.cachedTable
                return if (table != null) {
                    table.apply(last.string, newElement.piece)
                } else {
                    when (val p = newElement.piece) {
                        is InputPiece.CharPiece -> {
                            last.string.add(p.char)
                            0
                        }
                        is InputPiece.CompositionSeparator -> 0
                    }
                }
            } else {
                val table = when (newElement.inputStyle) {
                    InputStyle.DIRECT, InputStyle.FROZEN -> null
                    InputStyle.ROMAN2KANA -> DefaultRomanToKana.table
                }
                val s = mutableListOf<Char>()
                if (table != null) {
                    table.apply(s, newElement.piece)
                } else {
                    when (val p = newElement.piece) {
                        is InputPiece.CharPiece -> s.add(p.char)
                        is InputPiece.CompositionSeparator -> {}
                    }
                }
                currentElements.add(ConvertTargetElement(s, newElement.inputStyle, table))
                return 0
            }
        }

        fun getConvertTarget(elements: List<InputElement>): String {
            val list = mutableListOf<ConvertTargetElement>()
            for (element in elements) {
                updateConvertTargetElements(list, element)
            }
            val sb = java.lang.StringBuilder()
            for (item in list) {
                for (ch in item.string) {
                    sb.append(ch)
                }
            }
            return sb.toString()
        }
    }

    private fun getIndependentSegmentBoundaries(): MutableList<IndexPair> {
        val boundaries = mutableListOf(IndexPair(inputIndex = 0, surfaceIndex = 0))
        val converting = mutableListOf<ConvertTargetElement>()
        var convertedLength = 0

        for ((currentInputIndex, element) in input.withIndex()) {
            val previousElementCount = converting.size
            val previousTailCount = converting.lastOrNull()?.string?.size ?: 0
            val deletedCount = updateConvertTargetElements(converting, element)

            val previousConvertedLength = convertedLength
            val currentTailCount = converting.lastOrNull()?.string?.size ?: 0
            if (converting.size == previousElementCount) {
                convertedLength += currentTailCount - previousTailCount
            } else {
                convertedLength += currentTailCount
            }

            while (boundaries.isNotEmpty()) {
                val last = boundaries.last()
                if (last.surfaceIndex <= previousConvertedLength - deletedCount) {
                    break
                }
                boundaries.removeAt(boundaries.size - 1)
            }
            boundaries.add(IndexPair(inputIndex = currentInputIndex + 1, surfaceIndex = convertedLength))
        }

        return boundaries
    }

    /** Test a raw-input boundary without freezing or otherwise mutating the input. */
    fun isIndependentInputBoundary(surfaceIndex: Int): Boolean {
        if (surfaceIndex !in 0..convertTarget.length) return false
        if (surfaceIndex > 0 && surfaceIndex < convertTarget.length &&
            Character.isHighSurrogate(convertTarget[surfaceIndex - 1]) && Character.isLowSurrogate(convertTarget[surfaceIndex])) return false
        return getIndependentSegmentBoundaries().any { it.surfaceIndex == surfaceIndex }
    }

    /**
     * Finds the index in `input` corresponding to `targetSurfaceIndex`.
     * If the cursor falls in the middle of a roman-to-kana conversion unit,
     * the affected segment is converted to frozen characters so that the boundary becomes valid.
     */
    fun forceGetInputCursorPosition(targetSurfaceIndex: Int): Int {
        if (targetSurfaceIndex <= 0) return 0
        if (targetSurfaceIndex >= convertTarget.length) return input.size

        val boundaries = getIndependentSegmentBoundaries()
        var cursorSegmentEnd = IndexPair(inputIndex = input.size, surfaceIndex = convertTarget.length)
        var cursorSegmentStart = IndexPair(inputIndex = 0, surfaceIndex = 0)

        while (boundaries.isNotEmpty()) {
            val independentStart = boundaries.removeAt(boundaries.size - 1)
            if (independentStart.surfaceIndex == targetSurfaceIndex) {
                return independentStart.inputIndex
            } else if (independentStart.surfaceIndex < targetSurfaceIndex) {
                cursorSegmentStart = independentStart
                break
            }
            if (independentStart.surfaceIndex < cursorSegmentEnd.surfaceIndex) {
                cursorSegmentEnd = independentStart
            }
        }

        // Replace the segment containing targetSurfaceIndex with frozen kana
        val cursorSegmentChars = convertTarget.substring(cursorSegmentStart.surfaceIndex, cursorSegmentEnd.surfaceIndex)
        val frozenElements = cursorSegmentChars.map { InputElement(it, InputStyle.FROZEN) }

        val removeCount = cursorSegmentEnd.inputIndex - cursorSegmentStart.inputIndex
        for (i in 0 until removeCount) {
            input.removeAt(cursorSegmentStart.inputIndex)
        }
        input.addAll(cursorSegmentStart.inputIndex, frozenElements)

        return targetSurfaceIndex - cursorSegmentStart.surfaceIndex + cursorSegmentStart.inputIndex
    }

    fun insertAtCursorPosition(string: String, inputStyle: InputStyle) {
        if (string.isEmpty()) return
        val elements = ArrayList<InputElement>(string.length + 1)
        if (inputStyle == InputStyle.DIRECT &&
            isAtEndIndex &&
            convertTarget.endsWith("n") &&
            input.lastOrNull()?.let {
                it.piece is InputPiece.CharPiece && it.inputStyle == InputStyle.ROMAN2KANA
            } == true
        ) {
            elements.add(InputElement(InputPiece.CompositionSeparator, InputStyle.ROMAN2KANA))
        }
        for (ch in string) {
            elements.add(InputElement(ch, inputStyle))
        }
        val nb = nativeBuffer
        if (nb != null && nativeSynced && isAtEndIndex) {
            // Fast primitive JNI path for end-of-composition keystrokes (zero JSON, zero Kotlin trie work).
            input.addAll(elements)
            convertTarget = nb.insertStr(string, styleToNative(inputStyle))
            convertTargetCursorPosition = nb.cursorUtf16()
            return
        }
        insertAtCursorPosition(elements)
    }

    fun insertAtCursorPosition(elements: List<InputElement>) {
        if (elements.isEmpty()) return
        val elementsToInsert = elements.toMutableList()
        var inputCursorPosition = forceGetInputCursorPosition(convertTargetCursorPosition)

        // If cursor is not at the end, prevent subsequent roman2kana merges by appending a composition separator
        if (!isAtEndIndex) {
            elementsToInsert.add(InputElement(InputPiece.CompositionSeparator, InputStyle.FROZEN))
        }

        val leftInputIndex = inputCursorPosition - 1
        if (leftInputIndex in input.indices) {
            val left = input[leftInputIndex]
            if (left.piece is InputPiece.CompositionSeparator && left.inputStyle == InputStyle.FROZEN) {
                input.removeAt(leftInputIndex)
                inputCursorPosition = leftInputIndex
            }
        }

        input.addAll(inputCursorPosition, elementsToInsert)

        val oldPrefix = convertTarget.take(convertTargetCursorPosition)
        val newTargetForPrefix = getConvertTarget(input.take(inputCursorPosition + elementsToInsert.size))

        val cpl = commonPrefixLength(oldPrefix, newTargetForPrefix)
        val deletedFromOld = oldPrefix.length - cpl
        val addedFromNew = newTargetForPrefix.length - cpl

        convertTarget = getConvertTarget(input)
        convertTargetCursorPosition = convertTargetCursorPosition - deletedFromOld + addedFromNew
        resyncNativeFromElements()
    }

    fun deleteBackwardFromCursorPosition(count: Int) {
        val actualCount = min(convertTargetCursorPosition, count)
        if (actualCount <= 0) return

        var targetCursorPosition = forceGetInputCursorPosition(convertTargetCursorPosition - actualCount)
        var inputCursorPosition = forceGetInputCursorPosition(convertTargetCursorPosition)

        val targetLeft = targetCursorPosition - 1
        if (targetLeft in input.indices) {
            val left = input[targetLeft]
            if (left.piece is InputPiece.CompositionSeparator && left.inputStyle == InputStyle.FROZEN) {
                input.removeAt(targetLeft)
                targetCursorPosition = targetLeft
                inputCursorPosition -= 1
            }
        }

        if (targetCursorPosition == 0 || inputCursorPosition == input.size) {
            val removeCount = inputCursorPosition - targetCursorPosition
            for (i in 0 until removeCount) {
                input.removeAt(targetCursorPosition)
            }
        } else {
            val removeCount = inputCursorPosition - targetCursorPosition
            for (i in 0 until removeCount) {
                input.removeAt(targetCursorPosition)
            }
            input.add(targetCursorPosition, InputElement(InputPiece.CompositionSeparator, InputStyle.FROZEN))
        }

        convertTargetCursorPosition -= actualCount
        convertTarget = getConvertTarget(input)
        resyncNativeFromElements()
    }

    fun deleteForwardFromCursorPosition(count: Int) {
        val actualCount = min(convertTarget.length - convertTargetCursorPosition, count)
        if (actualCount <= 0) return
        convertTargetCursorPosition += actualCount
        deleteBackwardFromCursorPosition(actualCount)
    }

    fun moveCursorFromCursorPosition(count: Int): Int {
        val rawTarget = max(0, min(convertTarget.length, convertTargetCursorPosition + count))
        val target = com.zeroconvert.ime.ComposingEditorState.snapBoundary(
            convertTarget,
            rawTarget,
            preferForward = count > 0,
        )
        val moved = target - convertTargetCursorPosition
        convertTargetCursorPosition = target
        nativeBuffer?.setCursorUtf16(target)
        return moved
    }

    fun prefixComplete(surfaceCount: Int) {
        val rawCount = min(convertTarget.length, max(0, surfaceCount))
        val count = com.zeroconvert.ime.ComposingEditorState.snapBoundary(convertTarget, rawCount)
        if (count == 0) return
        val index = forceGetInputCursorPosition(count)

        for (i in 0 until index) {
            input.removeAt(0)
        }
        convertTarget = convertTarget.drop(count)
        convertTargetCursorPosition = com.zeroconvert.ime.ComposingEditorState.snapBoundary(
            convertTarget,
            max(0, convertTargetCursorPosition - count),
        )
        if (convertTargetCursorPosition == 0 && convertTarget.isNotEmpty()) {
            convertTargetCursorPosition = convertTarget.length
        }
        resyncNativeFromElements()
    }

    fun prefixToCursorPosition(): ComposingText {
        val index = forceGetInputCursorPosition(convertTargetCursorPosition)
        return ComposingText(
            convertTargetCursorPosition = convertTargetCursorPosition,
            input = input.take(index).map { it.copy() }.toMutableList(),
            convertTarget = convertTarget.take(convertTargetCursorPosition)
        )
    }

    /** Exclusive code-point ends of roman-input runs; 0 marks direct/frozen input. */
    fun keyboardTypoSurfaceEnds(): IntArray {
        val converted = mutableListOf<ConvertTargetElement>()
        for (element in input) updateConvertTargetElements(converted, element)
        if (converted.joinToString("") { it.string.joinToString("") } != convertTarget) return IntArray(0)
        val count = convertTargetBeforeCursor.codePointCount(0, convertTargetBeforeCursor.length)
        if (count !in 1..512) return IntArray(0)
        val result = IntArray(count)
        var start = 0
        for (element in converted) {
            val text = element.string.joinToString("")
            val end = minOf(count, start + text.codePointCount(0, text.length))
            if (element.inputStyle == InputStyle.ROMAN2KANA) for (index in start until end) result[index] = end
            start = end
            if (start >= count) break
        }
        return result
    }

    fun stopComposition() {
        input.clear()
        convertTarget = ""
        convertTargetCursorPosition = 0
        nativeBuffer?.clear()
        nativeSynced = true
    }

    /** Restore raw input as well as its surface; undo must not turn romaji into frozen kana. */
    fun restoreFrom(snapshot: ComposingText) {
        if (snapshot === this) return
        input.clear()
        input.addAll(snapshot.input.map { it.copy() })
        convertTarget = snapshot.convertTarget
        convertTargetCursorPosition = snapshot.convertTargetCursorPosition
        val dst = nativeBuffer
        val src = snapshot.nativeBuffer
        if (dst != null && src != null && snapshot.nativeSynced) {
            dst.restoreFrom(src)
            nativeSynced = true
        } else {
            resyncNativeFromElements()
        }
    }

    fun clone(): ComposingText {
        val copy = ComposingText(
            convertTargetCursorPosition = convertTargetCursorPosition,
            input = input.map { it.copy() }.toMutableList(),
            convertTarget = convertTarget
        )
        val src = nativeBuffer
        if (src != null && nativeSynced) {
            copy.nativeBuffer?.close()
            copy.nativeBuffer = src.cloneBuffer()
            copy.nativeSynced = true
        } else {
            copy.nativeSynced = nativeSynced
        }
        return copy
    }
}
