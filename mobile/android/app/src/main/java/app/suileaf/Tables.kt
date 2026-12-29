package app.suileaf

import android.app.AlertDialog
import android.content.res.ColorStateList
import android.graphics.drawable.RippleDrawable
import android.text.TextUtils
import android.view.Gravity
import android.widget.HorizontalScrollView
import android.widget.LinearLayout
import android.widget.ScrollView
import org.json.JSONArray
import org.json.JSONObject
import java.time.YearMonth
import java.util.UUID

internal fun MainActivity.renderTables(tableId: String = LEDGER) {
    val root = column()
    val body = column(18)
    val title = button("正在打开…") {
        pickTable("切换表格", false) { goTables(it) }
    }.apply {
        textSize = 17f
        isAccessibilityHeading = true
        maxLines = 1
        ellipsize = TextUtils.TruncateAt.END
        gravity = Gravity.CENTER
        setCompoundDrawablesRelative(lineIcon("table", 18), null, lineIcon("chevron", 16), null)
        compoundDrawablePadding = dp(6)
    }
    root.add(row().apply {
        setPadding(dp(16), dp(12), dp(16), dp(4))
        add(iconButton("back", "返回写作") { back() })
        gap(10)
        add(title, 1f)
        gap(10)
        add(iconButton("plus", "新建表格") { newTable { goTables(it) } })
    })
    root.add(ScrollView(this).apply { addView(body) }, 1f)
    replaceContent(root)
    request(json("op" to "tables"), { error ->
        title.text = "切换表格"
        body.add(text(error, 15, Danger))
        body.add(button("重试") { goTables(tableId) })
    }) { response ->
        val table = response.availableTables().singleOrNull { it.str("id") == tableId }
        if (table == null) {
            title.text = "切换表格"
            body.add(text("这张表不存在、已加锁或有待解决的冲突。"))
            return@request
        }
        title.text = table.tableTitle()
        title.contentDescription = "${table.tableTitle()}，切换表格"
        val initial = if (tableId == LEDGER) {
            json("sort" to JSONArray().put(json("column" to "date", "desc" to true)))
        } else json()
        showRecords(body, table, initial)
    }
}

private fun MainActivity.tableRipple(radius: Int) =
    RippleDrawable(ColorStateList.valueOf(tint(Pine, 26)), null, surface(White, radius))

/** 组合工具栏只绘制一次玻璃背景，次级操作使用透明水波纹。 */
internal fun MainActivity.tableAction(label: String, active: Boolean = false, click: () -> Unit) =
    button(label, active, click).apply {
        setPadding(dp(6), dp(6), dp(6), dp(6))
        isSelected = active
        if (!active) {
            elevation = 0f
            background = tableRipple(24)
        }
    }

private fun MainActivity.tableMenu(id: String, view: JSONObject, views: () -> Unit) {
    showDialog(AlertDialog.Builder(this).setTitle("表格操作")
        .setItems(arrayOf("切换或保存视图", "导入 CSV", "导出 CSV", "回收站")) { _, choice ->
            when (choice) {
                0 -> views()
                1 -> importTable()
                2 -> exportTable(id, view)
                3 -> showDeletedRows()
            }
        }.setNegativeButton("取消", null))
}

