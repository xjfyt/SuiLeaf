package app.suileaf

/**
 * A component never owns an editor or its contents. The only return targets
 * are an ordinary record ID for a fresh read or the location of an empty page.
 */
internal sealed interface WritingLocation {
    class Document(val id: String) : WritingLocation
    class Blank(
        val path: String = "", val date: String = "", val placement: DraftPlacement? = null
    ) : WritingLocation

    companion object {
        fun capture(
            id: String, path: String = "", date: String = "", isProtected: Boolean = false,
            placement: DraftPlacement? = null
        ): WritingLocation = when {
            isProtected -> Blank()
            id.isNotBlank() -> Document(id)
            else -> Blank(path, date, placement)
        }
    }
}
