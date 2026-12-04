package com.zeroconvert.ime.assist

import com.zeroconvert.ime.KanaKanjiConverter

/** Kana-to-romaji normalizer used by touch-bias hint generation. */
object RomajiDecoder {
    fun normalizedRomaji(rawInput: String): String? {
        val hasAlpha = rawInput.any { (it in 'a'..'z' || it in 'A'..'Z') || it in '\uFF21'..'\uFF3A' || it in '\uFF41'..'\uFF5A' }
        if (!hasAlpha) return null

        val sb = StringBuilder()
        val chars = rawInput.toList()
        var idx = 0
        while (idx < chars.size) {
            val c = chars[idx]
            when {
                c in '\uFF21'..'\uFF3A' -> { sb.append((c.code - 0xFF21 + 'a'.code).toChar()); idx++ }
                c in '\uFF41'..'\uFF5A' -> { sb.append((c.code - 0xFF41 + 'a'.code).toChar()); idx++ }
                (c in 'a'..'z' || c in 'A'..'Z') -> { sb.append(c.lowercaseChar()); idx++ }
                else -> {
                    // digraph check
                    if (idx + 1 < chars.size) {
                        val digraph = digraphToRomaji(c, chars[idx + 1])
                        if (digraph != null) { sb.append(digraph); idx += 2; continue }
                    }
                    val r = kanaCharToRomaji(c)
                    if (r.isNotEmpty()) sb.append(r) else sb.append(c)
                    idx++
                }
            }
        }
        return sb.toString()
    }

    /** Evidence for automatic application: exactly one full-word adjacent-key repair. */
    private fun digraphToRomaji(c1: Char, c2: Char): String? = when (c1 to c2) {
        'き' to 'ゃ' -> "kya"; 'き' to 'ゅ' -> "kyu"; 'き' to 'ょ' -> "kyo"
        'し' to 'ゃ' -> "sha"; 'し' to 'ゅ' -> "shu"; 'し' to 'ょ' -> "sho"
        'ち' to 'ゃ' -> "cha"; 'ち' to 'ゅ' -> "chu"; 'ち' to 'ょ' -> "cho"
        'に' to 'ゃ' -> "nya"; 'に' to 'ゅ' -> "nyu"; 'に' to 'ょ' -> "nyo"
        'ひ' to 'ゃ' -> "hya"; 'ひ' to 'ゅ' -> "hyu"; 'ひ' to 'ょ' -> "hyo"
        'み' to 'ゃ' -> "mya"; 'み' to 'ゅ' -> "myu"; 'み' to 'ょ' -> "myo"
        'り' to 'ゃ' -> "rya"; 'り' to 'ゅ' -> "ryu"; 'り' to 'ょ' -> "ryo"
        'ぎ' to 'ゃ' -> "gya"; 'ぎ' to 'ゅ' -> "gyu"; 'ぎ' to 'ょ' -> "gyo"
        'じ' to 'ゃ' -> "ja"; 'じ' to 'ゅ' -> "ju"; 'じ' to 'ょ' -> "jo"
        'び' to 'ゃ' -> "bya"; 'び' to 'ゅ' -> "byu"; 'び' to 'ょ' -> "byo"
        'ぴ' to 'ゃ' -> "pya"; 'ぴ' to 'ゅ' -> "pyu"; 'ぴ' to 'ょ' -> "pyo"
        else -> null
    }

    private fun kanaCharToRomaji(c: Char): String = when (c) {
        'あ' -> "a"; 'い' -> "i"; 'う' -> "u"; 'え' -> "e"; 'お' -> "o"
        'か' -> "ka"; 'き' -> "ki"; 'く' -> "ku"; 'け' -> "ke"; 'こ' -> "ko"
        'さ' -> "sa"; 'し' -> "si"; 'す' -> "su"; 'せ' -> "se"; 'そ' -> "so"
        'た' -> "ta"; 'ち' -> "ti"; 'つ' -> "tu"; 'て' -> "te"; 'と' -> "to"
        'な' -> "na"; 'に' -> "ni"; 'ぬ' -> "nu"; 'ね' -> "ne"; 'の' -> "no"
        'は' -> "ha"; 'ひ' -> "hi"; 'ふ' -> "hu"; 'へ' -> "he"; 'ほ' -> "ho"
        'ま' -> "ma"; 'み' -> "mi"; 'む' -> "mu"; 'め' -> "me"; 'も' -> "mo"
        'や' -> "ya"; 'ゆ' -> "yu"; 'よ' -> "yo"
        'ら' -> "ra"; 'り' -> "ri"; 'る' -> "ru"; 'れ' -> "re"; 'ろ' -> "ro"
        'わ' -> "wa"; 'を' -> "wo"; 'ん' -> "n'"
        'が' -> "ga"; 'ぎ' -> "gi"; 'ぐ' -> "gu"; 'げ' -> "ge"; 'ご' -> "go"
        'ざ' -> "za"; 'じ' -> "zi"; 'ず' -> "zu"; 'ぜ' -> "ze"; 'ぞ' -> "zo"
        'だ' -> "da"; 'ぢ' -> "di"; 'づ' -> "du"; 'で' -> "de"; 'ど' -> "do"
        'ば' -> "ba"; 'び' -> "bi"; 'ぶ' -> "bu"; 'べ' -> "be"; 'ぼ' -> "bo"
        'ぱ' -> "pa"; 'ぴ' -> "pi"; 'ぷ' -> "pu"; 'ぺ' -> "pe"; 'ぽ' -> "po"
        'ゃ' -> "xya"; 'ゅ' -> "xyu"; 'ょ' -> "xyo"; 'っ' -> "xtu"; 'ー' -> "-"
        else -> ""
    }

}
