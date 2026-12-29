package app.suileaf

import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

class SettingsConflictSecretsTest {
    @Test fun onePasswordHasNoBranchOverrides() {
        val secret = ConflictSecrets("共同密码")
        secret.provide { password, previous ->
            assertEquals("共同密码", password)
            assertTrue(previous.isEmpty())
        }
        secret.close()
    }

    @Test fun branchCredentialsSurviveClearingInputsOnlyUntilDismissed() {
        val future = StringBuilder("新的选择")
        val first = StringBuilder("✎ 一")
        val second = StringBuilder("二 ")
        val secret = ConflictSecrets(future, mapOf("r1" to first, "r2" to second, "r3" to ""))
        listOf(future, first, second).forEach { it.clear() }
        repeat(2) {
            secret.provide { password, previous ->
                assertEquals("新的选择", password)
                assertEquals(mapOf("r1" to "✎ 一", "r2" to "二 "), previous)
            }
        }
        secret.close()
        secret.close()
        assertThrows(IllegalStateException::class.java) { secret.provide { _, _ -> } }
    }

    @Test fun requiresResultPasswordAndKnownRevisions() {
        assertThrows(IllegalArgumentException::class.java) { ConflictSecrets("") }
        assertThrows(IllegalArgumentException::class.java) { ConflictSecrets("new", mapOf("" to "old")) }
    }
}
