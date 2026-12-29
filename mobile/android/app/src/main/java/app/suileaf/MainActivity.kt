package app.suileaf

import android.app.Activity
import android.app.AlertDialog
import android.content.Intent
import android.content.res.Configuration
import android.net.ConnectivityManager
import android.net.Network
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.view.Gravity
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.View
import android.view.WindowInsets
import android.view.WindowInsetsController
import android.view.WindowManager
import android.view.inputmethod.InputMethodManager
import android.widget.FrameLayout
import android.widget.TextView
import android.widget.Toast
import android.window.OnBackInvokedDispatcher
import org.json.JSONObject
import java.io.File
import java.time.LocalDate
import java.time.YearMonth
import java.util.concurrent.Executors

/** All sessions use a single Rust worker. Destroyed activities cannot receive its replies. */
class MainActivity : Activity() {
    private companion object {
        val io = Executors.newSingleThreadExecutor()
        const val PICK_FILE = 111
        const val PICK_TIMEOUT = 120_000L
        const val INACTIVE_TIMEOUT = 300_000L
    }

    private val main = Handler(Looper.getMainLooper())
    private val dialogs = mutableSetOf<AlertDialog>()
    private val biometrics by lazy { DeviceKey(this) }
    private lateinit var body: FrameLayout
    private lateinit var root: FrameLayout
    private lateinit var cover: TextView
    val appearanceMode get() = palette.mode
    val appearanceAccent get() = palette.accent
    var setupLabel = "设置"
        private set
    private val systemDark get() =
        resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK == Configuration.UI_MODE_NIGHT_YES
    // Keep only an ordinary note identifier in memory. A lock always forgets the page.
    private var location: WritingLocation = WritingLocation.Blank()
    internal val readingHistory = ReadingHistory()
    private var appearancePending = false
    private var changingAppearance = false
    private var restoringEmpty = false
    private var returnPage: (() -> Unit)? = null
    private var editing = false
    private var privateEditing = false
    private var pendingLockedStatus: JSONObject? = null
    private var manuallyLocked = false
    private var opening = false
    private var promptOnce = true
    private var authPendingStop = false
    internal var access = VaultAccess(json())
        private set
    internal val authForeground get() = resumed
    private var resumed = false
    private var session = false
    private var nextTickAt = Long.MAX_VALUE
    private var callback: ((Uri) -> Unit)? = null
    private var pickDeadline = 0L
    private var monitorActive = false
    private var ready = false
    private var deferredNotice = false

    val vaultDir: File get() = File(noBackupFilesDir, "vault")
    var vaultId: String = ""
        private set
    @Volatile var pageToken = 0L
        private set
    var onLeave: ((() -> Unit) -> Unit)? = null
    internal var onFind: (() -> Unit)? = null
    internal var onHistoryChange: (() -> Unit)? = null
    var onHide: (() -> Unit)? = null
    var onRepaint: (() -> Unit)? = null
    var onClearConflict: (() -> Unit)? = null
    var statusObserver: ((JSONObject) -> Unit)? = null
    val biometricEnabled get() = biometrics.enabled
    val legacyBiometric get() = biometrics.legacyOnly
    fun today(): String = LocalDate.now().toString()

