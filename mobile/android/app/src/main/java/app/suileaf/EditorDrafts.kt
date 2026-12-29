package app.suileaf

import android.app.AlertDialog
import org.json.JSONObject
import java.security.SecureRandom
import java.util.concurrent.ConcurrentLinkedQueue
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.SecretKeyFactory
import javax.crypto.spec.GCMParameterSpec
import javax.crypto.spec.PBEKeySpec
import javax.crypto.spec.SecretKeySpec

/**
 * A last resort for failed writes while backgrounding. Nothing goes to disk.
 * The queue dies with this process. Never retain a password in the queue.
 */
private class InterruptedEdit(
    val vault: String,
    val source: String?,
    private val salt: ByteArray?,
    private val nonce: ByteArray,
    private val ciphertext: ByteArray,
) {
    val privateNote get() = salt != null

    companion object {
        val queue = ConcurrentLinkedQueue<InterruptedEdit>()
        private val processKey = KeyGenerator.getInstance("AES").apply { init(256) }.generateKey()

        private fun key(password: String?, salt: ByteArray?): SecretKey {
            if (salt == null) return processKey
            val spec = PBEKeySpec(requireNotNull(password).toCharArray(), salt, 600_000, 256)
            return try {
                val bytes = SecretKeyFactory.getInstance("PBKDF2WithHmacSHA256").generateSecret(spec).encoded
                try { SecretKeySpec(bytes, "AES") } finally { bytes.fill(0) }
            } finally { spec.clearPassword() }
        }

        fun remember(vault: String, id: String?, data: JSONObject, password: String?) {
            val salt = if (password == null) null else ByteArray(32).also { SecureRandom().nextBytes(it) }
            val cipher = Cipher.getInstance("AES/GCM/NoPadding")
            cipher.init(Cipher.ENCRYPT_MODE, key(password, salt))
            cipher.updateAAD(vault.toByteArray())
            val bytes = data.toString().toByteArray()
            val ciphertext = try { cipher.doFinal(bytes) } finally { bytes.fill(0) }
            queue.add(InterruptedEdit(vault, id, salt, cipher.iv, ciphertext))
        }
    }

    fun decrypt(password: String?): JSONObject {
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.DECRYPT_MODE, key(password, salt), GCMParameterSpec(128, nonce))
        cipher.updateAAD(vault.toByteArray())
        val bytes = cipher.doFinal(ciphertext)
        return try { JSONObject(String(bytes, Charsets.UTF_8)) } finally { bytes.fill(0) }
    }
}

internal fun rememberEdit(vault: String, id: String?, data: JSONObject, password: String?) {
    InterruptedEdit.remember(vault, id, data, password)
}

fun MainActivity.recallDraft() {
    if (vaultId.isBlank()) return
    val pending = InterruptedEdit.queue.firstOrNull { it.vault == vaultId } ?: return
    fun recover(password: String?) {
        worker({
            val mode = VaultAccess(invokeCore(json("op" to "status")))
            check(mode.unlocked && mode.vaultId == pending.vault)
            if (mode.autoOpen) invokeCore(json("op" to "verifyLocal", "vaultId" to pending.vault))
            if (!pending.privateNote && pending.source != null) {
                // A remote device might have added an independent lock after this edit.
                invokeCore(json("op" to "get", "id" to pending.source))
            }
            val copy = detachedCopy(pending.decrypt(password), "恢复副本 · ")
            val saved = invokeCore(json("op" to "save", "kind" to "note", "data" to copy, "password" to password))
            InterruptedEdit.queue.remove(pending)
            saved
        }, { toast("无法恢复，请检查密码、原文锁定状态和存储空间。草稿仍保留在本次进程中。") }) {
            goEditor(it, password)
        }
    }
    showDialog(AlertDialog.Builder(this).setTitle("上次编辑未能保存")
        .setMessage("原版本保持不变。可恢复为独立副本，退出本次进程后待恢复内容会丢失。")
        .setNegativeButton("稍后", null).setPositiveButton("恢复副本") { _, _ ->
            if (pending.privateNote) promptPassword("验证原单篇密码") { recover(it) } else recover(null)
        })
}
