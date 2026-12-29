package app.suileaf

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test

class TablesPickerTest {
    private val table = TableChoice("A_9-z", "r1", "table", locked = false, deleted = false, conflict = false)
    private val ledger = table.copy(id = "ledger", rev = "")

    private fun reject(selected: TableChoice, current: TableChoice?) {
        assertFalse(selected.deliverIfCurrent(current) { fail("失效的选择不应触发回调") })
    }

    @Test fun unchangedTableAndBuiltInLedgerDeliverExactlyOnce() {
        for (choice in listOf(table, ledger, table.copy(id = "a"), table.copy(id = "Z".repeat(128)))) {
            val delivered = mutableListOf<String>()
            assertTrue(choice.readable)
            assertTrue(choice.deliverIfCurrent(choice.copy()) { delivered.add(it) })
            assertEquals(listOf(choice.id), delivered)
        }
    }

    @Test fun cancellationAndChangedIdentityOrRevisionRejectDelivery() {
        reject(table, null)
        reject(table, table.copy(id = "another"))
        reject(table, table.copy(rev = "r2"))
        reject(ledger, ledger.copy(rev = "r1"))
    }

    @Test fun bothSnapshotsMustBeReadableEvenForLedger() {
        for (choice in listOf(table, ledger)) {
            for (blocked in listOf(
                choice.copy(kind = "note"), choice.copy(locked = true),
                choice.copy(deleted = true), choice.copy(conflict = true)
            )) {
                assertFalse(blocked.readable)
                reject(choice, blocked)
                reject(blocked, choice)
            }
        }
    }

    @Test fun invalidIdentifiersAndMissingRevisionsCannotPassByMatchingThemselves() {
        val ids = listOf("", "a".repeat(129), "a.b", "../table", "a\n", "表", "x]]![[table:y", "a|b")
        val invalid = ids.map { table.copy(id = it) } + listOf(table.copy(rev = ""), table.copy(rev = " \t"))
        for (choice in invalid) {
            assertFalse(choice.readable)
            reject(choice, choice.copy())
        }
    }
}