    private val autoLock = Runnable { closeSession() }
    private val periodic = Runnable { nextTickAt = Long.MAX_VALUE; tick() }
    private val monitor = object : ConnectivityManager.NetworkCallback() {
        override fun onAvailable(network: Network) {
            main.post { if (session && resumed) scheduleTick(50) }
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        window.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
        if (Build.VERSION.SDK_INT >= 33) {
            setRecentsScreenshotEnabled(false)
            onBackInvokedDispatcher.registerOnBackInvokedCallback(
                OnBackInvokedDispatcher.PRIORITY_DEFAULT
            ) { systemBack() }
        }
        if (Build.VERSION.SDK_INT < 35) {
            @Suppress("DEPRECATION")
            window.setDecorFitsSystemWindows(false)
        }
        palette = Appearance("system", "blue", systemDark)
        root = FrameLayout(this).apply {
            setBackgroundColor(Paper)
            importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS
            importantForContentCapture = View.IMPORTANT_FOR_CONTENT_CAPTURE_NO_EXCLUDE_DESCENDANTS
            isSaveFromParentEnabled = false
        }
        body = FrameLayout(this)
        root.addView(body)
        cover = text("", 26, Pine, true).apply {
            gravity = Gravity.CENTER
            contentDescription = "已遮挡"
            setBackgroundColor(Paper)
            isClickable = true
        }
        root.addView(cover)
        root.setOnApplyWindowInsetsListener { v, insets ->
            val padding = insets.getInsets(WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout())
            val ime = insets.getInsets(WindowInsets.Type.ime())
            v.setPadding(padding.left, padding.top, padding.right, maxOf(ime.bottom, padding.bottom))
            insets
        }
        setContentView(root)
        applyPalette(palette)
        initialize()
    }

    private fun applyPalette(selected: Appearance) {
        palette = selected
        setTheme(if (darkMode) R.style.SuiLeafDark else R.style.SuiLeaf)
        val light = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS or
            WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS
        window.insetsController?.setSystemBarsAppearance(if (darkMode) 0 else light, light)
        root.setBackgroundColor(Paper)
        cover.setBackgroundColor(Paper)
        cover.setTextColor(Pine)
    }

    private fun applyPreferences(result: JSONObject) {
        appearancePending = false
        applyPalette(Appearance(result.str("mode"), result.str("accent"), systemDark))
    }

    fun updateAppearance(mode: String, accent: String) {
        if (changingAppearance) return
        val target = Appearance(mode, accent, systemDark)
        changingAppearance = true
        request(json("op" to "setAppearance", "mode" to target.mode, "accent" to target.accent), {
            changingAppearance = false
            toast(it)
        }) {
            changingAppearance = false
            applyPreferences(it)
            goSettings()
        }
    }

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        if (appearanceMode != "system" || systemDark == darkMode) return
        // Defer while a password dialog, system picker or IME composition owns input.
        // The next screen will pick up the new colors without discarding a draft.
        appearancePending = true
        if (session && dialogs.isEmpty() && callback == null) {
            if (editing) onRepaint?.invoke()
            else if (!editing) returnPage?.invoke()
        }
    }

    private fun initialize() {
        replaceContent(column())
        worker({
            val cleaned = runCatching { cleanupTransferCache(cacheDir) }.isSuccess
            decodeReply(NativeBridge.open(vaultDir.absolutePath))
            invokeCore(json("op" to "lock")).put("cacheOk", cleaned)
                .put("appearance", invokeCore(json("op" to "appearance")))
        }, {
            val p = page("无法打开本机资料库", "请确认设备空间和应用版本。原有资料会保留。")
            p.add(button("重试") { initialize() })
        }) {
            ready = true
            applyPreferences(it.getJSONObject("appearance"))
            if (!it.optBoolean("cacheOk")) toast("上次传输缓存未能清理，请检查本机空间并重新打开。")
            displayAccess(it)
        }
    }

    fun replaceContent(view: View) {
        body.removeAllViews()
        body.addView(view, FrameLayout.LayoutParams(-1, -1))
        if (session) view.enterMotion(writing = editing)
    }

    fun toast(message: String) {
        if (resumed && !isFinishing) Toast.makeText(this, message.take(140), Toast.LENGTH_SHORT).show()
    }

    fun showDialog(builder: AlertDialog.Builder): AlertDialog {
        val dialog = builder.create()
        dialog.window?.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
        dialog.window?.decorView?.apply {
            importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS
            importantForContentCapture = View.IMPORTANT_FOR_CONTENT_CAPTURE_NO_EXCLUDE_DESCENDANTS
            isSaveFromParentEnabled = false
        }
        dialogs.add(dialog)
        dialog.setOnDismissListener { dialogs.remove(dialog) }
        dialog.show()
        return dialog
    }

