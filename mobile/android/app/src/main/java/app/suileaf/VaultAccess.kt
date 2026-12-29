package app.suileaf

import org.json.JSONObject

/** Only explicit local authorization permits opening an existing vault without authentication. */
internal class VaultAccess(status: JSONObject) {
    val exists = status.opt("exists") != false
    val vaultId = status.str("vaultId")
    val unlocked = exists && status.opt("unlocked") == true && vaultId.isNotBlank()
    val hasPassword = exists && status.opt("hasPassword") != false
    val autoOpen = status.opt("autoOpen") == true || !exists
    val canRestore = unlocked && autoOpen && !hasPassword && status.opt("canRestore") == true
    val systemEligible = exists && hasPassword && !autoOpen && vaultId.isNotBlank()

    enum class Route { EDITOR, OPEN_LOCAL, CONTINUE, UNLOCK }

    fun route(manual: Boolean, attempted: Boolean = false) = when {
        unlocked -> Route.EDITOR
        autoOpen && !manual && !attempted -> Route.OPEN_LOCAL
        autoOpen -> Route.CONTINUE
        else -> Route.UNLOCK
    }

    fun sameAuthorization(other: VaultAccess) = unlocked && other.unlocked &&
        vaultId == other.vaultId && hasPassword == other.hasPassword && autoOpen == other.autoOpen

    fun sameRestoreTarget(other: VaultAccess) = canRestore && other.canRestore && sameAuthorization(other)

    fun idleTimeout(protected: Boolean) = !autoOpen || protected

    fun passwordCommand(old: String, next: String, repeat: String): JSONObject {
        require(unlocked)
        if (hasPassword && old.isEmpty()) throw CoreFailure("请先输入当前库密码。")
        if (next.isBlank() || next.codePointCount(0, next.length) < 8)
            throw CoreFailure("库密码至少需要 8 个字符。")
        if (next != repeat) throw CoreFailure("两次输入的库密码不同。")
        return json("op" to "setPassword", "vaultId" to vaultId, "newPassword" to next,
            "password" to old.takeIf { hasPassword })
    }

    fun changeLocal(password: String): JSONObject {
        require(unlocked && hasPassword && password.isNotEmpty())
        return json("op" to if (autoOpen) "requirePassword" else "allowLocal",
            "vaultId" to vaultId, "password" to password)
    }
}
