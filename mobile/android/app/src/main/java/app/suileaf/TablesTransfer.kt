package app.suileaf

import android.app.AlertDialog
import android.content.ContentResolver
import android.os.ParcelFileDescriptor
import org.json.JSONObject
import java.io.ByteArrayOutputStream
import java.io.InputStream

/** 移动端一次只接收 4 MiB 内的 UTF-8 文本。遇到坏编码或过长文件不可只导入前半段。 */
internal fun readTableText(source: InputStream, maxBytes: Int = 4 * 1024 * 1024): String {
    val buffer = ByteArray(8192)
    val result = ByteArrayOutputStream()
    while (true) {
        val count = source.read(buffer)
        if (count < 0) break
        require(count > 0 && count <= maxBytes - result.size())
        result.write(buffer, 0, count)
    }
    return result.toByteArray().decodeToString(throwOnInvalidSequence = true).removePrefix("\uFEFF")
}

internal fun MainActivity.importTable() {
    chooseFile("*/*") { uri ->
        worker({
            require(uri.scheme == ContentResolver.SCHEME_CONTENT)
            val source = contentResolver.openInputStream(uri) ?: error("读取失败")
            val csv = source.use { readTableText(it) }
            val preview = invokeCore(json("op" to "csvPreview", "text" to csv))
            json("text" to csv, "columns" to preview.optJSONArray("columns"),
                "count" to preview.optJSONArray("rows")?.length())
        }, { toast("无法预览，请选择小于 4 MiB、有列名且格式正确的 UTF-8 CSV 或 TSV") }) { preview ->
            val specs = preview.optJSONArray("columns").objects()
            val form = column()
            form.add(text("共 ${specs.size} 列、${preview.optInt("count")} 行，将作为文本导入。"))
            form.add(text(specs.take(8).joinToString("  ·  ") { it.str("name") }, 14, Faded))
            form.gap()
            val title = field("新表名称")
            form.add(title)
            tableForm("导入预览", form) { submit ->
                val name = title.text.toString().trim()
                if (name.isBlank()) return@tableForm toast("请填写表名")
                submit(json("op" to "csvImport", "text" to preview.str("text"), "title" to name)) {
                    toast("此次新增 ${it.optInt("imported")} 行")
                    it.optJSONObject("table")?.let { table -> deliverTable(table) { id -> goTables(id) } }
                }
            }
        }
    }
}

internal fun MainActivity.exportTable(id: String, view: JSONObject) {
    val options = arrayOf("当前筛选结果", "全部可访问记录")
    showDialog(AlertDialog.Builder(this).setTitle("导出 CSV").setItems(options) { _, index ->
        val spec = if (index == 0) view else JSONObject()
        val command = json("op" to "csvExport", "tableId" to id, "view" to spec)
        request(command) { export ->
            val count = export.optInt("count")
            val warnings = buildString {
                if (export.optBoolean("excludedLocked")) append("已排除锁定记录。")
                if (export.optInt("excludedConflicts") != 0) append("已排除冲突记录。")
                if ((export.optJSONArray("errors")?.length() ?: 0) > 0) append("存在计算异常，请核对数据。")
            }
            showDialog(AlertDialog.Builder(this).setTitle("确认明文导出")
                .setMessage("${options[index]}包含 $count 行。$warnings 能读取文件的人都能看到导出的明细。")
                .setNegativeButton("取消", null)
                .setPositiveButton("选择位置") { _, _ ->
                    createFile("SuiLeaf-${today()}.csv", "text/csv") { uri ->
                        val active = activeCheck()
                        worker({
                            require(active() && uri.scheme == ContentResolver.SCHEME_CONTENT)
                            // 从系统选择器返回时记录可能已改动、删除或加锁。只允许写入刚才确认的内容。
                            val current = invokeCore(command)
                            require(active() && current.getString("text") == export.getString("text"))
                            val fd = contentResolver.openFileDescriptor(uri, "rw") ?: error("无法创建文件")
                            fd.use {
                                require(active() && it.statSize == 0L)
                                ParcelFileDescriptor.AutoCloseOutputStream(it).buffered().use { stream ->
                                    stream.write(current.getString("text").encodeToByteArray())
                                }
                            }
                            json()
                        }, { toast("导出未完成。请刷新记录，并选择空白可写的目标。") }) { toast("已导出 $count 行") }
                    }
                })
        }
    })
}