    fun promptPassword(title: String, action: (String) -> Unit) {
        val panel = column(20)
        val password = field("请输入密码", secret = true)
        panel.add(password)
        val dialog = showDialog(AlertDialog.Builder(this).setTitle(title).setView(panel)
            .setNegativeButton("取消", null).setPositiveButton("确认", null))
        dialog.getButton(-1).setOnClickListener {
            if (password.text.isEmpty()) password.error = "请填写密码"
            else {
                val value = password.text.toString()
                password.text.clear()
                dialog.dismiss()
                action(value)
            }
        }
    }

    fun invokeCore(input: JSONObject): JSONObject {
        check(Looper.myLooper() != Looper.getMainLooper())
        return decodeReply(NativeBridge.call(input.toString()))
    }

    fun activeCheck(): () -> Boolean {
        val token = pageToken
        return { token == pageToken && !isFinishing && !isDestroyed }
    }

    fun <T> worker(
        work: () -> T,
        fail: (String) -> Unit = { toast(it) },
        done: (T) -> Unit
    ) {
        val current = activeCheck()
        io.execute {
            val result = runCatching { work() }
            main.post {
                if (current()) result.fold(done) { error ->
                    // Only the core's sanitized API errors may leave the worker.
                    fail((error as? CoreFailure)?.message ?: "操作未完成，请检查可用空间或重新尝试。")
                }
            }
        }
    }

    fun request(
        input: JSONObject,
        fail: (String) -> Unit = { toast(it) },
        done: (JSONObject) -> Unit
    ) {
        val op = input.str("op")
        val encoded = input.toString()
        worker({ decodeReply(NativeBridge.call(encoded)) }, fail) {
            done(it)
            if (op in setOf("sync", "configure", "save", "delete", "restore", "resolve", "protect"))
                scheduleTick(if (op == "sync") 1_000L else 2_500L)
        }
    }

    fun saveOnHide(work: () -> JSONObject) {
        io.execute {
            if (runCatching(work).isFailure) main.post { deferredNotice = true }
        }
    }

    internal fun checkSyncSoon() = scheduleTick(50)

    fun savedLocally() = scheduleTick(2_500)

    private fun scheduleTick(delay: Long) {
        if (!session || !resumed || restoringEmpty) return
        // 连续打字或快速切换页面时保留更早的请求，不能无限推迟已安排的同步。
        val next = SystemClock.uptimeMillis() + delay
        if (nextTickAt <= next) return
        main.removeCallbacks(periodic)
        nextTickAt = next
        main.postAtTime(periodic, next)
    }

    private fun tick() {
        if (!session || !resumed || restoringEmpty) return
        request(json("op" to "tick"), {
            setupLabel = "设置 · 同步状态未确认"
            scheduleTick(30_000)
        }) { status ->
            if (!refreshAccess(status)) return@request closeSession()
            val syncing = status.optBoolean("syncing")
            val count = status.optInt("conflicts")
            setupLabel = when {
                count > 0 -> "设置 · $count 个版本冲突"
                syncing -> "设置 · 正在同步"
                status.str("syncError").isNotBlank() -> "设置 · 同步未完成"
                status.optBoolean("configured") && status.optInt("pending") > 0 -> "设置 · 待同步"
                else -> "设置"
            }
            statusObserver?.invoke(status)
            scheduleTick(if (syncing) 3_000 else 30_000)
        }
    }

    private fun resetScreen() {
        pageToken++
        onClearConflict?.invoke()
        onClearConflict = null
        onLeave = null
        onFind = null
        onHistoryChange = null
        onHide = null
        onRepaint = null
        statusObserver = null
        editing = false
        privateEditing = false
        returnPage = null
        callback = null
        if (appearancePending) {
            appearancePending = false
            applyPalette(Appearance(appearanceMode, appearanceAccent, systemDark))
        }
        biometrics.cancel()
        dialogs.toList().forEach { it.dismiss() }
        dialogs.clear()
        getSystemService(InputMethodManager::class.java)?.hideSoftInputFromWindow(body.windowToken, 0)
        body.removeAllViews()
    }

