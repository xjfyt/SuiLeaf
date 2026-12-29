package app.suileaf

import android.app.AlertDialog
import android.graphics.Typeface
import android.text.InputType
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.widget.LinearLayout
import android.widget.ScrollView
import org.json.JSONArray
import org.json.JSONObject
import java.util.Locale

internal typealias Submit = (JSONObject, (JSONObject) -> Unit) -> Unit

/** 写入失败时保留整个表单。重复点按不能再次提交同一笔。 */
internal fun MainActivity.tableForm(
    title: String,
    form: View,
    remove: JSONObject? = null,
    password: String? = null,
    removed: () -> Unit = {},
    save: (Submit) -> Unit
) {
    val parent = column(16).apply { setBackgroundColor(Paper) }
    parent.add(form)
    val builder = AlertDialog.Builder(this).setTitle(title)
        .setView(ScrollView(this).apply { addView(parent) })
        .setPositiveButton("保存", null).setNegativeButton("取消", null)
    if (!remove?.str("rev").isNullOrEmpty()) builder.setNeutralButton("移入回收站", null)
    val dialog = showDialog(builder)
    val submit: Submit = { input, done ->
        fun busy(enabled: Boolean) {
            dialog.setCancelable(!enabled)
            dialog.setCanceledOnTouchOutside(false)
            listOf(-1, -2, -3).forEach { dialog.getButton(it)?.isEnabled = !enabled }
            fun toggle(view: View) {
                view.isEnabled = !enabled
                if (view is LinearLayout) for (i in 0 until view.childCount) toggle(view.getChildAt(i))
            }
            toggle(form)
        }
        busy(true)
        request(input, { busy(false); toast(it) }) { saved ->
            dialog.dismiss()
            done(saved)
        }
    }
    dialog.setCanceledOnTouchOutside(false)
    dialog.getButton(-3)?.setTextColor(Danger)
    dialog.getButton(-1).setOnClickListener { save(submit) }
    if (remove != null) dialog.getButton(-3)?.setOnClickListener {
        showDialog(AlertDialog.Builder(this).setTitle("将这条记录移入回收站？")
            .setMessage("可以从回收站恢复这条记录。")
            .setNegativeButton("取消", null)
            .setPositiveButton("移入") { _, _ ->
                submit(json("op" to "delete", "id" to remove.str("id"),
                    "rev" to remove.str("rev"), "password" to password)) { removed() }
            })
    }
}

internal fun saveTableObject(kind: String, source: JSONObject, password: String? = null): JSONObject {
    val data = JSONObject(source.toString())
    val id = data.str("id").takeIf { it.isNotBlank() }
    val rev = data.str("rev").takeIf { it.isNotBlank() }
    listOf("id", "kind", "rev", "deleted", "locked", "conflict").forEach { data.remove(it) }
    return json("op" to "save", "kind" to kind, "id" to id, "rev" to rev, "data" to data, "password" to password)
}

internal fun MainActivity.editExpense(date: String, noteId: String? = null, password: String? = null) {
    editLedger(json("date" to date, "noteId" to noteId), password) {
        toast(if (password == null) "已保存到收支表" else "已作为独立加锁记录保存")
    }
}