private fun MainActivity.showRecords(output: LinearLayout, table: JSONObject, view: JSONObject) {
    val id = table.str("id")
    val ledger = id == LEDGER
    output.removeAllViews()
    val content = column()
    output.add(content)
    fun applyQuery(next: JSONObject) = showRecords(output, table, next)
    fun refresh() = applyQuery(view)
    fun newEntry() {
        if (ledger) editLedger(json("date" to today()), refresh = ::refresh)
        else editTableRow(table, json(), ::refresh)
    }
    val filters = view.optJSONArray("filters")
    val filterCount = filters?.length() ?: 0
    content.add(row().apply {
        background = glass(28)
        softShadow(2f)
        setPadding(dp(5), dp(5), dp(5), dp(5))
        add(tableAction(if (ledger) "记一笔" else "新增记录", true, ::newEntry), 1.1f)
        val label = if (filterCount > 0) "筛选 · $filterCount" else "筛选与统计"
        add(tableAction(label) { editTableQuery(table, view, ::applyQuery) }, 1.4f)
        add(iconButton("more", "更多操作，视图、导入、导出和回收站") {
            tableMenu(id, view) { chooseView(table, view, ::applyQuery) }
        })
    })
    content.gap(16)
    if (ledger) {
        val periods = row().apply {
            background = surface(Mist, 28)
            setPadding(dp(4), dp(4), dp(4), dp(4))
        }
        val month = YearMonth.now()
        val keys = listOf("全部" to null, "本月" to month, "上月" to month.minusMonths(1))
        keys.forEach { (label, period) ->
            val date = period?.let {
                json("column" to "date", "op" to "between", "value" to JSONArray()
                    .put(it.atDay(1).toString()).put(it.atEndOfMonth().toString()))
            }
            val active = if (period == null) filterCount == 0 else {
                val first = filters?.optJSONObject(0)
                filterCount == 1 && first != null && first.str("column") == "date" && first.str("op") == "between" &&
                    first.optJSONArray("value")?.toString() == date?.optJSONArray("value")?.toString()
            }
            periods.add(tableAction(label, active) {
                val sorted = json("column" to "date", "desc" to true)
                val preset = json("name" to label, "sort" to JSONArray().put(sorted))
                if (date != null) preset.put("filters", JSONArray().put(date))
                applyQuery(preset)
            }, 1f)
        }
        content.add(periods)
        content.gap()
    }
    val progress = text("正在核对明细…", 14, Faded)
    content.add(progress)
    request(json("op" to "query", "tableId" to id, "view" to view), { error ->
        progress.text = error
        progress.setTextColor(Danger)
        content.add(button("清除筛选") { applyQuery(json()) })
    }) { result ->
        // 同一页可以快速切换多组条件。仅在对应容器仍可见时展示查询结果。
        if (content.parent !== output) return@request
        content.removeView(progress)
        val visible = result.optInt("visible")
        val total = result.optInt("total")
        val label = view.str("name").ifBlank { if (ledger) "收支总览" else "当前视图" }
        val headline = card()
        headline.add(row().apply {
            add(text(label, 16, Ink, true).apply {
                isAccessibilityHeading = true
                setCompoundDrawablesRelative(lineIcon(if (ledger) "receipt" else "table", 19), null, null, null)
                compoundDrawablePadding = dp(7)
            }, 1f)
            add(text("$visible / $total ${if (ledger) "笔" else "行"}", 13, Faded))
        })
        val ops = result.optJSONObject("summaryOps")
        val opTitles = mapOf("sum" to "合计", "max" to "最高", "min" to "最低", "average" to "平均",
            "count" to "计数", "empty" to "空白", "filled" to "已填", "unique" to "去重计数")
        val names = table.optJSONArray("columns").objects().associate { it.str("id") to it.str("name") }
        fun formatted(obj: JSONObject, all: Boolean = false, compact: Boolean = true): String {
            val summary = obj.optJSONObject(if (all) "totals" else "summaries") ?: JSONObject()
            val values = summary.keys().asSequence()
                .filterNot { ledger && it == "amount" && view.optJSONObject("summaries")?.has(it) != true }
                .map { "${names[it] ?: it} ${opTitles[ops?.str(it).orEmpty()].orEmpty()}  ${displayCell(summary.opt(it))}" }
            val amounts = obj.optJSONObject(if (all) "ledgerTotals" else "ledger") ?: JSONObject()
            val entries = amounts.keys().asSequence().mapNotNull { currency ->
                val group = amounts.optJSONObject(currency) ?: return@mapNotNull null
                "$currency  收入 ${group.str("income")}   支出 ${group.str("expense")}   结余 ${group.str("balance")}"
            }
            return (if (compact) entries + values else values).joinToString("\n")
        }
        val amounts = result.optJSONObject("ledger")
        if (amounts != null) amounts.keys().forEach { code ->
            val totalForCurrency = amounts.optJSONObject(code) ?: return@forEach
            headline.gap(16)
            headline.add(text("结余  ·  $code", 13, Faded))
            headline.add(text(totalForCurrency.str("balance"), 28, Pine, true).apply { fontFeatureSettings = "tnum" })
            headline.gap(12)
            val pair = row()
            for ((key, name) in listOf("income" to "收入", "expense" to "支出")) {
                val value = column()
                value.add(text(name, 13, Faded))
                value.gap(3)
                value.add(text(totalForCurrency.str(key), 17, Ink, true).apply { fontFeatureSettings = "tnum" })
                pair.add(value, 1f)
                if (key == "income") pair.gap()
            }
            headline.add(pair)
        }
        formatted(result, compact = false).takeIf { it.isNotEmpty() }?.let {
            headline.gap(5)
            headline.add(text(it, 16, Ink, true))
        }
        if (total != visible) formatted(result, true).takeIf { it.isNotEmpty() }?.let {
            headline.gap(12)
            headline.add(text("全表\n$it", 13, Faded))
        }
        if (result.optBoolean("excludedLocked")) {
            headline.gap(12)
            headline.add(text("已排除锁定记录", 13, Faded).apply {
                setCompoundDrawablesRelative(lineIcon("lock", 16, Faded), null, null, null)
                compoundDrawablePadding = dp(5)
            })
            if (ledger) {
                headline.gap(6)
                headline.add(button("查看单独加锁的记录") { lockedLedger(::refresh) })
            }
        }
        val conflicts = result.optInt("excludedConflicts")
        if (conflicts > 0) headline.add(text("已排除 $conflicts 条待核对的冲突，请前往设置处理。", 14, Danger))
        val errors = result.optJSONArray("errors")
        if (errors != null && errors.length() > 0) {
            val first = errors.optJSONObject(0)
            val cause = first?.str("message").orEmpty()
            val field = names[first?.str("column").orEmpty()].orEmpty()
            headline.add(text("${errors.length()} 项计算异常，已跳过错误值。$field $cause", 14, Danger))
        }
        content.add(headline)
        content.gap(18)
        val rows = result.optJSONArray("rows") ?: JSONArray()
        val groups = result.optJSONArray("groups")
        fun edit(item: JSONObject) {
            request(json("op" to "get", "id" to item.str("id"))) { raw ->
                if (raw.str("tableId") != id || raw.str("rev") != item.str("rev")) {
                    toast("这条记录已变更，请核对新版本")
                    refresh()
                } else if (ledger) editLedger(raw, refresh = ::refresh)
                else editTableRow(table, raw, ::refresh)
            }
        }
        val cols = table.optJSONArray("columns").objects()
        val selected = view.optJSONArray("columns")
        val order = if (selected == null || selected.length() == 0) cols else {
            val lookup = cols.associateBy { it.str("id") }
            (0 until selected.length()).mapNotNull { lookup[selected.optString(it)] }
        }
        if (rows.length() == 0) {
            content.add(text(if (total == 0) "还没有记录" else "没有符合这些条件的记录", 15, Faded).apply {
                gravity = Gravity.CENTER
                setPadding(0, dp(18), 0, dp(14))
            })
            if (total == 0) content.add(button(if (ledger) "记下第一笔" else "新增记录", action = ::newEntry))
            else content.add(button("清除筛选") { applyQuery(json()) })
        } else if (view.str("groupBy").isNotBlank() && groups != null) {
            paginate(content, groups, 12) { holder, index ->
                val group = groups.optJSONObject(index) ?: return@paginate
                val details = column()
                val heading = group.str("key").ifBlank { "空白" }
                holder.add(button("$heading  ·  ${group.optInt("count")} 行") {
                    if (details.childCount != 0) details.removeAllViews()
                    else grid(details, group.optJSONArray("rows") ?: JSONArray(), order, ::edit)
                })
                holder.gap(6)
                holder.add(text(formatted(group), 14, Faded))
                holder.gap(8)
                holder.add(details)
                holder.gap()
            }
        } else if (ledger && (selected == null || selected.length() == 0)) {
            val container = column()
            val toggle = button("查看宽表") {}
            var wide = false
            fun drawLedger() {
                container.removeAllViews()
                toggle.text = if (wide) "列表" else "宽表"
                toggle.setCompoundDrawablesRelative(lineIcon(if (wide) "receipt" else "table", 17), null, null, null)
                toggle.compoundDrawablePadding = dp(5)
                if (wide) grid(container, rows, order, ::edit)
                else paginate(container, rows, 20) { holder, index ->
                    val entry = rows.optJSONObject(index) ?: return@paginate
                    holder.add(ledgerCard(entry) { edit(entry) })
                    holder.gap(8)
                }
            }
            toggle.setOnClickListener { wide = !wide; drawLedger() }
            content.add(row().apply {
                add(text("收支明细", 19, Ink, true).apply { isAccessibilityHeading = true }, 1f)
                add(toggle)
            })
            content.gap(8)
            content.add(container)
            drawLedger()
        } else grid(content, rows, order, ::edit)
    }
}

