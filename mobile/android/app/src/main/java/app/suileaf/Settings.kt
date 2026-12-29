package app.suileaf

import android.app.AlertDialog
import android.content.res.ColorStateList
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.RippleDrawable
import android.view.Gravity
import android.view.View
import android.widget.Button
import android.widget.CheckBox
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.ScrollView
import org.json.JSONObject
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter

/** Keep the icon, label and chevron in one accessibility target. */
private fun MainActivity.settingRow(
    label: String, icon: String, destructive: Boolean = false, disclosure: Boolean = true,
    action: () -> Unit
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
        lineIcon(icon, 21, if (destructive) Danger else Pine), null,
        if (disclosure) lineIcon("right", 16, Faded) else null, null
    )
    compoundDrawablePadding = dp(13)
    setPaddingRelative(dp(13), dp(10), dp(12), dp(10))
}

private fun MainActivity.settingsGroup(
    body: LinearLayout, title: String, vararg entries: View, description: String? = null
) {
    if (body.childCount > 0) body.gap(18)
    body.add(text(title, 15, Ink, true).apply {
        isAccessibilityHeading = true
        setPaddingRelative(dp(10), 0, dp(10), 0)
    })
    body.gap(8)
    body.add(column(4).apply {
        background = glass(23)
        // Android skips hidden rows when placing these dividers as sync state changes.
        dividerDrawable = GradientDrawable().apply {
            setSize(1, 1)
            setColor(Border)
        }
        dividerPadding = dp(14)
        showDividers = LinearLayout.SHOW_DIVIDER_MIDDLE
        entries.forEach { add(it) }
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
    val body = settingsPanel()
    val modeRow = appearanceRow("主题", "eye", appearanceMode,
        mapOf("system" to "跟随系统", "light" to "浅色", "abyss" to "深色")
    ) { updateAppearance(it, appearanceAccent) }
    val accentRow = appearanceRow("强调色", "edit", appearanceAccent,
        mapOf("blue" to "蓝色", "teal" to "青色", "violet" to "紫色", "rose" to "玫红")
    ) { updateAppearance(appearanceMode, it) }
    settingsGroup(body, "外观", modeRow, accentRow)
    settingsGroup(body, "写作", settingRow("日记模板", "calendar") { editDailyTemplate() })
    val summary = text("正在读取同步状态", 16, Ink, true).apply {
        accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE
    }
    val details = text("", 14, Faded)
    val error = text("", 14, Danger).apply {
        setPadding(0, dp(8), 0, 0)
        visibility = View.GONE
    }
    val conflicts = settingRow("核对冲突", "link") { showConflicts() }
    val configure = settingRow("设置 S3", "cloud") {
        withVaultPassword("S3 同步") {
            request(json("op" to "syncConfig")) { showSyncConfig(it) }
        }
    }
    val sync = settingRow("立即同步", "sync", disclosure = false) {
        request(json("op" to "sync")) { status -> statusObserver?.invoke(status) }
    }
    var displayed: AutoSyncChoice? = null
    val unlink = settingRow("移除本机同步配置", "close", destructive = true) {
        val target = displayed ?: return@settingRow
        showDialog(AlertDialog.Builder(this).setTitle("移除本机连接？")
            .setMessage("此设备将停止同步并移除已存的连接凭据。云端和本机记录均会保留。")
            .setNegativeButton("取消", null).setPositiveButton("移除") { _, _ ->
                request(json("op" to "clearSync", "vaultId" to target.vaultId,
                    "syncRevision" to target.revision)) { status -> statusObserver?.invoke(status) }
            })
    }
    sync.visibility = View.GONE
    unlink.visibility = View.GONE
    conflicts.visibility = View.GONE
    configure.isEnabled = false
    val statusInfo = column().apply {
        setPaddingRelative(dp(13), dp(10), dp(13), dp(12))
        add(summary)
        gap(4)
        add(details)
        add(error)
    }
    var toggling = false
    val automatic = SyncSwitchBinding(this, syncSwitch()) { saving ->
        toggling = saving
        if (saving) {
            for (action in listOf(sync, configure, unlink)) action.isEnabled = false
        }
    }
    settingsGroup(body, "同步", statusInfo, automatic.view, configure, sync, conflicts, unlink,
        description = "开启后，在前台联网时自动检查更新。关闭后可点「立即同步」。")
    val backup = settingRow("保存加密备份", "download") {
        withVaultPassword("加密备份") { saveArchive(false) }
    }
    val export = settingRow("导出明文 ZIP", "upload") { saveArchive(true) }
    val restore = settingRow("从备份或 S3 恢复", "folder") { showRestore() }
    restore.visibility = View.GONE
    settingsGroup(body, "备份与导出", backup, restore, export,
        description = "加密备份可在新设备上恢复。明文 ZIP 可直接阅读，请妥善保管。")
    val pass = settingRow("设置库密码", "lock") { setVaultPassword() }
    val local = settingRow("本机免密", "eye") { toggleLocalOpening() }
    val biometric = settingRow("系统认证", "fingerprint") { toggleSystemUnlock() }
    val lockNow = settingRow("立即锁定", "shield", disclosure = false) { lock() }
    fun updateAccess() {
        pass.text = if (access.hasPassword) "更改库密码" else "设置库密码"
        local.visibility = if (access.hasPassword) View.VISIBLE else View.GONE
        local.text = if (access.autoOpen) "关闭本机免密" else "开启本机免密"
        biometric.text = when {
            !biometricEnabled || !access.systemEligible -> "开启系统认证"
            legacyBiometric -> "关闭生物识别"
            else -> "关闭系统认证"
        }
        lockNow.text = if (access.autoOpen) "暂时遮挡" else "立即锁定"
        restore.visibility = if (access.canRestore) View.VISIBLE else View.GONE
    }
    updateAccess()
    settingsGroup(body, "隐私保护", pass, biometric, local, lockNow,
        description = "系统认证可用指纹、面容或锁屏凭据。单篇密码单独保管。")
    body.gap(16)

    statusObserver = { status ->
        displayed = AutoSyncChoice.read(status, vaultId)
        automatic.refresh(displayed)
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
        unlink.visibility = sync.visibility
        conflicts.visibility = if (count > 0) View.VISIBLE else View.GONE
        conflicts.text = "核对 $count 个冲突"
        configure.text = if (configured) "编辑 S3 连接" else "设置 S3"
        sync.text = if (running) "正在同步" else "立即同步"
        for (action in listOf(sync, backup, export, conflicts, configure, unlink, restore, pass, local, biometric)) {
            action.isEnabled = !running
            action.alpha = if (running) 0.58f else 1f
        }
        if (displayed == null) unlink.isEnabled = false
        if (toggling) for (action in listOf(sync, configure, unlink)) action.isEnabled = false
        updateAccess()
    }
    request(json("op" to "status")) {
        if (refreshAccess(it)) statusObserver?.invoke(it) else lock()
    }
}

private fun formatInstant(raw: String): String = runCatching {
    Instant.parse(raw).atZone(ZoneId.systemDefault()).format(DateTimeFormatter.ofPattern("yyyy-MM-dd HH:mm"))
}.getOrDefault(raw)

internal fun MainActivity.showSyncConfig(current: JSONObject, restoring: Boolean = false) {
    val panel = column(20)
    val targetVault = vaultId
    val targetRevision = current.opt("syncRevision") as? String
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
    val note = if (restoring) "请填写已有云端库的连接信息和建库时的库密码。"
        else "请为笔记库单独设置路径。连接凭据仅存于本机加密库。"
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
        panel.add(text("连接位置不变时，两项密钥可留空。测试连接需重新填写。", 13, Faded))
    }
    val access = input("访问密钥 ID", "Access Key", secret = true)
    val secret = input("访问密钥", "Secret Key", secret = true)
    val password = if (restoring) input("库密码", "已有云端库的库密码", secret = true) else null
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
        if (targetVault != vaultId || known && targetRevision.isNullOrBlank()) {
            toast("同步连接已更改，请重新打开设置。")
            return
        }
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
                    toast("请填写库密码")
                    return
                }
                json("op" to "bootstrap", "config" to config, "password" to password.text.toString())
            }
            else -> json("op" to "configure", "config" to config,
                "vaultId" to targetVault, "syncRevision" to (targetRevision ?: JSONObject.NULL))
        }
        status.text = when {
            test -> "正在测试连接…"
            restoring -> "正在校验云端库…"
            else -> "正在保存…"
        }
        busy(true)
        if (restoring) {
            restoreEmpty({ restore -> restore(input) }, { message ->
                busy(false)
                status.text = message
            }) { d.dismiss() }
            return
        }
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
                statusObserver?.invoke(response)
            }
        }
    }
    if (!restoring) d.getButton(AlertDialog.BUTTON_NEUTRAL).setOnClickListener { submit(true) }
    d.getButton(AlertDialog.BUTTON_POSITIVE).setOnClickListener { submit(false) }
}