internal fun MainActivity.editLedger(record: JSONObject, password: String? = null, refresh: () -> Unit) {
    val form = column()
    val amount = field("金额 0.00", record.str("amount")).apply {
        textSize = 24f
        fontFeatureSettings = "tnum"
        setTextColor(Pine)
        setTypeface(typeface, Typeface.BOLD)
        setRawInputType(InputType.TYPE_CLASS_NUMBER or InputType.TYPE_NUMBER_FLAG_DECIMAL)
    }
    val currency = field("币种", record.str("currency").ifBlank { "CNY" }).apply {
        gravity = Gravity.CENTER
        setPadding(dp(5), dp(12), dp(5), dp(12))
        setTypeface(typeface, Typeface.BOLD)
        setTextColor(Pine)
    }
    val date = field("日期 YYYY-MM-DD", record.str("date", today()))
    val category = field("分类", record.str("category"))
    val memo = field("备注（可选）", record.str("memo"))
    val mode = row().apply {
        background = glass(28)
        softShadow(2f)
        setPadding(dp(4), dp(4), dp(4), dp(4))
    }
    var income = record.str("direction") == "income"
    fun choose(asIncome: Boolean) {
        income = asIncome
        mode.removeAllViews()
        mode.add(tableAction("支出", !income) { choose(false) }, 1f)
        mode.gap(6)
        mode.add(tableAction("收入", income) { choose(true) }, 1f)
    }
    choose(income)
    form.add(mode)
    form.gap(16)
    form.add(text("金额与币种", 13, Faded, true))
    form.gap(6)
    form.add(row().apply {
        isBaselineAligned = false
        add(amount, 2f)
        gap(8)
        add(currency, 1f)
        (currency.layoutParams as LinearLayout.LayoutParams).height = ViewGroup.LayoutParams.MATCH_PARENT
    })
    for ((input, icon) in listOf(date to "calendar", category to "tag", memo to "note")) {
        input.setCompoundDrawablesRelative(lineIcon(icon, 18, Faded), null, null, null)
        input.compoundDrawablePadding = dp(9)
        form.gap()
        form.add(input)
    }
    if (password != null) {
        form.gap()
        form.add(text("独立加锁的记录不会出现在普通汇总中。", 13, Faded).apply {
            setCompoundDrawablesRelative(lineIcon("lock", 16, Faded), null, null, null)
            compoundDrawablePadding = dp(8)
        })
    }
    val note = record.str("noteId")
    if (note.isNotEmpty() && record.has("rev")) {
        form.gap(12)
        form.add(button("打开来源笔记") { openNote(note, password != null) }.apply {
            setCompoundDrawablesRelative(lineIcon("link", 18), null, null, null)
            compoundDrawablePadding = dp(6)
        })
    }
    tableForm(if (record.has("rev")) "修改收支" else "记一笔", form, record, password, refresh) { submit ->
        val edited = JSONObject(record.toString())
            .put("tableId", "ledger").put("date", date.text.toString().trim())
            .put("category", category.text.toString().trim()).put("memo", memo.text.toString())
            .put("amount", amount.text.toString().trim())
            .put("currency", currency.text.toString().trim().uppercase(Locale.ROOT))
            .put("direction", if (income) "income" else "expense")
        if (edited.str("amount").contains(',')) return@tableForm toast("请用小数点分隔元和分，去掉千分位逗号")
        if (edited.str("currency").isEmpty()) return@tableForm toast("请填写币种，例如 CNY")
        submit(saveTableObject("row", edited, password)) { refresh() }
    }
}

internal fun MainActivity.editTableRow(table: JSONObject, record: JSONObject, refresh: () -> Unit) {
    val form = column()
    val readers = linkedMapOf<String, () -> Any?>()
    for (column in table.optJSONArray("columns").objects()) {
        val key = column.str("id")
        val kind = column.str("kind")
        if (kind == "formula" || column.str("formula").isNotEmpty()) continue
        val title = column.str("name", key)
        if (form.childCount > 0) form.gap(14)
        if (kind == "checkbox") {
            val labels = arrayOf("未填", "已勾选", "未勾选")
            var state = when { record.isNull(key) -> 0; record.optBoolean(key) -> 1; else -> 2 }
            val choice = button(labels[state]) {}
            choice.setOnClickListener {
                showDialog(AlertDialog.Builder(this).setTitle(title).setItems(labels) { _, index ->
                    state = index
                    choice.text = labels[index]
                })
            }
            form.add(row().apply {
                add(text(title, 14, Ink, true), 1f)
                gap(6)
                add(choice)
            })
            readers[key] = { if (state == 0) null else state == 1 }
            continue
        }
        val hint = when (kind) {
            "date" -> "YYYY-MM-DD"
            "month" -> "YYYY-MM"
            "multiSelect" -> "用逗号分隔"
            else -> title
        }
        val original = record.opt(key)
        val initial = when (original) {
            is JSONArray -> (0 until original.length()).joinToString("，") { original.optString(it) }
            else -> record.str(key)
        }
        val field = field(hint, initial)
        if (kind == "money" || kind == "number") field.fontFeatureSettings = "tnum"
        form.add(text(title, 14, Ink, true))
        form.gap(5)
        form.add(field)
        readers[key] = {
            val value = field.text.toString()
            when {
                value == initial -> original
                value.isBlank() -> null
                kind == "multiSelect" -> JSONArray(value.split(',', '，').map { it.trim() }.filter { it.isNotEmpty() })
                kind in setOf("date", "month", "number", "money") -> value.trim()
                else -> value
            }
        }
    }
    tableForm(if (record.has("rev")) "修改记录" else "新增记录", form, record, removed = refresh) { submit ->
        val edited = JSONObject(record.toString()).put("tableId", table.str("id"))
        readers.forEach { (key, read) -> edited.put(key, read()) }
        submit(saveTableObject("row", edited)) { refresh() }
    }
}