private fun MainActivity.ledgerCard(entry: JSONObject, edit: () -> Unit): LinearLayout {
    val income = entry.str("direction") == "income"
    val caption = entry.str("category").ifBlank { "未分类" }
    val value = "${if (income) "＋" else "−"}${entry.str("amount", "—")} ${entry.str("currency")}"
    val secondary = listOf(entry.str("date"), entry.str("memo")).filter { it.isNotBlank() }
    val badge = text(if (income) "收" else "支", 14, if (income) Pine else Ink, true).apply {
        gravity = Gravity.CENTER
        contentDescription = if (income) "收入" else "支出"
        background = if (income) surface(Mist, 22) else surface(Paper, 22, Border)
    }
    val detail = column()
    detail.add(text(caption, 16, Ink, true).apply {
        maxLines = 1
        ellipsize = TextUtils.TruncateAt.END
        if (entry.str("noteId").isNotBlank()) {
            setCompoundDrawablesRelative(null, null, lineIcon("link", 15, Faded), null)
            compoundDrawablePadding = dp(4)
        }
    })
    detail.gap(2)
    detail.add(text(secondary.joinToString("  ·  "), 13, Faded).apply {
        maxLines = 2
        ellipsize = TextUtils.TruncateAt.END
    })
    val amount = text(value, 16, if (income) Pine else Ink, true).apply {
        gravity = Gravity.END
        fontFeatureSettings = "tnum"
        maxWidth = dp(148)
    }
    return card().apply {
        setPadding(dp(12), dp(12), dp(12), dp(12))
        add(row().apply {
            addView(badge, dp(36), dp(36))
            gap(10)
            add(detail, 1f)
            gap(6)
            add(amount)
        })
        foreground = tableRipple(22)
        setOnClickListener { edit() }
    }
}

