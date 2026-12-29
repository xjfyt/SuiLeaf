package app.suileaf

import android.app.AlertDialog
import android.content.res.Configuration
import android.text.method.PasswordTransformationMethod
import android.view.Gravity
import android.view.View
import android.view.ViewTreeObserver
import android.view.inputmethod.EditorInfo
import android.widget.LinearLayout
import android.widget.ScrollView

/** Reflow the same input views on rotation, preserving secure IME composition and focus. */
private class LoginPage(private val host: MainActivity, form: View) : LinearLayout(host) {
    private val scene = LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT)
    private val sheet = LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT)

    init {
        gravity = Gravity.CENTER
        isBaselineAligned = false
        clipChildren = false
        setPadding(0, host.dp(14), 0, host.dp(24))
        addView(LoginLandscape(host), scene)
        addView(form, sheet)
    }

    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        val width = MeasureSpec.getSize(widthMeasureSpec)
        val landscape = resources.configuration.orientation == Configuration.ORIENTATION_LANDSCAPE
        val split = width >= host.dp(900) || (landscape && width >= host.dp(620))
        val inset = host.dp(if (width < host.dp(360)) 12 else 20)
        val typeScale = resources.configuration.fontScale.coerceIn(1f, 1.8f)
        orientation = if (split) HORIZONTAL else VERTICAL
        if (split) {
            sheet.width = minOf(width / 2, host.dp(410))
            sheet.setMargins(0, 0, 0, 0)
            scene.width = minOf(width - sheet.width - 2 * inset, host.dp(460))
            scene.height = maxOf(host.dp(280), (scene.width * 0.85f).toInt())
        } else {
            sheet.width = (width - 2 * inset).coerceIn(1, host.dp(420))
            sheet.setMargins(0, -host.dp(28), 0, 0)
            scene.width = minOf(width, host.dp(560))
            scene.height = (scene.width * 0.72f).toInt().coerceIn(host.dp(232), host.dp(356))
        }
        scene.height += (host.dp(130) * (typeScale - 1f)).toInt()
        super.onMeasure(widthMeasureSpec, heightMeasureSpec)
    }
}

