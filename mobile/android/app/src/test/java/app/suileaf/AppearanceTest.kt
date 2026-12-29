package app.suileaf

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class AppearanceTest {
    @Test fun modesHonorExplicitUserChoice() {
        assertFalse(Appearance("system", "blue", false).dark)
        assertTrue(Appearance("system", "blue", true).dark)
        assertFalse(Appearance("light", "blue", true).dark)
        assertTrue(Appearance("abyss", "blue", false).dark)
    }

    @Test fun defaultPaletteMatchesPlatformTokens() {
        val fallback = Appearance("?", "?", true)
        assertEquals("system", fallback.mode)
        assertEquals("blue", fallback.accent)
        assertEquals(0xff000c18.toInt(), fallback.canvas)
        assertEquals(0xff051336.toInt(), fallback.panel)
        assertEquals(0xff409fff.toInt(), fallback.action)
        assertEquals(0xffced5df.toInt(), fallback.ink)
        assertEquals(0xff1677e6.toInt(), Appearance("light", "blue", true).action)
    }

    @Test fun accentsRemainDistinctAndStableAcrossModes() {
        val names = listOf("blue", "teal", "violet", "rose")
        for (night in listOf(true, false)) {
            val selections = names.map { Appearance("system", it, night) }
            assertEquals(names, selections.map { it.accent })
            assertEquals(4, selections.distinctBy { it.action }.size)
            selections.forEach {
                assertEquals(it.action, mix(it.action, it.panel, 0))
                assertEquals(it.panel, mix(it.action, it.panel, 100))
                assertTrue(it.mist != it.action && it.mist != it.panel)
                assertEquals(255, it.mist ushr 24)
            }
        }
    }
}
