package app.suileaf

import android.app.AlertDialog
import android.widget.ScrollView
import org.json.JSONObject

/** Apply a credentials change only to the same open vault, then update the visible rows. */
private fun MainActivity.applyAccess(
    command: JSONObject, failed: (String) -> Unit, done: (JSONObject) -> Unit
) {
    val current = activeCheck()
    val expected = access
    worker({
        val live = VaultAccess(invokeCore(json("op" to "status")))
        if (!current() || !expected.sameAuthorization(live))
            throw CoreFailure("笔记库或解锁方式已变更，请重试。")
        invokeCore(command)
    }, failed) { result ->
        if (!refreshAccess(result)) return@worker lock()
        invalidateBiometric()
        scheduleIdleLock()
        statusObserver?.invoke(result)
        done(result)
    }
}

/** Only portable encryption and system authentication need a password. Writing stays unrestricted. */
internal fun MainActivity.withVaultPassword(purpose: String, perform: () -> Unit) {
    if (access.hasPassword) perform()
    else setVaultPassword("$purpose 需要库密码，方便换机后恢复。") { perform() }
}

internal fun MainActivity.setVaultPassword(
    purpose: String = "", after: (String) -> Unit = {}
) {
    val previous = access
    if (!previous.unlocked) return
    val old = if (previous.hasPassword) field("当前库密码", secret = true) else null
    val first = field("新库密码，至少 8 个字符", secret = true)
    val repeat = field("再次输入库密码", secret = true)
    val fields = listOfNotNull(old, first, repeat)
    val error = text("", 14, Danger)
    val panel = column(18).apply {
        val explanation = if (old == null) "设置后打开笔记库需要验证。请保管好库密码和恢复码。"
            else "更改后需要重新开启系统认证。已有备份仍需使用备份时的密码。"
        add(text(listOf(purpose, explanation).filter(String::isNotBlank).joinToString("\n"), 14, Faded))
        fields.forEach { gap(); add(it) }
        add(error)
    }
    val dialog = showDialog(AlertDialog.Builder(this)
        .setTitle(if (old == null) "设置库密码" else "更改库密码")
        .setView(ScrollView(this).apply { addView(panel) })
        .setNegativeButton("取消", null)
        .setPositiveButton("保存", null))
    val proceed = dialog.getButton(AlertDialog.BUTTON_POSITIVE)
    fun busy(value: Boolean) {
        fields.forEach { it.isEnabled = !value }
        proceed.isEnabled = !value
        dialog.getButton(AlertDialog.BUTTON_NEGATIVE).isEnabled = !value
        dialog.setCancelable(!value)
    }
    proceed.setOnClickListener {
        val secret = first.text.toString()
        val command = try {
            previous.passwordCommand(old?.text?.toString().orEmpty(), secret, repeat.text.toString())
        } catch (e: CoreFailure) {
            error.text = e.message
            return@setOnClickListener
        }
        if (!previous.sameAuthorization(access)) {
            error.text = "笔记库已变化，请重新打开设置。"
            return@setOnClickListener
        }
        busy(true)
        applyAccess(command, { busy(false); error.text = it }) { result ->
            fields.forEach { it.text.clear() }
            dialog.dismiss()
            val code = result.str("recoveryCode")
            if (code.isNotEmpty()) {
                showDialog(AlertDialog.Builder(this).setTitle("离线恢复码")
                    .setMessage("$code\n\n请单独保存。此码可以重设库密码，不能代替单篇密码。")
                    .setCancelable(false)
                    .setPositiveButton("已保存") { _, _ -> after(secret) })
            } else {
                toast("库密码已更新")
                after(secret)
            }
        }
    }
}

internal fun MainActivity.toggleLocalOpening(enroll: Boolean = false) {
    val previous = access
    if (!previous.hasPassword || !previous.unlocked || (enroll && !previous.autoOpen)) return
    val info = when {
        enroll -> "启用系统认证将关闭本机免密。若设备不支持或取消验证，仍可使用库密码。"
        previous.autoOpen -> "关闭后需验证身份才能打开本机笔记库。"
        else -> "开启后，能使用这台设备的人可以直接查看普通笔记。系统认证会关闭，库密码与单篇密码仍然有效。"
    }
    val panel = column(18)
    val password = field("当前库密码", secret = true)
    panel.add(text(info, 14, if (previous.autoOpen) Ink else Danger))
    panel.gap()
    panel.add(password)
    val dialog = showDialog(AlertDialog.Builder(this).setTitle(if (previous.autoOpen) "关闭本机免密" else "开启本机免密")
        .setView(ScrollView(this).apply { addView(panel) })
        .setNegativeButton("取消", null)
        .setPositiveButton(if (enroll) "继续" else "确认", null))
    val proceed = dialog.getButton(AlertDialog.BUTTON_POSITIVE)
    fun busy(value: Boolean) {
        password.isEnabled = !value
        proceed.isEnabled = !value
        dialog.getButton(AlertDialog.BUTTON_NEGATIVE).isEnabled = !value
        dialog.setCancelable(!value)
    }
    proceed.setOnClickListener {
        val current = password.text.toString()
        if (current.isEmpty()) {
            password.error = "请输入库密码。"
            return@setOnClickListener
        }
        if (!previous.sameAuthorization(access)) {
            password.error = "笔记库已变化，请重新打开设置。"
            return@setOnClickListener
        }
        busy(true)
        applyAccess(previous.changeLocal(current), { busy(false); password.error = it }) {
            password.text.clear()
            dialog.dismiss()
            if (enroll) enrollSystem(current)
        }
    }
}

internal fun MainActivity.toggleSystemUnlock() {
    when {
        biometricEnabled && access.systemEligible -> disableBiometric()
        !access.hasPassword -> setVaultPassword("请先设置备用库密码。系统认证不可用时，可用它解锁。", ::enrollSystem)
        access.autoOpen -> toggleLocalOpening(enroll = true)
        else -> promptPassword("启用系统认证 · 确认库密码") { password ->
            request(json("op" to "verifyPassword", "password" to password)) { enrollSystem(password) }
        }
    }
}
