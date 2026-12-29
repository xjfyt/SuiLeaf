package app.suileaf

import org.json.JSONArray
import org.junit.Assert.*
import org.junit.Test

class QuickFindModelTest {
    private fun note() = json("id" to "d", "kind" to "note", "rev" to "r", "icon" to "🎒",
        "title" to "周末", "path" to "日记", "date" to "2025-10-11", "snippet" to "山路")
    private fun table(id: String) = json("id" to id, "kind" to "table", "rev" to "s", "title" to "周末预算")

    @Test fun queryForwardsScopeAndNeverUsesUnprojectedNoteBodies() {
        val query = FindQuery("v", "   周末 ", FindScope.JOURNAL)
        val hits = query.load {
            assertEquals("quickFind", it.str("op"))
            assertEquals("v", it.str("vaultId"))
            assertEquals("周末", it.str("query"))
            assertEquals("journal", it.str("scope"))
            json("items" to JSONArray().put(note().put("locked", true)).put(note().put("conflict", true))
                .put(note().put("deleted", true)).put(note().put("body", "仅限正文")))
        }
        val hit = hits.single()
        assertTrue(hit.matches(note()))
        assertFalse(hit.matches(note().put("rev", "changed")))
        assertFalse(hit.matches(note().put("locked", true)))
        assertEquals("山路", hit.details)
        assertEquals("🎒", hit.glyph)
    }

    @Test fun allAndTableScopeExcludeOnlyTheBuiltInLedger() {
        for (scope in listOf(FindScope.ALL, FindScope.TABLES)) {
            val hits = FindQuery("v", "周末", scope).load {
                when (it.str("op")) {
                    "quickFind" -> json("items" to JSONArray().put(note()))
                    "status" -> json("vaultId" to "v", "unlocked" to true)
                    "tables" -> json("items" to JSONArray().put(table("ledger")).put(table("custom")))
                    else -> error("unexpected operation")
                }
            }
            assertEquals(if (scope == FindScope.ALL) listOf("d", "custom") else listOf("custom"), hits.map { it.id })
            assertEquals("s", hits.last().tableRef().str("rev"))
        }
        assertThrows(CoreFailure::class.java) {
            FindQuery("v", "", FindScope.TABLES).load { json("vaultId" to "other", "unlocked" to true) }
        }
    }

    @Test fun lateResponsesAndRowsAreRevokedAcrossEditingAndClosing() {
        val model = FindSession("v")
        val first = model.start("", FindScope.ALL)
        assertEquals(FindRow.NewNote, model.rows[model.selected])
        model.move(1)
        assertEquals(FindRow.Today, model.rows[model.selected])
        val next = model.start("a", FindScope.NOTES)
        assertTrue(model.rows.isEmpty())
        assertFalse(model.pending(first))
        assertTrue(model.pending(next))
        val hits = first.load { json("items" to JSONArray().put(note())) }
        assertFalse(model.accept(first, "v", hits))
        assertFalse(model.accept(next, "other", hits))
        assertTrue(model.accept(next, "v", hits))
        assertEquals(1, model.rows.size)
        model.close()
        assertFalse(model.accept(next, "v", hits))
        assertTrue(model.rows.isEmpty())
    }

    @Test fun recentListIsBoundedAndKeyboardSkipsSectionTitles() {
        val model = FindSession("v")
        val recent = model.start("", FindScope.ALL)
        val results = recent.load {
            json("items" to JSONArray().apply { repeat(40) { put(note().put("id", "n$it")) } })
        }
        assertEquals(12, results.size)
        model.accept(recent, "v", results)
        model.move(-1)
        assertEquals(model.rows.lastIndex, model.selected)
        model.move(1)
        model.move(1)
        model.move(1)
        assertEquals(FindRow.Result(results[0]), model.rows[model.selected])
    }
}
