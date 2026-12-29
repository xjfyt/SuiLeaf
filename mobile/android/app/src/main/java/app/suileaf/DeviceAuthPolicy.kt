package app.suileaf

/** V1 was opt-in for strong biometrics only. Never broaden its accepted factors in place. */
internal enum class DeviceSlot(val alias: String, val filename: String) {
    LEGACY("app.suileaf.vault.v1", "biometric.bin"),
    CURRENT("app.suileaf.vault.v2", "system-auth.bin");

    fun associatedData(vaultId: String): ByteArray {
        require(vaultId.isNotBlank())
        val binding = if (this == LEGACY) alias else "$alias\u0000$vaultId"
        return binding.toByteArray(Charsets.UTF_8)
    }

    companion object {
        fun select(legacy: Boolean, current: Boolean): DeviceSlot? = when {
            current -> CURRENT
            legacy -> LEGACY
            else -> null
        }
    }
}

/** System credential UI may return a result just before the Activity resumes. */
internal class DeviceAuthWindow(private val vaultId: String, private val startedAt: Long) {
    private var result: ByteArray? = null
    private var closed = false

    fun current(vault: String, now: Long) = !closed && vault.isNotBlank() && vaultId == vault &&
        now >= startedAt && now - startedAt < TIMEOUT_MS

    val ready get() = result != null

    fun hold(bytes: ByteArray) {
        if (closed || result != null) {
            bytes.fill(0)
            return
        }
        result = bytes
    }

    fun cancel() {
        closed = true
        result?.fill(0)
        result = null
    }

    fun consume(vault: String, now: Long, foreground: Boolean, deliver: (ByteArray) -> Unit) {
        if (!current(vault, now)) return cancel()
        if (!foreground) return
        val bytes = result ?: return
        closed = true
        result = null
        try { deliver(bytes) } finally { bytes.fill(0) }
    }

    companion object {
        const val TIMEOUT_MS = 90_000L
    }
}
