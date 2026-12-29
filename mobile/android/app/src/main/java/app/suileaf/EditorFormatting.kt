package app.suileaf

/** 工具栏、长按和鼠标菜单共用同一组 Markdown 操作。 */
internal enum class EditorFormat(
    val title: String,
    val prefix: String,
    val suffix: String = "",
    val sample: String,
    val block: Boolean = false,
) {
    HEADING("标题", "## ", sample = "小标题", block = true),
    BOLD("加粗", "**", "**", "重点"),
    ITALIC("斜体", "*", "*", "文字"),
    HIGHLIGHT("高亮", "==", "==", "高亮"),
    TASK("待办", "- [ ] ", sample = "事项", block = true),
    LIST("列表", "- ", sample = "内容", block = true),
    QUOTE("引用", "> ", sample = "引用", block = true),
    TABLE("Markdown 表格", "| 项目 | ", " |\n| --- | --- |\n|  |  |\n", "内容", true),
    LINK("链接", "[", "](https://)", "名称"),
    CODE("代码", "`", "`", "code"),
    CODE_BLOCK("代码块", "```\n", "\n```", "code", true),
    STRIKE("删除线", "~~", "~~", "删除"),
}

/** 原生浮动栏收起时可能清空选区。仅持有偏移量，正文改变后旧位置立即失效。 */
internal data class EditorTarget(val anchor: Int, val caret: Int, val revision: Long) {
    fun validFor(length: Int, serial: Long) =
        serial == revision && anchor in 0..length && caret in 0..length

    fun shortcuts() = if (anchor == caret) {
        listOf(EditorFormat.HEADING, EditorFormat.TASK, EditorFormat.LIST)
    } else {
        listOf(EditorFormat.BOLD, EditorFormat.HIGHLIGHT, EditorFormat.LINK)
    }

    fun edit(source: CharSequence, serial: Long, format: EditorFormat): MarkdownEdit? {
        if (!validFor(source.length, serial)) return null
        return markdownEdit(source, anchor, caret, format.prefix, format.suffix, format.sample, format.block)
    }
}
