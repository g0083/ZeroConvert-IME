package com.zeroconvert.ime

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class SettingsTabNavigationTest {

    @Test
    fun transitionDurationIsZeroWhenAlreadyOnTargetTab() {
        assertEquals(0, settingsTabTransitionDurationMillis(fromPage = 2, toPage = 2))
    }

    @Test
    fun transitionDurationScalesWithDistanceAndCapsAtUpperBound() {
        val adjacent = settingsTabTransitionDurationMillis(fromPage = 0, toPage = 1)
        val twoSteps = settingsTabTransitionDurationMillis(fromPage = 0, toPage = 2)
        val reverseAdjacent = settingsTabTransitionDurationMillis(fromPage = 4, toPage = 3)
        val farJump = settingsTabTransitionDurationMillis(fromPage = 0, toPage = SettingsTabs.lastIndex)

        assertEquals(260, adjacent)
        assertEquals(adjacent, reverseAdjacent)
        assertTrue(twoSteps > adjacent)
        assertTrue(farJump >= twoSteps)
        assertTrue(farJump <= 380)
    }

    @Test
    fun tabRevealScrollDeltaIsZeroWhenTabFullyVisible() {
        assertEquals(
            0,
            computeTabRevealScrollDelta(
                itemOffset = 100,
                itemSize = 80,
                viewportStart = 0,
                viewportEnd = 400
            )
        )
        assertEquals(
            0,
            computeTabRevealScrollDelta(
                itemOffset = 0,
                itemSize = 80,
                viewportStart = 0,
                viewportEnd = 400
            )
        )
        assertEquals(
            0,
            computeTabRevealScrollDelta(
                itemOffset = 320,
                itemSize = 80,
                viewportStart = 0,
                viewportEnd = 400
            )
        )
    }

    @Test
    fun tabRevealScrollDeltaMovesLeftWhenPartiallyClippedAtStart() {
        assertEquals(
            -25,
            computeTabRevealScrollDelta(
                itemOffset = -25,
                itemSize = 90,
                viewportStart = 0,
                viewportEnd = 400
            )
        )
    }

    @Test
    fun tabRevealScrollDeltaMovesRightWhenPartiallyClippedAtEnd() {
        assertEquals(
            30,
            computeTabRevealScrollDelta(
                itemOffset = 340,
                itemSize = 90,
                viewportStart = 0,
                viewportEnd = 400
            )
        )
    }
}