    private fun component(render: () -> Unit): Unit = navigate {
        resetScreen()
        returnPage = { component(render) }
        render()
        scheduleTick(500)
    }

    private fun navigate(action: () -> Unit) {
        if (!session || changingAppearance || restoringEmpty) return
        val check = activeCheck()
        val leave = onLeave
        if (leave == null) action() else leave { if (check()) action() }
    }

    fun goDay(day: String = today()) = component { renderDay(LocalDate.parse(day)) }
    fun goCalendar(month: YearMonth) = component { renderCalendar(month) }
    fun showDateComponent() = goCalendar(YearMonth.now())
    fun goTables(tableId: String = "ledger") = component { renderTables(tableId) }
    fun openDirectory() = component { renderNotes() }
    fun goSettings() = component { renderSettings() }
    fun newNote(path: String = "") = goEditor(json("path" to path), focusDraft = true)

    internal fun directoryFocusId(): String? = when (val target = location) {
        is WritingLocation.Document -> target.id
        is WritingLocation.Blank -> (target.placement as? DraftPlacement.Child)?.parentId
    }

    internal fun forgetDirectoryNote(id: String) {
        readingHistory.forget(id)
        if (directoryFocusId() == id) location = WritingLocation.Blank()
    }

    fun rememberNote(id: String) {
        if (!session || !editing) return
        location = WritingLocation.capture(id)
    }

    private fun resumeWriting() {
        val id = when (val selected = location) {
            is WritingLocation.Document -> selected.id
            is WritingLocation.Blank -> {
                if (selected.placement.isDiary) return writeDay(selected.date, focus = false)
                goEditor(json("path" to selected.path, "date" to selected.date.takeIf(String::isNotEmpty)),
                    placement = selected.placement)
                return
            }
        }
        request(json("op" to "get", "id" to id), {
            location = WritingLocation.Blank()
            toast("原笔记暂时不可用，请从目录重新打开。")
            openDirectory()
        }) { note ->
            if (note.str("kind") == "note" && note.str("id") == id &&
                !note.optBoolean("deleted") && !note.optBoolean("locked") && !note.optBoolean("conflict")
            ) goEditor(note)
            else {
                location = WritingLocation.Blank()
                openDirectory()
            }
        }
    }

    internal fun goEditor(
        note: JSONObject, password: String? = null,
        placement: DraftPlacement? = null, focusDraft: Boolean = false,
    ) = navigate { presentEditor(note, password, placement, focusDraft) }

    private fun presentEditor(
        note: JSONObject, password: String? = null, placement: DraftPlacement? = null, focusDraft: Boolean = false
    ) {
        resetScreen()
        editing = true
        privateEditing = password != null || note.optBoolean("locked")
        if (privateEditing) scheduleIdleLock()
        location = WritingLocation.capture(
            note.str("id"), note.str("path"), note.str("date"),
            isProtected = password != null || note.optBoolean("locked"), placement = placement
        )
        renderEditor(note, password, placement, focusDraft)
        scheduleTick(500)
    }

    private fun canTravel() = editing && session && resumed && dialogs.none { it.isShowing }

