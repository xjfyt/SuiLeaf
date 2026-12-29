package app.suileaf

import android.app.AlertDialog
import android.content.res.ColorStateList
import android.graphics.Typeface
import android.graphics.drawable.RippleDrawable
import android.view.Gravity
import android.view.View
import android.widget.Button
import android.widget.CheckBox
import android.widget.EditText
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.ScrollView
import org.json.JSONObject
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter

/** Keep the icon, label and chevron in one accessibility target. */
private fun MainActivity.settingRow(
    label: String, icon: String, destructive: Boolean = false, action: () -> Unit
): Button = button(label, action = action).apply {
    setTextColor(if (destructive) Danger else Ink)
    typeface = Typeface.DEFAULT
    textSize = 16f
    gravity = Gravity.START or Gravity.CENTER_VERTICAL
    setSingleLine(false)
    minimumHeight = dp(52)
    minHeight = dp(52)
    background = RippleDrawable(
        ColorStateList.valueOf(Pine).withAlpha(26), null, surface(White, 19)
    )
    elevation = 0f
    setCompoundDrawablesRelative(
        lineIcon(icon, 21, if (destructive) Danger else Pine), null, lineIcon("right", 16, Faded), null
    )
    compoundDrawablePadding = dp(13)
    setPaddingRelative(dp(13), dp(10), dp(12), dp(10))
}

private fun MainActivity.settingsGroup(
    body: LinearLayout, title: String, first: Button, second: Button, description: String? = null
) {
    body.gap(22)
    body.add(text(title, 16, Ink, true).apply {
        isAccessibilityHeading = true
        setPaddingRelative(dp(10), 0, dp(10), 0)
    })
    body.gap(8)
    body.add(column(4).apply {
        background = glass(23)
        add(first)
        addView(View(context).apply {
            setBackgroundColor(Border)
            importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
        }, LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, 1).apply {
            marginStart = dp(47)
            marginEnd = dp(14)
        })
        add(second)
    })
    if (description == null) return
    body.gap(7)
    body.add(text(description, 13, Faded).apply {
        setPaddingRelative(dp(10), 0, dp(10), 0)
    })
}

private fun MainActivity.appearanceRow(
    title: String, icon: String, current: String, choices: Map<String, String>, select: (String) -> Unit
): Button {
    val keys = choices.keys.toList()
    val selected = keys.indexOf(current).coerceAtLeast(0)
    val labels = choices.values.toTypedArray()
    return settingRow("$title　${labels[selected]}", icon) {
        showDialog(AlertDialog.Builder(this).setTitle(title)
            .setSingleChoiceItems(labels, selected) { dialog, index ->
                dialog.dismiss()
                if (keys[index] != current) select(keys[index])
            }
            .setNegativeButton("取消", null))
    }
}

