package app.suileaf

import android.graphics.Typeface
import android.text.SpannableStringBuilder
import android.text.Spanned
import android.text.style.BackgroundColorSpan
import android.text.style.ForegroundColorSpan
import android.text.style.QuoteSpan
import android.text.style.RelativeSizeSpan
import android.text.style.StrikethroughSpan
import android.text.style.StyleSpan
import android.text.style.TypefaceSpan
import android.text.style.UnderlineSpan
import kotlin.math.roundToInt

private val titleScale = floatArrayOf(1.55f, 1.35f, 1.2f, 1.12f, 1.06f, 1f)
private val heading = Regex("""^ {0,3}(#{1,6})(?:[ \t]+|$)(.*)$""")
private val item = Regex("""^(\s*)([-+*]|\d{1,9}[.)])\s+(?:\[([ xX])\]\s+)?(.*)$""")
private val fence = Regex("""^ {0,3}(`{3,}|~{3,}).*$""")
private val divider = Regex("""^ {0,3}(?:-{3,}|\*{3,}|_{3,})\s*$""")
private val separator = Regex(""":?-{3,}:?""")
private val cellBreak = Regex("""(?<!\\)\|""")

// Bounds on link labels and destinations keep malformed input cheap to display.
private val token = Regex(
    """\\[\\`*_~\[\]()|#>!]|""" +
        """`[^`]{1,4096}`|""" +
        """!?\[\[[^\]]{1,512}\]\]|""" +
        """!?\[[^\]]{0,512}\](?:\([^)]{0,2048}\)|\[[^\]]{0,512}\])|""" +
        """\*\*[^*]{1,2048}\*\*|__[^_]{1,2048}__|~~[^~]{1,2048}~~|==[^=]{1,2048}==|""" +
        """\*[^*]{1,2048}\*|(?<!\w)_[^_]{1,2048}_(?!\w)"""
)

private fun SpannableStringBuilder.styled(vararg spans: Any, write: () -> Unit) {
    val start = length
    write()
    if (length > start) spans.forEach { setSpan(it, start, length, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE) }
}

private fun SpannableStringBuilder.inlineText(line: String) {
    var last = 0
    for (match in token.findAll(line)) {
        append(line, last, match.range.first)
        val part = match.value
        val inner = part.substring(1, part.lastIndex)
        when {
            part.startsWith('\\') -> append(part.last())
            part.startsWith('`') -> styled(TypefaceSpan("monospace"), BackgroundColorSpan(Mist)) { append(inner) }
            part.startsWith("[[") || part.startsWith("![[") -> {
                val reference = part.substringAfter("[[").dropLast(2)
                val target = reference.substringBefore('|')
                val alias = reference.substringAfter('|', "")
                val label = when {
                    alias.isNotBlank() -> alias
                    target == "table:ledger" -> "收支表"
                    target.startsWith("table:") -> "数据表"
                    target.startsWith("block:") -> "引用段落"
                    else -> target
                }
                styled(ForegroundColorSpan(Pine), BackgroundColorSpan(Mist)) { append(" $label ") }
            }
            part.startsWith('[') || part.startsWith('!') -> {
                val label = part.substringAfter('[').substringBefore(']')
                if (part.startsWith('!')) {
                    styled(ForegroundColorSpan(Pine), BackgroundColorSpan(Mist)) {
                        append(" 〔图片〕").append(label).append(" ")
                    }
                } else {
                    styled(ForegroundColorSpan(Pine), UnderlineSpan()) { append(label.ifBlank { "链接" }) }
                }
            }
            part.startsWith("**") || part.startsWith("__") ->
                styled(StyleSpan(Typeface.BOLD)) { append(inner.drop(1).dropLast(1)) }
            part.startsWith("~~") -> styled(StrikethroughSpan()) { append(inner.drop(1).dropLast(1)) }
            part.startsWith("==") ->
                styled(BackgroundColorSpan(Mist)) { append(inner.drop(1).dropLast(1)) }
            else -> styled(StyleSpan(Typeface.ITALIC)) { append(inner) }
        }
        last = match.range.last + 1
    }
    append(line, last, line.length)
}

private fun tableCells(line: String): List<String> {
    val bare = line.trim().removePrefix("|")
    val body = if (bare.endsWith("\\|")) bare else bare.removeSuffix("|")
    return cellBreak.split(body).map { it.trim().replace("\\|", "|") }
}

