package app.suileaf

import android.app.KeyguardManager
import android.hardware.biometrics.BiometricManager
import android.hardware.biometrics.BiometricPrompt
import android.os.CancellationSignal
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.AtomicFile
import java.io.File
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/** Device-only storage for an optional vault password. Note passwords never enter this path. */
internal class DeviceKey(private val host: MainActivity) {
    private val backend = "AndroidKeyStore"
    private val store get() = KeyStore.getInstance(backend).apply { load(null) }
    private val files = DeviceSlot.entries.associateWith { AtomicFile(File(host.noBackupFilesDir, it.filename)) }
    private val main = Handler(Looper.getMainLooper())
    @Volatile private var pending: Attempt? = null
    private val installed get() = DeviceSlot.select(
        files.getValue(DeviceSlot.LEGACY).baseFile.exists(),
        files.getValue(DeviceSlot.CURRENT).baseFile.exists()
    )
    val enabled get() = installed != null
    val legacyOnly get() = installed == DeviceSlot.LEGACY
    val authenticating get() = pending != null

    private inner class Attempt(
        val slot: DeviceSlot,
        val secret: ByteArray?,
        val failed: (String) -> Unit,
        val done: (ByteArray) -> Unit
    ) {
        val enrollment = secret != null
        val vaultId = host.vaultId
        val active = host.activeCheck()
        val window = DeviceAuthWindow(vaultId, SystemClock.elapsedRealtime())
        val signal = CancellationSignal()
        val timeout = Runnable { fail("系统验证超时，请使用库密码。") }

        fun fail(message: String) {
            if (pending !== this) return
            pending = null
            main.removeCallbacks(timeout)
            window.cancel()
            secret?.fill(0)
            signal.cancel()
            if (active()) failed(message)
        }

        fun valid(): Boolean {
            if (pending !== this) return false
            if (!active() || !window.current(host.vaultId, SystemClock.elapsedRealtime()) ||
                (if (enrollment) enabled else installed != slot)
            ) {
                fail("验证已过期或笔记库已变化，请使用库密码。")
                return false
            }
            return true
        }

        fun deliver() {
            if (!valid() || !window.ready || !host.authForeground) return
            window.consume(host.vaultId, SystemClock.elapsedRealtime(), host.authForeground) { bytes ->
                pending = null
                main.removeCallbacks(timeout)
                if (enrollment && !writeCredential(bytes)) {
                    failed("未能保存设备凭据，仍需输入库密码。")
                } else done(bytes)
            }
            if (pending === this && !window.ready) fail("系统验证超时，请使用库密码。")
        }
    }

    fun onResume() { pending?.deliver() }

    fun cancel() { pending?.fail("已取消系统验证，仍可使用库密码。") }

    fun disable(): Boolean {
        cancel()
        var clean = true
        for ((slot, file) in files) {
            if (runCatching {
                    val keys = store
                    if (keys.containsAlias(slot.alias)) keys.deleteEntry(slot.alias)
                }.isFailure
            ) clean = false
            if (runCatching { file.delete() }.isFailure) clean = false
        }
        return clean && !enabled
    }

