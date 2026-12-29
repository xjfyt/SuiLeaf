package app.suileaf

import android.graphics.Canvas
import android.graphics.ColorFilter
import android.graphics.Paint
import android.graphics.Path
import android.graphics.PixelFormat
import android.graphics.drawable.Drawable

/** Shared 24-unit grid. Paths stay vector-sharp at any device density. */
internal fun MainActivity.lineIcon(icon: String, size: Int = 22, color: Int = Pine): Drawable =
    StrokeIcon(icon, dp(size), color)

private class StrokeIcon(icon: String, private val side: Int, color: Int) : Drawable() {
    private val ink = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        this.color = color
        style = Paint.Style.STROKE
        strokeWidth = 1.72f
        strokeCap = Paint.Cap.ROUND
        strokeJoin = Paint.Join.ROUND
    }
    private val shape = symbol(icon)
    init { setBounds(0, 0, side, side) }

    override fun getIntrinsicWidth() = side
    override fun getIntrinsicHeight() = side
    @Suppress("OVERRIDE_DEPRECATION")
    override fun getOpacity() = PixelFormat.TRANSLUCENT
    override fun setAlpha(alpha: Int) { ink.alpha = alpha; invalidateSelf() }
    override fun setColorFilter(filter: ColorFilter?) { ink.colorFilter = filter; invalidateSelf() }
    override fun draw(canvas: Canvas) {
        val state = canvas.save()
        canvas.translate(bounds.left.toFloat(), bounds.top.toFloat())
        canvas.scale(bounds.width() / 24f, bounds.height() / 24f)
        canvas.drawPath(shape, ink)
        canvas.restoreToCount(state)
    }
}