internal fun MainActivity.renderSettings() {
    val body = column(20)
    body.add(row().apply {
        add(iconButton("back", "返回写作") { back() })
        gap(14)
        add(text("设置", 28, Ink, true).apply { isAccessibilityHeading = true }, 1f)
    })
    replaceContent(ScrollView(this).apply { addView(body) })
    val modeRow = appearanceRow("主题", "eye", appearanceMode,
        mapOf("system" to "跟随系统", "light" to "浅色", "abyss" to "深色")
    ) { updateAppearance(it, appearanceAccent) }
    val accentRow = appearanceRow("强调色", "edit", appearanceAccent,
        mapOf("blue" to "蓝色", "teal" to "青色", "violet" to "紫色", "rose" to "玫红")
    ) { updateAppearance(appearanceMode, it) }
    settingsGroup(body, "外观", modeRow, accentRow)
    body.gap(22)
    val summary = text("正在读取同步状态", 19, Ink, true).apply {
        accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE
    }
    val details = text("", 14, Faded)
    val error = text("", 14, Danger).apply {
        setPadding(0, dp(8), 0, 0)
        visibility = View.GONE
    }
    val conflicts = settingRow("核对冲突", "link") { showConflicts() }
    val configure = button("设置 S3") {
        request(json("op" to "syncConfig")) { showSyncConfig(it) }
    }.apply {
        setCompoundDrawablesRelative(lineIcon("settings", 18), null, null, null)
        compoundDrawablePadding = dp(6)
    }
    val sync = button("立即同步", true) {
        request(json("op" to "sync")) { status -> statusObserver?.invoke(status) }
    }.apply {
        setCompoundDrawablesRelative(lineIcon("sync", 18, OnAccent), null, null, null)
        compoundDrawablePadding = dp(6)
    }
    val unlink = settingRow("移除本机同步配置", "close", destructive = true) {
        showDialog(AlertDialog.Builder(this).setTitle("移除本机连接？")
            .setMessage("此设备将停止同步并移除已存的连接凭据。云端和本机记录均会保留。")
            .setNegativeButton("取消", null).setPositiveButton("移除") { _, _ ->
                request(json("op" to "clearSync")) { status -> statusObserver?.invoke(status) }
            })
    }
    sync.visibility = View.GONE
    unlink.visibility = View.GONE
    conflicts.visibility = View.GONE
    configure.isEnabled = false
    val compact = resources.configuration.run { screenWidthDp < 360 || fontScale > 1.18f }
    val actions = if (compact) column() else row()
    val syncGap = View(this).apply { visibility = View.GONE }
    actions.apply {
        val weight = if (compact) 0f else 1f
        add(configure, weight)
        addView(syncGap, dp(8), dp(8))
        add(sync, weight)
    }
    body.add(column(16).apply {
        background = glass(27)
        add(row().apply {
            addView(ImageView(context).apply {
                background = surface(Mist, 24)
                setImageDrawable(lineIcon("cloud", 26))
                val inset = dp(11)
                setPadding(inset, inset, inset, inset)
                scaleType = ImageView.ScaleType.FIT_CENTER
                importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
            }, dp(48), dp(48))
            gap(13)
            add(column().apply {
                add(text("S3 同步", 13, Pine, true).apply { isAccessibilityHeading = true })
                gap(2)
                add(summary)
            }, 1f)
        })
        gap(12)
        add(details)
        add(error)
        gap(15)
        add(actions)
        add(conflicts)
        add(unlink)
    })
    val backup = settingRow("保存加密备份", "download") { saveArchive(false) }
    val export = settingRow("导出明文 ZIP", "upload") { saveArchive(true) }
    settingsGroup(body, "备份与导出", backup, export,
        "加密备份可在新设备上恢复。明文 ZIP 可直接阅读，请保存在可信位置。")
    val biometric = settingRow(if (biometricEnabled) "关闭生物识别" else "开启生物识别", "fingerprint") {
        if (biometricEnabled) disableBiometric() else enableBiometric()
    }
    settingsGroup(body, "隐私保护", biometric, settingRow("立即锁定", "lock") { lock() },
        "生物识别仅用于本机解锁。独立加锁的笔记仍需单篇密码。")
    body.gap(16)

    statusObserver = { status ->
        val configured = status.optBoolean("configured")
        val running = status.optBoolean("syncing")
        val pending = status.optInt("pending")
        val count = status.optInt("conflicts")
        val problem = status.str("syncError")
        val last = status.str("lastSync").takeIf { it.isNotBlank() }?.let(::formatInstant)
        summary.text = when {
            !configured -> "仅保存在本机"
            running -> "正在同步"
            problem.isNotBlank() -> "同步未完成"
            count > 0 -> "有待核对的版本"
            pending > 0 -> "本机已保存，等待上传"
            last != null -> "云端已确认"
            else -> "等待首次同步"
        }
        details.text = if (configured) {
            val mode = if (status.optBoolean("autoSync")) "前台自动同步" else "手动同步"
            "$mode · 待上传 $pending 项\n上次确认 ${last ?: "暂无"}"
        } else "使用独立的 S3 存储路径，多台设备可以同步加密内容。"
        error.visibility = if (configured && !running && problem.isNotBlank()) View.VISIBLE else View.GONE
        error.text = problem
        sync.visibility = if (configured) View.VISIBLE else View.GONE
        syncGap.visibility = sync.visibility
        unlink.visibility = sync.visibility
        conflicts.visibility = if (count > 0) View.VISIBLE else View.GONE
        conflicts.text = "核对 $count 个冲突"
        configure.text = if (configured) "编辑连接" else "设置 S3"
        sync.text = if (running) "正在同步" else "立即同步"
        for (action in listOf(sync, backup, export, conflicts, configure, unlink)) {
            action.isEnabled = !running
            action.alpha = if (running) 0.58f else 1f
        }
        biometric.text = if (biometricEnabled) "关闭生物识别" else "开启生物识别"
    }
    request(json("op" to "status")) { statusObserver?.invoke(it) }
}

private fun formatInstant(raw: String): String = runCatching {
    Instant.parse(raw).atZone(ZoneId.systemDefault()).format(DateTimeFormatter.ofPattern("yyyy-MM-dd HH:mm"))
}.getOrDefault(raw)

