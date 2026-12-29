package app.suileaf

import org.json.JSONObject

/** A draft's destination is supplied by the user action, never by note content. */
internal sealed interface DraftPlacement {
    data object Diary : DraftPlacement
    class TemplatedDiary(val vault: String, val date: String, val id: String, val rev: String) : DraftPlacement {
        init { require(listOf(vault, date, id, rev).all { it.isNotBlank() }) }
    }
    class Child(val parentId: String, val revision: String) : DraftPlacement {
        init { require(parentId.isNotBlank() && revision.isNotBlank()) }
    }
}

internal val DraftPlacement?.isDiary: Boolean
    get() = this == DraftPlacement.Diary || this is DraftPlacement.TemplatedDiary

private val recordFields = listOf("id", "rev", "locked", "deleted", "conflict", "kind", "updatedAt")
internal fun noteData(note: JSONObject): JSONObject =
    JSONObject(note.toString()).apply { recordFields.forEach { remove(it) } }

/** Receipts must update already-queued snapshots as well as the next UI snapshot. */
internal class DocumentWrites(note: JSONObject, private val placement: DraftPlacement?) {
    val cursor = EditorRevision(note.str("id").ifBlank { null }, note.str("rev").ifBlank { null })
    private var receipt = json()
    private var copied = false

    init {
        require((cursor.id == null) == (cursor.rev == null))
        require(placement == null || cursor.id == null)
    }

    fun markCopied() { copied = true }

    fun persist(
        at: Long, data: JSONObject, password: String?, save: (JSONObject) -> JSONObject
    ): JSONObject {
        if (at <= cursor.saved || copied) return receipt
        val request = json("op" to "save", "kind" to "note", "id" to cursor.id,
            "rev" to cursor.rev, "data" to data, "password" to password)
        if (cursor.id == null) {
            when (placement) {
                is DraftPlacement.Child -> {
                    data.remove("path")
                    data.put("parentId", placement.parentId)
                    request.put("parentRev", placement.revision)
                }
                DraftPlacement.Diary, is DraftPlacement.TemplatedDiary -> {
                    require(data.str("date").isNotEmpty())
                    data.remove("path")
                    data.remove("parentId")
                    request.put("diaryTree", true)
                    if (placement is DraftPlacement.TemplatedDiary) {
                        require(password == null && data.str("date") == placement.date)
                        request.put("vaultId", placement.vault)
                            .put("templateId", placement.id).put("templateRev", placement.rev)
                    }
                }
                null -> require(data.str("parentId").isEmpty())
            }
        } else if (cursor.saved > 0) {
            adoptPlacement(data, receipt)
        }
        val result = save(request)
        cursor.accept(at, result.getString("id"), result.getString("rev"))
        receipt = json("id" to cursor.id, "rev" to cursor.rev,
            "locked" to result.optBoolean("locked", true)).apply { adoptPlacement(this, result) }
        return receipt
    }
}

internal fun adoptPlacement(data: JSONObject, saved: JSONObject) {
    for (key in listOf("path", "parentId", "createdAt")) {
        if (saved.isNull(key)) data.remove(key) else data.put(key, saved.getString(key))
    }
}

/** An independent recovery copy cannot implicitly attach itself to a stale parent. */
internal fun detachedCopy(data: JSONObject, prefix: String): JSONObject = data.apply {
    remove("parentId")
    put("title", prefix + str("title"))
}

internal fun availableNote(note: JSONObject, id: String, rev: String): Boolean =
    id.isNotBlank() && rev.isNotBlank() && note.str("id") == id && note.str("rev") == rev &&
        note.str("kind") == "note" && !note.optBoolean("locked") && !note.optBoolean("conflict") &&
        !note.optBoolean("deleted")

/** Read the exact live record. Sidebar projections have no body and may have a projected path. */
internal fun directoryChange(
    id: String, revision: String, live: JSONObject, key: String, value: Any
): JSONObject {
    require((key == "favorite" && value is Boolean) || (key in setOf("title", "icon") && value is String))
    if (!availableNote(live, id, revision)) throw CoreFailure("笔记已变更，请重新打开目录。")
    return json("op" to "save", "kind" to "note", "id" to id, "rev" to revision,
        "data" to noteData(live).put(key, value))
}