internal fun MainActivity.renderLogin(existing: Boolean) {
    val content = column(22).apply {
        background = glass(radius = 30)
        softShadow(8f)
    }
    val scroll = ScrollView(this).apply {
        isFillViewport = true
        isVerticalScrollBarEnabled = false
        setBackgroundColor(Paper)
        addView(LoginPage(this@renderLogin, content))
    }
    replaceContent(scroll)
    content.add(text(if (existing) "解锁资料库" else "创建本机资料库", 23, Ink, true).apply {
        isAccessibilityHeading = true
    })
    if (!existing) {
        content.gap(6)
        content.add(text("主密码至少 8 个字符，用于保护本机笔记。", 14, Faded))
    }
    content.gap(18)
    val password = field("主密码", secret = true)
    val eye = iconButton("eye", "显示密码") {}
    fun reveal(visible: Boolean) {
        if (visible == eye.isSelected) return
        val start = password.selectionStart.coerceIn(0, password.text.length)
        val end = password.selectionEnd.coerceIn(0, password.text.length)
        // Change only rendering. Keep the password input type and IME privacy flags.
        password.transformationMethod = if (visible) null else PasswordTransformationMethod.getInstance()
        password.setSelection(start, end)
        eye.isSelected = visible
        eye.contentDescription = if (visible) "隐藏密码" else "显示密码"
        eye.stateDescription = if (visible) "密码可见" else "密码已隐藏"
    }
    eye.setOnClickListener { reveal(!eye.isSelected) }
    val hideOnBlur = ViewTreeObserver.OnWindowFocusChangeListener { if (!it) reveal(false) }
    password.addOnAttachStateChangeListener(object : View.OnAttachStateChangeListener {
        override fun onViewAttachedToWindow(view: View) {
            view.viewTreeObserver.addOnWindowFocusChangeListener(hideOnBlur)
        }
        override fun onViewDetachedFromWindow(view: View) {
            val observer = view.viewTreeObserver
            if (observer.isAlive) observer.removeOnWindowFocusChangeListener(hideOnBlur)
            password.text.clear()
        }
    })
    content.add(row().apply {
        add(password, 1f)
        gap(8)
        add(eye)
    })
    val hint = text("", 14, Danger).apply {
        accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE
    }
    content.add(hint)
    val proceed = button(if (existing) "解锁" else "创建资料库", true) {}.apply {
        minHeight = dp(50)
        textSize = 16f
    }
    val alternate = button(if (existing) "使用离线恢复码" else "从备份或 S3 恢复") {
        reveal(false)
        if (existing) recoverPassword() else showRestore()
    }
    val biometric = button("使用生物识别解锁") { reveal(false); biometricLogin() }
    val controls = listOf(proceed, alternate, biometric, password, eye)
    content.add(proceed)
    if (existing && biometricEnabled) {
        content.gap()
        content.add(biometric)
    }
    content.gap()
    content.add(alternate)
    proceed.setOnClickListener {
        reveal(false)
        val secret = password.text.toString()
        if (secret.isEmpty() || !existing && secret.codePointCount(0, secret.length) < 8) {
            hint.text = if (existing) "请输入密码" else "密码至少需要 8 个字符"
            return@setOnClickListener
        }
        hint.text = if (existing) "正在验证…" else "正在创建…"
        hint.setTextColor(Faded)
        controls.forEach { it.isEnabled = false }
        val op = if (existing) "unlock" else "create"
        request(json("op" to op, "password" to secret), {
            controls.forEach { it.isEnabled = true }
            hint.text = it
            hint.setTextColor(Danger)
        }) { reply ->
            password.text.clear()
            if (existing) loginComplete() else {
                invalidateBiometric()
                val recovery = reply.str("recoveryCode")
                scheduleIdleLock()
                showDialog(AlertDialog.Builder(this).setTitle("保存离线恢复码")
                    .setMessage("$recovery\n\n请抄下恢复码并与设备分开保管。它能重设主密码，无法代替单篇笔记密码。")
                    .setCancelable(false)
                    .setPositiveButton("已保存，进入岁笺") { _, _ -> loginComplete() })
            }
        }
    }
    password.setOnEditorActionListener { _, action, _ ->
        if (action == EditorInfo.IME_ACTION_DONE && proceed.isEnabled) proceed.performClick() else false
    }
}

private fun MainActivity.recoverPassword() {
    val panel = column(20)
    val code = field("离线恢复码", secret = true)
    val first = field("新主密码", secret = true)
    val repeat = field("再次输入新主密码", secret = true)
    val error = text("", 14, Danger)
    panel.add(text("验证恢复码后重设本机主密码。原有单篇密码保持不变。", 14, Faded))
    listOf(code, first, repeat).forEach { panel.gap(); panel.add(it) }
    panel.add(error)
    val dialog = showDialog(AlertDialog.Builder(this).setTitle("使用离线恢复码")
        .setView(ScrollView(this).apply { addView(panel) })
        .setNegativeButton("取消", null).setPositiveButton("重设密码", null))
    val proceed = dialog.getButton(AlertDialog.BUTTON_POSITIVE)
    proceed.setOnClickListener {
        val secret = first.text.toString()
        if (code.text.isBlank() || secret.codePointCount(0, secret.length) < 8 || secret != repeat.text.toString()) {
            error.text = "请填写恢复码，并输入两次相同的新密码，至少 8 个字符。"
            return@setOnClickListener
        }
        fun busy(value: Boolean) {
            listOf(code, first, repeat, proceed, dialog.getButton(-2)).forEach { it.isEnabled = !value }
            dialog.setCancelable(!value)
        }
        busy(true)
        request(json("op" to "recover", "code" to code.text.toString().trim(), "newPassword" to secret),
            { busy(false); error.text = it }) {
            invalidateBiometric()
            dialog.dismiss()
            loginComplete()
        }
    }
}
