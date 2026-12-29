package app.suileaf

import android.app.AlertDialog
import android.view.View
import android.widget.CheckBox
import android.widget.EditText
import android.widget.ScrollView
import org.json.JSONObject

internal fun MainActivity.showConflicts() {
    request(json("op" to "conflicts")) { result ->
        val records = result.optJSONArray("items").objects()
        if (records.isEmpty()) {
            toast("没有待处理的冲突")
            request(json("op" to "status")) { statusObserver?.invoke(it) }
            return@request
        }
        val labels = records.map {
            val kind = when (it.str("kind")) {
                "note" -> "笔记"
                "row" -> "记录"
                "table" -> "表格"
                "asset" -> "附件"
                else -> "其他"
            }
            val count = it.optJSONArray("choices")?.length() ?: 0
            "$kind · ${it.str("id").takeLast(8)}　$count 个版本"
        }
        showDialog(AlertDialog.Builder(this).setTitle("核对同步冲突")
            .setItems(labels.toTypedArray()) { _, index -> showChoices(records[index]) }
            .setNegativeButton("稍后处理", null))
    }
}

private fun MainActivity.showChoices(record: JSONObject) {
    val choices = record.optJSONArray("choices").objects()
    val labels = choices.mapIndexed { index, candidate ->
        val state = when {
            candidate.optBoolean("deleted") -> "已删除"
            candidate.optBoolean("locked") -> "已加锁"
            else -> "预览"
        }
        "版本 ${index + 1} · ${candidate.str("rev").takeLast(8)}　$state"
    }
    showDialog(AlertDialog.Builder(this).setTitle("选择待核对的版本")
        .setItems(labels.toTypedArray()) { _, index ->
            previewChoice(record, choices[index], choices)
        }.setNegativeButton("返回列表") { _, _ -> showConflicts() })
}

