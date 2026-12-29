package app.suileaf

import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Test
import java.io.ByteArrayInputStream
import java.nio.charset.CharacterCodingException

class TablesTransferTest {
    @Test fun utf8AndDelimiterPreserved() {
        val content = "项目\t金额\r\n纸张\t0.00\r\n"
        val bytes = ("\uFEFF" + content).encodeToByteArray()
        assertEquals(content, readTableText(ByteArrayInputStream(bytes), bytes.size))
    }

    @Test fun rejectCorruptOrOversizedCsvBeforeImport() {
        assertThrows(CharacterCodingException::class.java) {
            readTableText(ByteArrayInputStream(byteArrayOf(0xe5.toByte())))
        }
        val bytes = "甲".repeat(3000).encodeToByteArray()
        assertThrows(IllegalArgumentException::class.java) {
            readTableText(ByteArrayInputStream(bytes), maxBytes = bytes.size - 1)
        }
    }
}