private fun displayCell(value: Any?): String = when (value) {
    null, JSONObject.NULL -> "—"
    is JSONObject -> value.keys().asSequence().joinToString("  ") { "$it ${value.str(it)}" }
    is JSONArray -> (0 until value.length()).joinToString("、") { value.optString(it) }
    is Boolean -> if (value) "是" else "否"
    else -> value.toString()
}

private fun MainActivity.paginate(
    parent: LinearLayout, items: JSONArray, count: Int,
    render: (LinearLayout, Int) -> Unit
) {
    val holder = column()
    val pager = row()
    parent.add(pager)
    parent.add(holder)
    fun draw(start: Int) {
        val end = minOf(items.length(), start + count)
        holder.removeAllViews()
        pager.removeAllViews()
        if (items.length() > count) {
            pager.setPadding(0, 0, 0, dp(10))
            pager.add(button("上一页") { draw(start - count) }.apply { isEnabled = start > 0 })
            pager.add(text("${start + 1}–$end", 14, Faded).apply { gravity = Gravity.CENTER }, 1f)
            pager.add(button("下一页") { draw(end) }.apply { isEnabled = end < items.length() })
        }
        for (i in start until end) render(holder, i)
    }
    draw(0)
}

private fun MainActivity.grid(
    parent: LinearLayout, rows: JSONArray, columns: List<JSONObject>, onEdit: (JSONObject) -> Unit
) {
    val fixed = column()
    val rest = column()
    val firstColumn = mix(White, Pine, if (darkMode) 10 else 6)
    val stripe = mix(White, Pine, if (darkMode) 4 else 2)
    val view = row().apply {
        background = surface(Border, 16)
        clipToOutline = true
        setPadding(1, 1, 0, 0)
    }
    // 把首列和其余列的行高保持一致，横向浏览宽表时首列仍可见。
    fun paint(target: LinearLayout, columnsOnPage: List<JSONObject>, item: JSONObject?, index: Int) {
        val line = row()
        val fill = when {
            item == null -> Mist
            target === fixed && columns.size > 1 -> firstColumn
            index % 2 == 0 -> White
            else -> stripe
        }
        if (item != null) line.setOnClickListener { onEdit(item) }
        for (col in columnsOnPage) {
            val key = col.str("id")
            val heading = col.str("name", key)
            val raw = item?.opt(key)
            val value = when {
                item == null -> heading
                key == "direction" && raw == "income" -> "收入"
                key == "direction" && raw == "expense" -> "支出"
                key == "noteId" && item.str(key).isNotBlank() -> "已关联"
                else -> displayCell(raw)
            }
            val numeric = when (col.str("kind")) {
                "money", "number", "formula" -> true
                else -> false
            }
            val cell = text(value, 14, if (item == null) Pine else Ink, item == null).apply {
                gravity = Gravity.CENTER_VERTICAL or (if (numeric) Gravity.END else Gravity.START)
                isAccessibilityHeading = item == null
                if (numeric) fontFeatureSettings = "tnum"
                maxLines = 1
                ellipsize = TextUtils.TruncateAt.END
                setPadding(dp(10), 0, dp(10), 0)
                setBackgroundColor(fill)
            }
            // 单元格间留出一个物理像素显示底色，避免为每条网格线单独创建视图。
            val width = dp(if (target === fixed) 116 else 140)
            line.addView(cell, LinearLayout.LayoutParams(width, dp(48)).apply {
                if (target === rest || columns.size == 1) weight = 1f
                marginEnd = 1
                bottomMargin = 1
            })
        }
        target.add(line)
    }
    val rowsPage = column()
    val pageSize = (240 / columns.size.coerceAtLeast(1)).coerceIn(1, 20)
    paginate(rowsPage, rows, pageSize) { _, index ->
        if (index % pageSize == 0) {
            fixed.removeAllViews()
            rest.removeAllViews()
            paint(fixed, columns.take(1), null, -1)
            paint(rest, columns.drop(1), null, -1)
        }
        val item = rows.optJSONObject(index) ?: return@paginate
        paint(fixed, columns.take(1), item, index)
        paint(rest, columns.drop(1), item, index)
    }
    view.add(fixed, if (columns.size == 1) 1f else 0f)
    if (columns.size > 1) view.add(HorizontalScrollView(this).apply {
        isFillViewport = true
        addView(rest)
    }, 1f)
    parent.add(rowsPage)
    parent.add(view)
}

