package app.suileaf

import org.junit.Assert.*
import org.junit.Test

class DocumentWritesTest {
    private fun saved(id: String, rev: String) = json(
        "id" to id, "rev" to rev, "kind" to "note", "path" to "日记", "locked" to false,
        "title" to "今天", "body" to "一段记录", "parentId" to "month", "createdAt" to "first",
        "icon" to "🧑🏽‍💻"
    )

    @Test fun firstDiaryReceiptCorrectsAlreadyQueuedSaves() {
        val writes = DocumentWrites(json(), DraftPlacement.Diary)
        val before = json("date" to "2024-02-29", "path" to "旧路径", "parentId" to "wrong")
        val queued = json("date" to "2024-02-29", "path" to "旧路径", "body" to "第二段")
        val result = writes.persist(1, before, null) {
            assertTrue(it.getBoolean("diaryTree"))
            assertFalse(it.getJSONObject("data").has("parentId"))
            assertFalse(it.getJSONObject("data").has("path"))
            assertFalse(it.has("parentRev"))
            saved("day", "first")
        }
        assertEquals("month", result.getString("parentId"))
        assertFalse(result.has("body"))
        writes.persist(2, queued, null) {
            val data = it.getJSONObject("data")
            assertFalse(it.has("diaryTree"))
            assertFalse(it.has("parentRev"))
            assertEquals("日记", data.getString("path"))
            assertEquals("month", data.getString("parentId"))
            assertEquals("第二段", data.getString("body"))
            assertEquals("first", data.getString("createdAt"))
            assertEquals("first", it.getString("rev"))
            saved("day", "second")
        }
        writes.persist(2, json(), null) { error("已保存的内容不应重复写入") }
    }

    @Test fun newChildRequiresParentRevisionAndRetryKeepsIt() {
        val target = DraftPlacement.Child("month", "version")
        val writes = DocumentWrites(json(), target)
        assertThrows(CoreFailure::class.java) {
            writes.persist(1, json(), null) { throw CoreFailure("模拟并发编辑") }
        }
        assertNull(writes.cursor.id)
        writes.persist(2, json("path" to "旧目录"), null) {
            assertEquals("month", it.getJSONObject("data").getString("parentId"))
            assertEquals("version", it.getString("parentRev"))
            assertFalse(it.getJSONObject("data").has("path"))
            assertFalse(it.has("diaryTree"))
            saved("child", "v2")
        }
        assertThrows(IllegalArgumentException::class.java) { DraftPlacement.Child("month", "") }
        assertThrows(IllegalArgumentException::class.java) { DocumentWrites(saved("a", "r"), target) }
    }

    @Test fun existingNoteNeverInvokesCreationRules() {
        val note = saved("d", "1").put("date", "2024-02-29")
        val writes = DocumentWrites(note, null)
        writes.persist(1, noteData(note), null) {
            assertFalse(it.has("diaryTree"))
            assertFalse(it.has("parentRev"))
            assertEquals("month", it.getJSONObject("data").getString("parentId"))
            assertEquals("d", it.getString("id"))
            saved("d", "2")
        }
    }

    @Test fun inlineEditsOnlyChangeTheSelectedField() {
        val note = saved("d", "v")
        val command = directoryChange("d", "v", note, "icon", "🌿")
        val changed = command.getJSONObject("data")
        assertEquals("🌿", changed.getString("icon"))
        assertFalse(changed.has("rev"))
        assertEquals("month", changed.getString("parentId"))
        assertEquals("一段记录", changed.getString("body"))
        assertEquals("🧑🏽‍💻", note.getString("icon"))
        val renamed = directoryChange("d", "v", note, "title", "新标题")
        assertEquals("🧑🏽‍💻", renamed.getJSONObject("data").getString("icon"))
        assertEquals("新标题", renamed.getJSONObject("data").getString("title"))
        assertThrows(IllegalArgumentException::class.java) { directoryChange("d", "v", note, "body", "x") }
    }

    @Test fun staleAndProtectedDirectoryEntriesAreRejected() {
        val notes = listOf(saved("d", "v2"), saved("other", "v"), saved("d", "v").put("locked", true),
            saved("d", "v").put("deleted", true), saved("d", "v").put("conflict", true),
            saved("d", "v").put("kind", "table"))
        for (note in notes) assertThrows(CoreFailure::class.java) { directoryChange("d", "v", note, "icon", "🎒") }
    }

    @Test fun newDraftCanReturnToItsParentButPrivateLocationsClearIt() {
        val target = DraftPlacement.Child("parent", "r")
        val blank = WritingLocation.capture("", placement = target) as WritingLocation.Blank
        assertSame(target, blank.placement)
        val secret = WritingLocation.capture("", placement = target, isProtected = true) as WritingLocation.Blank
        assertNull(secret.placement)
        val copy = detachedCopy(noteData(saved("n", "r")), "副本 · ")
        assertFalse(copy.has("parentId"))
        assertFalse(copy.has("id"))
        assertEquals("副本 · 今天", copy.getString("title"))
        assertEquals("2024年2月29日", localizedNoteDay("2024-02-29"))
    }

    @Test fun oldImportsDecodeIconsForDisplayOnly() {
        val old = saved("n", "r").put("siyuanId", "demo").put("icon", "1f469-200d-1f4bb")
        assertEquals("👩‍💻", noteIcon(old))
        assertEquals("1f469-200d-1f4bb", noteData(old).getString("icon"))
        for (token in listOf("110000", "D801", "1f35a-1f30a", "000a", "http://example.invalid")) {
            assertEquals("", noteIcon(old.put("icon", token)))
        }
        val removed = directoryChange("n", "r", old, "icon", "")
        assertEquals("", removed.getJSONObject("data").getString("icon"))
    }

    @Test fun glyphRenderingIsBoundedAndKeepsComplexEmoji() {
        for (glyph in listOf("👩🏽‍💻", "💡", "🇫🇮", "🏳️‍🌈")) assertEquals(glyph, safeNoteIcon(glyph))
        for (text in listOf("📖🍃", "\u202eX", "A\n", "z".repeat(80))) assertEquals("", safeNoteIcon(text))
    }
}
