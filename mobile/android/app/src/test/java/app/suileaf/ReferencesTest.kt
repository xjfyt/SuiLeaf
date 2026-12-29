package app.suileaf

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ReferencesTest {
    @Test fun onlyAcceptInternalIds() {
        val body = "[[a|第一篇]] [[a|同一篇]] ![[table:ledger]] [[block:b|段落]] [[https://example.invalid]] [[../private]]"
        assertEquals(
            listOf(LocalLink("note", "a", "第一篇"), LocalLink("table", "ledger", ""), LocalLink("block", "b", "段落")),
            localLinks(body)
        )
    }

    @Test fun boundedReferenceList() {
        assertEquals(128, localLinks((1..1_000).joinToString(" ") { "[[$it]]" }).size)
    }

    @Test fun embedCommandsProduceLocalIdentifiersOnly() {
        assertEquals("![[table:ledger]]", tableEmbed("ledger"))
        assertEquals("![[table:weekly_1-A]]", tableEmbed("weekly_1-A"))
        for (candidate in listOf("", "a".repeat(129), "../vault", "x]]\n[[table:y", "https://invalid")) {
            assertNull(tableEmbed(candidate))
        }
    }

    @Test fun chipsAreDistinctAndOnlyForEmbeddedTables() {
        val source = "[[table:link]] ![[table:ledger]] ![[table:a|本周]] ![[table:ledger|重复]] " +
            "![[table:../vault]] ![[block:c]]"
        assertEquals(listOf("ledger", "a"), embeddedTableIds(source))
        assertEquals(128, embeddedTableIds((1..1_000).joinToString(" ") { "![[table:$it]]" }).size)
    }

    @Test fun protectedReferencesExcludeTablesBeforeTruncating() {
        val tables = (1..180).joinToString(" ") { "![[table:$it]]" }
        assertEquals(listOf(LocalLink("note", "a", "日记")),
            localLinks("$tables [[a|日记]]", includeTables = false))
    }

    @Test fun tableWarningIsIndependentOfListAndLabelBounds() {
        val many = (1..180).joinToString(" ") { "[[$it]]" }
        assertTrue(refersToTable("$many ![[table:ledger]]"))
        assertTrue(refersToTable("[[table:demo|" + "长".repeat(300) + "]]"))
        assertFalse(refersToTable("|日期|金额|\n|---|---|\n|今天|200|\n[[block:b]]"))
        assertFalse(refersToTable("[[table:../vault]]"))
    }
}