// Android uses a fallback font for Han text even in monospace. Reserve two Latin cells for it.
private fun String.cellWidth(): Int {
    var width = 0
    var i = 0
    while (i < length) {
        val cp = codePointAt(i)
        width += when {
            Character.getType(cp) == Character.NON_SPACING_MARK.toInt() -> 0
            cp in 0x2e80..0x9fff || cp in 0xac00..0xd7af || cp in 0xf900..0xfaff ||
                cp in 0xff01..0xff60 || cp >= 0x1f000 -> 2
            else -> 1
        }
        i += Character.charCount(cp)
    }
    return width
}

private fun SpannableStringBuilder.table(lines: List<String>, first: Int): Int {
    if ('|' !in lines[first] || first + 1 >= lines.size || '|' !in lines[first + 1]) return first
    val delimiters = tableCells(lines[first + 1])
    if (delimiters.size > 64 || delimiters.any { !separator.matches(it) }) return first
    val header = tableCells(lines[first])
    if (header.size != delimiters.size) return first
    val rows = mutableListOf(header)
    var next = first + 2
    while (next < lines.size && '|' in lines[next]) {
        val row = tableCells(lines[next])
        if (row.size > header.size) break
        rows.add(row)
        next++
    }
    val widths = header.indices.map { col -> rows.maxOf { it.getOrNull(col)?.cellWidth() ?: 0 }.coerceAtMost(20) }
    styled(TypefaceSpan("monospace"), RelativeSizeSpan(0.91f)) {
        rows.forEachIndexed { index, cells ->
            if (index > 0) append('\n')
            val start = length
            cells.forEachIndexed { col, cell ->
                if (col > 0) append(" │ ")
                val gap = (widths[col] - cell.cellWidth()).coerceAtLeast(0)
                val left = when {
                    !delimiters[col].endsWith(':') -> 0
                    delimiters[col].startsWith(':') -> gap / 2
                    else -> gap
                }
                append(" ".repeat(left))
                inlineText(cell)
                append(" ".repeat(gap - left))
            }
            if (index == 0 && start < length) {
                setSpan(StyleSpan(Typeface.BOLD), start, length, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
                setSpan(ForegroundColorSpan(Pine), start, length, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
                setSpan(BackgroundColorSpan(Mist), start, length, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
            }
        }
    }
    return next
}

/** Local, non-interactive preview. No HTML, Intent, image loaders, or clickable URL spans. */
internal fun markdownPreview(markdown: String, density: Float): CharSequence {
    val lines = markdown.lines()
    val output = SpannableStringBuilder()
    var index = 0
    while (index < lines.size) {
        val line = lines[index]
        val start = fence.matchEntire(line)?.groupValues?.get(1)
        if (index > 0) output.append('\n')
        if (start != null) {
            val first = ++index
            output.styled(
                TypefaceSpan("monospace"), BackgroundColorSpan(Mist),
                ForegroundColorSpan(Ink), RelativeSizeSpan(0.92f)
            ) {
                while (index < lines.size) {
                    val code = lines[index]
                    val end = fence.matchEntire(code)?.groupValues?.get(1)
                    if (end != null && end.startsWith(start) && code.trim() == end) {
                        index++
                        break
                    }
                    if (index > first) output.append('\n')
                    output.append(code)
                    index++
                }
            }
            continue
        }
        val next = output.table(lines, index)
        if (next > index) {
            index = next
            continue
        }
        val title = heading.matchEntire(line)
        val bullet = item.matchEntire(line)
        when {
            title != null -> {
                val level = title.groupValues[1].length
                output.styled(
                    RelativeSizeSpan(titleScale[level - 1]), ForegroundColorSpan(if (level <= 2) Ink else Pine),
                    StyleSpan(Typeface.BOLD)
                ) {
                    output.inlineText(title.groupValues[2])
                }
            }
            divider.matches(line) -> output.styled(ForegroundColorSpan(Faded)) { output.append("────────────") }
            line.trimStart().startsWith('>') -> {
                output.styled(
                    QuoteSpan(Pine, (2 * density).roundToInt(), (12 * density).roundToInt()),
                    ForegroundColorSpan(Faded)
                ) {
                    output.inlineText(line.trimStart().drop(1).removePrefix(" "))
                }
            }
            bullet != null -> {
                val (indent, mark, task, content) = bullet.destructured
                val label = when (task.lowercase()) {
                    "x" -> "☑"
                    " " -> "☐"
                    else -> if (mark.length == 1) "•" else mark
                }
                output.append(indent).append(label).append("  ")
                output.inlineText(content)
            }
            else -> output.inlineText(line)
        }
        index++
    }
    return output
}
