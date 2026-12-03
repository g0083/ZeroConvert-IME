package com.zeroconvert.ime

import com.zeroconvert.ime.assist.AssistPolicyTransport
import com.zeroconvert.ime.assist.CorrectionSession
import com.zeroconvert.ime.azookey.input.ComposingText
import com.zeroconvert.ime.azookey.input.InputStyle
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class InputCrashGuardTest {

    @Test
    fun resolveClipMimeTypeHandlesEmptyAndMismatchedCounts() {
        assertNull(resolveClipMimeType(emptyList(), 0))
        assertNull(resolveClipMimeType(emptyList(), 2))

        assertEquals("text/plain", resolveClipMimeType(listOf("text/plain"), 0))
        assertEquals("text/plain", resolveClipMimeType(listOf("text/plain"), 1))
        assertEquals("text/plain", resolveClipMimeType(listOf("text/plain"), 5))

        assertEquals("image/png", resolveClipMimeType(listOf("text/plain", "image/png"), 1))
        assertNull(resolveClipMimeType(listOf("text/plain", "image/png"), 2))
        assertNull(resolveClipMimeType(listOf("text/plain", "image/png"), -1))
    }

    @Test
    fun clampFlickPopupCenterXNeverThrowsOnNarrowWidths() {
        // Zero / unmeasured width falls back to raw coordinate
        assertEquals(30f, clampFlickPopupCenterX(30f, 0f, 65f, 6f), 0.001f)

        // Normal width clamps into [minX, maxX]
        assertEquals(71f, clampFlickPopupCenterX(10f, 400f, 65f, 6f), 0.001f)
        assertEquals(329f, clampFlickPopupCenterX(390f, 400f, 65f, 6f), 0.001f)
        assertEquals(200f, clampFlickPopupCenterX(200f, 400f, 65f, 6f), 0.001f)

        // Narrow width where minX (71) > maxX (29) must not throw and should center
        assertEquals(50f, clampFlickPopupCenterX(10f, 100f, 65f, 6f), 0.001f)
        assertEquals(0.5f, clampFlickPopupCenterX(10f, 1f, 65f, 6f), 0.001f)

        // Exact boundary where minX == maxX
        assertEquals(71f, clampFlickPopupCenterX(10f, 142f, 65f, 6f), 0.001f)
    }

    @Test
    fun clipboardEntryIdsAreUniqueAcrossRapidInstantiation() {
        val entries = List(1000) { ClipboardEntry(text = "item-$it") }
        val uniqueIds = entries.map { it.id }.toSet()
        assertEquals(entries.size, uniqueIds.size)
    }

    @Test
    fun correctionSessionSurvivesFailingPolicyTransport() {
        val failingPolicy = AssistPolicyTransport {
            throw IllegalStateException("Simulated native policy error")
        }
        val session = CorrectionSession(policy = failingPolicy)
        val input = ComposingText().apply {
            insertAtCursorPosition("にほんご", InputStyle.DIRECT)
        }

        assertFalse(session.apply(input, "日本語", "にほんご", explicit = true))
        assertEquals("にほんご", input.convertTarget)
        assertNull(session.revert(input))
        assertNull(session.autoRevert(input))
        session.edited()
        session.discardUndo()
        assertFalse(session.isRejected("にほんご", "日本語"))
        assertEquals("", session.fixedPrefix("にほんご"))
        assertTrue(session.acceptancesForCommit("日本語").isEmpty())
        assertTrue(session.committed("日本語").isEmpty())
    }
}
