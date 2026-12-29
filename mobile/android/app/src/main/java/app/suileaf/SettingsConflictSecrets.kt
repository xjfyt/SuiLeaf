package app.suileaf

/** Scoped to a single preview. No password survives via an Activity or saved view state. */
internal class ConflictSecrets(
    default: CharSequence,
    previous: Map<String, CharSequence> = emptyMap()
) : AutoCloseable {
    private fun copy(value: CharSequence) = CharArray(value.length) { value[it] }

    init {
        require(default.isNotEmpty())
        require(previous.keys.none { it.isBlank() })
    }

    private val password = copy(default)
    private val branches = previous.filterValues { it.isNotEmpty() }.mapValues { copy(it.value) }
    private var closed = false

    // The platform bridge serializes these values once. Keep no immutable strings here.
    fun provide(send: (String, Map<String, String>) -> Unit) {
        check(!closed)
        send(password.concatToString(), branches.mapValues { it.value.concatToString() })
    }

    override fun close() {
        closed = true
        password.fill('\u0000')
        branches.values.forEach { it.fill('\u0000') }
    }
}
