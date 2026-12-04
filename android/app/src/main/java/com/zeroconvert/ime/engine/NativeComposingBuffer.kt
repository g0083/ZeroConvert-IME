package com.zeroconvert.ime.engine

import com.zeroconvert.ime.ZenzNative
import java.io.Closeable

/**
 * Primitive handle-based JNI wrapper around Rust `shared::composing_buffer::ComposingBuffer`.
 *
 * Avoids JSON serialization on every keystroke so UI-thread reading updates complete in
 * microseconds while sharing 100% identical romaji expansion, boundary rules, and typo
 * differential revert logic with Windows.
 */
class NativeComposingBuffer private constructor(
    private var handle: Long,
) : Closeable {

    data class DifferentialRevertOutcome(
        val buffer: NativeComposingBuffer,
        val originalPrefixCharCount: Int,
        val appliedPrefixCharCount: Int,
        val trailingCharCount: Int,
    )

    class CorrectionSnapshot internal constructor(
        private var handle: Long,
    ) : Closeable {
        internal val rawHandle: Long
            get() = handle

        override fun close() {
            val h = handle
            if (h != 0L) {
                handle = 0L
                nativeSnapFree(h)
            }
        }

        protected fun finalize() {
            close()
        }
    }

    val isClosed: Boolean
        get() = handle == 0L

    fun clear() {
        val h = handle
        if (h != 0L) nativeClear(h)
    }

    fun restoreFrom(source: NativeComposingBuffer) {
        val dst = handle
        val src = source.handle
        if (dst != 0L && src != 0L && dst != src) {
            nativeRestoreFrom(dst, src)
        }
    }

    fun cloneBuffer(): NativeComposingBuffer {
        val h = handle
        return NativeComposingBuffer(if (h != 0L) nativeClone(h) else nativeNew())
    }

    fun insertChar(codePoint: Int, style: Int): String {
        val h = handle
        return if (h != 0L) nativeInsertChar(h, codePoint, style) else ""
    }

    fun insertStr(text: String, style: Int): String {
        val h = handle
        return if (h != 0L) nativeInsertStr(h, text, style) else ""
    }

    fun deleteBackward(count: Int): String {
        val h = handle
        return if (h != 0L) nativeDeleteBackward(h, count) else ""
    }

    fun deleteForward(count: Int): String {
        val h = handle
        return if (h != 0L) nativeDeleteForward(h, count) else ""
    }

    fun moveCursor(deltaCodePoints: Int): Int {
        val h = handle
        return if (h != 0L) nativeMoveCursor(h, deltaCodePoints) else 0
    }

    fun setCursorUtf16(utf16Offset: Int): Int {
        val h = handle
        return if (h != 0L) nativeSetCursorUtf16(h, utf16Offset) else 0
    }

    fun prefixCompleteUtf16(utf16Count: Int): String {
        val h = handle
        return if (h != 0L) nativePrefixCompleteUtf16(h, utf16Count) else ""
    }

    fun convertTarget(): String {
        val h = handle
        return if (h != 0L) nativeConvertTarget(h) else ""
    }

    fun cursorUtf16(): Int {
        val h = handle
        return if (h != 0L) nativeCursorUtf16(h) else 0
    }

    fun charPieceCount(): Int {
        val h = handle
        return if (h != 0L) nativeCharPieceCount(h) else 0
    }

    fun isAllDirect(): Boolean {
        val h = handle
        return h != 0L && nativeIsAllDirect(h)
    }

    fun isIndependentBoundaryUtf16(utf16Offset: Int): Boolean {
        val h = handle
        return h != 0L && nativeIsIndependentBoundaryUtf16(h, utf16Offset)
    }

    fun rawRomajiIfPureAtEnd(): String? {
        val h = handle
        return if (h != 0L) nativeRawRomaji(h) else null
    }

    fun exportSwiftElementsJson(): String {
        val h = handle
        return if (h != 0L) nativeExportSwiftElementsJson(h) else "[]"
    }

    fun applyCorrection(
        surface: String,
        previous: CorrectionSnapshot? = null,
        isRefinement: Boolean = false,
    ): CorrectionSnapshot? {
        val h = handle
        if (h == 0L) return null
        val snap = nativeApplyCorrection(h, surface, previous?.rawHandle ?: 0L, isRefinement)
        return if (snap != 0L) CorrectionSnapshot(snap) else null
    }

    fun hasIntactPrefix(snapshot: CorrectionSnapshot): Boolean {
        val h = handle
        val s = snapshot.rawHandle
        return h != 0L && s != 0L && nativeHasIntactPrefix(h, s)
    }

    fun buildDifferentialRevert(snapshot: CorrectionSnapshot): DifferentialRevertOutcome? {
        val h = handle
        val s = snapshot.rawHandle
        if (h == 0L || s == 0L) return null
        val counts = IntArray(3)
        val rev = nativeBuildDifferentialRevert(h, s, counts)
        if (rev == 0L) return null
        return DifferentialRevertOutcome(
            buffer = NativeComposingBuffer(rev),
            originalPrefixCharCount = counts[0],
            appliedPrefixCharCount = counts[1],
            trailingCharCount = counts[2],
        )
    }

    fun revertCorrection(snapshot: CorrectionSnapshot, editedAfterApply: Boolean): Boolean {
        val h = handle
        val s = snapshot.rawHandle
        return h != 0L && s != 0L && nativeRevertCorrection(h, s, editedAfterApply)
    }

    override fun close() {
        val h = handle
        if (h != 0L) {
            handle = 0L
            nativeFree(h)
        }
    }

    protected fun finalize() {
        close()
    }

    companion object {
        const val STYLE_ROMAN2KANA = 0
        const val STYLE_DIRECT = 1
        const val STYLE_FROZEN = 2

        val isAvailable: Boolean by lazy {
            try {
                // Ensure libzenz_jni.so is loaded via ZenzNative before probing native symbols.
                ZenzNative.hashCode()
                val probe = nativeNew()
                if (probe != 0L) {
                    nativeFree(probe)
                    true
                } else {
                    false
                }
            } catch (_: UnsatisfiedLinkError) {
                false
            } catch (_: Throwable) {
                false
            }
        }

        fun createOrNull(): NativeComposingBuffer? {
            if (!isAvailable) return null
            val handle = nativeNew()
            return if (handle != 0L) NativeComposingBuffer(handle) else null
        }

        @JvmStatic private external fun nativeNew(): Long
        @JvmStatic private external fun nativeClone(handle: Long): Long
        @JvmStatic private external fun nativeFree(handle: Long)
        @JvmStatic private external fun nativeClear(handle: Long)
        @JvmStatic private external fun nativeRestoreFrom(dst: Long, src: Long)
        @JvmStatic private external fun nativeInsertChar(handle: Long, codePoint: Int, style: Int): String
        @JvmStatic private external fun nativeInsertStr(handle: Long, text: String, style: Int): String
        @JvmStatic private external fun nativeDeleteBackward(handle: Long, count: Int): String
        @JvmStatic private external fun nativeDeleteForward(handle: Long, count: Int): String
        @JvmStatic private external fun nativeMoveCursor(handle: Long, delta: Int): Int
        @JvmStatic private external fun nativeSetCursorUtf16(handle: Long, utf16Offset: Int): Int
        @JvmStatic private external fun nativePrefixCompleteUtf16(handle: Long, utf16Count: Int): String
        @JvmStatic private external fun nativeConvertTarget(handle: Long): String
        @JvmStatic private external fun nativeCursorUtf16(handle: Long): Int
        @JvmStatic private external fun nativeCharPieceCount(handle: Long): Int
        @JvmStatic private external fun nativeIsAllDirect(handle: Long): Boolean
        @JvmStatic private external fun nativeIsIndependentBoundaryUtf16(handle: Long, utf16Offset: Int): Boolean
        @JvmStatic private external fun nativeRawRomaji(handle: Long): String?
        @JvmStatic private external fun nativeExportSwiftElementsJson(handle: Long): String
        @JvmStatic private external fun nativeApplyCorrection(handle: Long, surface: String, prevSnap: Long, isRefinement: Boolean): Long
        @JvmStatic private external fun nativeSnapFree(snap: Long)
        @JvmStatic private external fun nativeHasIntactPrefix(handle: Long, snap: Long): Boolean
        @JvmStatic private external fun nativeBuildDifferentialRevert(handle: Long, snap: Long, outCounts: IntArray): Long
        @JvmStatic private external fun nativeRevertCorrection(handle: Long, snap: Long, editedAfterApply: Boolean): Boolean
    }
}
