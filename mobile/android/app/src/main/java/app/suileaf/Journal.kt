package app.suileaf

import android.app.AlertDialog
import android.content.res.ColorStateList
import android.graphics.drawable.RippleDrawable
import android.text.TextUtils
import android.view.Gravity
import android.view.View
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import org.json.JSONArray
import org.json.JSONObject
import java.time.LocalDate
import java.time.YearMonth
import java.time.format.DateTimeFormatter
import java.util.Locale

private val fullDay = DateTimeFormatter.ofPattern("yyyy年M月d日  EEEE", Locale.CHINA)
private val shortDay = DateTimeFormatter.ofPattern("M月d日  EEEE", Locale.CHINA)

internal fun <T : LinearLayout> MainActivity.journalToolbar(toolbar: T) = toolbar.apply {
    background = glass(28)
    softShadow(2f)
    setPadding(dp(5), dp(4), dp(5), dp(4))
    gravity = Gravity.CENTER_VERTICAL
}

internal fun MainActivity.listFeedback(radius: Int) = RippleDrawable(
    ColorStateList.valueOf(tint(Pine, 24)), null, surface(White, radius)
)

/** Directory and date tools always return to writing, even after scrolling a long list. */
internal fun MainActivity.writingComponent(
    title: String, subtitle: String = "", actions: LinearLayout.() -> Unit = {}
): LinearLayout {
    val pane = column()
    pane.add(row().apply {
        setPadding(dp(14), dp(10), dp(14), dp(10))
        add(iconButton("back", "返回写作") { back() })
        gap(12)
        add(column().apply {
            add(text(title, 21, Ink, true).apply { isAccessibilityHeading = true })
            if (subtitle.isNotBlank()) add(text(subtitle, 13, Faded))
        }, 1f)
        actions()
    })
    val body = column(18)
    body.setPadding(dp(18), dp(8), dp(18), dp(22))
    pane.add(ScrollView(this).apply { addView(body) }, 1f)
    replaceContent(pane)
    return body
}

internal fun MainActivity.noteCard(note: JSONObject): LinearLayout {
    val isPrivate = note.optBoolean("locked")
    val deleted = note.optBoolean("deleted")
    val readable = !isPrivate && !deleted && !note.optBoolean("conflict")
    val label = when {
        deleted -> "已删除${trashKind(note)} · " + note.str("id").takeLast(8)
        isPrivate -> "独立加密笔记 · " + note.str("id").takeLast(8)
        !readable -> "待核对的笔记"
        else -> note.str("title").ifBlank { note.str("date").ifBlank { "无标题笔记" } }
    }
    val item = card()
    item.foreground = listFeedback(22)
    item.add(row().apply {
        val icon = if (readable) noteIcon(note) else ""
        if (icon.isNotEmpty()) { add(text(icon, 20)); gap(8) }
        add(text(label, 17, Ink, true).apply {
            maxLines = 2
            ellipsize = TextUtils.TruncateAt.END
            if (deleted || isPrivate) {
                compoundDrawablePadding = dp(9)
                setCompoundDrawablesRelative(lineIcon(if (deleted) "trash" else "lock", 18), null, null, null)
            }
        }, 1f)
        if (readable && note.optBoolean("favorite")) {
            gap(8)
            add(text("收藏", 12, Pine, true).apply {
                setCompoundDrawablesRelative(lineIcon("star", 14), null, null, null)
                compoundDrawablePadding = dp(4)
                background = surface(Mist, 16)
                setPadding(dp(9), dp(3), dp(9), dp(3))
            })
        }
    })
    if (readable) {
        val preview = note.str("body").trim().take(240)
        if (preview.isNotEmpty()) {
            item.gap(7)
            item.add(text(preview, 15, Ink).apply {
                maxLines = 3
                ellipsize = TextUtils.TruncateAt.END
            })
        }
        val meta = listOf(note.str("date").takeUnless { it == label }.orEmpty(), note.str("path"))
            .filter(String::isNotBlank).joinToString("  ·  ")
        if (meta.isNotEmpty()) {
            item.gap(10)
            item.add(text(meta, 13, Faded).apply {
                maxLines = 1
                ellipsize = TextUtils.TruncateAt.END
            })
        }
    }
    item.setOnClickListener {
        when {
            note.optBoolean("conflict") -> showConflicts()
            deleted -> restoreNote(note)
            else -> openNote(note.str("id"), isPrivate)
        }
    }
    return item
}

