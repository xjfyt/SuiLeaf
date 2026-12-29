package app.suileaf

import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test

class DailyTemplateTest {
    private val current = DailyTemplate("note", "r1", "每日记录")
    private val date = "2026-03-02"

    @Test fun explicitChangeBindsBothFormerAndRequestedTemplate() {
        val disabled = current.change("vault", null)
        assertEquals("vault", disabled.getString("vaultId"))
        assertEquals("note", disabled.getString("expectedId"))
        assertEquals("r1", disabled.getString("expectedRev"))
        for (key in listOf("id", "rev")) assertEquals(JSONObject.NULL, disabled.get(key))
        val first = DailyTemplate("", "", "").change("vault", current)
        assertEquals("", first.getString("expectedId"))
        assertEquals("note", first.getString("id"))
        assertEquals("r1", first.getString("rev"))
        assertFalse(first.has("title"))
        assertThrows(IllegalArgumentException::class.java) { current.change("", null) }
    }

    @Test fun prefilledDraftIsNeverSavedAutomaticallyAndBindsOnlyItsFirstWrite() {
        val (draft, placement) = current.draft("vault", date, "星期一")
        assertTrue(placement.isDiary)
        assertEquals(setOf("date", "body"), draft.keys().asSequence().toSet())
        val writes = DocumentWrites(draft, placement)
        assertTrue(writes.persist(0, draft, null) { error("未修改的模板不应写入") }.length() == 0)
        val first = writes.persist(1, draft.put("body", "星期一\n见闻"), null) { command ->
            assertEquals("vault", command.getString("vaultId"))
            assertEquals("note", command.getString("templateId"))
            assertEquals("r1", command.getString("templateRev"))
            assertTrue(command.getBoolean("diaryTree"))
            assertFalse(command.getJSONObject("data").has("templateId"))
            json("id" to "day", "rev" to "d1", "parentId" to "month")
        }
        assertEquals("day", first.getString("id"))
        writes.persist(2, draft, null) { command ->
            assertFalse(command.has("templateId"))
            assertFalse(command.has("templateRev"))
            assertFalse(command.has("diaryTree"))
            assertEquals("month", command.getJSONObject("data").getString("parentId"))
            json("id" to "day", "rev" to "d2")
        }
    }

    @Test fun occupiedDayDoesNotReuseAnExistingTemplate() {
        val (draft, placement) = current.draft("vault", date, "")
        assertFalse(draft.has("body"))
        assertEquals(DraftPlacement.Diary, placement)
        DocumentWrites(draft, placement).persist(1, draft, null) {
            assertFalse(it.has("templateId"))
            assertTrue(it.getBoolean("diaryTree"))
            json("id" to "second", "rev" to "r1")
        }
    }

    @Test fun aFailedFirstWriteKeepsTheOriginalBindingAndEdits() {
        val (draft, placement) = current.draft("vault", date, "本文")
        val writes = DocumentWrites(draft, placement)
        assertThrows(IllegalArgumentException::class.java) {
            writes.persist(1, json("date" to "2026-03-03"), null) { error("日期已变") }
        }
        assertThrows(CoreFailure::class.java) {
            writes.persist(1, draft.put("body", "本文已修改"), null) { throw CoreFailure("来源已改变") }
        }
        assertNull(writes.cursor.id)
        assertEquals(0L, writes.cursor.saved)
        writes.persist(1, draft, null) { command ->
            assertEquals("r1", command.getString("templateRev"))
            assertEquals("本文已修改", command.getJSONObject("data").getString("body"))
            json("id" to "day", "rev" to "d1")
        }
    }
}
