package app.suileaf

import android.hardware.biometrics.BiometricManager
import android.hardware.biometrics.BiometricPrompt
import android.os.CancellationSignal
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.AtomicFile
import java.io.File
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * Device-only wrapping of the main passphrase, opt-in. Independent document
 * passwords never enter this path. Each operation requires a fresh biometric.
 */
internal class DeviceKey(private val host: MainActivity) {
    private val alias = "app.suileaf.vault.v1"
    private val backend = "AndroidKeyStore"
    private val file = AtomicFile(File(host.noBackupFilesDir, "biometric.bin"))
    private val store get() = KeyStore.getInstance(backend).apply { load(null) }
    private var prompt: CancellationSignal? = null
    private val strong = BiometricManager.Authenticators.BIOMETRIC_STRONG

    val enabled get() = file.baseFile.exists()

    fun cancel() {
        prompt?.cancel()
        prompt = null
    }

    fun disable(): Boolean {
        cancel()
        val removed = runCatching {
            val keyStore = store
            if (keyStore.containsAlias(alias)) keyStore.deleteEntry(alias)
        }.isSuccess
        file.delete()
        return removed && !enabled
    }

    private fun createKey(): SecretKey {
        val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, backend)
        val spec = KeyGenParameterSpec.Builder(
            alias, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT
        )
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setKeySize(256)
            .setUserAuthenticationRequired(true)
            .setUserAuthenticationParameters(0, KeyProperties.AUTH_BIOMETRIC_STRONG)
            .setInvalidatedByBiometricEnrollment(true)
            .build()
        generator.init(spec)
        return generator.generateKey()
    }

    private fun use(
        title: String,
        initialize: (Cipher) -> Unit,
        authenticated: (Cipher) -> Unit
    ) {
        val available = host.getSystemService(BiometricManager::class.java)?.canAuthenticate(strong)
        if (available != BiometricManager.BIOMETRIC_SUCCESS) {
            host.toast("暂时无法使用强生物识别，请输入主密码。")
            return
        }
        cancel()
        val active = host.activeCheck()
        val sign = CancellationSignal()
        prompt = sign
        try {
            val cipher = Cipher.getInstance("AES/GCM/NoPadding")
            initialize(cipher)
            val dialog = BiometricPrompt.Builder(host)
                .setTitle(title)
                .setAllowedAuthenticators(strong)
                .setNegativeButton("取消", host.mainExecutor) { _, _ -> sign.cancel() }
                .build()
            dialog.authenticate(
                BiometricPrompt.CryptoObject(cipher), sign, host.mainExecutor,
                object : BiometricPrompt.AuthenticationCallback() {
                    override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) {
                        if (!active() || prompt !== sign || sign.isCanceled) return
                        prompt = null
                        runCatching {
                            val confirmed = requireNotNull(result.cryptoObject?.cipher)
                            confirmed.updateAAD(alias.toByteArray())
                            authenticated(confirmed)
                        }.onFailure { host.toast("凭据不可用，请用主密码解锁并重新设置。") }
                    }

                    override fun onAuthenticationError(errorCode: Int, errString: CharSequence) {
                        if (active() && prompt === sign && !sign.isCanceled) {
                            prompt = null
                            host.toast("未通过系统验证，仍可使用主密码。")
                        }
                    }
                }
            )
        } catch (_: Exception) {
            cancel()
            host.toast("设备密钥不可用，请使用主密码。")
        }
    }

    fun enroll(password: String, done: () -> Unit) {
        if (enabled) return
        use("开启岁笺生物识别", { cipher ->
            cipher.init(Cipher.ENCRYPT_MODE, createKey())
        }) { cipher ->
            val clear = password.toByteArray(Charsets.UTF_8)
            val encrypted = try { cipher.doFinal(clear) } finally { clear.fill(0) }
            require(cipher.iv.size == 12)
            val out = file.startWrite()
            try {
                out.write(cipher.iv)
                out.write(encrypted)
                file.finishWrite(out)
            } catch (error: Exception) {
                file.failWrite(out)
                throw error
            }
            done()
        }
    }

    fun unlock(done: (String) -> Unit) {
        var encrypted: ByteArray? = null
        use("解锁岁笺", { cipher ->
            val bytes = file.readFully()
            require(bytes.size > 28)
            encrypted = bytes.copyOfRange(12, bytes.size)
            val key = store.getKey(alias, null) as SecretKey
            cipher.init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(128, bytes, 0, 12))
        }) { cipher ->
            val clear = cipher.doFinal(requireNotNull(encrypted))
            try { done(String(clear, Charsets.UTF_8)) } finally { clear.fill(0) }
        }
    }
}
