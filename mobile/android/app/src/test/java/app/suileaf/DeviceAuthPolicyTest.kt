package app.suileaf

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

class DeviceAuthPolicyTest {
    @Test fun currentSlotCannotFallBackToLegacyWhenBothFilesExist() {
        assertNull(DeviceSlot.select(false, false))
        assertEquals(DeviceSlot.LEGACY, DeviceSlot.select(true, false))
        assertEquals(DeviceSlot.CURRENT, DeviceSlot.select(false, true))
        assertEquals(DeviceSlot.CURRENT, DeviceSlot.select(true, true))
    }

    @Test fun legacySlotIsReadCompatibleAndNewCredentialsAreBoundToVaultIdentity() {
        assertArrayEquals("app.suileaf.vault.v1".toByteArray(), DeviceSlot.LEGACY.associatedData("sample"))
        assertEquals("biometric.bin", DeviceSlot.LEGACY.filename)
        assertFalse(DeviceSlot.CURRENT.associatedData("one").contentEquals(DeviceSlot.CURRENT.associatedData("two")))
        assertFalse(DeviceSlot.CURRENT.associatedData("one").contentEquals(DeviceSlot.LEGACY.associatedData("one")))
        assertThrows(IllegalArgumentException::class.java) { DeviceSlot.CURRENT.associatedData("") }
    }

    @Test fun promptResultWaitsForForegroundAndIsDeliveredOnlyOnce() {
        val state = DeviceAuthWindow("sample", 10)
        val clear = byteArrayOf(4, 5, 6)
        val duplicate = byteArrayOf(7, 8)
        state.hold(clear)
        state.hold(duplicate)
        assertArrayEquals(ByteArray(2), duplicate)
        state.consume("sample", 12, false) { error("不能向后台传递凭据") }
        assertTrue(state.ready)
        var calls = 0
        state.consume("sample", 15, true) { calls++; assertArrayEquals(byteArrayOf(4, 5, 6), it) }
        state.consume("sample", 16, true) { calls++ }
        assertEquals(1, calls)
        assertArrayEquals(ByteArray(3), clear)
        assertFalse(state.ready)
    }

    @Test fun staleVaultTimeoutAndCancelledAttemptsErasePendingResults() {
        for ((vault, now) in listOf("another" to 11L, "a" to (10L + DeviceAuthWindow.TIMEOUT_MS), "a" to 9L)) {
            val state = DeviceAuthWindow("a", 10)
            val clear = byteArrayOf(1, 2)
            state.hold(clear)
            state.consume(vault, now, true) { error("过期操作必须丢弃") }
            assertArrayEquals(ByteArray(2), clear)
            assertFalse(state.ready)
        }
        val cancelled = DeviceAuthWindow("a", 10)
        val first = byteArrayOf(3)
        val late = byteArrayOf(4)
        cancelled.hold(first)
        cancelled.cancel()
        cancelled.hold(late)
        assertArrayEquals(ByteArray(1), first)
        assertArrayEquals(ByteArray(1), late)
        assertFalse(cancelled.current("a", 11))
    }

    @Test fun callbackFailureStillErasesClearBytes() {
        val state = DeviceAuthWindow("sample", 100)
        val clear = byteArrayOf(3, 4)
        state.hold(clear)
        assertThrows(IllegalStateException::class.java) {
            state.consume("sample", 101, true) { error("模拟宿主失效") }
        }
        assertArrayEquals(ByteArray(2), clear)
        assertFalse(state.ready)
    }
}
