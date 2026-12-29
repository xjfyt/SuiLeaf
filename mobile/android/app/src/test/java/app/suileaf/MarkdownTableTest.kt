package app.suileaf

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

class MarkdownTableTest {
    private fun String.table(at: Int): MarkdownTable =
        requireNotNull(MarkdownTable.at(this, EditorTarget(at, at, 1)))

    private fun String.applyEdit(edit: MarkdownEdit): String =
        replaceRange(edit.start, edit.end, edit.replacement).also {
            assertTrue(edit.selectionStart in 0..edit.selectionEnd && edit.selectionEnd <= it.length)
        }

    @Test fun sizeAndSelectionRoundTrip() {
        val text = "前🌙后"
        val insert = insertMarkdownGrid(text, EditorTarget(3, 1, 1), 20, 12)
        val result = text.applyEdit(insert)
        val table = result.table(insert.selectionStart)
        assertEquals("🌙", result.substring(insert.selectionStart, insert.selectionEnd))
        assertEquals(21, table.grid.rows.size)
        assertEquals(12, table.grid.rules.size)
        assertNull(table.grid.widths)
        assertEquals("前\n后", result.applyEdit(table.remove()))
        val prose = "a|b\nc"
        val block = insertMarkdownGrid(prose, EditorTarget(0, prose.length, 1), 1, 1)
        assertTrue(prose.applyEdit(block).endsWith(prose))
        assertThrows(IllegalArgumentException::class.java) {
            insertMarkdownGrid("", EditorTarget(0, 0, 1), 1, 13)
        }
    }

    @Test fun widthChangesOnlyRuleAndKeepsAlignmentAndEscapes() {
        val source = "头\r\nA | B\r\n:---: | ---:\r\n甲\\|乙 | [[id|🌙]]\r\n尾"
        val table = source.table(source.indexOf("🌙"))
        assertEquals(1, table.column)
        assertEquals(1, table.row)
        val edit = table.width(9)
        val widened = source.applyEdit(edit)
        val selected = widened.table(edit.selectionStart)
        assertEquals(listOf(16, 9), selected.grid.widths)
        assertEquals(listOf("甲\\|乙", "[[id|🌙]]"), selected.grid.rows.last())
        assertEquals(source.replace(":---: | ---:", ":----------------: | ---------:"), widened)
        assertEquals(widened.indexOf("🌙"), edit.selectionStart)
        val restored = widened.applyEdit(selected.width(null))
        assertEquals(source, restored)
        assertNull(MarkdownGrid.read(listOf("A|B", "------|---"), 0)?.widths)
    }

    @Test fun rowAndColumnActionsPreserveDataAndFocus() {
        val source = "| 日期 | 总计 |\n| ------ | ----------: |\n| 周三 | 8 |\n后文"
        val table = source.table(source.indexOf("周三"))
        val added = table.changeColumn(true)
        val updated = source.applyEdit(added)
        val next = updated.table(added.selectionStart)
        assertEquals(1, next.column)
        assertEquals(listOf(6, 16, 10), next.grid.widths)
        assertEquals(source, updated.applyEdit(next.changeColumn(false)))
        val row = table.changeRow(true)
        val rows = source.applyEdit(row)
        val after = rows.table(row.selectionStart)
        assertEquals(2, after.row)
        assertEquals(source, rows.applyEdit(after.changeRow(false)))
        assertEquals("后文", source.applyEdit(table.remove()))
    }

    @Test fun lastLineAndAdjacentTablesRemainIndependent() {
        val first = "| 甲 |\n| --- |\n| 一 |\n"
        val second = "| 乙 |\n| --- |"
        val both = first + second
        assertEquals(second, both.applyEdit(both.table(0).remove()))
        val table = both.table(both.length)
        assertEquals(first, both.applyEdit(table.remove()))
        assertEquals(both + "\n|  |\n", both.applyEdit(table.changeRow(true)))
        assertThrows(IllegalArgumentException::class.java) { table.changeRow(false) }
        assertThrows(IllegalArgumentException::class.java) { table.changeColumn(false) }
    }

    @Test fun removesOnlyTheStandaloneEmbed() {
        val embed = "![[table:example|清单]]"
        val source = "前文\r\n$embed\r\n后文"
        val edit = requireNotNull(removeTableEmbed(source, EditorTarget(7, 7, 1)))
        assertEquals("前文\r\n后文", source.applyEdit(edit))
        assertNull(removeTableEmbed(embed + " 保留", EditorTarget(0, 0, 1)))
        assertNull(removeTableEmbed(embed + embed, EditorTarget(0, 0, 1)))
        assertNull(removeTableEmbed("~~~\n$embed\n~~~", EditorTarget(7, 7, 1)))
    }

    @Test fun fencedSamplesAndCrossTableSelectionsCannotBeDeleted() {
        val sample = "| A |\n| --- |\n| B |\n"
        val fenced = "~~~md\n" + sample + "~~~\n"
        val source = fenced + sample + "![[table:abc|表格]]"
        assertNull(MarkdownTable.at(source, EditorTarget(9, 9, 1)))
        assertNull(MarkdownTable.at(source, EditorTarget(fenced.length, source.length, 1)))
        assertEquals(fenced + "![[table:abc|表格]]", source.applyEdit(source.table(fenced.length).remove()))
    }
}
