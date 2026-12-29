package app.suileaf

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.time.LocalDate
import java.time.YearMonth

class CalendarMathTest {
    private fun directoryLines(books: List<String>, paths: List<String>, expanded: Set<String>) =
        DirectoryTree(books, paths.map { DirectoryRecord(it) }).lines(expanded, emptySet())

    @Test fun leapYearAndMondayStart() {
        val grid = dayCells(YearMonth.of(2024, 2))
        assertEquals(35, grid.size)
        assertEquals(List(3) { null }, grid.take(3))
        assertEquals(LocalDate.of(2024, 2, 29), grid[31])
        assertEquals(29, grid.filterNotNull().size)
        assertEquals(28, dayCells(YearMonth.of(2021, 2)).size)
    }

    @Test fun monthCanUseSixWeeks() {
        val grid = dayCells(YearMonth.of(2026, 3))
        assertEquals(42, grid.size)
        assertEquals(31, grid.filterNotNull().size)
    }

    @Test fun datesAreNotUniqueRecordKeys() {
        val dates = listOf("2024-02-29", "2024-02-29", "2024-02-30", "2024-01-29", "")
        assertEquals(mapOf(LocalDate.of(2024, 2, 29) to 2), countDays(dates, YearMonth.of(2024, 2)))
    }

    @Test fun directoryBoundaryAndNestedResults() {
        val paths = listOf("日记", "日记本/年", "日记/年/春", "日记/年/冬", "日记/月", "")
        assertEquals(listOf("年", "月"), nextFolders(paths, "日记"))
        assertTrue(withinPath("日记/年/春", "日记/年"))
        assertFalse(withinPath("日记本", "日记"))
    }

    @Test fun directoryCombinesEmptyBooksAndImplicitParents() {
        val books = listOf("A", "A/子", "B", "B")
        val paths = listOf("A/子", "A/子", "C", "")
        val folded = directoryLines(books, paths, emptySet())
        assertEquals(listOf(DirectoryLine.Folder("A", 0), DirectoryLine.Folder("B", 0),
            DirectoryLine.Folder("C", 0), DirectoryLine.Item(3, 0)), folded)
        val expanded = directoryLines(books, paths, setOf("A", "A/子"))
        assertEquals(listOf(DirectoryLine.Folder("A/子", 1),
            DirectoryLine.Item(0, 2), DirectoryLine.Item(1, 2)), expanded.subList(1, 4))
        assertEquals(folded, directoryLines(books, paths, setOf("A/子")))
    }

    @Test fun directoryKeepsLegacySlashPathsReachable() {
        val rows = directoryLines(emptyList(), listOf("/A//B/", "/"), setOf("A", "A/B"))
        assertEquals(listOf(0, 1), rows.filterIsInstance<DirectoryLine.Item>().map { it.index })
    }

    @Test fun notebookNameStaysUnderSelectedParent() {
        assertEquals("旅行/春天", notebookPath("旅行", " 春天 "))
        assertEquals("新笔记本", notebookPath("", "新笔记本"))
        for (invalid in listOf("", "  ", ".", "..", "a/b", "a\\b", "a\nb")) {
            assertEquals(null, notebookPath("旅行", invalid))
        }
    }

    @Test fun tableSearchAcceptsNamesLocationsAndTagsButOmitsBuiltInLedger() {
        for (query in listOf("记账", "", "流水", "表格")) {
            assertFalse(tableMatches(query, "ledger", "收支流水", "", emptyList()))
        }
        assertTrue(tableMatches("收支", "custom", "收支流水", "", emptyList()))
        assertFalse(tableMatches("记账", "stock", "库存", "", emptyList()))
        for (keyword in listOf("表格", "inventory", "工作", "五月")) {
            assertTrue(tableMatches(keyword, "stock", "Inventory", "工作/记录", listOf("五月")))
        }
    }
}