private fun trashKind(note: JSONObject) = when (note.str("kind")) {
    "notebook" -> "笔记本"
    "table" -> "表格"
    else -> "笔记"
}

private fun MainActivity.restoreNote(note: JSONObject) {
    val vault = vaultId
    val current = activeCheck()
    fun recover(password: String?) {
        if (!current() || !authForeground || vault.isBlank() || vault != vaultId) return
        request(json("op" to "restore", "id" to note.str("id"), "rev" to note.str("rev"), "password" to password)) {
            if (vaultId != vault || !authForeground || it.str("id") != note.str("id")) return@request
            toast("已恢复${trashKind(note)}")
            if (it.str("kind") == "note") goEditor(it, password) else openDirectory()
        }
    }
    showDialog(AlertDialog.Builder(this).setTitle("恢复${trashKind(note)}？")
        .setMessage("恢复至删除前的版本，仍会保留历史。")
        .setNegativeButton("取消", null).setPositiveButton("恢复") { _, _ ->
            if (note.optBoolean("locked")) promptPassword("输入单篇密码", ::recover)
            else recover(null)
        })
}

/** One tap target per line. Narrow displays can wrap long values without clipping amounts. */
private fun MainActivity.detailLine(
    label: String, value: String, accent: Boolean = false, select: () -> Unit
) = row().apply {
    minimumHeight = dp(48)
    foreground = listFeedback(14)
    add(text(label, 15, Ink).apply { maxLines = 2; ellipsize = TextUtils.TruncateAt.END }, 1f)
    gap(8)
    add(text(value, 15, if (accent) Pine else Ink, true).apply {
        gravity = Gravity.END or Gravity.CENTER_VERTICAL
        compoundDrawablePadding = dp(6)
        setCompoundDrawablesRelative(null, null, lineIcon("right", 14, Faded), null)
    }, 1.15f)
    setOnClickListener { select() }
}

internal fun MainActivity.renderDay(day: LocalDate) {
    val iso = day.toString()
    val current = LocalDate.now()
    val screen = writingComponent("日记", day.format(fullDay))
    screen.add(journalToolbar(row()).apply {
        add(iconButton("left", "前一天") { goDay(day.minusDays(1).toString()) })
        add(row().apply {
            gravity = Gravity.CENTER
            add(button("选择日期") { goCalendar(YearMonth.from(day)) }.apply {
                background = listFeedback(24)
                setCompoundDrawablesRelative(lineIcon("calendar", 18), null, null, null)
                compoundDrawablePadding = dp(7)
            })
        }, 1f)
        add(iconButton("right", "后一天") { goDay(day.plusDays(1).toString()) })
    })
    screen.gap(20)
    val writings = column()
    val ledger = column()
    val history = column()
    screen.add(writings)
    screen.gap(20)
    screen.add(ledger)
    screen.gap(20)
    screen.add(history)
    val newEntry = { writeDay(iso) }
    writings.add(text("正在查找当天记录…", 15, Faded))
    request(json("op" to "today", "date" to iso), { message ->
        writings.removeAllViews()
        writings.add(text(message, 15, Danger))
        writings.add(button("重试") { goDay(iso) })
    }) { result ->
        writings.removeAllViews()
        val entries = result.optJSONArray("entries").objects()
        if (entries.isEmpty()) {
            writings.add(card().apply {
                gap(8)
                add(text(if (day == current) "写下今天的第一段" else "记下这一天", 20, Ink, true).apply {
                    gravity = Gravity.CENTER
                    setCompoundDrawablesRelative(null, lineIcon("edit", 31), null, null)
                    compoundDrawablePadding = dp(14)
                })
                gap(6)
                add(text("开始输入后才会创建日记。", 14, Faded).apply { gravity = Gravity.CENTER })
                gap(18)
                add(row().apply {
                    gravity = Gravity.CENTER
                    add(button("写日记", true, newEntry).apply { minimumWidth = dp(126) })
                })
                gap(6)
            })
        } else {
            val recent = entries.maxBy { it.str("updatedAt") }
            writings.add(row().apply {
                add(button("继续写", true) { openNote(recent.str("id"), false) }, 1f)
                gap(9)
                add(button("另写一篇", action = newEntry), 1f)
            })
            entries.forEach { writings.gap(12); writings.add(noteCard(it)) }
        }
        val anniversaries = result.optJSONArray("anniversaries").objects()
        if (anniversaries.isNotEmpty()) {
            history.add(text("往年今日", 20, Ink, true).apply { isAccessibilityHeading = true })
            anniversaries.forEach { history.gap(12); history.add(noteCard(it)) }
            history.gap(16)
        }
    }
    renderDayLedger(ledger, iso)
}

