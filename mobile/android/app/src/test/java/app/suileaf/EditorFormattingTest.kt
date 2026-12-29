package app.suileaf

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Test

class EditorFormattingTest {
    @Test fun selectionOffersInlineCommandsAndPreservesReversedRange() {
        val selected = EditorTarget(4, 1, 17)
        assertEquals(listOf(EditorFormat.BOLD, EditorFormat.HIGHLIGHT, EditorFormat.LINK), selected.shortcuts())
        assertEquals(MarkdownEdit(1, 4, "**🌙夜**", 3, 6), selected.edit("晚🌙夜色", 17, EditorFormat.BOLD))
    }

    @Test fun insertionOffersBlocksAndSelectsOnlyTheSample() {
        val insertion = EditorTarget(0, 0, 3)
        assertEquals(listOf(EditorFormat.HEADING, EditorFormat.TASK, EditorFormat.LIST), insertion.shortcuts())
        assertEquals(MarkdownEdit(0, 0, "- [ ] 事项", 6, 8), insertion.edit("", 3, EditorFormat.TASK))
    }

    @Test fun staleAndInvalidSelectionCannotRewriteAnotherRange() {
        val mark = EditorTarget(0, 1, 8)
        assertNull(mark.edit("同", 9, EditorFormat.HIGHLIGHT))
        assertNull(mark.edit("", 8, EditorFormat.HIGHLIGHT))
        assertFalse(EditorTarget(-1, 0, 8).validFor(1, 8))
        assertFalse(EditorTarget(1, -1, 8).validFor(1, 8))
    }

    @Test fun everyFormattingMenuPreservesFullSelectedGraphemes() {
        val sample = "家庭👨‍👩‍👧‍👦\ne\u0301"
        val mark = EditorTarget(0, sample.length, 6)
        for (item in EditorFormat.entries) {
            val patch = requireNotNull(mark.edit(sample, 6, item))
            assertEquals(sample, patch.replacement.substring(patch.selectionStart, patch.selectionEnd))
        }
    }
}
