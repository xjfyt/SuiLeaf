package app.suileaf

import org.junit.Assert.*
import org.junit.Test

class VaultAccessTest {
    private fun mode(
        local: Boolean = true, pass: Boolean = false, empty: Boolean = false,
        unlocked: Boolean = true, id: String = "demo"
    ) = VaultAccess(json("vaultId" to id, "exists" to true, "unlocked" to unlocked,
        "autoOpen" to local, "hasPassword" to pass, "canRestore" to empty))

    @Test fun freshAndExplicitlyAuthorizedVaultOpenDirectly() {
        val new = VaultAccess(json("exists" to false, "unlocked" to false))
        assertEquals(VaultAccess.Route.OPEN_LOCAL, new.route(false))
        assertEquals(VaultAccess.Route.OPEN_LOCAL, mode(unlocked = false).route(false))
        assertEquals(VaultAccess.Route.EDITOR, mode().route(false))
        assertEquals(VaultAccess.Route.EDITOR, mode(pass = true).route(true))
    }

    @Test fun aLockedOrUnknownVaultNeverOptsIntoLocalOpening() {
        for (mode in listOf(mode(local = false, pass = true, unlocked = false), VaultAccess(json()),
            VaultAccess(json("exists" to true, "unlocked" to false, "autoOpen" to "true")),
            VaultAccess(json("exists" to true, "hasPassword" to false)))) {
            assertEquals(VaultAccess.Route.UNLOCK, mode.route(false))
        }
        assertFalse(mode(local = false, pass = true, id = "").unlocked)
    }

    @Test fun manualCoverAndRefusedOpeningDoNotReenterAutomatically() {
        val local = mode(unlocked = false)
        assertEquals(VaultAccess.Route.CONTINUE, local.route(true))
        assertEquals(VaultAccess.Route.CONTINUE, local.route(false, attempted = true))
        assertFalse(local.idleTimeout(protected = false))
        assertTrue(local.idleTimeout(protected = true))
        assertTrue(mode(false, true).idleTimeout(protected = false))
    }

    @Test fun onlyOpenBlankNonPasswordVaultCanPrepareRestore() {
        val before = mode(empty = true)
        assertTrue(before.canRestore)
        assertTrue(before.sameRestoreTarget(mode(empty = true)))
        assertFalse(before.sameRestoreTarget(VaultAccess(json())))
        assertFalse(before.sameRestoreTarget(VaultAccess(json("exists" to false))))
        assertFalse(before.sameRestoreTarget(mode(empty = true, id = "replacement")))
        assertFalse(before.sameRestoreTarget(mode(empty = true, unlocked = false)))
        assertFalse(before.sameRestoreTarget(mode(empty = true, pass = true)))
        assertFalse(before.sameRestoreTarget(mode(empty = false)))
        assertFalse(mode(empty = false).canRestore)
        assertFalse(mode(empty = true, unlocked = false).canRestore)
        assertFalse(mode(empty = true, pass = true).canRestore)
        assertFalse(mode(empty = true, local = false).canRestore)
    }

    @Test fun systemAuthorizationRequiresRecoverablePasswordAndKnownIdentity() {
        assertTrue(mode(false, true, unlocked = false).systemEligible)
        assertTrue(mode(false, true).systemEligible)
        assertFalse(mode(pass = true).systemEligible)
        assertFalse(mode().systemEligible)
        assertFalse(mode(false, true, id = "").systemEligible)
    }

    @Test fun bindPasswordSetupToCurrentVaultAndRequireOldPasswordOnChanges() {
        val sample = "示例测试专用口令"
        val local = mode()
        val password = mode(false, true)
        val fresh = local.passwordCommand("", sample, sample)
        assertEquals("setPassword", fresh.getString("op"))
        assertEquals("demo", fresh.getString("vaultId"))
        assertFalse(fresh.has("password"))
        assertEquals(sample, password.passwordCommand(sample, sample, sample).getString("password"))
        assertThrows(CoreFailure::class.java) { password.passwordCommand("", sample, sample) }
        assertThrows(CoreFailure::class.java) { local.passwordCommand("", sample, "确认不一致") }
        assertThrows(CoreFailure::class.java) { local.passwordCommand("", "😀".repeat(6), "😀".repeat(6)) }
    }

    @Test fun localModeSwitchRejectsUnprotectedOrChangedVault() {
        assertThrows(IllegalArgumentException::class.java) { mode().changeLocal("demo") }
        assertThrows(IllegalArgumentException::class.java) { mode(pass = true).changeLocal("") }
        val secure = mode(false, true)
        assertEquals("allowLocal", secure.changeLocal("demo").getString("op"))
        assertEquals("requirePassword", mode(pass = true).changeLocal("demo").getString("op"))
        assertFalse(secure.sameAuthorization(mode(false, true, id = "replacement")))
        assertFalse(secure.sameAuthorization(mode(pass = true)))
        assertFalse(secure.sameAuthorization(mode(false, true, unlocked = false)))
        assertTrue(secure.sameAuthorization(mode(false, true)))
    }
}