private fun MainActivity.renderDayLedger(ledger: LinearLayout, iso: String) {
    fun refreshLedger() = renderDayLedger(ledger, iso)
    ledger.removeAllViews()
    val summary = card()
    ledger.add(summary)
    summary.add(row().apply {
        add(text("当日收支", 18, Ink, true).apply { isAccessibilityHeading = true }, 1f)
        add(button("记一笔") { editLedger(json("date" to iso)) { refreshLedger() } }.apply {
            setCompoundDrawablesRelative(lineIcon("plus", 16), null, null, null)
            compoundDrawablePadding = dp(4)
        })
    })
    val filters = JSONArray().put(json("column" to "date", "op" to "eq", "value" to iso))
    request(json("op" to "query", "tableId" to "ledger", "view" to json("filters" to filters)),
        { summary.add(text("无法核对当日收支", 14, Danger)) }) { data ->
        if (summary.parent !== ledger) return@request
        val currencies = data.optJSONObject("ledger")
        if (currencies == null || currencies.length() == 0) {
            summary.gap(6)
            summary.add(text("暂无可见记录", 14, Faded))
        } else currencies.keys().forEach { code ->
            val totals = currencies.optJSONObject(code) ?: return@forEach
            summary.gap(14)
            summary.add(row().apply {
                for ((key, label) in listOf("expense" to "支出", "income" to "收入")) {
                    add(column().apply {
                        add(text("$label  $code", 13, Faded))
                        gap(3)
                        add(text(totals.str(key), 20, if (key == "income") Pine else Ink, true))
                    }, 1f)
                }
            })
        }
        if (data.optBoolean("excludedLocked") || data.optInt("excludedConflicts") > 0 ||
            data.optJSONArray("errors").objects().isNotEmpty()) {
            summary.gap(8)
            summary.add(text("已排除加锁、冲突或无效的记录", 13, Danger))
        }
        val rows = data.optJSONArray("rows").objects().take(4)
        if (rows.isNotEmpty()) {
            summary.gap(12)
            summary.addView(View(this).apply { setBackgroundColor(Border) }, -1, dp(1))
        }
        rows.forEach { record ->
            val label = record.str("category").ifBlank { "未分类" }
            val income = record.str("direction") == "income"
            val sign = if (income) "＋" else "－"
            summary.add(detailLine(label, "$sign${record.str("amount")} ${record.str("currency")}", income) {
                request(json("op" to "get", "id" to record.str("id"))) details@{ raw ->
                    if (summary.parent !== ledger) return@details
                    if (raw.str("id") == record.str("id") && raw.str("tableId") == "ledger" &&
                        raw.str("rev") == record.str("rev")) {
                        editLedger(raw) { refreshLedger() }
                    } else {
                        toast("这条记录已变更，请核对新版本。")
                        refreshLedger()
                    }
                }
            })
        }
        if (data.optInt("visible") > 4) summary.add(button("查看完整收支表") { goTables() })
    }
}

