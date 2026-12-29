package app.suileaf

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ReadingHistoryTest {
    private val history = ReadingHistory()
    private val bookmark = ReadingPosition(7, 2, 160, preview = true)

    private fun step(id: String, rev: String, forward: Boolean = false): ReadingPosition? {
        val plan = checkNotNull(history.plan("v", forward))
        assertTrue(history.commit(plan, "v", id, rev))
        return history.visit("v", id, rev)
    }

    @Test fun selectionSurvivesBackAndForwardUntilRevisionOrBranchChanges() {
        history.visit("v", "a", "a1")
        assertTrue(history.capture("v", "a", "a2", bookmark))
        history.visit("v", "b", "b1")
        val cursor = ReadingPosition(3, 3)
        assertTrue(history.capture("v", "b", "b1", cursor))
        assertEquals(bookmark, step("a", "a2"))
        assertFalse(history.canBack)
        assertEquals(cursor, step("b", "b1", forward = true))
        assertNull(history.visit("v", "b", "b2"))
        assertEquals(bookmark, step("a", "a2"))
        history.visit("v", "c", "c1")
        assertFalse(history.canForward)
        assertEquals(bookmark, step("a", "a2"))
    }

    @Test fun repeatedVisitsAfterAnEditDropOnlyPositionsFromTheOldRevision() {
        history.visit("v", "a", "a1")
        history.capture("v", "a", "a1", ReadingPosition(1, 1))
        history.visit("v", "b", "b1")
        history.visit("v", "a", "a1")
        history.capture("v", "a", "a2", bookmark)
        step("b", "b1")
        assertNull(step("a", "a2"))
        step("b", "b1", forward = true)
        assertEquals(bookmark, step("a", "a2", forward = true))
    }

    @Test fun failedReadDoesNotConsumeTargetAndSuccessfulReadCannotReplay() {
        history.visit("v", "a", "a1")
        history.visit("v", "b", "b1")
        history.capture("v", "b", "b1", bookmark)
        val plan = checkNotNull(history.plan("v", false))
        assertFalse(history.commit(plan, "other", "a", "a1"))
        assertFalse(history.commit(plan, "v", "another", "a1"))
        assertFalse(history.commit(plan, "v", "a", "a2"))
        assertFalse(history.commit(plan, "v", "a", "a1", privateNote = true))
        assertTrue(history.canBack)
        assertFalse(history.canForward)
        assertTrue(history.capture("v", "b", "b1", bookmark))
        assertTrue(history.commit(plan, "v", "a", "a1"))
        assertFalse(history.commit(plan, "v", "a", "a1"))
        assertTrue(history.canForward)
    }

    @Test fun lateFailureDoesNotForgetMoreRecentNavigation() {
        listOf("a", "b", "c").forEach { history.visit("v", it, "1") }
        val stale = checkNotNull(history.plan("v", false))
        step("b", "1")
        assertFalse(history.discard(stale, "v"))
        step("c", "1", forward = true)
        val active = checkNotNull(history.plan("v", false))
        assertFalse(history.discard(active, "other"))
        assertTrue(history.discard(active, "v"))
        step("a", "1")
        assertFalse(history.canBack)
    }

    @Test fun asynchronousReadsCannotCrossSavesNavigationVaultChangesOrLocks() {
        history.visit("v", "a", "a1")
        history.visit("v", "b", "b1")
        fun pending() = checkNotNull(history.plan("v", false))
        val beforeSave = pending()
        assertFalse(history.capture("v", "a", "a1", bookmark))
        assertFalse(history.capture("other", "b", "b1", bookmark))
        assertTrue(history.capture("v", "b", "b2", bookmark))
        assertFalse(history.commit(beforeSave, "v", "a", "a1"))
        val beforeNavigation = pending()
        history.visit("v", "c", "c1")
        step("b", "b2")
        assertFalse(history.commit(beforeNavigation, "v", "a", "a1"))
        val beforeSwitch = pending()
        history.visit("other", "b", "b2")
        assertFalse(history.canBack || history.canForward)
        assertFalse(history.commit(beforeSwitch, "v", "a", "a1"))
        history.visit("v", "a", "a1")
        history.visit("v", "b", "b1")
        val beforeLock = pending()
        history.clear()
        history.visit("v", "a", "a1")
        history.visit("v", "b", "b1")
        assertFalse(history.commit(beforeLock, "v", "a", "a1"))
    }

    @Test fun blankAndPrivateVisitsNeverBecomeReturnTargets() {
        history.visit("v", "a", "a1")
        history.visit("v", "b", "b1")
        step("a", "a1")
        history.visit("v", "", "")
        assertTrue(history.canBack && history.canForward)
        assertFalse(history.capture("v", "", "r", bookmark))
        step("b", "b1", forward = true)
        history.visit("v", "a", "a1", privateNote = true)
        assertFalse(history.capture("v", "a", "a1", bookmark))
        step("b", "b1")
        assertFalse(history.canBack || history.canForward)
        history.visit("v", "", "")
        history.visit("v", "saved", "r")
        step("b", "b1")
        assertFalse(history.canBack)
    }

    @Test fun forgettingRemovesAllVisitsAndCollapsesNewlyAdjacentDuplicates() {
        listOf("a", "b", "a", "c", "b", "c").forEach { history.visit("v", it, "1") }
        step("b", "1")
        step("c", "1")
        history.forget("b")
        assertFalse(history.canForward)
        step("a", "1")
        assertFalse(history.canBack)
        history.forget("a")
        step("c", "1", forward = true)
        assertFalse(history.canBack || history.canForward)
    }

    @Test fun retainedHistoryIsBounded() {
        val small = ReadingHistory(capacity = 2)
        repeat(20) { small.visit("v", "n$it", "r") }
        val plan = checkNotNull(small.plan("v", false))
        assertTrue(small.commit(plan, "v", "n18", "r"))
        assertFalse(small.canBack)
        assertTrue(small.canForward)
    }

    @Test fun restorationInspectsOnlySmallWindowsAtEachEndpoint() {
        val content = "字".repeat(100_000) + "🌿" + "文".repeat(100_000)
        val limited = object : CharSequence by content {
            override fun subSequence(startIndex: Int, endIndex: Int): CharSequence {
                assertTrue(endIndex - startIndex <= 128)
                return content.subSequence(startIndex, endIndex)
            }
        }
        val inside = ReadingPosition(11, 100_001)
        assertEquals(ReadingPosition(11, 100_002), inside.safeFor(limited))
    }

    @Test fun restoreClampsBoundsAndPreservesGraphemesAndSelectionDirection() {
        val text = "甲👩‍🔬e\u0301乙"
        assertEquals(ReadingPosition(6, 6), ReadingPosition(2, 2, -20).safeFor(text))
        assertEquals(ReadingPosition(8, 1, 160, true), bookmark.safeFor(text))
        assertEquals(ReadingPosition(0, text.length), ReadingPosition(-1, Int.MAX_VALUE).safeFor(text))
        assertEquals(ReadingPosition(), ReadingPosition(4, 6).safeFor(""))
    }
}
