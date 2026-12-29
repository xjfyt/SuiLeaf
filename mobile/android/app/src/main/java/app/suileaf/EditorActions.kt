package app.suileaf

import android.app.AlertDialog
import android.content.ContentResolver
import android.util.Base64
import android.webkit.MimeTypeMap
import org.json.JSONObject
import java.io.ByteArrayOutputStream

internal fun MainActivity.noteAction(
    index: Int, id: String, rev: String, password: String?, includesTable: Boolean,
    busy: (Boolean) -> Unit,
) {
    fun operation(name: String) = json("op" to name, "id" to id, "rev" to rev, "password" to password)
    fun perform(command: JSONObject, then: (JSONObject) -> Unit) {
        busy(true)
        request(command, { busy(false); toast(it) }) { busy(false); then(it) }
    }

    when (index) {
        2 -> {
            val first = field("新密码，至少 8 个字符", secret = true)
            val repeat = field("再次输入", secret = true)
            val content = column(18).apply {
                if (includesTable) {
                    add(text("独立数据表不会随笔记加锁", 16, Danger, true))
                    gap(5)
                    add(text("单篇密码只保护正文中的引用。解锁资料库后，仍可从其他入口访问原表。需要一起保密的内容请写在正文或普通 Markdown 表格中。", 14))
                    gap(14)
                }
                add(text("单篇密码独立于库密码，遗忘后可能无法找回。旧备份中的原文不会随之改变。", 14, Faded))
                gap(14)
                add(first)
                gap()
                add(repeat)
            }
            fun protect(next: String?) {
                perform(json("op" to "protect", "id" to id, "rev" to rev,
                    "oldPassword" to password, "newPassword" to next)) {
                    forgetDirectoryNote(id)
                    toast(if (next == null) "已解除单篇密码" else "已锁定")
                    back()
                }
            }
            val prompt = AlertDialog.Builder(this).setTitle("单篇密码").setIcon(lineIcon("lock"))
                .setView(android.widget.ScrollView(this).apply { addView(content) })
                .setPositiveButton("保存并锁定", null).setNegativeButton("取消", null)
            if (password != null) prompt.setNeutralButton("解除") { _, _ ->
                showDialog(AlertDialog.Builder(this).setTitle("解除单篇密码？").setIcon(lineIcon("lock"))
                    .setMessage("库解锁后，这篇笔记将可以直接阅读。")
                    .setNegativeButton("取消", null).setPositiveButton("解除") { _, _ -> protect(null) })
            }
            val dialog = showDialog(prompt)
            dialog.getButton(AlertDialog.BUTTON_POSITIVE).setOnClickListener {
                val one = first.text.toString()
                when {
                    one.isBlank() || one.codePointCount(0, one.length) < 8 -> first.error = "至少 8 个字符"
                    one != repeat.text.toString() -> repeat.error = "两次输入的密码不一致"
                    else -> { first.text.clear(); repeat.text.clear(); dialog.dismiss(); protect(one) }
                }
            }
        }
        3 -> perform(operation("history")) { response ->
            val revisions = response.optJSONArray("items").objects()
                .filter { !it.optBoolean("deleted") && it.str("rev") != rev && it.str("rev").isNotBlank() }
            if (revisions.isEmpty()) { toast("没有更早的历史版本"); return@perform }
            val labels = revisions.map { item ->
                item.str("updatedAt").take(19).replace('T', ' ') + "  " +
                    item.str("title").ifEmpty { item.str("body") }.take(25)
            }
            showDialog(AlertDialog.Builder(this).setTitle("选择历史版本").setIcon(lineIcon("calendar"))
                .setItems(labels.toTypedArray()) { _, selected ->
                    val version = revisions[selected]
                    showDialog(AlertDialog.Builder(this).setTitle("恢复为新版本？").setIcon(lineIcon("note"))
                        .setMessage(version.str("body").take(350) + "\n\n当前版本会保留在历史中。")
                        .setNegativeButton("取消", null).setPositiveButton("恢复") { _, _ ->
                            perform(operation("restore").put("targetRev", version.str("rev"))) {
                                goEditor(it, password)
                            }
                        })
                })
        }
        4 -> showDialog(AlertDialog.Builder(this).setTitle("移入回收站？").setIcon(lineIcon("trash", 22, Danger))
            .setMessage("可在回收站恢复这篇笔记。")
            .setNegativeButton("取消", null).setPositiveButton("移入") { _, _ ->
                perform(operation("delete")) { forgetDirectoryNote(id); back() }
            })
    }
}

