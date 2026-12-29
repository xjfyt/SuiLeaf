package app.suileaf

import org.junit.Assert.*
import org.junit.Test

class AutoSyncChoiceTest {
    private fun profile(revision: String = "legacy", enabled: Boolean = false) = json(
        "vaultId" to "local", "unlocked" to true, "hasPassword" to true, "configured" to true,
        "syncing" to false, "autoSync" to enabled, "syncRevision" to revision
    )

    @Test fun requiresConfiguredUnlockedPasswordVaultAndTypedFlags() {
        assertNull(AutoSyncChoice.read(profile(), "different"))
        for ((key, value) in listOf(
            "unlocked" to false, "configured" to false, "hasPassword" to false, "syncRevision" to "",
            "syncRevision" to 9, "syncing" to "false", "autoSync" to 1
        )) assertNull(AutoSyncChoice.read(profile().put(key, value), "local"))
    }

    @Test fun togglingEitherWayBindsOnlyVaultAndRevision() {
        for (enabled in listOf(false, true)) {
            val state = profile(enabled = enabled)
            val choice = AutoSyncChoice.read(state, "local")!!
            val command = choice.change(state, !enabled)
            assertEquals(4, command.length())
            assertEquals("setAutoSync", command.getString("op"))
            assertEquals("legacy", command.getString("syncRevision"))
            assertEquals("local", command.getString("vaultId"))
            assertEquals(!enabled, command.getBoolean("autoSync"))
            assertTrue(choice.confirms(profile("changed", !enabled), !enabled))
        }
    }

    @Test fun staleOrBusyProfilesCannotChangeOrConfirmAnotherVault() {
        val original = profile()
        val choice = AutoSyncChoice.read(original, "local")!!
        val busy = profile().put("syncing", true)
        for (state in listOf(profile("changed"), busy, profile().put("vaultId", "different"),
            profile().put("configured", false), profile().put("autoSync", true))) {
            assertThrows(CoreFailure::class.java) { choice.change(state, true) }
        }
        assertThrows(CoreFailure::class.java) { AutoSyncChoice.read(busy, "local")!!.change(busy, true) }
        assertThrows(CoreFailure::class.java) { choice.change(original, false) }
        assertFalse(choice.confirms(profile(enabled = true), true))
        assertFalse(choice.confirms(profile("changed", true).put("vaultId", "different"), true))
        assertFalse(choice.confirms(profile("changed"), true))
    }
}
