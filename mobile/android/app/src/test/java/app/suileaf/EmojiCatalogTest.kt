package app.suileaf

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class EmojiCatalogTest {
    private val catalog = EmojiCatalog.read(sequenceOf(
        "\uFEFF自然\t🌷\t花 tulip",
        "旅行\t🏳️‍🌈\t彩虹旗 rainbow",
        "常用\t🌷\t郁金香 tulip",
        "常用\t👩🏽‍💻\t程序员 developer",
        "自然\t🍃\t叶子 leaf",
        "自然\t🍃\t新芽 sprout"
    ))

    @Test fun commonFirstAndBlankQueryStaysInSection() {
        assertEquals(listOf("常用", "自然", "旅行"), catalog.categories)
        assertEquals(listOf("🌷", "🍃"), catalog.search("自然", "  ").map { it.glyph })
        assertTrue(catalog.search("不存在", "").isEmpty())
    }

    @Test fun crossCategorySearchKeepsAliasesAndReturnsOneGlyph() {
        assertEquals(listOf("🌷"), catalog.search("旅行", "TuLiP").map { it.glyph })
        assertEquals("🍃", catalog.search("常用", " 自然   SPROUT ").single().glyph)
        assertEquals("🌷", catalog.search("旅行", "花").single().glyph)
        assertTrue(catalog.search("常用", "彩虹 叶子").isEmpty())
    }

    @Test fun exactGlyphSurvivesSkinToneJoinersAndVariationSelectors() {
        assertEquals("👩🏽‍💻", catalog.search("自然", "👩🏽‍💻").single().glyph)
        assertEquals("🏳️‍🌈", catalog.search("常用", "旅行").single().glyph)
    }

    @Test fun malformedRowsAreSkippedWithoutLosingLaterIcons() {
        val parsed = EmojiCatalog.read(sequenceOf(
            "", "无分隔符", "\t🎒\t书包", "物品\t\t书包", "物品\t🎒\t ", "物品\t🎒\t书\t包",
            "物品\t\uFFFD\t损坏", "符号\t 1️⃣ \t 数字 one "
        ))
        assertEquals(listOf("符号"), parsed.categories)
        assertEquals(EmojiEntry("符号", "1️⃣", "数字 one"), parsed.search("符号", "").single())
        assertTrue(EmojiCatalog.read(emptySequence()).categories.isEmpty())
    }
}