    internal fun travel(forward: Boolean) {
        if (!canTravel()) return
        navigate {
            val vault = vaultId
            val plan = readingHistory.plan(vault, forward) ?: return@navigate
            worker({
                val metadata = invokeCore(json("op" to "metadata", "id" to plan.id))
                if (availableNote(metadata, plan.id, plan.rev))
                    invokeCore(json("op" to "get", "id" to plan.id))
                else metadata
            }) { note ->
                if (!canTravel() || vault != vaultId) return@worker
                if (!availableNote(note, plan.id, plan.rev)) {
                    if (readingHistory.discard(plan, vault)) {
                        onHistoryChange?.invoke()
                        toast("笔记已变化，请从目录重新打开。")
                    }
                    return@worker
                }
                // The editor may have changed during the read. Flush it, then verify the original plan.
                navigate {
                    if (canTravel() && readingHistory.commit(plan, vaultId, note.str("id"), note.str("rev")))
                        presentEditor(note)
                }
            }
        }
    }

    override fun dispatchGenericMotionEvent(event: MotionEvent): Boolean {
        if (event.actionMasked == MotionEvent.ACTION_BUTTON_PRESS && canTravel() &&
            (event.actionButton == MotionEvent.BUTTON_BACK || event.actionButton == MotionEvent.BUTTON_FORWARD)
        ) {
            travel(event.actionButton == MotionEvent.BUTTON_FORWARD)
            return true
        }
        return super.dispatchGenericMotionEvent(event)
    }

    override fun dispatchKeyEvent(event: KeyEvent): Boolean {
        val forward = when {
            event.hasModifiers(KeyEvent.META_ALT_ON) -> when (event.keyCode) {
                KeyEvent.KEYCODE_DPAD_LEFT -> false
                KeyEvent.KEYCODE_DPAD_RIGHT -> true
                else -> null
            }
            event.hasModifiers(KeyEvent.META_CTRL_ON) || event.hasModifiers(KeyEvent.META_META_ON) ->
                when (event.keyCode) {
                    KeyEvent.KEYCODE_LEFT_BRACKET -> false
                    KeyEvent.KEYCODE_RIGHT_BRACKET -> true
                    else -> null
                }
            else -> null
        }
        if (forward != null && canTravel()) {
            if (event.action == KeyEvent.ACTION_DOWN && event.repeatCount == 0) travel(forward)
            return true
        }
        return super.dispatchKeyEvent(event)
    }

    fun openNote(id: String, locked: Boolean) {
        fun load(password: String?) {
            request(json("op" to "get", "id" to id, "password" to password)) {
                if (it.str("kind") == "note" && it.str("id") == id && !it.optBoolean("deleted")) goEditor(it, password)
                else toast("链接未指向笔记")
            }
        }
        if (locked) promptPassword("打开独立加密笔记") { load(it) } else load(null)
    }

    fun back() {
        if (!session) finish()
        else if (changingAppearance || restoringEmpty) return
        else if (!editing) resumeWriting()
        else openDirectory()
    }

    override fun onKeyShortcut(keyCode: Int, event: KeyEvent): Boolean {
        val search = onFind
        if (search != null && session && resumed && dialogs.none { it.isShowing } &&
            keyCode == KeyEvent.KEYCODE_P && event.hasModifiers(KeyEvent.META_CTRL_ON)
        ) {
            if (event.repeatCount == 0) search()
            return true
        }
        return super.onKeyShortcut(keyCode, event)
    }

    private fun systemBack() {
        if (session && editing) navigate { moveTaskToBack(true) }
        else back()
    }

    @Suppress("DEPRECATION")
    @Deprecated("Android 11–12 system back dispatch")
    override fun onBackPressed() = systemBack()

    fun lock() = navigate {
        manuallyLocked = true
        closeSession()
    }

    private fun closeSession() {
        if (!ready) return
        opening = false
        pendingLockedStatus = null
        authPendingStop = false
        main.removeCallbacks(autoLock)
        main.removeCallbacks(periodic)
        nextTickAt = Long.MAX_VALUE
        if (session) onHide?.invoke()
        resetScreen()
        session = false
        vaultId = ""
        readingHistory.clear()
        location = WritingLocation.Blank()
        changingAppearance = false
        restoringEmpty = false
        setupLabel = "设置"
        page("正在锁定…")
        worker({
            invokeCore(json("op" to "lock"))
                .put("appearance", invokeCore(json("op" to "appearance")))
        }, { page("锁定未完成", "请彻底退出应用并重新打开。") }) {
            applyPreferences(it.getJSONObject("appearance"))
            displayAccess(it)
        }
    }

