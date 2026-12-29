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
        super.onMeasure(widthMeasureSpec, heightMeasureSpec)
    }
}

internal fun MainActivity.renderContinue() {
    val panel = column(24).apply {
        gravity = Gravity.CENTER
        add(button("继续写作", true) { openLocal() })
        if (access.hasPassword) {
            gap()
            add(button("使用库密码") { renderLogin() })
        }
    }
    replaceContent(panel)
}

internal fun MainActivity.renderLogin() {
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
    content.add(text("解锁笔记库", 23, Ink, true).apply {
        isAccessibilityHeading = true
    })
    content.gap(18)
    val password = field("库密码", secret = true)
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
    val proceed = button("解锁", true) {}.apply {
        minHeight = dp(50)
        textSize = 16f
    }
    val alternate = button("使用离线恢复码") {
        reveal(false)
        recoverPassword()
    }
    val biometric = button(if (legacyBiometric) "使用生物识别" else "使用系统认证") {
        reveal(false)
        biometricLogin()
    }
    val controls = listOf(proceed, alternate, biometric, password, eye)
    content.add(proceed)
    if (access.systemEligible && biometricEnabled) {
        content.gap()
        content.add(biometric)
        // Prompt once per automatic unlock. Cancellation leaves the password form in place.
        biometric.post {
            if (biometric.isAttachedToWindow && biometric.hasWindowFocus() && password.text.isEmpty()) {
                biometricLogin(automatic = true)
            }
        }
    }
    content.gap()
    content.add(alternate)
    proceed.setOnClickListener {
        reveal(false)
        val secret = password.text.toString()
        if (secret.isEmpty()) {
            hint.text = "请输入库密码"
            return@setOnClickListener
        }
        hint.text = "正在验证…"
        hint.setTextColor(Faded)
        controls.forEach { it.isEnabled = false }
        request(json("op" to "unlock", "password" to secret), {
            controls.forEach { it.isEnabled = true }
            hint.text = it
            hint.setTextColor(Danger)
        }) {
            password.text.clear()
            loginComplete()
        }
    }
    password.setOnEditorActionListener { _, action, _ ->
        if (action == EditorInfo.IME_ACTION_DONE && proceed.isEnabled) proceed.performClick() else false
    }
}

private fun MainActivity.recoverPassword() {
    val panel = column(20)
    val code = field("离线恢复码", secret = true)
    val first = field("新库密码", secret = true)
    val repeat = field("再次输入新库密码", secret = true)
    val error = text("", 14, Danger)
    panel.add(text("验证恢复码后重设本机库密码。原有单篇密码保持不变。", 14, Faded))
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
