package app.suileaf

import android.app.AlertDialog
import android.content.ContentResolver
import android.net.Uri
import android.os.ParcelFileDescriptor
import android.text.format.Formatter
import org.json.JSONObject
import java.io.File
import java.io.FilterInputStream
import java.io.FilterOutputStream
import java.io.IOException

/** 先由用户选定新文件，再在专属缓存里生成快照。不会把外部 URI 交给 Rust 当作文件路径。 */
internal fun MainActivity.saveArchive(plaintext: Boolean) {
    val title = if (plaintext) "导出明文 ZIP" else "保存加密备份"
    val warning = if (plaintext) {
        "可读取的正文、表格和附件将以明文写入 ZIP。单独加锁的内容会跳过。" +
            "能访问目标文件的人也能读取其中的数据，请选用可信位置。"
    } else {
        "备份包含历史版本和加密内容。请另外保管库密码和单篇密码，确保新设备可以恢复。"
    }
    showDialog(AlertDialog.Builder(this).setTitle(title).setMessage(warning)
        .setNegativeButton("取消", null)
        .setPositiveButton("选择位置") { _, _ ->
            val ext = if (plaintext) "zip" else "suileaf"
            val mime = if (plaintext) "application/zip" else "application/octet-stream"
            val filename = if (plaintext) "笔记导出" else "笔记备份"
            createFile("$filename-${today()}.$ext", mime) { uri ->
                val active = activeCheck()
                transfer(title, "保存未完成。请保留旧备份，并重新选择可直接读写的空白文件。", {
                    check(active())
                    require(uri.scheme == ContentResolver.SCHEME_CONTENT)
                    withTransferCache(cacheDir) { work ->
                        val target = File(work, if (plaintext) "files" else "snapshot.suileaf")
                        val report = invokeCore(json(
                            "op" to if (plaintext) "export" else "backup", "path" to target.path
                        ))
                        check(active())
                        // 不用会截断已有文件的模式。只接受可检查长度的空文件，并在每次外部写入前复核会话。
                        val fd = contentResolver.openFileDescriptor(uri, "rw") ?: throw IOException()
                        ParcelFileDescriptor.AutoCloseOutputStream(fd).use { file ->
                            check(fd.statSize == 0L)
                            val output = object : FilterOutputStream(file) {
                                override fun write(data: ByteArray, offset: Int, count: Int) {
                                    check(active())
                                    out.write(data, offset, count)
                                }
                                override fun write(value: Int) {
                                    check(active())
                                    out.write(value)
                                }
                            }.buffered()
                            if (plaintext) zipExport(target, output)
                            else target.inputStream().use { source ->
                                check(source.copyTo(output) == report.getLong("bytes"))
                            }
                            output.flush()
                            file.channel.force(true)
                            check(fd.statSize > 0L && fd.statSize == file.channel.position())
                        }
                        report
                    }
                }) { report ->
                    val body = if (plaintext) exportSummary(report) else {
                        val size = Formatter.formatFileSize(this, report.getLong("bytes"))
                        "已写入 ${report.getLong("revisions")} 个版本，共 $size。建议在新设备上试恢复。"
                    }
                    showDialog(AlertDialog.Builder(this).setTitle(if (plaintext) "明文导出报告" else "备份已保存")
                        .setMessage(body).setPositiveButton("完成", null))
                }
            }
        })
}

private fun exportSummary(report: JSONObject): String = buildString {
    if (report.optBoolean("incomplete")) appendLine("部分内容未导出，请同时保留加密备份。")
    appendLine("笔记 ${report.optInt("notes")} 篇，附件 ${report.optInt("assets")} 个")
    appendLine("表格 ${report.optInt("tables")} 张，记录 ${report.optInt("rows")} 行")
    listOf("skipped" to "跳过", "excludedLocked" to "加锁", "conflicts" to "冲突",
        "deleted" to "已删", "missingAssets" to "缺失附件", "formulaErrors" to "公式错误",
        "csvSkipped" to "跳过的 CSV", "unsupported" to "未知类型", "excludedRelated" to "关联受限",
        "orphanAssets" to "未关联附件", "oversizedAssets" to "超限附件").forEach { (key, label) ->
        val count = report.optJSONArray(key)?.length() ?: report.optInt(key)
        if (count > 0) appendLine("$label $count 项")
        else if (report.optBoolean(key)) appendLine("包含$label 的项目")
    }
}.trimEnd()

