package app.suileaf

import android.graphics.Canvas
import android.graphics.LinearGradient
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RadialGradient
import android.graphics.Shader
import android.graphics.Typeface
import android.view.Gravity
import android.widget.FrameLayout

/** Shared lock-screen motifs, laid out for the short mobile header. No bitmap or offscreen buffer. */
internal class LoginLandscape(host: MainActivity) : FrameLayout(host) {
    private val ink = Paint(Paint.ANTI_ALIAS_FLAG)
    private val path = Path()
    private val night = darkMode
    private fun tone(daylight: Long, moonlight: Long) = (if (night) moonlight else daylight).toInt()

    private val sky = LinearGradient(
        0f, 0f, 0f, 198f, intArrayOf(Paper, tone(0xffe7f5ff, 0xff051336), tone(0xfffff7e9, 0xff285282)),
        null, Shader.TileMode.CLAMP
    )
    private val lake = LinearGradient(
        0f, 197f, 0f, 300f, intArrayOf(tone(0xffe0f3ff, 0xff204476), tone(0xffb9dffa, 0xff0e2854), Paper),
        null, Shader.TileMode.CLAMP
    )
    private val glow = RadialGradient(
        0f, 0f, 86f, tone(0x9affd898, 0x8c73caff), tone(0x00ffdaaa, 0x002368cb), Shader.TileMode.CLAMP
    )
    private val sun = LinearGradient(
        0f, -31f, 0f, 31f, tone(0xffffac6e, 0xffeaf7ff), tone(0xffffd591, 0xff98d6ff), Shader.TileMode.CLAMP
    )