    private fun displayAccess(status: JSONObject, attempted: Boolean = false) {
        if (!resumed) {
            if (status.optBoolean("unlocked")) closeSession()
            else pendingLockedStatus = status
            return
        }
        access = VaultAccess(status)
        vaultId = access.vaultId
        when (access.route(manuallyLocked, attempted)) {
            VaultAccess.Route.OPEN_LOCAL -> openLocal()
            VaultAccess.Route.CONTINUE -> renderContinue()
            VaultAccess.Route.UNLOCK -> renderLogin()
            VaultAccess.Route.EDITOR -> beginWriting()
        }
    }

    internal fun openLocal() {
        if (session || !resumed || opening) return
        opening = true
        request(json("op" to "openLocal"), { message ->
            opening = false
            val retry = page("暂时无法打开笔记库", message)
            retry.add(button("重试") { openLocal() })
            if (access.exists && access.hasPassword) {
                retry.add(button("使用库密码") { renderLogin() })
            }
        }) { status ->
            opening = false
            displayAccess(status, attempted = true)
        }
    }

    internal fun refreshAccess(status: JSONObject): Boolean {
        val next = VaultAccess(status)
        if (!session || !next.unlocked || next.vaultId != vaultId) return false
        access = next
        return true
    }

    internal fun loginComplete() {
        request(json("op" to "status"), { closeSession() }) { status ->
            if (!VaultAccess(status).unlocked) closeSession()
            else displayAccess(status)
        }
    }

    private fun beginWriting() {
        if (!access.unlocked || !resumed) return closeSession()
        manuallyLocked = false
        readingHistory.clear()
        promptOnce = true
        session = true
        onUserInteraction()
        goEditor(json())
        recallDraft()
        if (deferredNotice) {
            deferredNotice = false
            toast("上次保存未完成，请核对最新版本。")
        }
    }

    private fun authFailed(message: String) {
        if (!resumed || authPendingStop) closeSession() else toast(message)
    }

    internal fun enrollSystem(password: String) {
        if (!session || !resumed || !access.systemEligible) return
        biometrics.enroll(password, ::authFailed) {
            if (session && resumed) goSettings()
        }
    }

    internal fun disableBiometric() {
        invalidateBiometric()
        goSettings()
    }

    internal fun biometricLogin(automatic: Boolean = false) {
        if (automatic && (!promptOnce || manuallyLocked)) return
        if (session || !resumed || !access.systemEligible || biometrics.authenticating) return
        promptOnce = false
        biometrics.unlock(::authFailed) { password ->
            request(json("op" to "unlock", "password" to password), {
                toast("系统凭据无法打开此库，请改用库密码。")
            }) { loginComplete() }
        }
    }

    internal fun invalidateBiometric() {
        if (biometrics.enabled && !biometrics.disable()) toast("本机认证凭据未完全移除，请重新检查设置。")
    }

