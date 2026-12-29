package app.suileaf

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class MotionTest {
    @Test fun pressDoesNotSqueezeWideLabelsOrTinyIcons() {
        assertEquals(1f, Motion.compression(0f), 0f)
        for (span in listOf(2f, 20f, 44f, 180f, 360f, 844f)) {
            val pressed = Motion.compression(span)
            assertTrue(pressed in .945f..1f)
            assertTrue(span * (1f - pressed) <= 2.501f)
        }
    }

    @Test fun editorAndReducedMotionNeverShiftInputTargets() {
        assertEquals(0f, Motion.arrivalDistance(writing = true, enabled = true), 0f)
        assertEquals(0f, Motion.arrivalDistance(writing = false, enabled = false), 0f)
        assertTrue(Motion.arrivalDistance(writing = false, enabled = true) > 0f)
    }

    @Test fun selectionRemainsInsideTrackAfterResize() {
        assertEquals(0f, Motion.selectionOffset(-12, 70, 230), 0f)
        assertEquals(100f, Motion.selectionOffset(100, 70, 230), 0f)
        assertEquals(160f, Motion.selectionOffset(210, 70, 230), 0f)
        assertEquals(0f, Motion.selectionOffset(30, 70, 0), 0f)
        assertEquals(0f, Motion.direction(expanded = false), 0f)
        assertEquals(90f, Motion.direction(expanded = true), 0f)
    }
}