internal fun MainActivity.showSyncConfig(current: JSONObject, restoring: Boolean = false) {
    val panel = column(20)
    val known = !restoring && current.str("endpoint").isNotBlank()
    val inputs = mutableListOf<EditText>()
    fun input(caption: String, hint: String, initial: String = "", secret: Boolean = false): EditText {
        panel.gap(15)
        val value = field(hint, initial, secret).apply {
            id = View.generateViewId()
            importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS
            isSaveEnabled = false
        }
        panel.add(text(caption, 13, Pine, true).apply { labelFor = value.id })
        panel.gap(5)
        panel.add(value)
        inputs.add(value)
        return value
    }
    fun check(label: String, checked: Boolean) = CheckBox(this).apply {
        text = label
        isChecked = checked
        setTextColor(Ink)
        buttonTintList = ColorStateList.valueOf(Pine)
        panel.add(this)
    }
    val note = if (restoring) "使用已有岁笺的连接信息和创建云端库时的主密码。"
        else "请使用岁笺专属路径。连接凭据仅存于本机加密库。"
    panel.add(text(note, 14, Ink).apply {
        background = glass(17)
        setPadding(dp(14), dp(11), dp(14), dp(11))
    })
    val endpoint = input("服务端点", "https://", current.str("endpoint"))
    val bucket = input("存储桶", "桶名称", current.str("bucket"))
    val prefix = input("路径前缀", "独立路径", current.str("prefix", "suileaf"))
    val region = input("区域", "区域标识", current.str("region", "us-east-1"))
    if (known) {
        panel.gap()
        panel.add(text("仅修改自动同步时，两项密钥可留空。测试连接需重新填写。", 13, Faded))
    }
    val access = input("访问密钥 ID", "Access Key", secret = true)
    val secret = input("访问密钥", "Secret Key", secret = true)
    val password = if (restoring) input("库密码", "已有云端库的主密码", secret = true) else null
    val pathStyle = check("用路径指定存储桶", current.optBoolean("pathStyle", true))
    val auto = check("在前台自动同步", current.optBoolean("autoSync", false))
    if (!restoring) panel.add(text("连接测试会在指定路径写入临时对象，确认并发写入保护。", 13, Faded))
    val status = text("", 14, Pine, true)
    panel.add(status)
    val builder = AlertDialog.Builder(this)
        .setTitle(if (restoring) "从 S3 恢复" else "S3 连接")
        .setView(ScrollView(this).apply { addView(panel) })
        .setNegativeButton("取消", null)
        .setPositiveButton(if (restoring) "恢复" else "保存", null)
    if (!restoring) builder.setNeutralButton("测试连接", null)
    val d = showDialog(builder)
    fun busy(value: Boolean) {
        inputs.forEach { it.isEnabled = !value }
        pathStyle.isEnabled = !value
        auto.isEnabled = !value
        d.getButton(AlertDialog.BUTTON_POSITIVE).isEnabled = !value
        if (!restoring) d.getButton(AlertDialog.BUTTON_NEUTRAL).isEnabled = !value
        d.getButton(AlertDialog.BUTTON_NEGATIVE).isEnabled = !value
        d.setCancelable(!value)
    }
    fun submit(test: Boolean) {
        val config = json(
            "endpoint" to endpoint.text.toString().trim(),
            "bucket" to bucket.text.toString().trim(),
            "prefix" to prefix.text.toString().trim(),
            "region" to region.text.toString().trim(),
            "pathStyle" to pathStyle.isChecked,
            "autoSync" to auto.isChecked
        )
        if (!config.str("endpoint").startsWith("https://") ||
            listOf("bucket", "prefix", "region").any { config.str(it).isEmpty() }) {
            toast("请填写 HTTPS 端点、存储桶、路径和区域")
            return
        }
        val unchanged = known && listOf("endpoint", "bucket", "prefix", "region").all {
            current.str(it) == config.str(it)
        } && current.optBoolean("pathStyle", true) == pathStyle.isChecked
        if (!unchanged || test || access.text.isNotEmpty() || secret.text.isNotEmpty()) {
            if (access.text.isBlank() || secret.text.isBlank()) {
                toast("请填写两项密钥")
                return
            }
            config.put("accessKey", access.text.toString().trim()).put("secretKey", secret.text.toString())
        }
        val input = when {
            test -> json("op" to "probe", "config" to config)
            restoring -> {
                if (password == null || password.text.isEmpty()) {
                    toast("请填写主密码")
                    return
                }
                json("op" to "bootstrap", "config" to config, "password" to password.text.toString())
            }
            else -> json("op" to "configure", "config" to config)
        }
        status.text = when {
            test -> "正在测试连接…"
            restoring -> "正在校验云端库…"
            else -> "正在保存…"
        }
        busy(true)
        request(input, { message ->
            busy(false)
            status.text = message
            toast(message)
        }) { response ->
            busy(false)
            if (test) {
                status.text = if (response.optBoolean("conditionalWrites")) "连接正常，支持条件写入" else "未验证条件写入"
                toast(status.text.toString())
            } else {
                d.dismiss()
                if (restoring && response.optBoolean("unlocked")) loginComplete()
                else statusObserver?.invoke(response)
            }
        }
    }
    if (!restoring) d.getButton(AlertDialog.BUTTON_NEUTRAL).setOnClickListener { submit(true) }
    d.getButton(AlertDialog.BUTTON_POSITIVE).setOnClickListener { submit(false) }
}
