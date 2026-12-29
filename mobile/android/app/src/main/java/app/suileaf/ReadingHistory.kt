package app.suileaf

import java.util.regex.Pattern

/** UTF-16 offsets in the saved editor text, never a reference to the editor or its contents. */
internal data class ReadingPosition(
    val start: Int = 0, val end: Int = 0, val scrollY: Int = 0, val preview: Boolean = false
) {
    fun safeFor(text: CharSequence): ReadingPosition {
        val a = start.coerceIn(0, text.length)
        val b = end.coerceIn(0, text.length)
        // Expand a partial selection to glyph boundaries. A caret stays collapsed.
        val anchor = boundary(text, a, after = a >= b)
        val caret = if (a == b) anchor else boundary(text, b, after = b > a)
        return ReadingPosition(anchor, caret, scrollY.coerceAtLeast(0), preview)
    }

    private companion object {
        private const val CONTEXT = 64
        val glyph = runCatching { Pattern.compile("\\X") }.getOrNull()

        fun boundary(text: CharSequence, offset: Int, after: Boolean): Int {
            if (offset !in 1 until text.length) return offset
            // A long imported note must not be scanned or copied on the UI thread.
            val from = maxOf(0, offset - CONTEXT)
            val to = offset + minOf(CONTEXT, text.length - offset)
            val glyphs = glyph?.matcher(text.subSequence(from, to))
            while (glyphs != null && glyphs.find()) {
                if (from + glyphs.end() <= offset) continue
                if (from + glyphs.start() == offset) return offset
                if (from + glyphs.start() > offset) break
                val edge = from + if (after) glyphs.end() else glyphs.start()
                if ((edge != from || from == 0) && (edge != to || to == text.length)) return edge
                break
            }
            // Unknown cluster support or a glyph longer than our bounded window.
            if (text[offset - 1].isHighSurrogate() && text[offset].isLowSurrogate()) {
                return if (after) offset + 1 else offset - 1
            }
            return offset
        }
    }
}

/** One UI-thread session. A background read can only consume its target after a successful recheck. */
internal class ReadingHistory(private val capacity: Int = 64) {
    private data class Entry(val id: String, val rev: String, val position: ReadingPosition? = null)
    class Plan internal constructor(
        val id: String, val rev: String, internal val forward: Boolean, internal val generation: Any
    )

    init { require(capacity > 0) }

    private var owner = ""
    private var generation = Any()
    private var current: Entry? = null
    private val past = ArrayDeque<Entry>()
    private val future = ArrayDeque<Entry>()
    val canBack get() = past.isNotEmpty()
    val canForward get() = future.isNotEmpty()

    /** Blank drafts and protected pages have no entry, but can return to the last public page. */
    fun visit(vault: String, id: String, rev: String, privateNote: Boolean = false): ReadingPosition? {
        if (vault != owner || vault.isBlank()) {
            clear()
            if (vault.isBlank()) return null
            owner = vault
        }
        generation = Any()
        if (privateNote || id.isBlank() || rev.isBlank()) {
            if (privateNote) forget(id)
            current?.let(past::addLast)
            current = null
            return null
        }
        if (current?.id != id) {
            current?.let(past::addLast)
            current = if (past.lastOrNull()?.id == id) past.removeLast() else null
            future.clear()
            while (past.size >= capacity) past.removeFirst()
        }
        if (current?.rev != rev) remember(Entry(id, rev))
        return current?.position
    }

    /** Called after the editor has flushed. A local save may have advanced its revision. */
    fun capture(vault: String, id: String, rev: String, position: ReadingPosition): Boolean {
        if (vault != owner || current?.id != id || rev.isBlank()) return false
        val next = Entry(id, rev, position)
        if (next != current) remember(next)
        return true
    }

    private fun remember(next: Entry) {
        // Revisiting a note after editing it must not request its old revision or reuse old offsets.
        if (current?.rev != next.rev) {
            for (stack in listOf(past, future)) {
                for (i in stack.indices) {
                    val visit = stack[i]
                    if (visit.id == next.id && visit.rev != next.rev) stack[i] = next.copy(position = null)
                }
            }
        }
        current = next
        generation = Any()
    }

    fun plan(vault: String, forward: Boolean): Plan? {
        if (vault != owner) return null
        val target = (if (forward) future else past).lastOrNull() ?: return null
        return Plan(target.id, target.rev, forward, generation)
    }

    /** A confirmed unavailable target can be skipped, but a late failure cannot alter a newer stack. */
    fun discard(plan: Plan, vault: String): Boolean {
        if (vault != owner || plan.generation !== generation) return false
        forget(plan.id)
        return true
    }

    /** The host checks note kind, deletion and conflict flags on the fresh read before committing. */
    fun commit(plan: Plan, vault: String, id: String, rev: String, privateNote: Boolean = false): Boolean {
        if (privateNote || vault != owner || plan.generation !== generation ||
            plan.id != id || plan.rev != rev) return false
        val source = if (plan.forward) future else past
        val destination = if (plan.forward) past else future
        val target = source.lastOrNull() ?: return false
        if (target.id != id || target.rev != rev) return false
        current?.let(destination::addLast)
        current = source.removeLast()
        if (destination.lastOrNull()?.id == id) destination.removeLast()
        generation = Any()
        return true
    }

    /** Remove every visit to a deleted or newly protected note, merging adjacent duplicates. */
    fun forget(id: String) {
        if (current?.id == id) current = null
        for (stack in listOf(past, future)) {
            var nearer = current?.id
            for (i in stack.lastIndex downTo 0) {
                val target = stack[i].id
                if (target == id || target == nearer) stack.removeAt(i)
                else nearer = target
            }
        }
        generation = Any()
    }

    fun clear() {
        current = null
        past.clear()
        future.clear()
        owner = ""
        generation = Any()
    }
}
