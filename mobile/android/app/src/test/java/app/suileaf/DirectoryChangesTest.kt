package app.suileaf

import org.json.JSONArray
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

class DirectoryChangesTest {
    private val source = TreeItem("note", "n", "nr", "日记", "不应进入请求")
    private val book = TreeItem("notebook", "b", "br", "日记/旅行", "旅行")
    private val folder = TreeItem("notebook", "", "", "阅读", "阅读")

    @Test fun bookOrderCoversExplicitAndImplicitPathsWithStableLegacyFallback() {
        val tree = DirectoryTree(listOf("A", "B/4", "B/2"), listOf(DirectoryRecord("B/3", "n")),
            listOf("B", "A", "B/3", "B/4"))
        val folders = tree.lines(setOf("B"), emptySet()).filterIsInstance<DirectoryLine.Folder>()
        assertEquals(listOf("B", "B/3", "B/4", "B/2", "A"), folders.map { it.path })
        assertEquals(folders.last(), tree.neighbor(folders.first(), 1))
        assertEquals(folders[1], tree.neighbor(folders[2], -1))
        assertNull(tree.neighbor(folders[1], -1))
    }

    @Test fun dropsAndMoveMenuResolveRealSiblingsAndSkipTheEntireSourceSubtree() {
        val tree = DirectoryTree(listOf("阅读"), listOf(
            DirectoryRecord("日记", "year"), DirectoryRecord("日记", "month", "year"),
            DirectoryRecord("日记", "day", "month"), DirectoryRecord("日记", "next"), DirectoryRecord("阅读")
        ))
        val year = DirectoryLine.Item(0, 1)
        val next = DirectoryLine.Item(3, 1)
        val day = DirectoryLine.Item(2, 3)
        val month = DirectoryLine.Item(1, 2)
        val diary = DirectoryLine.Folder("日记", 0)
        val reading = DirectoryLine.Folder("阅读", 0)
        assertEquals(listOf(year, month, day), tree.noteTrail(day))
        assertEquals(next, tree.neighbor(year, 1))
        assertEquals(year, tree.neighbor(next, -1))
        assertNull(tree.neighbor(month, 1))
        assertEquals("before", tree.drop(year, next, .2f))
        assertEquals("after", tree.drop(year, next, .9f))
        assertEquals("inside", tree.drop(year, next, .5f))
        assertEquals("inside", tree.drop(day, reading, .5f))
        assertNull(tree.drop(year, day, .1f))
        assertNull(tree.drop(year, year, .3f))
        assertNull(tree.drop(diary, next, .5f))
        assertNull(tree.drop(month, year, .5f))
        assertNull(tree.drop(year, next, Float.NaN))
        assertEquals(setOf(next, reading), tree.destinations(year).toSet())
        assertEquals(listOf(reading), tree.destinations(diary))
    }

    @Test fun eachRequestPinsTheSnapshotAndSendsOnlyDisplayedIdentities() {
        val request = source.move("v", "t", "inside", folder)
        assertEquals("moveTree", request.str("op"))
        assertEquals("v", request.str("vaultId"))
        assertEquals("t", request.str("treeToken"))
        assertEquals("nr", request.getJSONObject("source").str("rev"))
        assertEquals("", request.getJSONObject("target").getString("id"))
        assertEquals("", request.getJSONObject("target").getString("rev"))
        assertFalse(request.toString().contains(source.label))
        assertEquals("root", book.move("v", "t", "inside", null).getJSONObject("target").str("kind"))
        assertEquals("旅行", book.movedPath("inside", null))
        assertEquals("阅读/旅行", book.movedPath("inside", folder))
        assertFalse(source.move("v", "t", "reset", null).has("target"))
        assertThrows(IllegalArgumentException::class.java) { source.move("v", "t", "before", book) }
        assertThrows(IllegalArgumentException::class.java) { source.move("v", "", "inside", book) }
        assertThrows(IllegalArgumentException::class.java) { folder.move("v", "t", "after", book) }
        assertThrows(IllegalArgumentException::class.java) { book.move("v", "t", "inside", source) }
    }

    @Test fun confirmedTrashBindsCountsAndVerifiesCompleteUndoList() {
        val ids = listOf("n", "b", "t")
        val report = json("token" to "once", "notes" to 1, "notebooks" to 1, "tables" to 1,
            "ids" to JSONArray(ids), "skippedLocked" to 2, "skippedConflicts" to 1)
        val plan = requireNotNull(TrashPreview.read(book, report))
        assertTrue(plan.message.contains("1 个笔记本、1 篇笔记、1 张表格"))
        assertTrue(plan.message.contains("全库跳过 2 个加锁项、1 个冲突项"))
        assertEquals("trashPlan", book.trash("v").str("op"))
        assertEquals("once", book.trash("v", plan.token).str("token"))
        assertEquals("trashTree", book.trash("v", plan.token).str("op"))
        val undo = JSONArray(ids.map { json("id" to it, "rev" to "new") })
        report.put("undo", undo)
        assertEquals(undo, plan.undo(report))
        undo.remove(1)
        assertNull(plan.undo(report))
        report.put("ids", JSONArray(listOf("n", "n", "t")))
        assertNull(TrashPreview.read(book, report))
    }
}
