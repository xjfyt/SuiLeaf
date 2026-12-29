package app.suileaf

import org.json.JSONObject

/** A missing entry is an implicit folder, not an explicit book with a missing revision. */
internal data class NotebookEntry(val path: String, val id: String, val rev: String, val icon: String) {
    val explicit get() = rev.isNotEmpty() && id.isNotEmpty()

    fun change(glyph: String, vault: String): JSONObject {
        require(vault.isNotBlank() && path.isNotBlank())
        require((rev.isEmpty() && id.isEmpty()) || explicit)
        require(safeNoteIcon(glyph) == glyph)
        return json("op" to "setNotebookIcon", "vaultId" to vault, "path" to path,
            "rev" to rev.ifEmpty { JSONObject.NULL }, "icon" to glyph.ifEmpty { JSONObject.NULL })
    }

    fun acknowledges(saved: JSONObject, glyph: String): Boolean =
        saved.str("kind") == "notebook" && saved.str("path") == path &&
            saved.str("id").isNotBlank() && (!explicit || saved.str("id") == id) &&
            saved.str("rev").isNotBlank() && saved.str("icon") == glyph &&
            !saved.optBoolean("locked") && !saved.optBoolean("conflict") && !saved.optBoolean("deleted")

    companion object {
        fun implicit(path: String) = NotebookEntry(path, "", "", "")
        fun read(row: JSONObject): NotebookEntry? {
            if (row.str("kind") != "notebook" || row.str("path").isBlank() ||
                row.optBoolean("locked") || row.optBoolean("conflict") || row.optBoolean("deleted")
            ) return null
            return NotebookEntry(row.str("path"), row.str("id"), row.str("rev"), safeNoteIcon(row.str("icon")))
                .takeIf { it.explicit }
        }
    }
}

internal fun MainActivity.editNotebookIcon(book: NotebookEntry, done: () -> Unit) {
    val current = activeCheck()
    val vault = vaultId
    pickNoteIcon(book.icon) { glyph ->
        if (glyph == book.icon || !current() || vault.isBlank() || vaultId != vault) return@pickNoteIcon
        if (safeNoteIcon(glyph) != glyph) return@pickNoteIcon toast("系统暂不支持此图标。")
        val command = book.change(glyph, vault)
        worker({
            if (!current()) throw CoreFailure("页面已关闭。")
            val result = invokeCore(command)
            if (!book.acknowledges(result, glyph)) throw CoreFailure("请刷新目录后核对笔记本图标。")
        }) {
            if (vault == vaultId) {
                savedLocally()
                done()
            }
        }
    }
}
