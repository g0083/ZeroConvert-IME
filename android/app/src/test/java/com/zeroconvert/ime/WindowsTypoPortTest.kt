package com.zeroconvert.ime

import com.zeroconvert.ime.assist.AssistRequestGate
import com.zeroconvert.ime.assist.AssistVocabulary
import org.junit.Assert.*
import org.junit.Test

class WindowsTypoPortTest {
    @Test fun registeredReadingsRefreshProtectionAndInvalidateOldTickets() {
        try {
            val gate = AssistRequestGate()
            fun key() = AssistRequestGate.Key("にゅいん", 4, "", "", 0, true,
                vocabularyRevision = AssistVocabulary.revision)
            val ticket = gate.capture(key())
            AssistVocabulary.replaceUserEntries(listOf("にゅいん" to "登録語", "しmばし" to "個人表記"))
            assertTrue(AssistVocabulary.isKnownCleanReading("にゅいん"))
            assertFalse(gate.isCurrent(ticket, key()))
            AssistVocabulary.replaceUserEntries(emptyList())
            assertFalse(AssistVocabulary.isKnownCleanReading("にゅいん"))
        } finally { AssistVocabulary.replaceUserEntries(emptyList()) }
    }

    @Test fun everyRegisteredSpellingKeepsItsReadingAndInvalidatesRemovedReverseEntries() {
        try {
            AssistVocabulary.replaceUserEntries(listOf("ぜろこん" to "零魂", "ぜろこん" to "零婚", "れいこん" to "零魂"))
            assertEquals(listOf("ゼロコン"), AssistVocabulary.userReadings()["零婚"])
            assertEquals(listOf("ゼロコン", "レイコン"), AssistVocabulary.userReadings()["零魂"])
            val before = AssistVocabulary.revision
            AssistVocabulary.replaceUserEntries(listOf("ぜろこん" to "零魂", "れいこん" to "零魂"))
            assertNull(AssistVocabulary.userReadings()["零婚"])
            assertTrue(AssistVocabulary.revision > before)
        } finally { AssistVocabulary.replaceUserEntries(emptyList()) }
    }
}