internal fun MainActivity.attachImage(
    password: String?, busy: (Boolean) -> Unit, insert: (String) -> Unit,
) {
    chooseFile("image/*") { uri ->
        busy(true)
        worker({
            require(uri.scheme == ContentResolver.SCHEME_CONTENT)
            val mime = contentResolver.getType(uri) ?: error("无法确定图片格式")
            require(mime in setOf("image/jpeg", "image/png", "image/gif", "image/webp", "image/heic", "image/avif"))
            val ext = MimeTypeMap.getSingleton().getExtensionFromMimeType(mime) ?: "img"
            val output = ByteArrayOutputStream()
            val bytes = ByteArray(32 * 1024)
            (contentResolver.openInputStream(uri) ?: error("无法读取图片")).use { input ->
                while (true) {
                    val count = input.read(bytes)
                    if (count < 0) break
                    require(count > 0 && output.size() + count <= 16 * 1024 * 1024)
                    output.write(bytes, 0, count)
                }
            }
            require(output.size() > 0)
            val data = json("mime" to mime, "name" to "image.$ext",
                "base64" to Base64.encodeToString(output.toByteArray(), Base64.NO_WRAP))
            val result = invokeCore(json("op" to "save", "kind" to "asset", "data" to data, "password" to password))
            json("id" to result.getString("id"))
        }, { busy(false); toast("图片导入失败，请检查图片格式、16 MiB 限制或存储空间。") }) {
            busy(false)
            insert(it.getString("id"))
        }
    }
}

// A note cannot make external requests. Even local pictures require a deliberate tap.
internal fun MainActivity.showLocalPictures(body: String, password: String?) {
    val pictures = Regex("""!\[([^\]\n]{0,256})\]\(asset://([A-Za-z0-9_-]{1,128})\)""")
        .findAll(body).take(128).map { it.groupValues[1] to it.groupValues[2] }.toList()
    if (pictures.isEmpty()) return toast("未找到可读取的本地图片")
    val labels = pictures.mapIndexed { index, p -> "${index + 1} · " + p.first.ifEmpty { "图片" } }
    showDialog(AlertDialog.Builder(this).setTitle("本篇图片").setIcon(lineIcon("image"))
        .setItems(labels.toTypedArray()) { _, index ->
            val (name, asset) = pictures[index]
            worker({
                val data = invokeCore(json("op" to "get", "id" to asset, "password" to password))
                require(data.str("kind") == "asset" && data.str("id") == asset)
                val encoded = data.getString("base64")
                require(encoded.length < 23_000_000)
                val raw = Base64.decode(encoded, Base64.NO_WRAP)
                val options = android.graphics.BitmapFactory.Options().apply { inJustDecodeBounds = true }
                android.graphics.BitmapFactory.decodeByteArray(raw, 0, raw.size, options)
                require(options.outWidth in 1..65_536 && options.outHeight in 1..65_536)
                options.inJustDecodeBounds = false
                val side = maxOf(options.outWidth, options.outHeight)
                options.inSampleSize = 1
                while (side / options.inSampleSize > 2048) options.inSampleSize *= 2
                val bitmap = android.graphics.BitmapFactory.decodeByteArray(raw, 0, raw.size, options)
                    ?: error("图片无法解码")
                json("bitmap" to bitmap)
            }, { toast("无法显示图片，请确认附件可用且已解锁。") }) { result ->
                val image = android.widget.ImageView(this).apply {
                    contentDescription = name
                    adjustViewBounds = true
                    background = surface(Paper, 20)
                    clipToOutline = true
                    maxHeight = (resources.displayMetrics.heightPixels * 0.72f).toInt()
                    setImageBitmap(result.get("bitmap") as android.graphics.Bitmap)
                }
                val frame = column(12).apply { add(image) }
                showDialog(AlertDialog.Builder(this).setView(frame).setPositiveButton("关闭", null))
            }
        })
}
