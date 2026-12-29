package app.suileaf

import org.junit.Assert.assertEquals
import org.junit.Assert.fail
import org.junit.Test

class IconSelectionTest {
    @Test fun selectionAndResetAreOneShotEvenDuringReentry() {
        for (icon in listOf("👩‍💻", "")) {
            val picker = IconSelection("local")
            val selected = mutableListOf<String>()
            picker.select("local", true, icon) {
                selected.add(it)
                picker.select("local", true, "🌿") { fail("重复交付") }
            }
            picker.select("local", true, icon) { fail("第二次点击") }
            assertEquals(listOf(icon), selected)
        }
    }

    @Test fun cancellationPageChangesAndLockRejectStaleDelivery() {
        for ((original, current, active) in listOf(
            Triple("", "", true), Triple("a", "", true), Triple("a", "b", true),
            Triple("a", "a", false)
        )) {
            val picker = IconSelection(original)
            picker.select(current, active, "🍂") { fail("会话已失效") }
            picker.select(original, true, "🍂") { fail("失效会话不可恢复") }
        }
        val cancelled = IconSelection("a")
        cancelled.cancel()
        cancelled.select("a", true, "") { fail("取消后不可重设图标") }
    }
}
