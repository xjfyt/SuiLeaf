package app.suileaf

import org.json.JSONArray
import org.json.JSONObject

/** The title is a local label only. Writes always use the IDs and revision shown in the tree. */
internal class TreeItem(
    val kind: String, val id: String, val rev: String, val path: String, val label: String
) {
    val explicit get() = id.isNotBlank() && rev.isNotBlank()
    val book get() = kind == "notebook"
    val valid get() = if (book) path.isNotBlank() && (explicit || id.isEmpty() && rev.isEmpty())
        else kind == "note" && explicit

    private fun reference() = json("kind" to kind, "id" to id, "rev" to rev, "path" to path)

    /** A null destination denotes the root for inside and no destination for a reset. */
    fun move(vault: String, treeToken: String, position: String, target: TreeItem?): JSONObject {
        require(valid && explicit && vault.isNotBlank() && treeToken.isNotBlank())
        require(target == null || target.valid && id != target.id)
        when (position) {
            "before", "after" -> require(target?.kind == kind)
            "inside" -> require(!book || target == null || target.book && !withinPath(target.path, path))
            "reset" -> require(target == null)
            else -> error("Unknown placement")
        }
        val destination = if (position == "reset") null else target?.reference() ?: json("kind" to "root")
        return json("op" to "moveTree", "vaultId" to vault, "treeToken" to treeToken,
            "source" to reference(), "target" to destination, "position" to position)
    }

    fun trash(vault: String, token: String? = null): JSONObject {
        require(valid && vault.isNotBlank() && (token == null || token.isNotBlank()))
        return reference().put("vaultId", vault).put("op", if (token == null) "trashPlan" else "trashTree")
            .apply { if (token != null) put("token", token) }
    }

    fun movedPath(position: String, target: TreeItem?): String {
        if (!book || position == "reset") return path
        val parent = if (position == "inside") target?.path else target?.path?.substringBeforeLast('/', "")
        return listOfNotNull(parent?.takeIf { it.isNotEmpty() }, path.substringAfterLast('/')).joinToString("/")
    }
}

internal fun JSONObject.directorySkips(): String {
    val locked = optInt("skippedLocked")
    val conflicts = optInt("skippedConflicts")
    return if (locked == 0 && conflicts == 0) "" else "全库跳过 ${locked} 个加锁项、${conflicts} 个冲突项。"
}

internal class TrashPreview private constructor(
    val token: String, val ids: Set<String>, val message: String
) {
    companion object {
        fun read(source: TreeItem, report: JSONObject): TrashPreview? {
            val token = report.str("token")
            val notes = report.optInt("notes", -1)
            val books = report.optInt("notebooks", -1)
            val tables = report.optInt("tables", -1)
            val rows = report.optJSONArray("ids") ?: return null
            if (token.isBlank() || minOf(notes, books, tables) < 0 ||
                notes + books + tables != rows.length() || rows.length() == 0) return null
            val ids = List(rows.length()) { rows.opt(it) as? String ?: return null }.toSet()
            if (ids.size != rows.length() || ids.any { it.isBlank() } || source.explicit && source.id !in ids) return null
            val summary = listOfNotNull(
                if (books > 0) "${books} 个笔记本" else null,
                if (notes > 0) "${notes} 篇笔记" else null,
                if (tables > 0) "${tables} 张表格" else null
            ).joinToString("、")
            val message = "「${source.label.take(80)}」及其下级内容共 ${summary}。\n" +
                report.directorySkips() + "可从回收站恢复。"
            return TrashPreview(token, ids, message)
        }
    }

    fun undo(report: JSONObject): JSONArray? {
        val undo = report.optJSONArray("undo") ?: return null
        if (report.str("token") != token || undo.length() != ids.size) return null
        val restored = undo.objects().filter { it.str("rev").isNotBlank() }.map { it.str("id") }.toSet()
        return undo.takeIf { restored == ids }
    }
}
