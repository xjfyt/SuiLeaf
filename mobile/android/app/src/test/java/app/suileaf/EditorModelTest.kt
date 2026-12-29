package app.suileaf

import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Test

class EditorModelTest {
    @Test fun reversedSelectionKeepsOriginalContent() {
        val patch = markdownEdit("今日很晴朗", 5, 3, "**", "**", "粗体")
        assertEquals(MarkdownEdit(3, 5, "**晴朗**", 5, 7), patch)
    }

    @Test fun caretNeverSplitsEmoji() {
        val text = "🌿今天"
        val patch = markdownEdit(text, 1, 1, "[", "](https://)", "标题")
        assertEquals(2, patch.start)
        assertEquals("🌿[标题](https://)今天", text.replaceRange(patch.start, patch.end, patch.replacement))
    }

    @Test fun blockInParagraphCreatesSeparateLines() {
        val patch = markdownEdit("清晨", 1, 1, "## ", placeholder = "标题", block = true)
        assertEquals(MarkdownEdit(1, 1, "\n## 标题\n", 5, 7), patch)
    }

    @Test fun rejectedReceiptKeepsLastKnownRevision() {
        val cursor = EditorRevision(null, null)
        cursor.accept(1, "a", "ra")
        assertThrows(IllegalArgumentException::class.java) { cursor.accept(1, "a", "rb") }
        assertThrows(IllegalArgumentException::class.java) { cursor.accept(2, "b", "rc") }
        assertEquals("a", cursor.id)
        assertEquals("ra", cursor.rev)
        assertEquals(1L, cursor.saved)
    }
}
