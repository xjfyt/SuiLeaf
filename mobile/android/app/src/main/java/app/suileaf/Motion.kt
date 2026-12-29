package app.suileaf

import android.animation.ValueAnimator
import android.view.View
import android.view.animation.PathInterpolator
import android.widget.Button

/** Bounded displacements use logical pixels so full-width rows do not squeeze text sideways. */
internal object Motion {
    fun compression(spanDp: Float): Float =
        if (spanDp <= 0f) 1f else 1f - minOf(.055f, 2.5f / spanDp)

    fun arrivalDistance(writing: Boolean, enabled: Boolean) =
        if (writing || !enabled) 0f else 7f

    fun direction(expanded: Boolean) = if (expanded) 90f else 0f

    fun selectionOffset(origin: Int, width: Int, hostWidth: Int) =
        origin.coerceIn(0, (hostWidth - width).coerceAtLeast(0)).toFloat()
}

private val settle by lazy { PathInterpolator(.18f, .8f, .2f, 1f) }
private val release by lazy { PathInterpolator(.22f, .98f, .32f, 1.09f) }

/** Allocate press animation only on actual interaction. Native touch and click handling remain intact. */
internal open class GlassButton(host: MainActivity) : Button(host) {
    private var interacted = false

    override fun setPressed(pressed: Boolean) {
        val changed = isPressed != pressed
        super.setPressed(pressed)
        if (!changed || !isAttachedToWindow) return
        interacted = true
        if (!ValueAnimator.areAnimatorsEnabled()) {
            animate().cancel()
            scaleX = 1f
            scaleY = 1f
            return
        }
        val density = resources.displayMetrics.density
        animate()
            .scaleX(if (pressed) Motion.compression(width / density) else 1f)
            .scaleY(if (pressed) Motion.compression(height / density) else 1f)
            .setDuration(if (pressed) 90L else 225L)
            .setInterpolator(if (pressed) settle else release)
    }

    override fun onDetachedFromWindow() {
        super.onDetachedFromWindow()
        if (interacted) {
            interacted = false
            animate().cancel()
            scaleX = 1f
            scaleY = 1f
        }
    }
}

/** Animate only the incoming view. Never snapshot the outgoing page, even for a crossfade. */
internal fun View.enterMotion(writing: Boolean) {
    val enabled = ValueAnimator.areAnimatorsEnabled()
    translationY = Motion.arrivalDistance(writing, enabled) * resources.displayMetrics.density
    if (!enabled) {
        if (alpha != 1f) animate().cancel()
        alpha = 1f
        return
    }
    alpha = if (writing) .86f else .72f
    animate().translationY(0f).alpha(1f).setInterpolator(settle)
        .setDuration(if (writing) 125L else 210L)
}

/** Only the chevron being toggled turns. Redrawing other rows preserves their final state. */
internal fun View.turnDisclosure(expanded: Boolean, toggled: Boolean) {
    val end = Motion.direction(expanded)
    if (!toggled || !ValueAnimator.areAnimatorsEnabled()) {
        rotation = end
        return
    }
    rotation = Motion.direction(!expanded)
    animate().rotation(end).setInterpolator(settle).setDuration(180L)
}

/** Reuse one highlight across all categories and retarget it on rapid taps. */
internal fun View.placeHighlight(target: View, track: View, glide: Boolean) {
    if (target.width <= 0 || target.height <= 0) return
    val offset = Motion.selectionOffset(target.left, target.width, track.width)
    val params = layoutParams
    if (params.width != target.width || params.height != target.height) {
        params.width = target.width
        params.height = target.height
        layoutParams = params
    }
    val move = glide && isLaidOut && visibility == View.VISIBLE && ValueAnimator.areAnimatorsEnabled()
    visibility = View.VISIBLE
    if (move) animate().translationX(offset).setDuration(200L).setInterpolator(settle)
    else {
        animate().cancel()
        translationX = offset
    }
}
