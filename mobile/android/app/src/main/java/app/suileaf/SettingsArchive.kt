package app.suileaf

import java.io.File
import java.io.FilterOutputStream
import java.io.IOException
import java.io.InputStream
import java.io.InterruptedIOException
import java.io.OutputStream
import java.nio.channels.FileChannel
import java.nio.file.FileVisitResult.CONTINUE
import java.nio.file.Files
import java.nio.file.LinkOption.NOFOLLOW_LINKS
import java.nio.file.NoSuchFileException
import java.nio.file.Path
import java.nio.file.SimpleFileVisitor
import java.nio.file.StandardOpenOption.CREATE_NEW
import java.nio.file.StandardOpenOption.WRITE
import java.nio.file.attribute.BasicFileAttributes
import java.util.UUID
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream

private const val PREFIX = "suileaf-transfer-"
private const val LEASE = ".owner"
private const val MIB = 1L shl 20
private val sessions = mutableSetOf<Path>()

// 只清理本应用创建的工作目录。walkFileTree 默认不跟随符号链接。
private fun discard(root: Path) {
    Files.walkFileTree(root, object : SimpleFileVisitor<Path>() {
        override fun visitFile(file: Path, attrs: BasicFileAttributes) = CONTINUE.also {
            if (file != root.resolve(LEASE)) Files.delete(file)
        }
        override fun postVisitDirectory(dir: Path, exc: IOException?) = CONTINUE.also {
            if (exc != null) throw exc
            if (dir == root) Files.deleteIfExists(dir.resolve(LEASE))
            Files.delete(dir)
        }
    })
}

private fun cacheBase(cacheDir: File): Path {
    val base = cacheDir.toPath()
    require(Files.isDirectory(base, NOFOLLOW_LINKS))
    return base.toRealPath()
}

/** 进程中断后，可重新获得独占锁的目录才可回收。 */
@Synchronized
internal fun cleanupTransferCache(cacheDir: File) {
    Files.newDirectoryStream(cacheBase(cacheDir), "$PREFIX*").use { entries ->
        for (dir in entries) {
            if (!Files.isDirectory(dir, NOFOLLOW_LINKS)) continue
            if (synchronized(sessions) { dir in sessions }) continue
            val name = dir.fileName.toString().removePrefix(PREFIX)
            if (runCatching { UUID.fromString(name).toString() }.getOrNull() != name) continue
            val marker = dir.resolve(LEASE)
            // 另一进程可能刚创建锁文件但尚未持锁，work 只在持锁后创建。
            if (!Files.isDirectory(dir.resolve("work"), NOFOLLOW_LINKS)) continue
            if (!Files.isRegularFile(marker, NOFOLLOW_LINKS)) continue
            try {
                FileChannel.open(marker, WRITE, NOFOLLOW_LINKS).use { channel ->
                    channel.tryLock()?.use { discard(dir) }
                }
            } catch (_: NoSuchFileException) {
                // 另一个任务已完成清理。
            }
        }
    }
}

internal fun <T> withTransferCache(cacheDir: File, block: (File) -> T): T {
    val root = cacheBase(cacheDir).resolve(PREFIX + UUID.randomUUID())
    synchronized(sessions) {
        Files.createDirectory(root)
        sessions.add(root)
    }
    try {
        FileChannel.open(root.resolve(LEASE), CREATE_NEW, WRITE).use { channel ->
            channel.lock().use {
                try {
                    return block(Files.createDirectory(root.resolve("work")).toFile())
                } finally {
                    discard(root)
                }
            }
        }
    } finally {
        synchronized(sessions) { sessions.remove(root) }
    }
}

// 对文档提供方返回的未知长度流持续检查可用空间，大文件不分配等长数组。
private fun copyBounded(input: InputStream, output: OutputStream, budget: Long, disk: File? = null): Long {
    var copied = 0L
    var nextCheck = 0L
    val buffer = ByteArray(64 * 1024)
    while (true) {
        if (Thread.currentThread().isInterrupted) throw InterruptedIOException()
        val n = input.read(buffer)
        if (n < 0) return copied
        if (n == 0 || n > budget - copied) throw IOException("文件长度异常")
        if (copied >= nextCheck && disk != null) {
            if (disk.usableSpace < 20 * MIB) throw IOException("暂存空间不足")
            nextCheck = copied + 4 * MIB
        }
        output.write(buffer, 0, n)
        copied += n
    }
}

/** 目标位于 withTransferCache 的新目录。复制失败时外层回收整个目录。 */
internal fun stageBackup(input: InputStream, destination: File) {
    val path = destination.toPath().toAbsolutePath()
    require(path.parent.toRealPath() == path.parent)
    val disk = path.parent.toFile()
    val budget = disk.usableSpace - 16 * MIB
    Files.newOutputStream(path, CREATE_NEW, WRITE).use { output ->
        if (copyBounded(input, output, budget, disk) == 0L) throw IOException("空备份")
    }
}

/** 仅打包本次已授权导出的普通文件。外部流由文档提供方的调用者关闭。 */
internal fun zipExport(root: File, output: OutputStream) {
    val base = root.toPath().toAbsolutePath()
    require(base.toRealPath() == base && Files.isDirectory(base, NOFOLLOW_LINKS))
    val sink = object : FilterOutputStream(output) {
        override fun write(b: ByteArray, off: Int, len: Int) = out.write(b, off, len)
        override fun close() = flush()
    }
    ZipOutputStream(sink, Charsets.UTF_8).use { zip ->
        // ZIP 中央目录会保留条目和名称，限制其内存占用。
        var namesLeft = 8 * MIB
        var filesLeft = 100_000
        Files.walkFileTree(base, object : SimpleFileVisitor<Path>() {
            override fun visitFile(file: Path, attrs: BasicFileAttributes) = CONTINUE.also {
                val relative = base.relativize(file)
                require(attrs.isRegularFile && file.toRealPath() == file)
                val name = relative.joinToString("/") { it.toString() }
                require(!relative.isAbsolute && relative.normalize() == relative && name.none { it == '\\' || it == ':' })
                namesLeft -= name.toByteArray().size
                if (--filesLeft < 0 || namesLeft < 0) throw IOException("导出条目过多")
                zip.putNextEntry(ZipEntry(name))
                Files.newInputStream(file, NOFOLLOW_LINKS).use { input ->
                    if (copyBounded(input, zip, attrs.size()) != attrs.size()) throw IOException("导出文件已改变")
                }
                zip.closeEntry()
            }
        })
    }
}
