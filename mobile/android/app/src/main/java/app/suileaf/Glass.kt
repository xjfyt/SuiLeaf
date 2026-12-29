package app.suileaf

import android.graphics.Canvas
import android.graphics.ColorFilter
import android.graphics.LinearGradient
import android.graphics.Outline
import android.graphics.Paint
import android.graphics.PixelFormat
import android.graphics.Rect
import android.graphics.RectF
import android.graphics.Shader
import android.graphics.drawable.Drawable
import android.view.View

/**
 * A translucent surface with a cool edge, a white specular rim and a softer
 * inner reflection. Shaders change only when bounds change. No screenshots,
 * backdrop copies, bitmap caches or blur passes over private content.
 */
internal class Glass(
    private val radius: Float,
    private val density: Float,
    private val accent: Boolean
) : Drawable() {
    private val face = Paint(Paint.ANTI_ALIAS_FLAG)
    private val rim = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.STROKE
        strokeWidth = density * .83f
    }
    private val reflection = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.STROKE
        strokeWidth = density * 1.2f
    }
    private val outer = RectF()
    private val inner = RectF()
    private var curve = radius
    private var pressed = false

    override fun isStateful() = true

    override fun onStateChange(state: IntArray): Boolean {
        val down = android.R.attr.state_pressed in state && android.R.attr.state_enabled in state
        if (pressed == down) return false
        pressed = down
        invalidateSelf()
        return true
    }

    override fun onBoundsChange(bounds: Rect) {
        if (bounds.isEmpty) return
        outer.set(bounds)
        outer.inset(rim.strokeWidth / 2f, rim.strokeWidth / 2f)
        inner.set(outer)
        inner.inset(density * .93f, density * .93f)
        curve = minOf(radius, outer.height() / 2f, outer.width() / 2f).coerceAtLeast(0f)
        val base = when {
            accent -> intArrayOf(mix(Pine, 0xffffffff.toInt(), 7), Pine, mix(Pine, 0xff051336.toInt(), 9))
            darkMode -> intArrayOf(tint(mix(White, Pine, 8), 248), tint(White, 222), tint(White, 240))
            else -> intArrayOf(0xf8ffffff.toInt(), 0xe5f5faff.toInt(), 0xe5eff7ff.toInt())
        }
        face.shader = LinearGradient(0f, outer.top, 0f, outer.bottom, base,
            floatArrayOf(0f, .54f, 1f), Shader.TileMode.CLAMP)
        rim.shader = LinearGradient(outer.left, outer.top, outer.right, outer.bottom,
            intArrayOf(0x44ffffff, tint(Pine, 46), tint(Pine, 27), tint(Faded, 54)),
            null, Shader.TileMode.CLAMP)
        reflection.shader = LinearGradient(0f, inner.top, 0f, inner.bottom,
            if (accent || darkMode) intArrayOf(0x59ffffff, 0x08ffffff, 0x1affffff)
            else intArrayOf(0xffffffff.toInt(), 0x68ffffff, 0xa8ffffff.toInt()),
            floatArrayOf(0f, .64f, 1f), Shader.TileMode.CLAMP)
    }

    override fun getOutline(outline: Outline) {
        outline.setRoundRect(bounds, curve)
        outline.alpha = .64f
    }

    override fun draw(canvas: Canvas) {
        canvas.drawRoundRect(outer, curve, curve, face)
        canvas.drawRoundRect(outer, curve, curve, rim)
        val corner = (curve - density).coerceAtLeast(0f)
        // Keep optical feedback even when the system has disabled motion.
        reflection.strokeWidth = density * if (pressed) 2.1f else 1.2f
        canvas.drawRoundRect(inner, corner, corner, reflection)
    }

    override fun setAlpha(alpha: Int) {
        face.alpha = alpha
        rim.alpha = alpha
        reflection.alpha = alpha
        invalidateSelf()
    }
    override fun setColorFilter(filter: ColorFilter?) {
        face.colorFilter = filter
        rim.colorFilter = filter
        reflection.colorFilter = filter
        invalidateSelf()
    }
    @Suppress("OVERRIDE_DEPRECATION")
    override fun getOpacity() = PixelFormat.TRANSLUCENT
}

internal fun MainActivity.glass(radius: Int = 24, accent: Boolean = false): Drawable =
    Glass(dp(radius).toFloat(), resources.displayMetrics.density, accent)

internal fun View.softShadow(depth: Float) {
    elevation = resources.displayMetrics.density * depth
    outlineAmbientShadowColor = tint(Pine, 58)
    outlineSpotShadowColor = tint(Ink, 54)
}
