package app.suileaf

import java.io.ByteArrayOutputStream
import java.io.IOException
import java.io.InputStream
import java.nio.file.FileAlreadyExistsException
import java.nio.file.Files
import java.util.UUID
import java.util.zip.ZipInputStream
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class SettingsArchiveTest {
    @get:Rule val folder = TemporaryFolder()

    @Test fun cleanupReclaimsOnlyAbandonedSessions() {
        val cache = folder.root
        val stale = folder.newFolder("suileaf-transfer-${UUID.randomUUID()}")
        stale.resolve(".owner").writeBytes(byteArrayOf())
        val other = folder.newFile("retained").apply { writeText("safe") }
        val work = stale.resolve("work").apply { mkdir() }
        Files.createSymbolicLink(work.resolve("link").toPath(), other.toPath())
        withTransferCache(cache) { dir ->
            val file = dir.resolve("data")
            stageBackup("first".byteInputStream(), file)
            cleanupTransferCache(cache)
            assertFalse(stale.exists())
            assertThrows(FileAlreadyExistsException::class.java) {
                stageBackup("second".byteInputStream(), file)
            }
            assertEquals("first", file.readText())
        }
        assertEquals("safe", other.readText())
        assertEquals(listOf(other), cache.listFiles()!!.toList())
    }

    @Test fun interruptedInputLeavesNoPartialFile() {
        val broken = object : InputStream() {
            var calls = 0
            override fun read(): Int = if (++calls < 100) 3 else throw IOException()
        }
        assertThrows(IOException::class.java) {
            withTransferCache(folder.root) { stageBackup(broken, it.resolve("partial")) }
        }
        assertEquals(0, folder.root.listFiles()!!.size)
    }

    @Test fun zipPreservesUtf8PathsAndFileBytes() {
        val data = ByteArray(131073) { it.toByte() }
        val target = ByteArrayOutputStream()
        withTransferCache(folder.root) { dir ->
            dir.resolve("附件").mkdir()
            dir.resolve("附件/照片.bin").writeBytes(data)
            zipExport(dir, target)
        }
        ZipInputStream(target.toByteArray().inputStream()).use { zip ->
            assertEquals("附件/照片.bin", zip.nextEntry.name)
            assertArrayEquals(data, zip.readBytes())
            assertEquals(null, zip.nextEntry)
        }
    }

    @Test fun zipRejectsLinksAndWindowsEscapes() {
        val original = folder.newFile("outside").apply { writeText("safe") }
        withTransferCache(folder.root) { dir ->
            val link = dir.resolve("link").toPath()
            Files.createSymbolicLink(link, original.toPath())
            assertThrows(IllegalArgumentException::class.java) { zipExport(dir, ByteArrayOutputStream()) }
            Files.delete(link)
            dir.resolve("..\\escape").writeText("test")
            assertThrows(IllegalArgumentException::class.java) { zipExport(dir, ByteArrayOutputStream()) }
        }
        assertEquals("safe", original.readText())
    }
}