private fun MainActivity.chooseView(table: JSONObject, view: JSONObject, apply: (JSONObject) -> Unit) {
    val saved = table.optJSONArray("views").objects()
    val choices = listOf("清除筛选", "将当前视图另存为…") + saved.map { it.str("name", "已保存") }
    showDialog(AlertDialog.Builder(this).setTitle("切换视图").setItems(choices.toTypedArray()) { _, i ->
        when (i) {
            0 -> apply(json())
            1 -> {
                val name = field("视图名称")
                tableForm("另存视图", name) { submit ->
                    val label = name.text.toString().trim()
                    if (label.isBlank()) return@tableForm toast("请填写视图名称")
                    val copy = JSONObject(view.toString())
                        .put("id", UUID.randomUUID().toString()).put("name", label)
                    val data = JSONObject(table.toString()).put("views", JSONArray(saved).put(copy))
                    submit(saveTableObject("table", data)) { updated ->
                        table.put("rev", updated.str("rev")).put("views", updated.optJSONArray("views"))
                        apply(copy)
                    }
                }
            }
            else -> apply(saved[i - 2])
        }
    })
}


private fun MainActivity.showDeletedRows() {
    request(json("op" to "list", "kind" to "row", "deletedOnly" to true)) { response ->
        val rows = response.optJSONArray("items").objects().filter { it.optBoolean("deleted") }
        if (rows.isEmpty()) {
            toast("回收站中暂无表格记录。")
            return@request
        }
        val labels = rows.map {
            val label = if (it.optBoolean("locked")) "加锁记录" else "已删除记录"
            "$label · ${it.str("id").takeLast(8)}"
        }
        showDialog(AlertDialog.Builder(this).setTitle("所有表格中的已删除记录")
            .setItems(labels.toTypedArray()) { _, index ->
                val row = rows[index]
                fun restore(password: String?) {
                    request(json("op" to "restore", "id" to row.str("id"),
                        "rev" to row.str("rev"), "password" to password)) { saved ->
                        toast("已恢复记录。")
                        goTables(saved.str("tableId").ifBlank { LEDGER })
                    }
                }
                showDialog(AlertDialog.Builder(this).setTitle("恢复这条记录？")
                    .setMessage("将「${labels[index]}」恢复到删除前的版本，收支汇总会随之更新。")
                    .setNegativeButton("取消", null).setPositiveButton("恢复") { _, _ ->
                        if (row.optBoolean("locked")) promptPassword("输入这条记录的密码", ::restore)
                        else restore(null)
                    })
            }.setNegativeButton("关闭", null))
    }
}

private fun MainActivity.lockedLedger(refresh: () -> Unit) {
    request(json("op" to "list", "kind" to "row")) { items ->
        val rows = items.optJSONArray("items").objects().filter { it.optBoolean("locked") && !it.optBoolean("deleted") }
        val labels = rows.mapIndexed { n, row -> "锁定记录 ${n + 1} · ${row.str("id").takeLast(6)}" }
        showDialog(AlertDialog.Builder(this).setTitle("所有表格中的加锁记录")
            .setItems(labels.toTypedArray()) { _, i ->
                val row = rows[i]
                promptPassword("输入这条记录的密码") { password ->
                    request(json("op" to "get", "id" to row.str("id"), "password" to password)) { item ->
                        if (item.str("rev") != row.str("rev")) toast("该条记录已变更，请刷新后再试")
                        else if (item.str("tableId") == LEDGER) editLedger(item, password, refresh)
                        else toast("此记录属于其他表格")
                    }
                }
            })
    }
}