    // Leave the empty library in place until the user has supplied a complete restore request.
    // On a late failure, re-read the actual vault state instead of reusing the old session.
    internal fun restoreEmpty(
        stage: ((JSONObject) -> JSONObject) -> JSONObject,
        failed: (String) -> Unit,
        done: () -> Unit
    ) {
        if (restoringEmpty || !session || !access.canRestore) {
            failed("仅支持还原到空白的本机笔记库。")
            return
        }
        val current = activeCheck()
        val expected = access
        restoringEmpty = true
        main.removeCallbacks(periodic)
        nextTickAt = Long.MAX_VALUE
        worker({
            stage { command ->
                require(command.str("op") in setOf("restoreBackup", "bootstrap"))
                val live = VaultAccess(invokeCore(json("op" to "status")))
                check(current() && expected.sameRestoreTarget(live))
                invokeCore(json("op" to "prepareRestore", "vaultId" to expected.vaultId))
                check(current())
                invokeCore(command)
            }
        }, { message ->
            // prepareRestore can fail before or after closing the original vault.
            request(json("op" to "status"), {
                manuallyLocked = true
                closeSession()
                toast("无法确认当前笔记库，已关闭原会话。请重新检查。")
            }) { status ->
                if (expected.sameRestoreTarget(VaultAccess(status)) && refreshAccess(status)) {
                    restoringEmpty = false
                    scheduleTick(500)
                    failed(message)
                } else {
                    closeSession()
                    toast("恢复未完成，已关闭原会话。请检查备份和密码。")
                }
            }
        }) { status ->
            restoringEmpty = false
            invalidateBiometric()
            done()
            if (VaultAccess(status).unlocked) displayAccess(status) else closeSession()
        }
    }

    fun pickDocument(intent: Intent, result: (Uri) -> Unit) {
        if (callback != null) return
        callback = result
        pickDeadline = SystemClock.elapsedRealtime() + PICK_TIMEOUT
        main.removeCallbacks(autoLock)
        main.postDelayed(autoLock, PICK_TIMEOUT)
        try {
            @Suppress("DEPRECATION")
            startActivityForResult(intent, PICK_FILE)
        } catch (_: Exception) {
            callback = null
            toast("设备没有可用的文件选择器。")
            onUserInteraction()
        }
    }

    fun chooseFile(mime: String, result: (Uri) -> Unit) =
        pickDocument(Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType(mime), result)

    fun createFile(name: String, mime: String, result: (Uri) -> Unit) =
        pickDocument(Intent(Intent.ACTION_CREATE_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE)
            .setType(mime).putExtra(Intent.EXTRA_TITLE, name), result)

    @Deprecated("System document picker")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        if (requestCode != PICK_FILE) return
        val pending = callback ?: return
        callback = null
        main.removeCallbacks(autoLock)
        if (SystemClock.elapsedRealtime() >= pickDeadline) return closeSession()
        onUserInteraction()
        if (resultCode == RESULT_OK) data?.data?.takeIf { it.scheme == "content" }?.let(pending)
    }

    fun scheduleIdleLock() {
        main.removeCallbacks(autoLock)
        if (access.idleTimeout(privateEditing)) main.postDelayed(autoLock, INACTIVE_TIMEOUT)
    }

    override fun onUserInteraction() {
        super.onUserInteraction()
        if (session && callback == null) scheduleIdleLock()
    }

    override fun onResume() {
        super.onResume()
        resumed = true
        biometrics.onResume()
        authPendingStop = false
        pendingLockedStatus?.let {
            pendingLockedStatus = null
            displayAccess(it)
        }
        cover.visibility = View.GONE
        body.importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_AUTO
        if (!monitorActive) {
            runCatching { getSystemService(ConnectivityManager::class.java)?.registerDefaultNetworkCallback(monitor) }
                .onSuccess { monitorActive = true }
        }
        if (session) scheduleTick(100)
    }

    override fun onPause() {
        resumed = false
        onClearConflict?.invoke()
        onClearConflict = null
        cover.visibility = View.VISIBLE
        body.importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
        main.removeCallbacks(periodic)
        nextTickAt = Long.MAX_VALUE
        if (monitorActive) {
            runCatching { getSystemService(ConnectivityManager::class.java)?.unregisterNetworkCallback(monitor) }
            monitorActive = false
        }
        super.onPause()
    }

    override fun onStop() {
        if (biometrics.authenticating) {
            // System credential UI can pause and stop this Activity on some devices.
            authPendingStop = true
        } else if (callback == null) closeSession()
        super.onStop()
    }

    override fun onDestroy() {
        if (callback != null || authPendingStop) closeSession()
        main.removeCallbacksAndMessages(null)
        resetScreen()
        super.onDestroy()
    }
}
