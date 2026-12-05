package com.zeroconvert.ime.azookey.input

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Cross-platform parity golden tests matching `windows/crates/shared/src/composing_buffer.rs`.
 */
class ComposingBufferParityTest {

    @Test
    fun terminalNFollowedByDirectUppercasePreservesNAndDirectStyle() {
        val text = ComposingText()
        text.insertAtCursorPosition("an", InputStyle.ROMAN2KANA)
        assertEquals("あn", text.convertTarget)
        text.insertAtCursorPosition("A", InputStyle.DIRECT)
        assertEquals("あんA", text.convertTarget)
        text.insertAtCursorPosition("wosaiyousuru", InputStyle.ROMAN2KANA)
        assertEquals("あんAをさいようする", text.convertTarget)
        assertTrue(
            text.input.any {
                it.piece is InputPiece.CompositionSeparator && it.inputStyle == InputStyle.ROMAN2KANA
            }
        )
    }

    @Test
    fun doubleNFollowedByDirectUppercaseMatchesExpectedReading() {
        val text = ComposingText()
        text.insertAtCursorPosition("ann", InputStyle.ROMAN2KANA)
        text.insertAtCursorPosition("A", InputStyle.DIRECT)
        text.insertAtCursorPosition("wosaiyousuru", InputStyle.ROMAN2KANA)
        assertEquals("あんAをさいようする", text.convertTarget)
    }

    @Test
    fun consecutiveUppercaseDirectInputPreservesAllDirectChars() {
        val text = ComposingText()
        text.insertAtCursorPosition("an", InputStyle.ROMAN2KANA)
        text.insertAtCursorPosition("A", InputStyle.DIRECT)
        text.insertAtCursorPosition("B", InputStyle.DIRECT)
        text.insertAtCursorPosition("C", InputStyle.DIRECT)
        text.insertAtCursorPosition("no", InputStyle.ROMAN2KANA)
        assertEquals("あんABCの", text.convertTarget)
        assertEquals(6, text.convertTargetCursorPosition)
    }

    @Test
    fun midCursorInsertDeleteAndPrefixCompletePreserveStyles() {
        val text = ComposingText()
        text.insertAtCursorPosition("nihongo", InputStyle.ROMAN2KANA)
        assertEquals("にほんご", text.convertTarget)
        assertEquals(-2, text.moveCursorFromCursorPosition(-2))
        text.insertAtCursorPosition("X", InputStyle.DIRECT)
        assertEquals("にほXんご", text.convertTarget)
        text.deleteBackwardFromCursorPosition(1)
        assertEquals("にほんご", text.convertTarget)
        text.deleteForwardFromCursorPosition(1)
        assertEquals("にほご", text.convertTarget)
        text.prefixComplete(2)
        assertEquals("ご", text.convertTarget)
        assertEquals(1, text.convertTargetCursorPosition)
    }

    @Test
    fun constructedComposingTextAndRestoreFromPreserveContentOnSubsequentInput() {
        val seed = ComposingText()
        seed.insertAtCursorPosition("shutenndouji", InputStyle.ROMAN2KANA)
        val constructed = ComposingText(
            convertTargetCursorPosition = seed.convertTargetCursorPosition,
            input = seed.input.map { it.copy() }.toMutableList(),
            convertTarget = seed.convertTarget,
        )
        val target = ComposingText()
        target.insertAtCursorPosition("abc", InputStyle.DIRECT)
        target.restoreFrom(constructed)
        assertEquals("しゅてんどうじ", target.convertTarget)
        target.insertAtCursorPosition("n", InputStyle.ROMAN2KANA)
        target.insertAtCursorPosition("o", InputStyle.ROMAN2KANA)
        assertEquals("しゅてんどうじの", target.convertTarget)
        assertEquals(ComposingText.getConvertTarget(target.input), target.convertTarget)
    }

    @Test
    fun surrogatePairResyncAfterBackspacePreservesCharacters() {
        val text = ComposingText()
        text.insertAtCursorPosition("𠮷野家𠮟る", InputStyle.DIRECT)
        text.deleteBackwardFromCursorPosition(1)
        assertEquals("𠮷野家𠮟", text.convertTarget)
        text.insertAtCursorPosition("た", InputStyle.DIRECT)
        assertEquals("𠮷野家𠮟た", text.convertTarget)
    }
}
