package app.suileaf

import org.junit.Assert.assertEquals
import org.junit.Test

class WritingLocationTest {
    @Test fun emptyJournalKeepsItsFolderAndDayWithoutCreatingARecord() {
        val destination = WritingLocation.capture("", "日记/春", "2024-02-29") as WritingLocation.Blank
        assertEquals("日记/春", destination.path)
        assertEquals("2024-02-29", destination.date)
    }

    @Test fun savedNoteMustBeReadAgainById() {
        val destination = WritingLocation.capture("example", "项目", "") as WritingLocation.Document
        assertEquals("example", destination.id)
    }

    @Test fun privateNoteLeavesNoReturnAddress() {
        val destination = WritingLocation.capture("example", "合成数据", "2024-02-29", true)
            as WritingLocation.Blank
        assertEquals("", destination.path)
        assertEquals("", destination.date)
    }
}
