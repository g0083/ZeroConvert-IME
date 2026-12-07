package com.zeroconvert.ime

import org.junit.Assert.*
import org.junit.Test

class TopBarConfigTest {
    @Test fun defaultConfigMatchesExpectedLayout() {
        val cfg = TopBarConfig.DEFAULT
        assertEquals(TopBarAction.CLIPBOARD, cfg.topLeft)
        assertEquals(TopBarAction.EMOJI, cfg.topRight)
        assertEquals(
            listOf(TopBarAction.SELECT_ALL, TopBarAction.TRANSLATE, TopBarAction.MENU),
            cfg.bottomActions
        )
        assertFalse(cfg.emojiBackOnLeft())
        assertFalse(cfg.clipboardBackOnRight())
    }

    @Test fun serializeAndParseRoundTripPreservesCustomActions() {
        val original = TopBarConfig(
            topLeft = TopBarAction.EMOJI,
            topRight = TopBarAction.CLIPBOARD,
            bottomActions = listOf(
                TopBarAction.COPY,
                TopBarAction.PASTE,
                TopBarAction.SWITCH_LAYOUT,
                TopBarAction.SETTINGS
            )
        )
        val parsed = TopBarConfig.parse(original.serialize())
        assertEquals(original, parsed)
        assertTrue(parsed.emojiBackOnLeft())
        assertTrue(parsed.clipboardBackOnRight())
    }

    @Test fun sanitizeRestoresMenuWhenNoSettingsAccessExists() {
        val noSettings = TopBarConfig(
            topLeft = TopBarAction.CLIPBOARD,
            topRight = TopBarAction.EMOJI,
            bottomActions = listOf(TopBarAction.SELECT_ALL, TopBarAction.TRANSLATE)
        ).sanitize()
        assertTrue(noSettings.hasSettingsAccess())
        assertEquals(TopBarAction.MENU, noSettings.bottomActions.last())
    }

    @Test fun sanitizeAllowsEmptyBottomWhenTopAnchorHasMenu() {
        val topMenu = TopBarConfig(
            topLeft = TopBarAction.MENU,
            topRight = TopBarAction.EMOJI,
            bottomActions = emptyList()
        ).sanitize()
        assertTrue(topMenu.hasSettingsAccess())
        assertTrue(topMenu.bottomActions.isEmpty())
    }

    @Test fun parseInvalidOrBlankFallsBackToDefault() {
        assertEquals(TopBarConfig.DEFAULT, TopBarConfig.parse(null))
        assertEquals(TopBarConfig.DEFAULT, TopBarConfig.parse(""))
        assertEquals(TopBarConfig.DEFAULT, TopBarConfig.parse("corrupted_payload"))
    }
}