private fun symbol(name: String) = Path().apply {
    fun line(vararg p: Int) {
        moveTo(p[0].toFloat(), p[1].toFloat())
        for (i in 2 until p.size step 2) lineTo(p[i].toFloat(), p[i + 1].toFloat())
    }
    fun ring(x: Float, y: Float, r: Float) = addCircle(x, y, r, Path.Direction.CW)
    fun box(l: Float, t: Float, r: Float, b: Float) = addRoundRect(l, t, r, b, 3f, 3f, Path.Direction.CW)
    when (name) {
        "back", "left" -> line(15, 5, 8, 12, 15, 19)
        "chevron", "right" -> line(9, 5, 16, 12, 9, 19)
        "up" -> { line(12, 20, 12, 4); line(5, 11, 12, 4, 19, 11) }
        "down" -> { line(12, 4, 12, 20); line(5, 13, 12, 20, 19, 13) }
        "plus" -> { line(4, 12, 20, 12); line(12, 4, 12, 20) }
        "close" -> { line(5, 5, 19, 19); line(5, 19, 19, 5) }
        "check" -> line(4, 12, 9, 17, 20, 6)
        "search" -> { ring(10f, 10f, 7f); line(15, 15, 21, 21) }
        "undo", "redo" -> {
            if (name == "undo") {
                line(8, 5, 3, 10, 8, 15); line(3, 10, 14, 10)
                quadTo(21f, 10f, 21f, 18f)
            } else {
                line(16, 5, 21, 10, 16, 15); line(21, 10, 10, 10)
                quadTo(3f, 10f, 3f, 18f)
            }
        }
        "today" -> {
            arcTo(6f, 9f, 18f, 21f, 180f, 180f, true)
            line(2, 15, 22, 15); line(6, 19, 18, 19)
            line(12, 3, 12, 5); line(4, 6, 6, 8); line(20, 6, 18, 8)
        }
        "calendar" -> {
            box(3f, 5f, 21f, 21f); line(3, 10, 21, 10)
            line(8, 3, 8, 7); line(16, 3, 16, 7)
            ring(8f, 15.5f, 0.48f); ring(12f, 15.5f, 0.48f); ring(16f, 15.5f, 0.48f)
        }
        "table" -> {
            box(2.5f, 4f, 21.5f, 20f)
            line(3, 9, 21, 9); line(3, 14, 21, 14); line(10, 9, 10, 20)
        }
        "note" -> {
            box(4f, 2.5f, 20f, 21.5f)
            line(8, 8, 16, 8); line(8, 12, 16, 12); line(8, 16, 13, 16)
        }
        "settings" -> {
            ring(12f, 12f, 3.2f)
            // Six soft lobes with a circular hub.
            val stops = intArrayOf(-25, -14, 14, 25)
            for (n in 0 until 6) for (i in stops.indices) {
                val angle = Math.toRadians(60.0 * n + stops[i])
                val radius = if (i == 0 || i == 3) 8.3 else 10.0
                val x = (12 + radius * kotlin.math.cos(angle)).toFloat()
                val y = (12 + radius * kotlin.math.sin(angle)).toFloat()
                if (n == 0 && i == 0) moveTo(x, y) else lineTo(x, y)
            }
            close()
        }
        "image" -> {
            box(2.5f, 3f, 21.5f, 21f)
            ring(8f, 9f, 1.65f); line(3, 18, 9, 13, 13, 17, 18, 11, 21, 15)
        }
        "eye" -> {
            moveTo(2f, 12f); cubicTo(7f, 3f, 17f, 3f, 22f, 12f)
            cubicTo(17f, 21f, 7f, 21f, 2f, 12f); close(); ring(12f, 12f, 3.3f)
        }
        "edit" -> {
            line(4, 16, 16, 4)
            quadTo(18f, 2f, 20f, 4f); quadTo(22f, 6f, 20f, 8f)
            lineTo(8f, 20f); lineTo(3f, 21f); close()
            line(14, 6, 18, 10)
        }
        "link" -> {
            line(8, 16, 16, 8)
            moveTo(10f, 6f); cubicTo(19f, -4f, 28f, 5f, 17f, 14f)
            moveTo(14f, 18f); cubicTo(5f, 28f, -4f, 19f, 7f, 10f)
        }
        "folder" -> {
            line(3, 8, 3, 6); quadTo(3f, 4f, 5f, 4f)
            lineTo(9f, 4f); lineTo(12f, 7f); lineTo(19f, 7f)
            quadTo(21f, 7f, 21f, 9f); lineTo(21f, 17f)
            quadTo(21f, 20f, 18f, 20f); lineTo(6f, 20f)
            quadTo(3f, 20f, 3f, 17f); close(); line(3, 10, 21, 10)
        }
        "lock" -> {
            box(4f, 10f, 20f, 21f)
            line(7, 10, 7, 8); arcTo(7f, 3f, 17f, 13f, 180f, 180f, false)
            lineTo(17f, 10f); line(12, 14, 12, 17)
        }
        "trash" -> {
            line(3, 6, 21, 6); line(9, 6, 9, 3, 15, 3, 15, 6)
            line(5, 6, 6, 21, 18, 21, 19, 6); line(10, 10, 10, 17); line(14, 10, 14, 17)
        }
        "receipt" -> {
            line(5, 21, 5, 3, 19, 3, 19, 21, 15, 19, 12, 21, 9, 19); close()
            line(9, 8, 15, 8); line(9, 12, 15, 12)
        }
        "tag" -> { line(3, 3, 12, 3, 22, 13, 13, 22, 3, 12); close(); ring(8f, 8f, 1.1f) }
        "star" -> { line(12, 2, 15, 9, 22, 10, 17, 15, 18, 22, 12, 18, 6, 22, 7, 15, 2, 10, 9, 9); close() }
        "sync" -> {
            arcTo(4f, 4f, 20f, 20f, 195f, 150f, true); line(20, 4, 20, 10, 14, 10)
            arcTo(4f, 4f, 20f, 20f, 15f, 150f, true); line(4, 20, 4, 14, 10, 14)
        }
        "cloud" -> {
            moveTo(6f, 19f); cubicTo(0f, 19f, 0f, 11f, 5f, 10f)
            cubicTo(6f, 2f, 17f, 2f, 18f, 10f); cubicTo(24f, 10f, 24f, 19f, 18f, 19f); close()
        }
        "upload", "download" -> {
            line(4, 15, 4, 20, 20, 20, 20, 15); line(12, 3, 12, 15)
            if (name == "upload") line(7, 8, 12, 3, 17, 8) else line(7, 10, 12, 15, 17, 10)
        }
        "shield" -> {
            line(3, 6, 12, 2, 21, 6); quadTo(21f, 18f, 12f, 22f); quadTo(3f, 18f, 3f, 6f)
            line(8, 12, 11, 15, 16, 9)
        }
        "fingerprint" -> {
            arcTo(3f, 3f, 21f, 21f, 170f, 210f, true)
            moveTo(6f, 18f); cubicTo(8f, 16f, 4f, 7f, 12f, 7f)
            cubicTo(20f, 7f, 16f, 13f, 19f, 18f)
            moveTo(10f, 21f); cubicTo(13f, 16f, 10f, 11f, 12f, 11f)
            cubicTo(14f, 11f, 13f, 17f, 15f, 21f)
        }
        else -> { ring(5f, 12f, .78f); ring(12f, 12f, .78f); ring(19f, 12f, .78f) }
    }
}
