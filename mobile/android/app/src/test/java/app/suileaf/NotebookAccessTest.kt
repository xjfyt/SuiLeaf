package app.suileaf

import org.junit.Assert.*
import org.junit.Test

class NotebookAccessTest {
    private fun row() = json("id" to "b", "rev" to "r", "kind" to "notebook",
        "path" to "日记/草稿", "icon" to "🧑‍💻")

    @Test fun explicitAndDerivedIconRequestsHaveSeparateRevisionRules() {
        val book = NotebookEntry.read(row())!!
        assertEquals("🧑‍💻", book.icon)
        val reset = book.change("", "local")
        assertEquals("setNotebookIcon", reset.str("op"))
        assertEquals("local", reset.str("vaultId"))
        assertEquals("r", reset.str("rev"))
        assertTrue(reset.has("icon") && reset.isNull("icon"))
        val implicit = NotebookEntry.implicit("日记/草稿")
        val change = implicit.change("🍐", "local")
        assertTrue(change.has("rev") && change.isNull("rev"))
        assertEquals("🍐", change.str("icon"))
        assertEquals("日记/草稿", change.str("path"))
        assertThrows(IllegalArgumentException::class.java) { book.change("A\nB", "local") }
        assertThrows(IllegalArgumentException::class.java) { book.change("🍐", "") }
    }

    @Test fun lateOrInaccessibleRowsCannotSupplyIconsOrConfirmChanges() {
        val original = NotebookEntry.read(row())!!
        for (field in listOf("deleted", "locked", "conflict")) {
            val hidden = row().put(field, true)
            assertNull(NotebookEntry.read(hidden))
            assertFalse(original.acknowledges(hidden, original.icon))
        }
        for (field in listOf("kind", "path", "id", "icon", "rev")) {
            assertFalse(original.acknowledges(row().put(field, ""), original.icon))
        }
        val updated = row().put("icon", "📚").put("rev", "next")
        assertTrue(original.acknowledges(updated, "📚"))
        assertTrue(NotebookEntry.implicit(original.path).acknowledges(updated, "📚"))
        assertFalse(original.acknowledges(updated.put("id", "other"), "📚"))
    }

    @Test fun menuFavoriteChangesOnlyTheRequestedField() {
        val original = row().put("kind", "note").put("body", "正文").put("favorite", true)
        val change = directoryChange("b", "r", original, "favorite", false).getJSONObject("data")
        assertFalse(change.getBoolean("favorite"))
        assertTrue(original.getBoolean("favorite"))
        assertEquals("正文", change.str("body"))
        assertEquals("🧑‍💻", change.str("icon"))
        assertThrows(IllegalArgumentException::class.java) {
            directoryChange("b", "r", original, "favorite", "false")
        }
        assertThrows(CoreFailure::class.java) {
            directoryChange("b", "old", original, "favorite", true)
        }
    }
}
