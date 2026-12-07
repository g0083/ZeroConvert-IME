package com.zeroconvert.ime

/**
 * Actions that can be assigned to customizable slots in the keyboard top bars.
 */
enum class TopBarAction(
    val id: String,
    val label: String,
    val shortLabel: String = label
) {
    CLIPBOARD("clipboard", "クリップボード", "履歴"),
    EMOJI("emoji", "絵文字", "絵文字"),
    SYMBOLS("symbols", "記号", "記号"),
    MENU("menu", "メニュー", "メニュー"),
    SETTINGS("settings", "設定", "設定"),
    SWITCH_LAYOUT("switch_layout", "12キー / QWERTY 切替", "配列"),
    PLACEMENT("placement", "配置メニュー", "配置"),
    SELECT_ALL("select_all", "全選択", "全選択"),
    COPY("copy", "コピー", "コピー"),
    PASTE("paste", "貼り付け", "貼付"),
    TRANSLATE("translate", "翻訳", "翻訳"),
    RECONVERT("reconvert", "再変換", "再変換"),
    NONE("none", "なし", "なし");

    companion object {
        fun fromId(id: String?): TopBarAction? = entries.firstOrNull { it.id == id }
    }
}

/**
 * User-customizable configuration for the two-tier keyboard top bars:
 * - Row 2 (top): anchored left and right slots with animated center content.
 * - Row 1 (bottom, idle): right-aligned custom action buttons.
 */
data class TopBarConfig(
    val topLeft: TopBarAction = TopBarAction.CLIPBOARD,
    val topRight: TopBarAction = TopBarAction.EMOJI,
    val bottomActions: List<TopBarAction> = DEFAULT_BOTTOM_ACTIONS
) {
    fun hasSettingsAccess(): Boolean =
        topLeft == TopBarAction.MENU ||
            topLeft == TopBarAction.SETTINGS ||
            topRight == TopBarAction.MENU ||
            topRight == TopBarAction.SETTINGS ||
            bottomActions.any { it == TopBarAction.MENU || it == TopBarAction.SETTINGS }

    /**
     * Ensures the configuration stays bounded, free of NONE entries in the bottom list,
     * and always retains at least one path to Settings (MENU or SETTINGS).
     */
    fun sanitize(): TopBarConfig {
        val cleanedBottom = bottomActions
            .filter { it != TopBarAction.NONE }
            .distinct()
            .take(MAX_BOTTOM_ACTIONS)
            .toMutableList()
        val candidate = TopBarConfig(
            topLeft = topLeft,
            topRight = topRight,
            bottomActions = cleanedBottom
        )
        if (candidate.hasSettingsAccess()) {
            return candidate
        }
        if (cleanedBottom.size >= MAX_BOTTOM_ACTIONS) {
            cleanedBottom[cleanedBottom.lastIndex] = TopBarAction.MENU
        } else {
            cleanedBottom.add(TopBarAction.MENU)
        }
        return candidate.copy(bottomActions = cleanedBottom)
    }

    /**
     * Places the Emoji/Symbols panel Back button at the same horizontal edge as the Emoji button
     * so opening and closing happen at the exact same coordinates.
     */
    fun emojiBackOnLeft(): Boolean =
        topLeft == TopBarAction.EMOJI && topRight != TopBarAction.EMOJI

    /**
     * Places the Clipboard panel Back button at the same horizontal edge as the Clipboard button
     * (left by default, or right if moved to topRight).
     */
    fun clipboardBackOnRight(): Boolean =
        topRight == TopBarAction.CLIPBOARD && topLeft != TopBarAction.CLIPBOARD

    fun serialize(): String {
        val safe = sanitize()
        val bottomEncoded = safe.bottomActions.joinToString(",") { it.id }
        return "$SERIAL_PREFIX|topLeft=${safe.topLeft.id};topRight=${safe.topRight.id};bottom=$bottomEncoded"
    }

    companion object {
        private const val SERIAL_PREFIX = "v1"
        const val MAX_BOTTOM_ACTIONS = 5

        val DEFAULT_BOTTOM_ACTIONS: List<TopBarAction> = listOf(
            TopBarAction.SELECT_ALL,
            TopBarAction.TRANSLATE,
            TopBarAction.MENU
        )

        val DEFAULT: TopBarConfig = TopBarConfig(
            topLeft = TopBarAction.CLIPBOARD,
            topRight = TopBarAction.EMOJI,
            bottomActions = DEFAULT_BOTTOM_ACTIONS
        )

        val TOP_ANCHOR_OPTIONS: List<TopBarAction> = TopBarAction.entries.toList()

        val BOTTOM_ACTION_OPTIONS: List<TopBarAction> = TopBarAction.entries.filter {
            it != TopBarAction.NONE
        }

        fun parse(raw: String?): TopBarConfig {
            if (raw.isNullOrBlank()) return DEFAULT
            val payload = if (raw.startsWith("$SERIAL_PREFIX|")) {
                raw.removePrefix("$SERIAL_PREFIX|")
            } else {
                return DEFAULT
            }
            var topLeft = DEFAULT.topLeft
            var topRight = DEFAULT.topRight
            var bottom: List<TopBarAction> = DEFAULT_BOTTOM_ACTIONS
            for (part in payload.split(';')) {
                val idx = part.indexOf('=')
                if (idx <= 0) continue
                val key = part.substring(0, idx)
                val value = part.substring(idx + 1)
                when (key) {
                    "topLeft" -> TopBarAction.fromId(value)?.let { topLeft = it }
                    "topRight" -> TopBarAction.fromId(value)?.let { topRight = it }
                    "bottom" -> {
                        bottom = if (value.isBlank()) {
                            emptyList()
                        } else {
                            value.split(',').mapNotNull { TopBarAction.fromId(it.trim()) }
                        }
                    }
                }
            }
            return TopBarConfig(
                topLeft = topLeft,
                topRight = topRight,
                bottomActions = bottom
            ).sanitize()
        }
    }
}
