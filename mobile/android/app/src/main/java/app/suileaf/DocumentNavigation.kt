package app.suileaf

import android.text.TextUtils
import android.view.Gravity
import android.widget.TextView
import org.json.JSONObject

/** Re-read the selected record. Never replace the clicked note with a newer or private revision. */
internal fun MainActivity.openDirectoryNote(item: JSONObject) {
    val id = item.str("id")
    val rev = item.str("rev")
    val vault = vaultId
    if (!availableNote(item, id, rev) || vault.isBlank()) return toast("此笔记当前不可用")
    request(json("op" to "get", "id" to id)) { live ->
        if (authForeground && vaultId == vault && availableNote(live, id, rev)) goEditor(live)
        else toast("笔记已变更，请刷新目录。")
    }
}

internal fun MainActivity.newChild(parent: JSONObject) {
    val id = parent.str("id")
    val rev = parent.str("rev")
    if (!availableNote(parent, id, rev)) return toast("此笔记当前不可用")
    goEditor(json(), placement = DraftPlacement.Child(id, rev), focusDraft = true)
}

internal fun MainActivity.editDirectoryIcon(item: JSONObject, done: () -> Unit) {
    val current = safeNoteIcon(item.str("icon"))
    pickNoteIcon(current) { selected ->
        if (selected != item.str("icon")) updateDirectoryNote(item, "icon", selected, ::toast, done)
    }
}

internal fun MainActivity.updateDirectoryNote(
    item: JSONObject, key: String, value: Any, failed: (String) -> Unit, done: () -> Unit
) {
    val id = item.str("id")
    val revision = item.str("rev")
    if (!availableNote(item, id, revision)) return failed("此笔记当前不可用")
    val vault = vaultId
    val token = pageToken
    worker({
        if (token != pageToken || vault.isEmpty() || invokeCore(json("op" to "status")).str("vaultId") != vault)
            throw CoreFailure("笔记库已切换，请重试。")
        val live = invokeCore(json("op" to "get", "id" to id))
        val command = directoryChange(id, revision, live, key, value)
        if (token != pageToken) throw CoreFailure("此页面已关闭。")
        val saved = invokeCore(command)
        if (!availableNote(saved, id, saved.str("rev"))) throw CoreFailure("请刷新目录后核对结果。")
        json()
    }, failed) {
        savedLocally()
        done()
    }
}

/** Never use a title cached in a child. Only show the chain currently visible in this vault. */
internal fun MainActivity.parentTrail(
    label: TextView, parentId: String, path: String?, expectedRevision: String? = null
) {
    if (parentId.isEmpty()) return
    request(json("op" to "ancestors", "id" to parentId, "path" to path), {}) { response ->
        val chain = response.optJSONArray("items").objects()
        val parent = chain.lastOrNull() ?: return@request
        if (parent.str("id") != parentId || parent.str("rev").isEmpty() ||
            (expectedRevision != null && expectedRevision != parent.str("rev"))) return@request
        val names = chain.takeLast(4).joinToString("  ›  ") {
            it.str("title").ifBlank { it.str("date").ifBlank { "无标题笔记" } }.take(96)
        }
        label.text = if (chain.size > 4) "…  ›  $names" else names
        label.ellipsize = TextUtils.TruncateAt.START
        label.gravity = Gravity.CENTER_VERTICAL
        label.contentDescription = "返回上级笔记，$names"
        label.setTextColor(Pine)
        label.setOnClickListener { openNote(parentId, false) }
    }
}