    private fun createKey(): SecretKey {
        val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, backend)
        val spec = KeyGenParameterSpec.Builder(
            DeviceSlot.CURRENT.alias, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT
        )
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setKeySize(256)
            .setUserAuthenticationRequired(true)
            .setUserAuthenticationParameters(
                0, KeyProperties.AUTH_BIOMETRIC_STRONG or KeyProperties.AUTH_DEVICE_CREDENTIAL
            )
            .build()
        generator.init(spec)
        return generator.generateKey()
    }

    private fun writeCredential(bytes: ByteArray): Boolean = runCatching {
        val file = files.getValue(DeviceSlot.CURRENT)
        val out = file.startWrite()
        try {
            out.write(bytes)
            file.finishWrite(out)
        } catch (error: Exception) {
            file.failWrite(out)
            throw error
        }
        // AtomicFile may only log a failed rename. Verify the committed envelope.
        check(file.readFully().contentEquals(bytes))
    }.isSuccess

    private class Prepared(val cipher: Cipher, val ciphertext: ByteArray? = null)

    private fun prepare(attempt: Attempt, factors: Int): Prepared {
        val manager = host.getSystemService(BiometricManager::class.java)
        if (host.getSystemService(KeyguardManager::class.java)?.isDeviceSecure != true ||
            manager?.canAuthenticate(factors) != BiometricManager.BIOMETRIC_SUCCESS
        ) throw CoreFailure("系统验证不可用，请先设置安全锁屏，或使用库密码。")
        check(pending === attempt)
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        if (attempt.enrollment) {
            check(!enabled)
            cipher.init(Cipher.ENCRYPT_MODE, createKey())
            return Prepared(cipher)
        }
        val file = files.getValue(attempt.slot)
        val bytes = file.readFully()
        require(bytes.size > 28)
        val key = store.getKey(attempt.slot.alias, null) as SecretKey
        cipher.init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(128, bytes, 0, 12))
        return Prepared(cipher, bytes.copyOfRange(12, bytes.size))
    }

    private fun begin(attempt: Attempt) {
        if (pending != null) {
            attempt.secret?.fill(0)
            attempt.failed("请先完成当前系统验证。")
            return
        }
        pending = attempt
        if (!attempt.valid()) return
        main.postDelayed(attempt.timeout, DeviceAuthWindow.TIMEOUT_MS)
        val strong = BiometricManager.Authenticators.BIOMETRIC_STRONG
        val factors = if (attempt.slot == DeviceSlot.LEGACY) strong
            else strong or BiometricManager.Authenticators.DEVICE_CREDENTIAL
        host.worker({
            try {
                prepare(attempt, factors)
            } catch (error: CoreFailure) {
                throw error
            } catch (_: Exception) {
                throw CoreFailure("设备密钥不可用，请用库密码解锁并重新设置。")
            }
        }, attempt::fail) { prepared ->
            if (!attempt.valid()) return@worker
            if (!host.authForeground) return@worker attempt.fail("已离开应用，请重新验证。")
            try {
                val builder = BiometricPrompt.Builder(host)
                    .setTitle(if (attempt.enrollment) "开启系统验证" else "解锁笔记库")
                    .setAllowedAuthenticators(factors)
                // Android reserves the negative action for its lock-screen fallback.
                if (attempt.slot == DeviceSlot.LEGACY) {
                    builder.setNegativeButton("取消", host.mainExecutor) { _, _ ->
                        attempt.fail("已取消系统验证，仍可使用库密码。")
                    }
                }
                builder.build().authenticate(
                    BiometricPrompt.CryptoObject(prepared.cipher), attempt.signal, host.mainExecutor,
                    callback(attempt, prepared)
                )
            } catch (_: Exception) {
                attempt.fail("无法启动系统验证，请使用库密码。")
            }
        }
    }

    private fun callback(attempt: Attempt, prepared: Prepared) =
        object : BiometricPrompt.AuthenticationCallback() {
            override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) {
                if (!attempt.valid() || attempt.window.ready) return
                try {
                    val cipher = requireNotNull(result.cryptoObject?.cipher)
                    require(cipher === prepared.cipher)
                    cipher.updateAAD(attempt.slot.associatedData(attempt.vaultId))
                    val bytes = if (attempt.enrollment) {
                        val encrypted = cipher.doFinal(requireNotNull(attempt.secret))
                        require(cipher.iv.size == 12)
                        cipher.iv + encrypted
                    } else cipher.doFinal(requireNotNull(prepared.ciphertext))
                    attempt.window.hold(bytes)
                } catch (_: Exception) {
                    attempt.fail("设备凭据已失效或不属于本库，请用库密码解锁并重新设置。")
                    return
                } finally {
                    attempt.secret?.fill(0)
                }
                attempt.deliver()
            }

            override fun onAuthenticationError(errorCode: Int, errString: CharSequence) {
                attempt.fail("未通过系统验证，仍可使用库密码。")
            }
        }

    fun enroll(password: String, failed: (String) -> Unit = host::toast, done: () -> Unit) {
        if (enabled) return failed("已经启用系统验证，请先关闭再重新设置。")
        if (password.isBlank()) return failed("请先设置库密码。")
        begin(Attempt(DeviceSlot.CURRENT, password.toByteArray(Charsets.UTF_8), failed) { done() })
    }

    fun unlock(failed: (String) -> Unit = host::toast, done: (String) -> Unit) {
        val slot = installed ?: return failed("尚未启用系统验证，请使用库密码。")
        begin(Attempt(slot, null, failed) { clear -> done(String(clear, Charsets.UTF_8)) })
    }
}
