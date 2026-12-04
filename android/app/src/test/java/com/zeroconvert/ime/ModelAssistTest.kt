package com.zeroconvert.ime

import com.zeroconvert.ime.assist.ReverseReadingDictionary
import com.zeroconvert.ime.model.DictionaryDownloadManager
import org.junit.Assert.*
import org.junit.Assume.assumeNotNull
import org.junit.Test
import java.io.File
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.file.Files

class ModelAssistTest {
    private fun dictionary(): ReverseReadingDictionary {
        val entries = listOf("今日" to "キョウ", "今日" to "コンニチ", "学校" to "ガッコウ")
        val records = entries.map { (word, reading) ->
            val w = word.toByteArray(); val r = reading.toByteArray()
            ByteBuffer.allocate(8 + w.size + r.size).order(ByteOrder.LITTLE_ENDIAN).apply {
                putShort(w.size.toShort()); putShort(r.size.toShort()); putFloat(1f); put(w); put(r)
            }.array()
        }
        val header = 12 + records.size * 4
        val buffer = ByteBuffer.allocate(header + records.sumOf { it.size }).order(ByteOrder.LITTLE_ENDIAN)
        buffer.put("AZR2".toByteArray()); buffer.putInt(records.size)
        var offset = header
        for (record in records) { buffer.putInt(offset); offset += record.size }
        buffer.putInt(offset)
        records.forEach { buffer.put(it) }
        return ReverseReadingDictionary(buffer.array())
    }

    @Test fun reverseIndexChecksAllHomophonesAndRestoresMixedSurface() {
        val dictionary = dictionary()
        assertTrue(dictionary.matches("今日", "きょう"))
        assertTrue(dictionary.matches("今日", "こんにち"))
        assertFalse(dictionary.matches("今日", "あした"))
        assertEquals("ガッコウヘ", dictionary.restore("学校へ"))
        assertNull(dictionary.restore("未登録漢字"))
        assertTrue(dictionary.matches("学校へ", "がっこうへ"))
    }

    @Test fun malformedReverseDictionaryIsRejected() {
        assertThrows(IllegalArgumentException::class.java) { ReverseReadingDictionary(ByteArray(12)) }
    }

    @Test fun userDictionaryReadingsWorkInsideMixedSurfacesAndTakePriority() {
        val dictionary = dictionary()
        val users = mapOf("零魂" to listOf("ゼロコン"), "今日" to listOf("キョー"))
        assertEquals("ゼロコンヘ", dictionary.restore("零魂へ", users))
        assertTrue(dictionary.matches("零魂へ", "ぜろこんへ", users))
        assertFalse(dictionary.matches("零魂へ", "れいこんへ", users))
        assertEquals("キョー", dictionary.restore("今日", users))
        assertTrue(dictionary.matches("今日", "きょう", users))
        assertNull(dictionary.restore("零魂へ"))
    }

    @Test fun packagedReverseDictionarySupportsRealHomophonesAndCompoundWords() {
        val dictionary = ReverseReadingDictionary.map(TestAssets.file("dictionary/reverse-v2.bin"))
        assertTrue(dictionary.matches("今日", "きょう"))
        assertTrue(dictionary.matches("今日", "こんにち"))
        assertTrue(dictionary.matches("統一", "とういつ"))
        // Individual kanji can also carry valid proper-name readings in this dictionary.
        assertFalse(dictionary.matches("統一", "とういっつ"))
        assertEquals("トウイツ", dictionary.restore("統一"))
        assertEquals("ガッコウヘ", dictionary.restore("学校へ"))
    }

    @Test fun downloadedDictionaryRequiresTheCurrentAssetHashAndContents() {
        val root = Files.createTempDirectory("dictionary-test").toFile()
        try {
            val marker = root.resolve(".complete")
            val characters = root.resolve("Dictionary/louds/charID.chid")
            characters.parentFile?.mkdirs()
            characters.writeText("charset")
            assertFalse(DictionaryDownloadManager.isReadyAt(root))
            marker.writeText("9f406888dd17b8e9ab1aff60891a1786f40966898f90368d9e6e62d30d59d29b")
            assertFalse(DictionaryDownloadManager.isReadyAt(root))
            marker.writeText(DictionaryDownloadManager.SHA256)
            assertTrue(DictionaryDownloadManager.isReadyAt(root))
            characters.delete()
            assertFalse(DictionaryDownloadManager.isReadyAt(root))
        } finally {
            root.deleteRecursively()
        }
    }

    @Test fun expandedAddressIndexReadsChomeAndKoazaFromTheReleaseAsset() {
        val path = System.getenv("ZEROCON_ANDROID_DICTIONARY_INDEX")
        assumeNotNull(path)
        val dictionary = ReverseReadingDictionary.map(File(requireNotNull(path)))
        assertTrue(dictionary.matches("大通西１１丁目", "おおどおりにしじゅういっちょうめ"))
        assertTrue(dictionary.matches("大字留萌村字トイヨイ", "おおあざるもいむらあざといよい"))
    }
}