internal fun MainActivity.showRestore() {
    val options = arrayOf("用库密码恢复加密备份", "用恢复码恢复加密备份", "从已有 S3 仓库恢复")
    showDialog(AlertDialog.Builder(this)
        .setTitle("在此设备恢复笔记库")
        .setItems(options) { _, index ->
            if (index == 2) showSyncConfig(JSONObject(), restoring = true)
            else chooseFile("*/*") { uri ->
                if (index == 0) promptPassword("输入备份创建时的库密码") {
                    restoreBackup(uri, json("password" to it))
                } else recoveryCredentials(uri)
            }
        }
        .setNegativeButton("取消", null))
}

private fun MainActivity.recoveryCredentials(uri: Uri) {
    val code = field("备份对应的离线恢复码", secret = true)
    val password = field("设置新库密码，至少 8 个字符", secret = true)
    val repeat = field("再次输入新库密码", secret = true)
    val form = column(20).apply {
        add(text("这会为新库设置库密码。单独加锁的笔记仍需原来的单篇密码。", 14, Faded))
        gap()
        add(code)
        gap()
        add(password)
        gap()
        add(repeat)
    }
    val dialog = showDialog(AlertDialog.Builder(this).setTitle("用恢复码还原")
        .setView(android.widget.ScrollView(this).apply { addView(form) })
        .setNegativeButton("取消", null)
        .setPositiveButton("恢复", null))
    dialog.getButton(AlertDialog.BUTTON_POSITIVE).setOnClickListener {
        val secret = password.text.toString()
        when {
            code.text.isBlank() -> toast("请填写离线恢复码")
            secret.codePointCount(0, secret.length) < 8 -> toast("新密码至少需要 8 个字符")
            secret != repeat.text.toString() -> toast("两次输入的新密码不同")
            else -> {
                val credentials = json("code" to code.text.toString().trim(), "newPassword" to secret)
                dialog.dismiss()
                restoreBackup(uri, credentials)
            }
        }
    }
}

private fun MainActivity.restoreBackup(uri: Uri, credentials: JSONObject) {
    val active = activeCheck()
    val progress = showDialog(AlertDialog.Builder(this).setTitle("正在校验并恢复备份")
        .setMessage("请保持应用在前台。").setCancelable(false))
    restoreEmpty({ restore ->
        check(active())
        require(uri.scheme == ContentResolver.SCHEME_CONTENT)
        withTransferCache(cacheDir) { work ->
            val target = File(work, "snapshot.suileaf")
            val stream = contentResolver.openInputStream(uri) ?: throw IOException()
            stream.use {
                val guarded = object : FilterInputStream(it) {
                    override fun read(data: ByteArray, offset: Int, count: Int): Int {
                        check(active())
                        return super.read(data, offset, count)
                    }
                }
                stageBackup(guarded, target)
            }
            check(active())
            restore(credentials.put("op", "restoreBackup").put("path", target.path))
        }
    }, {
        progress.dismiss()
        toast("恢复未完成，请检查备份和剩余空间。原文件已保留。")
    }) {
        progress.dismiss()
        toast("备份已恢复")
    }
}

private fun MainActivity.transfer(
    label: String, failure: String, work: () -> JSONObject, done: (JSONObject) -> Unit
) {
    val progress = showDialog(AlertDialog.Builder(this).setTitle(label)
        .setMessage("正在处理文件，请保持应用在前台。").setCancelable(false))
    worker(work, {
        progress.dismiss()
        showDialog(AlertDialog.Builder(this).setTitle("操作未完成")
            .setMessage(failure).setPositiveButton("知道了", null))
    }) {
        progress.dismiss()
        done(it)
    }
}
