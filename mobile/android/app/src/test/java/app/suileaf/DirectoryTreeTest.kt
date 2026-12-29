package app.suileaf

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class DirectoryTreeTest {
    @Test fun coreOrderOnlyRearrangesSiblingsAndPreservesOriginalIndices() {
        val records = listOf(
            DirectoryRecord("日记", "y25", treeOrder = 1),
            DirectoryRecord("日记", "d2", "dec", 1),
            DirectoryRecord("日记", "feb", "y26", 1),
            DirectoryRecord("日记", "y26", treeOrder = 0),
            DirectoryRecord("日记", "dec", "y26", 0),
            DirectoryRecord("日记", "d10", "dec", 0),
            DirectoryRecord("日记", "jan", "y25", 0)
        )
        val tree = DirectoryTree(emptyList(), records)
        val books = mutableSetOf<String>()
        val docs = mutableSetOf<String>()
        tree.reveal("d2", books, docs)
        assertEquals(setOf("y26", "dec"), docs)
        val lines = tree.lines(books, docs).filterIsInstance<DirectoryLine.Item>()
        assertEquals(listOf("y26", "dec", "d10", "d2", "feb", "y25"), lines.map { records[it.index].id })
        assertEquals(listOf(1, 2, 3, 3, 2, 1), lines.map { it.depth })
    }

    @Test fun equalAndMissingRanksStayStableWithUnrankedItemsLast() {
        val tree = DirectoryTree(emptyList(), listOf(
            DirectoryRecord("", "legacy"),
            DirectoryRecord("", "a", treeOrder = 0),
            DirectoryRecord(""),
            DirectoryRecord("", "b", treeOrder = 0)
        ))
        val lines = tree.lines(emptySet(), emptySet()).filterIsInstance<DirectoryLine.Item>()
        assertEquals(listOf(1, 3, 0, 2), lines.map { it.index })
    }

    @Test fun diaryDateIsANoteUnderEditableYearAndMonth() {
        val tree = DirectoryTree(listOf("日记"), listOf(
            DirectoryRecord("日记", "day1", "month"),
            DirectoryRecord("日记", "year"),
            DirectoryRecord("日记", "day2", "month"),
            DirectoryRecord("日记", "month", "year"),
            DirectoryRecord("日记") // table
        ))
        val books = mutableSetOf<String>()
        val docs = mutableSetOf<String>()
        assertEquals("日记", tree.reveal("day2", books, docs))
        assertEquals(setOf("日记"), books)
        assertEquals(setOf("year", "month"), docs)
        assertTrue(tree.hasChildren(1))
        assertFalse(tree.hasChildren(0))
        assertEquals(listOf(DirectoryLine.Folder("日记", 0),
            DirectoryLine.Item(1, 1), DirectoryLine.Item(3, 2), DirectoryLine.Item(0, 3),
            DirectoryLine.Item(2, 3), DirectoryLine.Item(4, 1)), tree.lines(books, docs))
        docs.remove("year")
        assertEquals(listOf(DirectoryLine.Folder("日记", 0), DirectoryLine.Item(1, 1),
            DirectoryLine.Item(4, 1)), tree.lines(books, docs))
    }

    @Test fun missingHiddenAndCrossNotebookParentsDoNotHideChildren() {
        val tree = DirectoryTree(listOf("旅行"), listOf(
            DirectoryRecord("旅行", "a", "hidden"),
            DirectoryRecord("其他", "b", "a"),
            DirectoryRecord("其他", "c", "c")
        ))
        val books = mutableSetOf("旅行", "其他")
        val docs = mutableSetOf<String>()
        assertNull(tree.reveal("hidden", books, docs))
        assertEquals(3, tree.lines(books, docs).filterIsInstance<DirectoryLine.Item>().count { it.depth == 1 })
        tree.reveal("b", books, docs)
        assertTrue(docs.isEmpty())
    }

    @Test fun cycleMembersFallBackToRootsAndChildrenRemainReachable() {
        val tree = DirectoryTree(emptyList(), listOf(
            DirectoryRecord("", "leaf", "a"),
            DirectoryRecord("", "a", "b"),
            DirectoryRecord("", "b", "a"),
            DirectoryRecord("", "d", "duplicate"),
            DirectoryRecord("", "duplicate"),
            DirectoryRecord("", "duplicate", "a")
        ))
        val docs = mutableSetOf<String>()
        assertEquals("", tree.reveal("leaf", mutableSetOf(), docs))
        assertNull(tree.reveal("duplicate", mutableSetOf(), docs))
        assertEquals(setOf("a"), docs)
        assertEquals(listOf(DirectoryLine.Item(1, 0), DirectoryLine.Item(0, 1),
            DirectoryLine.Item(2, 0), DirectoryLine.Item(3, 0), DirectoryLine.Item(4, 0),
            DirectoryLine.Item(5, 0)), tree.lines(emptySet(), docs))
    }

    @Test fun notebookAndDocumentNamesCannotShareExpansionState() {
        val tree = DirectoryTree(emptyList(), listOf(
            DirectoryRecord("A/子", "A"),
            DirectoryRecord("A/子", "leaf", "A")
        ))
        val books = mutableSetOf<String>()
        val docs = mutableSetOf<String>()
        tree.reveal("A", books, docs)
        assertEquals(setOf("A", "A/子"), books)
        assertEquals(3, tree.lines(books, docs).size)
        docs.add("A")
        assertEquals(4, tree.lines(books, docs).size)
        books.remove("A")
        assertEquals(1, tree.lines(books, docs).size)
    }

    @Test fun diaryLabelsKeepTheDayVisibleWhenBodyHasText() {
        val date = "2026-09-07"
        assertEquals("2026年9月7日", directoryTitle(date, date, "早安"))
        assertEquals("2026年9月7日", directoryTitle("", date, "早安"))
        assertEquals("散步", directoryTitle("散步", date, "早安"))
        assertEquals("早安", directoryTitle("", "", "早安"))
    }

    @Test fun deepImportedChainsUseIterativeTraversal() {
        val depth = 10_000
        val records = List(depth) { i -> DirectoryRecord("", i.toString(), (i - 1).toString()) }
        val tree = DirectoryTree(emptyList(), records)
        val docs = mutableSetOf<String>()
        tree.reveal(records.last().id, mutableSetOf(), docs)
        assertEquals(depth - 1, docs.size)
        assertEquals(listOf(depth - 4, depth - 3, depth - 2, depth - 1),
            tree.noteTrail(DirectoryLine.Item(depth - 1, depth - 1)).map { it.index })
        assertEquals(DirectoryLine.Item(depth - 1, depth - 1), tree.lines(emptySet(), docs).last())
    }
}