    init {
        setWillNotDraw(false)
        isSaveEnabled = false
        val brand = host.column()
        brand.add(host.text("岁笺", 34, Pine).apply {
            typeface = Typeface.SERIF
            letterSpacing = 0.10f
            gravity = Gravity.CENTER
            isAccessibilityHeading = true
        })
        brand.add(host.text("SUILEAF", 11, Pine, true).apply {
            gravity = Gravity.CENTER
            letterSpacing = 0.24f
            importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
        })
        addView(brand, LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT).apply {
            marginStart = host.dp(28)
            topMargin = host.dp(18)
        })
    }

    private fun fill(canvas: Canvas, color: Int) {
        path.close()
        ink.color = color
        canvas.drawPath(path, ink)
        path.rewind()
    }

    override fun onDraw(canvas: Canvas) {
        super.onDraw(canvas)
        if (width == 0 || height == 0) return
        val sx = width / 420f
        val sy = height / 300f
        val fit = minOf(sx, sy)
        val saved = canvas.save()
        canvas.scale(sx, sy)
        ink.shader = sky
        canvas.drawRect(0f, 0f, 420f, 198f, ink)
        canvas.save()
        canvas.translate(287f, 110f)
        // Keep the sun circular even in a narrow landscape pane.
        canvas.scale(fit / sx, fit / sy)
        ink.shader = glow
        canvas.drawCircle(0f, 0f, 86f, ink)
        ink.shader = sun
        canvas.drawCircle(0f, 0f, 31f, ink)
        ink.shader = null
        path.moveTo(-91f, 9f)
        path.quadTo(-66f, 7f, -62f, 5f)
        path.quadTo(-51f, -1f, -39f, 6f)
        path.lineTo(7f, 9f)
        fill(canvas, tone(0xdffff9ed, 0xa44974a4))
        canvas.restore()
        if (night) {
            ink.color = 0xc2ecf7ff.toInt()
            canvas.drawCircle(173f, 79f, 1f, ink)
            canvas.drawCircle(205f, 45f, 1.3f, ink)
            canvas.drawCircle(249f, 34f, .8f, ink)
            canvas.drawCircle(343f, 60f, 1.4f, ink)
            canvas.drawCircle(380f, 85f, .8f, ink)
        } else {
            bird(canvas, 180f, 68f, 0.86f)
            bird(canvas, 201f, 57f, 1f)
            bird(canvas, 215f, 74f, 0.58f)
        }
        hills(canvas)
        ink.shader = lake
        canvas.drawRect(0f, 197f, 420f, 300f, ink)
        ink.shader = null
        ink.color = tone(0xdafff2ce, 0xadaadfff)
        for (index in 0..8) {
            val spread = if (index % 3 == 0) 23f else 12f
            val mid = 287f + (index * 7 % 13 - 6)
            val y = 199f + index * 2.4f + index * index * 0.45f
            canvas.drawOval(mid - spread, y, mid + spread, y + 1.4f, ink)
        }
        path.moveTo(326f, 215f)
        path.cubicTo(365f, 210f, 386f, 187f, 420f, 184f)
        path.lineTo(420f, 215f)
        fill(canvas, tone(0xff27659e, 0xff031633))
        pine(canvas, 371f, 205f, 17f)
        pine(canvas, 383f, 201f, 24f)
        pine(canvas, 393f, 197f, 16f)
        pine(canvas, 404f, 193f, 30f)
        pine(canvas, 418f, 189f, 23f)
        canvas.translate(154f, 232f)
        canvas.scale(fit / sx, fit / sy)
        boat(canvas)
        canvas.restoreToCount(saved)
    }

    private fun bird(canvas: Canvas, x: Float, y: Float, size: Float) {
        canvas.save()
        canvas.translate(x, y)
        canvas.scale(size, size)
        path.moveTo(-9f, -2f)
        path.quadTo(-4f, -3f, 0f, 0f)
        path.quadTo(3f, -5f, 9f, -5f)
        path.quadTo(3f, -3f, 0f, 2f)
        path.quadTo(-4f, -1f, -9f, -2f)
        fill(canvas, 0xff5b8bb7.toInt())
        canvas.restore()
    }

    private fun hills(canvas: Canvas) {
        path.moveTo(0f, 134f)
        path.cubicTo(60f, 161f, 78f, 161f, 143f, 123f)
        path.cubicTo(178f, 103f, 195f, 155f, 253f, 155f)
        path.cubicTo(321f, 155f, 332f, 118f, 358f, 125f)
        path.quadTo(374f, 130f, 420f, 96f)
        path.lineTo(420f, 198f)
        path.lineTo(0f, 198f)
        fill(canvas, tone(0xffc9e6f9, 0xff2a5183))
        path.moveTo(86f, 198f)
        path.cubicTo(139f, 188f, 201f, 143f, 227f, 159f)
        path.cubicTo(302f, 201f, 337f, 134f, 420f, 120f)
        path.lineTo(420f, 198f)
        fill(canvas, tone(0xffa0d2f6, 0xff1d4074))
        path.moveTo(0f, 119f)
        path.cubicTo(38f, 128f, 64f, 159f, 100f, 155f)
        path.cubicTo(152f, 149f, 155f, 192f, 249f, 198f)
        path.lineTo(0f, 198f)
        fill(canvas, tone(0xff73b4e8, 0xff143566))
        path.moveTo(233f, 198f)
        path.cubicTo(320f, 192f, 339f, 174f, 381f, 164f)
        path.quadTo(406f, 158f, 420f, 142f)
        path.lineTo(420f, 198f)
        fill(canvas, tone(0xff5e9dd6, 0xff0d2852))
        path.moveTo(0f, 145f)
        path.cubicTo(53f, 151f, 51f, 192f, 180f, 198f)
        path.lineTo(0f, 198f)
        fill(canvas, tone(0xff4384c0, 0xff071e42))
    }

    private fun pine(canvas: Canvas, x: Float, y: Float, size: Float) {
        canvas.save()
        canvas.translate(x, y)
        canvas.scale(size, size)
        path.moveTo(-0.25f, 0f)
        path.lineTo(-0.09f, -0.4f)
        path.lineTo(-0.15f, -0.36f)
        path.lineTo(0f, -1f)
        path.lineTo(0.17f, -0.36f)
        path.lineTo(0.08f, -0.4f)
        path.lineTo(0.25f, 0f)
        fill(canvas, tone(0xff27659e, 0xff031633))
        canvas.restore()
    }

    private fun boat(canvas: Canvas) {
        ink.color = tone(0xff84bade, 0xff3874ae)
        canvas.drawOval(-50f, 5f, 42f, 7f, ink)
        canvas.drawOval(-21f, 9f, 15f, 10f, ink)
        path.moveTo(-13f, 0f)
        path.quadTo(-13f, -10f, -7f, -10f)
        path.lineTo(5f, -10f)
        path.lineTo(8f, 0f)
        fill(canvas, tone(0xffdbab69, 0xff89bce5))
        path.moveTo(1f, 0f)
        path.cubicTo(1f, -13f, 9f, -13f, 9f, 0f)
        path.close()
        path.moveTo(-29f, -3f)
        path.quadTo(-6f, 2f, 25f, -2f)
        path.lineTo(19f, 3f)
        path.lineTo(-19f, 3f)
        path.quadTo(-26f, 3f, -29f, -3f)
        path.moveTo(15f, -10f)
        path.lineTo(16f, -11f)
        path.lineTo(29f, 5f)
        path.lineTo(28f, 5f)
        fill(canvas, tone(0xff145494, 0xff000c18))
    }
}
