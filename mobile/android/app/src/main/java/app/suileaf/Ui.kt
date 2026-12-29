package app.suileaf

import android.graphics.Typeface
import android.graphics.Canvas
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.RippleDrawable
import android.content.res.ColorStateList
import android.text.InputType
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.view.inputmethod.EditorInfo
import android.widget.Button
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.Space
import android.widget.TextView
import org.json.JSONArray
import org.json.JSONObject
import kotlin.math.roundToInt

internal fun json(vararg entries: Pair<String, Any?>): JSONObject =
    JSONObject().apply { entries.forEach { (key, value) -> if (value != null) put(key, value) } }

internal fun JSONArray?.objects(): List<JSONObject> =
    if (this == null) emptyList() else (0 until length()).mapNotNull { optJSONObject(it) }

internal fun JSONObject.str(key: String, fallback: String = ""): String =
    if (isNull(key)) fallback else optString(key, fallback)

internal fun MainActivity.dp(px: Int): Int = (resources.displayMetrics.density * px).roundToInt()

internal fun MainActivity.column(padding: Int = 0) = LinearLayout(this).apply {
    orientation = LinearLayout.VERTICAL
    val p = dp(padding)
    setPadding(p, p, p, p)
}

internal fun MainActivity.row() = LinearLayout(this).apply {
    orientation = LinearLayout.HORIZONTAL
    gravity = Gravity.CENTER_VERTICAL
}

internal fun MainActivity.surface(color: Int, radius: Int = 16, stroke: Int? = null) =
    GradientDrawable().apply {
        cornerRadius = dp(radius).toFloat()
        setColor(color)
        if (stroke != null) setStroke(dp(1), stroke)
    }

internal fun MainActivity.card() = column(16).apply {
    background = surface(White, 22, Border)
    softShadow(2f)
}

internal fun MainActivity.text(
    value: String, size: Int = 15, color: Int = Ink, bold: Boolean = false
) = TextView(this).apply {
    text = value
    textSize = size.toFloat()
    setTextColor(color)
    setLineSpacing(dp(2).toFloat(), 1.1f)
    if (bold) setTypeface(typeface, Typeface.BOLD)
    isSaveEnabled = false
}

private fun MainActivity.configureButton(
    control: Button, label: String, primary: Boolean, action: () -> Unit
) = control.apply {
        text = label
        isAllCaps = false
        setTextColor(if (primary) OnAccent else Pine)
        textSize = 14f
        setTypeface(typeface, Typeface.BOLD)
        minWidth = 0
        minimumWidth = 0
        minHeight = dp(44)
        minimumHeight = dp(44)
        gravity = Gravity.CENTER
        backgroundTintList = null
        stateListAnimator = null
        background = RippleDrawable(
            ColorStateList.valueOf(if (primary) tint(OnAccent, 54) else tint(Pine, 34)), glass(52, primary), null
        )
        setPadding(dp(14), dp(8), dp(14), dp(8))
        softShadow(if (primary) 3f else 1f)
        pressMotion()
        setOnClickListener { action() }
    }

internal fun MainActivity.button(label: String, primary: Boolean = false, action: () -> Unit): Button =
    configureButton(Button(this), label, primary, action)

internal fun MainActivity.iconButton(
    icon: String, description: String, primary: Boolean = false, action: () -> Unit
): Button {
    val glyph = lineIcon(icon, 21, if (primary) OnAccent else Pine)
    val control = object : Button(this) {
        override fun onDraw(canvas: Canvas) {
            super.onDraw(canvas)
            val state = canvas.save()
            canvas.translate((width - glyph.intrinsicWidth) / 2f, (height - glyph.intrinsicHeight) / 2f)
            glyph.draw(canvas)
            canvas.restoreToCount(state)
        }
    }
    return configureButton(control, "", primary, action).apply {
        contentDescription = description
        minWidth = dp(44)
        minimumWidth = dp(44)
        setPadding(0, 0, 0, 0)
    }
}

internal fun MainActivity.field(
    hint: String, value: String = "", secret: Boolean = false
) = EditText(this).apply {
    this.hint = hint
    isSaveEnabled = false
    importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS
    importantForContentCapture = View.IMPORTANT_FOR_CONTENT_CAPTURE_NO_EXCLUDE_DESCENDANTS
    isSingleLine = true
    if (secret) {
        inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_PASSWORD
        setTypeface(Typeface.DEFAULT)
    }
    imeOptions = EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING or EditorInfo.IME_ACTION_DONE
    setText(value)
    setTextColor(Ink)
    setHintTextColor(Faded)
    textSize = 16f
    minHeight = dp(48)
    background = surface(White, 16, Border)
    setPadding(dp(15), dp(12), dp(15), dp(12))
}

internal fun MainActivity.page(title: String, subtitle: String = ""): LinearLayout {
    val content = column(20)
    val scroll = ScrollView(this)
    scroll.addView(content, ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
    content.add(text(title, 31, Ink, true).apply { isAccessibilityHeading = true })
    if (subtitle.isNotEmpty()) {
        content.gap(3)
        content.add(text(subtitle, 14, Faded))
    }
    content.gap(18)
    replaceContent(scroll)
    return content
}

internal fun LinearLayout.add(view: View, weight: Float = 0f) {
    val horizontal = orientation == LinearLayout.HORIZONTAL
    val fill = ViewGroup.LayoutParams.MATCH_PARENT
    val wrap = ViewGroup.LayoutParams.WRAP_CONTENT
    val main = if (weight > 0f) 0 else wrap
    addView(view, LinearLayout.LayoutParams(
        if (horizontal) main else fill,
        if (horizontal) wrap else main,
        weight
    ))
}

internal fun LinearLayout.gap(size: Int = 10) {
    val pixels = (size * resources.displayMetrics.density).roundToInt()
    addView(Space(context), pixels, pixels)
}