internal fun MainActivity.renderCalendar(month: YearMonth) {
    val page = writingComponent("日历") {
        add(button("今天") { goDay() })
    }
    val yearControls = row().apply {
        visibility = View.GONE
        add(button("上一年") { goCalendar(month.minusYears(1)) }, 1f)
        gap(8)
        add(button("下一年") { goCalendar(month.plusYears(1)) }, 1f)
    }
    page.add(journalToolbar(row()).apply {
        add(iconButton("left", "上月") { goCalendar(month.minusMonths(1)) })
        val caption = "${month.year} 年 ${month.monthValue} 月"
        add(button(caption) {
            yearControls.visibility = if (yearControls.visibility == View.GONE) View.VISIBLE else View.GONE
        }.apply {
            textSize = 17f
            background = listFeedback(22)
            contentDescription = "$caption，切换年份"
            setCompoundDrawablesRelative(null, null, lineIcon("more", 17), null)
        }, 1f)
        add(iconButton("right", "下月") { goCalendar(month.plusMonths(1)) })
    })
    page.gap(8)
    page.add(yearControls)
    page.gap(8)
    val grid = card()
    page.add(grid)
    grid.add(row().apply {
        for (day in "一二三四五六日") {
            add(text(day.toString(), 13, Faded, true).apply { gravity = Gravity.CENTER }, 1f)
        }
    })
    val current = LocalDate.now()
    val counts = mutableMapOf<LocalDate, TextView>()
    dayCells(month).chunked(7).forEach { week ->
        grid.gap(4)
        grid.add(row().apply {
            week.forEach { date ->
                val cell = text(date?.dayOfMonth?.toString() ?: "", 15, Ink, date == current)
                cell.gravity = Gravity.CENTER
                cell.minHeight = dp(46)
                // Reserve marker space before counts arrive so every number shares its baseline.
                cell.setPadding(0, 0, 0, dp(7))
                if (date != null) {
                    counts[date] = cell
                    cell.foreground = listFeedback(25)
                    if (date == current) {
                        cell.background = glass(25, true)
                        cell.setTextColor(OnAccent)
                    }
                    cell.setOnClickListener { goDay(date.toString()) }
                    cell.contentDescription = date.format(fullDay)
                }
                add(cell, 1f)
            }
        })
    }
    page.gap(22)
    val stats = text("正在读取记录…", 17, Ink, true).apply { isAccessibilityHeading = true }
    page.add(stats)
    request(json("op" to "sidebar"), { stats.text = "日历记录读取失败，可重新选择月份。" }) {
        val notes = it.optJSONArray("notes").objects().filter { n ->
            !n.optBoolean("deleted") && !n.optBoolean("locked") && !n.optBoolean("conflict")
        }
        val days = countDays(notes.map { note -> note.str("date") }, month)
        stats.text = if (days.isEmpty()) "本月暂无可见日记" else "本月写过 ${days.size} 天，共 ${days.values.sum()} 篇"
        days.forEach { (date, count) ->
            val cell = counts[date] ?: return@forEach
            val color = if (date == current) OnAccent else Pine
            cell.setPadding(0, 0, 0, 0)
            cell.setCompoundDrawablesRelative(null, null, null, dayMarker(count, color))
            cell.compoundDrawablePadding = dp(3)
            cell.contentDescription = "${date.format(fullDay)}，$count 篇日记"
            if (date != current) cell.setTextColor(Pine)
        }
        page.gap(6)
        page.add(text("单点代表一篇，双点代表多篇。仅统计可读日记。", 13, Faded))
        if (days.isNotEmpty()) {
            page.gap(12)
            val list = card()
            page.add(list)
            for (date in days.keys.sortedDescending()) {
                list.add(detailLine(date.format(shortDay), "${days[date]} 篇", true) { goDay(date.toString()) })
            }
        }
    }
}

/** Dot markers stay independent of font size, locale and the available number of text lines. */
private fun MainActivity.dayMarker(count: Int, color: Int): android.graphics.drawable.Drawable {
    val size = dp(4)
    val dot = surface(color, 4)
    if (count == 1) return dot.apply { setBounds(0, 0, size, size) }
    return android.graphics.drawable.LayerDrawable(arrayOf(dot, surface(color, 4))).apply {
        val offset = size + dp(2)
        setLayerInset(0, 0, 0, offset, 0)
        setLayerInset(1, offset, 0, 0, 0)
        setBounds(0, 0, offset + size, size)
    }
}
