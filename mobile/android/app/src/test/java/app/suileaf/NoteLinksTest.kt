package app.suileaf

import org.json.JSONArray
import org.junit.Assert.*
import org.junit.Test

class NoteLinksTest {
    private fun prompt(text: String, cursor: Int = text.length) = LinkPrompt.at(text, cursor, cursor, 7)
    private val proposed = json("create" to true, "date" to "2026-03-01")
    private val live = json("id" to "n1", "rev" to "r1", "title" to "日记", "date" to "2026-03-01",
        "markdown" to "[[n1|日记]]")
    private val origin = LinkOrigin("vault", "n2", "r2", "", "2026-03-02", prompt("[[昨天")!!)

    @Test fun promptUsesEditorOffsetsAndLeavesSurroundingTextIntact() {
        for ((opening, closing) in listOf("[[" to "]]", "【【" to "】】", "［［" to "］］")) {
            val text = "🌿$opening" + "上周五" + closing + "之后"
            val trigger = prompt(text, 7)!!
            assertEquals("上周五", trigger.query)
            val edit = trigger.replacement("[[date|日期]]")
            assertEquals("🌿[[date|日期]]之后", text.replaceRange(edit.start, edit.end, edit.replacement))
            assertEquals(edit.selectionStart, edit.selectionEnd)
            assertEquals(2 + edit.replacement.length, edit.selectionEnd)
        }
        assertEquals("", prompt("[[")!!.query)
        assertNotEquals(prompt("[["), LinkPrompt.at("[[", 2, 2, 8))
        assertNull(LinkPrompt.at("[[日期", 1, 4, 1))
        for (invalid in listOf("![[id", "[[table:ledger", "[[block:p", "[[id|别名", "[[昨天]]",
            "[[昨天\n新行", "[[" + "x".repeat(129))) assertNull(prompt(invalid))
    }

    @Test fun tappingWithinAnExistingLinkCannotOverwriteTheRemainder() {
        assertNull(prompt("[[文档]]", 3))
        assertNull(prompt("[[n1|日记]]", 4))
        assertNull(prompt("【【上周六】】", 4))
        assertNotNull(prompt("[[昨天]]", 4))
        assertNotNull(prompt("段落[[昨天\n其他 [[笔记]]", 6))
    }

    @Test fun creationRechecksOriginRevisionAndPageBeforeWriting() {
        val source = json("kind" to "note", "id" to "n2", "rev" to "r2")
        val candidate = LinkTarget.read(proposed)!!
        var active = true
        val requests = mutableListOf<String>()
        val markdown = origin.resolve(candidate, { active }) { request ->
            requests.add(request.getString("op"))
            if (request.getString("op") == "metadata") source else live
        }
        assertEquals("[[n1|日记]]", markdown)
        assertEquals(listOf("metadata", "createDailyLink"), requests)
        assertThrows(CoreFailure::class.java) {
            origin.resolve(candidate, { active }) { input ->
                assertEquals("metadata", input.getString("op"))
                active = false
                source
            }
        }
        assertThrows(CoreFailure::class.java) {
            origin.resolve(candidate, { true }) { input ->
                assertEquals("metadata", input.getString("op"))
                source.put("rev", "r3")
            }
        }
    }

    @Test fun ignoreEscapesAndMarkdownCodeExamples() {
        for (text in listOf("\\[[昨天", "    [[今天", "```md\n[[今天", "~~~\n代码\n~~\n[[",
            "示例 ``a` [[", "`示例[[昨天")) assertFalse(prompt(text)!!.inProse(text))
        for (text in listOf("\\\\[[昨天", "```md\n[[今天\n```\n[[", "~~~\n~~~\n[[",
            "示例 ``a`` [[", "内容[[昨天")) assertTrue(prompt(text)!!.inProse(text))
    }

    @Test fun suggestionRequestIsReadOnlyAndExcludesSourceAndSameDayDraft() {
        val query = origin.query()
        assertEquals("linkSuggestions", query.getString("op"))
        assertEquals("vault", query.getString("vaultId"))
        assertEquals("昨天", query.getString("query"))
        assertEquals("2026-03-02", query.getString("today"))
        assertEquals("n2", query.getString("excludeId"))
        val rows = json("items" to JSONArray().put(proposed).put(live)
            .put(json("id" to "n2", "rev" to "r2")).put(json("id" to "x", "rev" to "r", "locked" to true)))
        assertEquals(2, origin.targets(rows).size)
        assertEquals(1, origin.copy(date = "2026-03-01").targets(rows).size)
        assertFalse(origin.copy(id = "").query().has("excludeId"))
    }

    @Test fun onlyExplicitAndValidCreationCanBindAResolvedDay() {
        val item = LinkTarget.read(proposed)!!
        assertEquals("createDailyLink", item.command("vault").getString("op"))
        assertEquals("[[n1|日记]]", item.checkedMarkdown(live))
        assertThrows(CoreFailure::class.java) { item.checkedMarkdown(live.put("date", "2026-03-02")) }
        assertNull(LinkTarget.read(proposed.put("date", "2026-02-29")))
        assertNull(LinkTarget.read(live.put("create", true)))
    }

    @Test fun staleLockedOrIncorrectlyBoundTargetsDoNotReachTheEditor() {
        val chosen = LinkTarget.read(live)!!
        val resolve = chosen.command("vault")
        assertEquals("resolveNoteLink", resolve.getString("op"))
        assertEquals("n1", resolve.getString("target"))
        assertEquals("[[n1|日记]]", chosen.checkedMarkdown(live))
        assertThrows(CoreFailure::class.java) { chosen.checkedMarkdown(live.put("locked", true)) }
        live.remove("locked")
        assertThrows(CoreFailure::class.java) { chosen.checkedMarkdown(live.put("rev", "r2")) }
        live.put("rev", "r1")
        assertThrows(CoreFailure::class.java) { chosen.checkedMarkdown(live.put("markdown", "[[n2|日记]]")) }
    }
}
