package app.suileaf

import android.app.AlertDialog
import android.graphics.drawable.GradientDrawable
import android.text.TextUtils
import android.view.View
import android.widget.Button
import android.widget.LinearLayout
import android.widget.ScrollView
import org.json.JSONArray
import org.json.JSONObject
import java.time.YearMonth

/** 查询只修改视图副本。保存视图与更新业务行由调用方分别处理。 */
internal fun MainActivity.editTableQuery(
    table: JSONObject,
    initial: JSONObject,
    onApply: (JSONObject) -> Unit
) {
    val columns = table.optJSONArray("columns").objects().associateBy { it.str("id") }
    if (columns.isEmpty()) return toast("请先添加数据列")
    val names = columns.map { (key, spec) -> key to spec.str("name").ifBlank { key } }
    val draft = JSONObject(initial.toString())
    val body = column(14).apply { setBackgroundColor(Paper) }
    // 只用分隔线留出间距，不改变动态输入项的子视图索引。
    fun LinearLayout.spacing(size: Int = 8) {
        dividerDrawable = GradientDrawable().apply {
            setColor(0)
            setSize(dp(size), dp(size))
        }
        showDividers = LinearLayout.SHOW_DIVIDER_MIDDLE
    }
    fun label(title: String) {
        if (body.childCount > 0) body.gap(20)
        body.add(text(title, 16, Ink, true).apply {
            isAccessibilityHeading = true
            setPadding(dp(6), 0, dp(6), 0)
        })
        body.gap(8)
    }
    fun choose(title: String, items: List<Pair<String, String>>, receive: (String) -> Unit) {
        val labels = items.map { it.second }.toTypedArray()
        showDialog(AlertDialog.Builder(this).setTitle(title).setItems(labels) { _, index ->
            receive(items[index].first)
        }.setNegativeButton("取消", null))
    }
    fun choice(title: String, items: List<Pair<String, String>>, key: String, change: (String) -> Unit): Button {
        var current = key
        val control = button(items.firstOrNull { it.first == key }?.second ?: key) {}
        control.apply {
            minHeight = dp(48)
            setPadding(dp(7), dp(6), dp(7), dp(6))
            maxLines = 2
            ellipsize = TextUtils.TruncateAt.END
            contentDescription = "$title，$text"
        }
        control.setOnClickListener {
            choose(title, items) { selected ->
                if (selected == current) return@choose
                current = selected
                control.text = items.first { it.first == selected }.second
                control.contentDescription = "$title，${control.text}"
                change(selected)
            }
        }
        return control
    }
    val modes = listOf("all" to "同时满足全部条件", "any" to "满足任一条件")
    val numberKinds = setOf("number", "money", "formula")
    val comparisons = listOf("gt" to "大于", "gte" to "大于等于", "lt" to "小于", "lte" to "小于等于")
    val checks = listOf("true" to "已勾选", "false" to "未勾选")
    val directions = listOf("expense" to "支出", "income" to "收入")

    fun section(key: String, caption: String, filtering: Boolean): () -> JSONArray {
        val rows = column().apply { spacing(10) }
        val readers = linkedMapOf<View, () -> JSONObject>()
        fun append(item: JSONObject) {
            val box = card().apply {
                setPadding(dp(10), dp(10), dp(10), dp(10))
                spacing()
            }
            rows.add(box)
            val head = row().apply { spacing(6) }
            val fields = column().apply {
                spacing()
                if (!filtering) visibility = View.GONE
            }
            box.add(head)
            box.add(fields)
            var col = item.str("column", names.first().first)
            val condition = json("column" to col)
            var read: () -> Any? = { null }
            fun operands(op: String, seed: Any? = null) {
                condition.put("op", op)
                fields.removeAllViews()
                if (op == "isEmpty" || op == "notEmpty") {
                    fields.visibility = View.GONE
                    read = { null }
                    return
                }
                fields.visibility = View.VISIBLE
                val inputs = mutableListOf<() -> Any>()
                fun operand(value: String, hint: String) {
                    val kind = columns[col]?.str("kind")
                    if (kind == "checkbox" || (col == "direction" && table.str("id") == "ledger" && op != "contains")) {
                        val options = if (kind == "checkbox") checks else directions
                        var selected = value.ifEmpty { options.first().first }
                        fields.add(choice("选择值", options, selected) { selected = it })
                        inputs.add { if (kind == "checkbox") selected.toBoolean() else selected }
                    } else {
                        val suffix = when (kind) {
                            "date" -> "  YYYY-MM-DD"
                            "month" -> "  YYYY-MM"
                            else -> ""
                        }
                        val input = field(hint + suffix, value)
                        fields.add(input)
                        inputs.add { input.text.toString() }
                    }
                }
                val values = seed as? JSONArray
                when (op) {
                    "between" -> {
                        operand(values?.optString(0).orEmpty(), "从")
                        operand(values?.optString(1).orEmpty(), "到")
                    }
                    "in" -> {
                        repeat(maxOf(1, values?.length() ?: 0)) { operand(values?.optString(it).orEmpty(), "任选值") }
                        val extras = row().apply { spacing(6) }
                        extras.add(button("＋ 任选值") { operand("", "任选值") }, 1f)
                        extras.add(button("移除末项") {
                            if (inputs.size > 1) {
                                inputs.removeAt(inputs.lastIndex)
                                fields.removeViewAt(fields.childCount - 1)
                            }
                        }, 1f)
                        fields.addView(extras, 0)
                    }
                    else -> operand(seed?.toString().orEmpty(), "条件值")
                }
                read = {
                    val data = inputs.map { it() }
                    require(data.none { it.toString().isBlank() }) { "请补全筛选条件，查空值可选择「为空」" }
                    if (op == "between" || op == "in") JSONArray(data) else data.first()
                }
            }
            fun render(reset: Boolean) {
                head.removeAllViews()
                condition.put("column", col)
                head.add(choice("选择列", names, col) { col = it; render(true) }, 1f)
                if (filtering) {
                    val kind = columns[col]?.str("kind")
                    val ops = mutableListOf("eq" to "等于", "ne" to "不等于")
                    if (kind in numberKinds || kind == "date" || kind == "month") {
                        ops.addAll(comparisons)
                        ops.add("between" to "介于（含）")
                    } else if (kind != "checkbox") ops.add("contains" to "包含")
                    if (kind != "checkbox") ops.add("in" to "符合任一值")
                    ops.addAll(listOf("isEmpty" to "为空", "notEmpty" to "不为空"))
                    val op = if (reset) "eq" else item.str("op", "eq")
                    head.add(choice("匹配方式", ops, op) { operands(it) }, 1f)
                    operands(op, if (reset) null else item.opt("value"))
                } else {
                    val order = listOf("false" to "升序", "true" to "降序")
                    if (!reset) condition.put("desc", item.optBoolean("desc"))
                    head.add(choice("排序方式", order, condition.str("desc")) { condition.put("desc", it.toBoolean()) }, 1f)
                }
                val name = columns[col]?.str("name").orEmpty()
                head.add(iconButton("close", "移除$name$caption") {
                    readers.remove(box)
                    rows.removeView(box)
                })
            }
            render(false)
            readers[box] = { if (filtering) condition.put("value", read()) else condition }
        }
        label(caption)
        if (filtering) {
            body.add(choice("条件组合", modes, draft.str("match", "all")) { draft.put("match", it) })
            body.gap(8)
        }
        body.add(rows)
        draft.optJSONArray(key).objects().forEach(::append)
        rows.showDividers = LinearLayout.SHOW_DIVIDER_MIDDLE or LinearLayout.SHOW_DIVIDER_END
        body.add(row().apply {
            background = glass(26, accent = true)
            setPadding(dp(4), dp(4), dp(4), dp(4))
            spacing(6)
            add(button("＋ 添加$caption") { append(JSONObject()) }.apply { minHeight = dp(48) }, 1f)
            val date = columns.entries.firstOrNull { it.value.str("kind") == "date" }
            if (filtering && date != null) add(button("本月") {
                val now = YearMonth.now()
                val limits = JSONArray().put(now.atDay(1).toString()).put(now.atEndOfMonth().toString())
                append(json("column" to date.key, "op" to "between", "value" to limits))
            }.apply { minHeight = dp(48) })
        })
        return { JSONArray(readers.values.map { it() }) }
    }
    val filters = section("filters", "筛选条件", true)
    val sort = section("sort", "排序规则", false)
    label("分组")
    val groups = mutableListOf("" to "不分组")
    if (columns["date"]?.str("kind") == "date") groups.addAll(listOf("month" to "按月", "year" to "按年"))
    groups.addAll(names.filter { it.first !in setOf("month", "year") })
    body.add(choice("分组方式", groups, draft.str("groupBy")) { draft.put("groupBy", it.ifEmpty { null }) })
    label("列汇总")
    val summaries = draft.optJSONObject("summaries") ?: JSONObject()
    val common = listOf("" to "沿用列设置", "none" to "不汇总", "count" to "计数", "empty" to "空值数", "filled" to "非空数", "unique" to "去重计数")
    val numeric = listOf("sum" to "合计", "average" to "平均", "max" to "最大", "min" to "最小")
    val summaryPanel = card().apply {
        dividerDrawable = GradientDrawable().apply {
            setColor(Mist)
            setSize(dp(1), dp(1))
        }
        showDividers = LinearLayout.SHOW_DIVIDER_MIDDLE
    }
    body.add(summaryPanel)
    names.forEach { (id, name) ->
        val options = if (columns[id]?.str("kind") in numberKinds) common + numeric else common
        summaryPanel.add(row().apply {
            setPadding(0, dp(5), 0, dp(5))
            add(text(name), 1f)
            gap(8)
            add(choice("${name}汇总方式", options, summaries.str(id)) { summaries.put(id, it.ifEmpty { null }) }, 1f)
        })
    }
    val dialog = showDialog(AlertDialog.Builder(this).setTitle("筛选与统计")
        .setView(ScrollView(this).apply { addView(body) })
        .setNegativeButton("取消", null).setPositiveButton("应用", null)
        .setNeutralButton("清除") { _, _ ->
            listOf("filters", "match", "sort", "groupBy", "summaries").forEach { draft.remove(it) }
            onApply(draft)
        })
    dialog.getButton(AlertDialog.BUTTON_POSITIVE).setOnClickListener {
        try {
            draft.put("filters", filters()).put("sort", sort()).put("summaries", summaries)
        } catch (error: IllegalArgumentException) {
            return@setOnClickListener toast(error.message ?: "请核对筛选条件")
        }
        dialog.dismiss()
        onApply(draft)
    }
}