internal fun MainActivity.newTable(insert: (String) -> Unit) {
    val form = column()
    val name = field("表格名称").apply {
        setCompoundDrawablesRelative(lineIcon("table", 18), null, null, null)
        compoundDrawablePadding = dp(8)
    }
    form.add(name)
    form.gap(16)
    form.add(text("数据列", 16, Ink, true).apply { isAccessibilityHeading = true })
    form.gap(5)
    form.add(text("选择列类型，公式可写成 [数量] * [单价]。", 13, Faded))
    val specs = linkedMapOf<LinearLayout, () -> JSONObject>()
    val rows = column()
    form.add(rows)
    val options = listOf(
        "text" to "文本", "month" to "年月", "date" to "日期", "money" to "金额",
        "number" to "数字", "formula" to "公式", "checkbox" to "勾选",
        "select" to "单选", "multiSelect" to "多选", "attachment" to "附件引用"
    )
    fun append(default: String = "", initial: String = "text") {
        val block = column()
        val nameInput = field("列名", default)
        val formula = field("例如 [数量] * [单价]")
        var kind = initial
        val type = button(options.first { it.first == kind }.second) {}
        type.setOnClickListener {
            showDialog(AlertDialog.Builder(this).setTitle("列类型")
                .setItems(options.map { it.second }.toTypedArray()) { _, which ->
                    kind = options[which].first
                    type.text = options[which].second
                    formula.visibility = if (kind == "formula") View.VISIBLE else View.GONE
                })
        }
        formula.visibility = View.GONE
        block.gap()
        block.add(row().apply {
            add(nameInput, 1f)
            gap(6)
            add(type)
            gap(6)
            add(iconButton("close", "移除本列") {
                rows.removeView(block)
                specs.remove(block)
            })
        })
        block.add(formula)
        (formula.layoutParams as LinearLayout.LayoutParams).topMargin = dp(6)
        rows.add(block)
        specs[block] = {
            val spec = json("name" to nameInput.text.toString().trim(), "kind" to kind)
            if (kind == "formula") spec.put("formula", formula.text.toString().trim())
            if (kind in setOf("money", "number", "formula")) spec.put("summary", "sum")
            spec
        }
    }
    append("项目")
    append("金额", "money")
    form.gap(14)
    form.add(button("新增列") { append() }.apply {
        setCompoundDrawablesRelative(lineIcon("plus", 18), null, null, null)
        compoundDrawablePadding = dp(6)
    })
    tableForm("新建表格", form) { submit ->
        val title = name.text.toString().trim()
        val columns = specs.values.map { it() }
        val names = columns.map { it.str("name") }
        if (title.isEmpty() || columns.isEmpty() || names.any { it.isBlank() } || names.distinct().size != names.size) {
            return@tableForm toast("请填写表名和互不重复的列名")
        }
        if (columns.any { it.str("kind") == "formula" && it.str("formula").isBlank() }) {
            return@tableForm toast("请补全公式")
        }
        var hasDate = false
        columns.forEachIndexed { i, spec ->
            val date = spec.str("kind") == "date" && !hasDate
            if (date) hasDate = true
            spec.put("id", if (date) "date" else "c${i + 1}")
        }
        val table = json("title" to title, "columns" to JSONArray(columns), "views" to JSONArray())
        submit(saveTableObject("table", table)) { deliverTable(it, insert) }
    }
}