private fun MainActivity.previewChoice(
    record: JSONObject, choice: JSONObject, choices: List<JSONObject>
) {
    if (choices.any { it.str("rev").isBlank() } ||
        choices.map { it.str("rev") }.distinct().size != choices.size) {
        toast("候选版本标识异常，请刷新重试")
        return
    }
    val id = record.str("id")
    val rev = choice.str("rev")
    val deleted = choice.optBoolean("deleted")
    val locked = record.optBoolean("locked") || choices.any { it.optBoolean("locked") }
    val panel = column(20)
    val credentials = column()
    val finalPassword = field("单篇密码", secret = true)
    val repeatPassword = field("再次输入最终密码", secret = true)
    val different = CheckBox(this).apply {
        text = "各版本使用不同密码"
        setTextColor(Pine)
    }
    val old = linkedMapOf<String, EditText>()
    if (locked) {
        val separate = column()
        separate.add(text("按版本填写原密码。留空的版本使用下方的最终密码。", 14, Faded))
        choices.forEachIndexed { index, branch ->
            if (branch.optBoolean("locked")) {
                val key = branch.str("rev")
                separate.gap()
                separate.add(text("版本 ${index + 1} · ${key.takeLast(8)}", 14, Ink))
                val oldPassword = field("原密码", secret = true)
                separate.add(oldPassword)
                old[key] = oldPassword
            }
        }
        separate.visibility = View.GONE
        repeatPassword.visibility = View.GONE
        different.setOnCheckedChangeListener { _, enabled ->
            separate.visibility = if (enabled) View.VISIBLE else View.GONE
            repeatPassword.visibility = separate.visibility
            finalPassword.hint = if (enabled) "采用后使用的最终密码" else "单篇密码"
            old.values.forEach { it.text.clear() }
            finalPassword.text.clear()
            repeatPassword.text.clear()
        }
        credentials.add(different)
        credentials.add(separate)
        credentials.gap()
        credentials.add(finalPassword)
        credentials.gap()
        credentials.add(repeatPassword)
        panel.add(credentials)
    }
    val detail = text("", 15, Ink)
    panel.add(detail)
    val dialog = showDialog(AlertDialog.Builder(this)
        .setTitle("核对版本 · ${rev.takeLast(8)}")
        .setView(ScrollView(this).apply { addView(panel) })
        .setNegativeButton("查看其他版本") { _, _ -> showChoices(record) }
        .setPositiveButton("预览", null))
    val submit = dialog.getButton(AlertDialog.BUTTON_POSITIVE)
    val active = activeCheck()
    var secrets: ConflictSecrets? = null
    var closed = false
    var previewed = false
    fun clearFields() {
        old.values.forEach { it.text.clear() }
        finalPassword.text.clear()
        repeatPassword.text.clear()
    }
    fun clear() {
        closed = true
        secrets?.close()
        secrets = null
        clearFields()
        detail.text = ""
    }
    val cancel: () -> Unit = { clear(); dialog.dismiss() }
    onClearConflict = cancel
    panel.addOnAttachStateChangeListener(object : View.OnAttachStateChangeListener {
        override fun onViewAttachedToWindow(view: View) = Unit
        override fun onViewDetachedFromWindow(view: View) {
            clear()
            if (onClearConflict === cancel) onClearConflict = null
        }
    })
    fun live() = !closed && active() && dialog.isShowing && onClearConflict === cancel
    fun failed(message: String) {
        if (!live()) return
        secrets?.close()
        secrets = null
        toast(message)
        if (previewed || !locked) dialog.dismiss()
        else {
            credentials.visibility = View.VISIBLE
            detail.text = "请核对每个加锁版本的密码。"
            submit.isEnabled = true
        }
    }
    submit.setOnClickListener {
        if (!live()) return@setOnClickListener
        if (!previewed && locked) {
            val value = finalPassword.text
            if (value.isEmpty()) return@setOnClickListener toast("请填写单篇密码")
            val separate = different.isChecked
            if (separate && !value.contentEquals(repeatPassword.text)) {
                return@setOnClickListener toast("两次最终密码不一致")
            }
            secrets = ConflictSecrets(value, if (separate) old.mapValues { it.value.text } else emptyMap())
            clearFields()
            credentials.visibility = View.GONE
        }
        val resolving = previewed
        val input = if (resolving) {
            // Resolve against the complete conflict token, not just the selected revision.
            json("op" to "resolve", "id" to id, "rev" to record.str("rev"), "chosenRev" to rev)
        } else json("op" to "getRevision", "id" to id, "rev" to rev)
        secrets?.provide { password, passwords ->
            input.put("password", password)
            if (passwords.isNotEmpty()) input.put("passwords", JSONObject(passwords))
        }
        submit.isEnabled = false
        detail.text = if (resolving) "正在保存…" else "正在核对版本…"
        try {
            request(input, ::failed) { item ->
                if (!live()) return@request
                if (resolving) {
                    dialog.dismiss()
                    toast("已在本机采用所选版本")
                    request(json("op" to "status")) { statusObserver?.invoke(it) }
                } else if (item.str("id") != id || item.str("rev") != rev ||
                    item.optBoolean("deleted") != deleted) {
                    dialog.dismiss()
                    toast("版本已变化，请刷新后重试")
                } else {
                    previewed = true
                    val warning = if (deleted) "采用后，此条记录将进入回收站。" else "采用后，当前记录将更新为以下版本。"
                    val protection = if (locked) "采用后将继续保留单篇密码保护。" else ""
                    detail.text = "$warning$protection\n\n${previewText(item)}"
                    submit.text = if (deleted) "采用删除" else "采用此版本"
                    submit.isEnabled = true
                }
            }
        } finally {
            input.remove("password")
            input.remove("passwords")
            if (resolving) {
                secrets?.close()
                secrets = null
            }
        }
    }
    if (!locked) submit.performClick()
}

private fun previewText(item: JSONObject): String {
    if (item.optBoolean("deleted")) return "这台设备收到了一次删除操作。"
    val preview = when (item.str("kind")) {
        "note" -> listOf(item.str("title"), item.str("date"), item.str("body"))
            .filter { it.isNotBlank() }.joinToString("\n\n")
        "asset" -> item.str("name", "附件")
        else -> {
            val hidden = setOf("rev", "kind", "id", "locked", "deleted", "base64")
            item.keys().asSequence().filterNot { it in hidden }
                .joinToString("\n") { key -> "$key　${item.opt(key)}" }
        }
    }
    return if (preview.length > 12000) preview.take(12000) + "\n… 仅展示前段" else preview
}
