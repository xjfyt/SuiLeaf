package app.suileaf

import android.app.AlertDialog
import org.json.JSONObject

/** Only the trusted response to an explicit date action may supply the initial body. */
internal data class DailyTemplate(val id: String, val rev: String, val title: String) {
    init {
        require(id.isEmpty() && rev.isEmpty() || id.isNotBlank() && rev.isNotBlank())
    }

    companion object {
        fun read(result: JSONObject) = DailyTemplate(
            result.getString("id"), result.getString("rev"), result.str("title")
        )
    }

    fun change(vault: String, source: DailyTemplate?): JSONObject {
        require(vault.isNotBlank() && (source == null || source.id.isNotBlank()))
        return json("op" to "setDailyTemplate", "vaultId" to vault,
            "expectedId" to id, "expectedRev" to rev,
            "id" to (source?.id ?: JSONObject.NULL), "rev" to (source?.rev ?: JSONObject.NULL))
    }

    fun draft(vault: String, date: String, body: String): Pair<JSONObject, DraftPlacement> {
        val data = json("date" to date)
        if (body.isEmpty()) return data to DraftPlacement.Diary
        require(id.isNotBlank())
        return data.put("body", body) to DraftPlacement.TemplatedDiary(vault, date, id, rev)
    }
}

internal fun MainActivity.writeDay(date: String, focus: Boolean = true) {
    val vault = vaultId
    val current = activeCheck()
    if (vault.isBlank()) return
    worker({
        val response = invokeCore(json("op" to "dailyTemplate", "vaultId" to vault, "date" to date))
        DailyTemplate.read(response).draft(vault, date, response.getString("body"))
    }, { message ->
        if (authForeground && vaultId == vault) {
            showDialog(AlertDialog.Builder(this).setTitle("未能读取日记模板")
                .setMessage(message)
                .setNegativeButton("取消", null)
                .setNeutralButton("重试") { _, _ -> writeDay(date, focus) }
                .setPositiveButton("从空白开始") { _, _ ->
                    if (current() && authForeground && vaultId == vault)
                        goEditor(json("date" to date), placement = DraftPlacement.Diary, focusDraft = focus)
                })
        }
    }) { (note, placement) ->
        if (authForeground && vaultId == vault) goEditor(note, placement = placement, focusDraft = focus)
    }
}

internal fun MainActivity.editDailyTemplate(source: DailyTemplate? = null) {
    val vault = vaultId
    val current = activeCheck()
    if (vault.isBlank()) return
    worker({
        DailyTemplate.read(invokeCore(json("op" to "dailyTemplate", "vaultId" to vault)))
    }) { previous ->
        if (!authForeground || vaultId != vault) return@worker
        val hasTemplate = previous.id.isNotBlank()
        val label = previous.title.ifBlank { "未命名文档" }.take(64)
        fun change(next: DailyTemplate?) {
            if (!current() || !authForeground || vaultId != vault) return
            worker({
                if (!current()) throw CoreFailure("操作已取消。")
                val saved = DailyTemplate.read(invokeCore(previous.change(vault, next)))
                if (saved.id != next?.id.orEmpty() || saved.rev != next?.rev.orEmpty())
                    throw CoreFailure("未能确认日记模板，请核对后重试。")
            }) {
                if (vaultId == vault) toast(if (next == null) "已停用日记模板" else "已设为日记模板")
            }
        }
        val builder = AlertDialog.Builder(this).setIcon(lineIcon("calendar")).setTitle("日记模板")
            .setMessage(buildString {
                append(if (hasTemplate) "当前模板为「$label」。" else "尚未设置模板。")
                if (source == null) append("在普通笔记的「更多」中可将它设为模板。")
                else if (source.id != previous.id) append("可改用「${source.title.ifBlank { "未命名文档" }.take(64)}」。")
                append("\n\n当天首篇日记会填入模板正文。{{date}} 和 {{weekday}} 会替换成日期和星期。已有日记保持原样。")
            })
            .setNegativeButton("关闭", null)
        if (source != null && source.id != previous.id)
            builder.setPositiveButton(if (hasTemplate) "换成这篇" else "设为模板") { _, _ -> change(source) }
        if (hasTemplate) builder.setNeutralButton("停用模板") { _, _ -> change(null) }
        showDialog(builder)
    }
}
