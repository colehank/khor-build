package cloud.khor.files

import android.app.Activity
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.res.Configuration
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.net.Uri
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.os.VibrationEffect
import android.os.Vibrator
import android.os.VibratorManager
import android.provider.OpenableColumns
import android.util.Log
import android.webkit.MimeTypeMap
import android.webkit.WebView
import androidx.activity.result.ActivityResult
import androidx.annotation.Keep
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.FileProvider
import androidx.core.view.WindowCompat
import androidx.documentfile.provider.DocumentFile
import app.tauri.annotation.ActivityCallback
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSArray
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import java.io.File
import java.io.IOException
import java.util.UUID
import kotlin.concurrent.thread

// Keep the provider copy bounded by the same limits the Rust snapshot uses
// (crates/node/src/tree.rs and drops.rs). Without this, a huge SAF tree is
// first copied in full into cache and only then refused by the resident.
private const val MAX_TREE_ENTRIES = 20_000
private const val MAX_TREE_BYTES = 200L * 1024 * 1024
private const val MAX_TREE_DEPTH = 64
private const val COPY_CHANNEL = "khor.filecopy"
private const val COPY_NOTIFICATION_ID = 4101
private const val ACTION_CANCEL_COPY = "cloud.khor.files.CANCEL_COPY"

private class TreeBudget {
    var entries = 0
    var bytes = 0L
}

@InvokeArg
class OpenArgs { lateinit var path: String }

@InvokeArg
class OpenUrlArgs { lateinit var url: String }

@InvokeArg
class SaveAsArgs {
    lateinit var path: String
    lateinit var name: String
}

@InvokeArg
class VibrateArgs { lateinit var kind: String }

@InvokeArg
class SystemBarsArgs { var dark: Boolean? = null }

@TauriPlugin
class KhorFilesPlugin(private val activity: Activity) : Plugin(activity) {
    @Volatile
    private var picking = false

    @Volatile
    private var saving = false

    @Volatile
    private var copyCancelled = false

    private var saveSource: File? = null

    private var networkCallback: ConnectivityManager.NetworkCallback? = null
    private var lastNetworkState: Int? = null
    private var lastNetworkId: Int? = null
    private val networkHandler = Handler(Looper.getMainLooper())
    private val networkCheck = Runnable {
        val manager = activity.getSystemService(Context.CONNECTIVITY_SERVICE) as? ConnectivityManager
        val active = manager?.activeNetwork
        val capabilities = active?.let { manager.getNetworkCapabilities(it) }
        var transports = 0
        if (capabilities != null) {
            if (capabilities.hasTransport(NetworkCapabilities.TRANSPORT_WIFI)) transports = transports or 1
            if (capabilities.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR)) transports = transports or 2
            if (capabilities.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET)) transports = transports or 4
            if (capabilities.hasTransport(NetworkCapabilities.TRANSPORT_VPN)) transports = transports or 8
            if (transports == 0) transports = 16
        }
        val usable = capabilities?.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET) == true &&
            transports != 0
        val state = if (usable) transports else 0
        val networkId = if (usable) active?.hashCode() ?: 0 else 0
        val was = lastNetworkState
        val wasId = lastNetworkId
        lastNetworkState = state
        lastNetworkId = networkId
        if (was == null || (was == state && wasId == networkId)) return@Runnable
        Log.i("KhorNetwork", "default network changed: $was -> $state network $wasId -> $networkId")
        nativeNetworkChanged(usable)
    }

    override fun load(webView: WebView) {
        super.load(webView)
        val manager = activity.getSystemService(Context.CONNECTIVITY_SERVICE) as? ConnectivityManager
            ?: return
        if (networkCallback != null) return
        val callback = object : ConnectivityManager.NetworkCallback() {
            override fun onAvailable(network: Network) {
                scheduleNetworkCheck()
            }

            override fun onLost(network: Network) {
                scheduleNetworkCheck()
            }

            override fun onCapabilitiesChanged(network: Network, capabilities: NetworkCapabilities) {
                scheduleNetworkCheck()
            }
        }
        try {
            manager.registerDefaultNetworkCallback(callback)
            networkCallback = callback
            scheduleNetworkCheck()
        } catch (error: Throwable) {
            Log.w("KhorNetwork", "cannot watch the default network", error)
        }
    }

    private fun scheduleNetworkCheck() {
        networkHandler.removeCallbacks(networkCheck)
        networkHandler.postDelayed(networkCheck, 300)
    }

    override fun onDestroy() {
        networkHandler.removeCallbacks(networkCheck)
        networkCallback?.let { callback ->
            try {
                (activity.getSystemService(Context.CONNECTIVITY_SERVICE) as? ConnectivityManager)
                    ?.unregisterNetworkCallback(callback)
            } catch (_: Throwable) {
            }
        }
        networkCallback = null
        super.onDestroy()
    }

    /** The native half lives in src-tauri/src/lib.rs and wakes the resident. */
    @Keep
    private external fun nativeNetworkChanged(usable: Boolean)

    @Command
    fun open(invoke: Invoke) {
        val args = invoke.parseArgs(OpenArgs::class.java)
        activity.runOnUiThread {
            try {
                val file = File(args.path).canonicalFile
                val roots = listOf(activity.cacheDir.canonicalFile, activity.filesDir.canonicalFile)
                if (!file.isFile || roots.none { file.path.startsWith(it.path + File.separator) }) {
                    invoke.reject("File is outside the app cache")
                    return@runOnUiThread
                }
                val uri = FileProvider.getUriForFile(activity, activity.packageName + ".khor.files", file)
                val mime = MimeTypeMap.getSingleton().getMimeTypeFromExtension(file.extension.lowercase()) ?: "application/octet-stream"
                val intent = Intent(Intent.ACTION_VIEW).apply {
                    setDataAndType(uri, mime)
                    addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                    clipData = ClipData.newRawUri(file.name, uri)
                }
                activity.startActivity(intent)
                invoke.resolve(JSObject())
            } catch (e: ActivityNotFoundException) {
                invoke.reject("No app can open this file")
            } catch (e: Exception) {
                invoke.reject(e.message ?: "File opening failed")
            }
        }
    }

    /**
     * Hands an app-owned original to Android's Sharesheet without giving the
     * receiving app a path into khor's cache. ACTION_SEND + the FileProvider
     * URI (plus ClipData and the read grant) is the same contract as "open
     * with", kept as a separate action: share only sends, open chooses a
     * viewer, Save As writes a copy through the document creator.
     */
    @Command
    fun share(invoke: Invoke) {
        val args = invoke.parseArgs(OpenArgs::class.java)
        activity.runOnUiThread {
            try {
                val file = File(args.path).canonicalFile
                val roots = listOf(activity.cacheDir.canonicalFile, activity.filesDir.canonicalFile)
                if (!file.isFile || roots.none { file.path.startsWith(it.path + File.separator) }) {
                    invoke.reject("File is outside the app cache")
                    return@runOnUiThread
                }
                val uri = FileProvider.getUriForFile(activity, activity.packageName + ".khor.files", file)
                val send = Intent(Intent.ACTION_SEND).apply {
                    type = mimeFor(file.name)
                    putExtra(Intent.EXTRA_STREAM, uri)
                    clipData = ClipData.newUri(activity.contentResolver, file.name, uri)
                    addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                }
                val chooser = Intent.createChooser(send, null).apply {
                    addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                }
                activity.startActivity(chooser)
                invoke.resolve(JSObject())
            } catch (e: ActivityNotFoundException) {
                invoke.reject("No app can receive this file")
            } catch (e: Exception) {
                invoke.reject(e.message ?: "File sharing failed")
            }
        }
    }

    /**
     * "Save a copy" for exports and downloads. The system document creator
     * chooses the destination; khor only writes the bytes of an app-owned
     * cache file into the returned URI. ACTION_CREATE_DOCUMENT is the right
     * semantic for file_handoff_save; ACTION_VIEW stays for "open with".
     */
    @Command
    fun saveAs(invoke: Invoke) {
        if (saving) {
            invoke.reject("A save dialog is already open")
            return
        }
        val args = invoke.parseArgs(SaveAsArgs::class.java)
        val source = File(args.path).canonicalFile
        val roots = listOf(activity.cacheDir.canonicalFile, activity.filesDir.canonicalFile)
        if (!source.isFile || roots.none { source.path.startsWith(it.path + File.separator) }) {
            invoke.reject("File is outside the app cache")
            return
        }
        saving = true
        saveSource = source
        val intent = Intent(Intent.ACTION_CREATE_DOCUMENT).apply {
            addCategory(Intent.CATEGORY_OPENABLE)
            type = mimeFor(args.name.ifBlank { source.name })
            putExtra(Intent.EXTRA_TITLE, args.name.ifBlank { source.name })
        }
        try {
            startActivityForResult(invoke, intent, "saveAsResult")
        } catch (e: Exception) {
            saving = false
            saveSource = null
            invoke.reject(e.message ?: "Cannot open the save dialog")
        }
    }

    @ActivityCallback
    fun saveAsResult(invoke: Invoke, result: ActivityResult) {
        val source = saveSource
        saveSource = null
        when (result.resultCode) {
            Activity.RESULT_CANCELED -> {
                saving = false
                resolveSaved(invoke, false)
                return
            }
            Activity.RESULT_OK -> {}
            else -> {
                saving = false
                invoke.reject("Save dialog failed")
                return
            }
        }
        val uri = result.data?.data
        if (uri == null || source == null) {
            saving = false
            invoke.reject("Save dialog returned no destination")
            return
        }
        thread(name = "khor-save-as") {
            var failure: String? = null
            try {
                val output = activity.contentResolver.openOutputStream(uri)
                    ?: throw IOException("Cannot open the destination")
                output.use { sink ->
                    source.inputStream().use { input -> input.copyTo(sink) }
                }
            } catch (e: Exception) {
                failure = e.message ?: "Cannot write the file"
            }
            val error = failure
            activity.runOnUiThread {
                saving = false
                if (error == null) {
                    resolveSaved(invoke, true)
                } else {
                    invoke.reject(error)
                }
            }
        }
    }

    /** Opens a URL with the system browser; used by khor's web page links. */
    @Command
    fun openUrl(invoke: Invoke) {
        val args = invoke.parseArgs(OpenUrlArgs::class.java)
        activity.runOnUiThread {
            try {
                val parsed = Uri.parse(args.url)
                val intent = if (parsed.scheme.equals("file", ignoreCase = true)) {
                    val file = File(parsed.path ?: throw IOException("File URI has no path")).canonicalFile
                    val roots = listOf(activity.cacheDir.canonicalFile, activity.filesDir.canonicalFile)
                    if (!file.isFile || roots.none { file.path.startsWith(it.path + File.separator) }) {
                        invoke.reject("File is outside the app's shared cache")
                        return@runOnUiThread
                    }
                    val uri = FileProvider.getUriForFile(activity, activity.packageName + ".khor.files", file)
                    val mime = MimeTypeMap.getSingleton().getMimeTypeFromExtension(file.extension.lowercase()) ?: "application/octet-stream"
                    Intent(Intent.ACTION_VIEW).apply {
                        setDataAndType(uri, mime)
                        addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                        clipData = ClipData.newRawUri(file.name, uri)
                    }
                } else {
                    Intent(Intent.ACTION_VIEW, parsed)
                }
                activity.startActivity(intent)
                invoke.resolve(JSObject())
            } catch (e: ActivityNotFoundException) {
                invoke.reject("No app can open this link")
            } catch (e: Exception) {
                invoke.reject(e.message ?: "Cannot open this link")
            }
        }
    }

    /**
     * Directory selection through the Storage Access Framework. The selected
     * tree is copied into a private cache batch so Rust can stage it under the
     * same rules as the iOS document picker; Kotlin never chooses the final
     * khor store path.
     */
    @Command
    fun pickFolders(invoke: Invoke) {
        if (picking) {
            invoke.reject("Folder picker is already open")
            return
        }
        picking = true
        try {
            val intent = Intent(Intent.ACTION_OPEN_DOCUMENT_TREE).apply {
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION)
            }
            startActivityForResult(invoke, intent, "pickFoldersResult")
        } catch (e: Exception) {
            picking = false
            invoke.reject(e.message ?: "Cannot open the folder picker")
        }
    }

    @ActivityCallback
    fun pickFoldersResult(invoke: Invoke, result: ActivityResult) {
        when (result.resultCode) {
            Activity.RESULT_CANCELED -> {
                picking = false
                resolveEmpty(invoke)
                return
            }
            Activity.RESULT_OK -> {}
            else -> {
                picking = false
                invoke.reject("Folder picker failed")
                return
            }
        }
        val uri = result.data?.data
        if (uri == null) {
            picking = false
            invoke.reject("Folder picker returned no folder")
            return
        }
        var persisted = false
        try {
            activity.contentResolver.takePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION)
            persisted = true
        } catch (_: Exception) {
            // Some providers grant only a temporary permission; the copy below
            // still runs while the activity result grant is alive.
        }
        thread(name = "khor-pick-folders") {
            var readyPath: String? = null
            var readyBatch: String? = null
            var failure: String? = null
            val batchDir = File(activity.cacheDir, "khor-picked/${UUID.randomUUID()}")
            val notifications = NotificationManagerCompat.from(activity)
            val canNotify = notifications.areNotificationsEnabled()
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                val manager = activity.getSystemService(NotificationManager::class.java)
                if (manager?.getNotificationChannel(COPY_CHANNEL) == null) {
                    manager?.createNotificationChannel(
                        NotificationChannel(COPY_CHANNEL, "Folder copy", NotificationManager.IMPORTANCE_LOW),
                    )
                }
            }
            copyCancelled = false
            val cancelPending = PendingIntent.getBroadcast(
                activity,
                1,
                Intent(ACTION_CANCEL_COPY).setPackage(activity.packageName),
                PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
            )
            val cancelReceiver = object : BroadcastReceiver() {
                override fun onReceive(context: Context?, intent: Intent?) {
                    copyCancelled = true
                    Log.i("KhorCopy", "cancel requested")
                }
            }
            var receiverRegistered = false
            try {
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                    activity.registerReceiver(
                        cancelReceiver,
                        IntentFilter(ACTION_CANCEL_COPY),
                        Context.RECEIVER_NOT_EXPORTED,
                    )
                } else {
                    activity.registerReceiver(cancelReceiver, IntentFilter(ACTION_CANCEL_COPY))
                }
                receiverRegistered = true
            } catch (e: Exception) {
                Log.w("KhorCopy", "cannot listen for cancel", e)
            }
            var lastNotify = 0L
            fun postProgress(entries: Int, bytes: Long, indeterminate: Boolean) {
                if (!canNotify) return
                try {
                    val builder = NotificationCompat.Builder(activity, COPY_CHANNEL)
                        .setSmallIcon(android.R.drawable.stat_sys_download)
                        .setContentTitle("Copying selected folder")
                        .setContentText("$entries items · ${bytes / (1024 * 1024)} MB")
                        .setOngoing(true)
                        .setOnlyAlertOnce(true)
                        .setPriority(NotificationCompat.PRIORITY_LOW)
                        .setProgress(0, 0, indeterminate)
                        .addAction(0, "Cancel", cancelPending)
                    notifications.notify(COPY_NOTIFICATION_ID, builder.build())
                } catch (e: Exception) {
                    Log.w("KhorCopy", "cannot post copy progress", e)
                }
            }
            val onProgress: (TreeBudget) -> Unit = { budget ->
                if (copyCancelled) throw IOException("Folder copy cancelled")
                val now = SystemClock.elapsedRealtime()
                if (lastNotify == 0L || now - lastNotify >= 150) {
                    lastNotify = now
                    postProgress(budget.entries, budget.bytes, false)
                }
            }
            try {
                val tree = DocumentFile.fromTreeUri(activity, uri)
                    ?: throw IOException("Selected folder is unavailable")
                val root = File(batchDir, safeName(tree.name, "folder"))
                if (!root.mkdirs()) {
                    throw IOException("Cannot stage the selected folder")
                }
                postProgress(0, 0, true)
                val budget = TreeBudget()
                Log.i("KhorCopy", "start ${tree.name ?: "folder"}")
                copyTree(tree, root, 0, budget, onProgress)
                Log.i("KhorCopy", "done entries=${budget.entries} bytes=${budget.bytes}")
                readyPath = root.absolutePath
                readyBatch = batchDir.absolutePath
            } catch (e: Exception) {
                failure = e.message ?: "Cannot read the selected folder"
                Log.i("KhorCopy", "stopped: $failure")
                batchDir.deleteRecursively()
            } finally {
                if (receiverRegistered) {
                    try {
                        activity.unregisterReceiver(cancelReceiver)
                    } catch (_: Exception) {
                    }
                }
                try {
                    notifications.cancel(COPY_NOTIFICATION_ID)
                } catch (_: Exception) {
                }
                if (persisted) {
                    try {
                        activity.contentResolver.releasePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION)
                    } catch (_: Exception) {
                    }
                }
            }
            val path = readyPath
            val batch = readyBatch
            val error = failure
            val cancelled = error == "Folder copy cancelled" || copyCancelled
            activity.runOnUiThread {
                picking = false
                if (path != null && batch != null && error == null) {
                    val paths = JSArray()
                    paths.put(path)
                    val batches = JSArray()
                    batches.put(batch)
                    val response = JSObject()
                    response.put("paths", paths)
                    response.put("batches", batches)
                    invoke.resolve(response)
                } else if (cancelled) {
                    // The person cancelled from the progress notification:
                    // an empty pick means "nothing chosen", not a failure.
                    val response = JSObject()
                    response.put("paths", JSArray())
                    response.put("batches", JSArray())
                    invoke.resolve(response)
                } else {
                    invoke.reject(error ?: "Cannot read the selected folder")
                }
            }
        }
    }

    /** Single-file SAF picker for SSH keys; the copy lives in app-private storage. */
    @Command
    fun pickFile(invoke: Invoke) {
        if (picking) {
            invoke.reject("A picker is already open")
            return
        }
        picking = true
        try {
            val intent = Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
                addCategory(Intent.CATEGORY_OPENABLE)
                type = "*/*"
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            }
            startActivityForResult(invoke, intent, "pickFileResult")
        } catch (e: Exception) {
            picking = false
            invoke.reject(e.message ?: "Cannot open the file picker")
        }
    }

    @ActivityCallback
    fun pickFileResult(invoke: Invoke, result: ActivityResult) {
        when (result.resultCode) {
            Activity.RESULT_CANCELED -> {
                picking = false
                resolvePicked(invoke, null)
                return
            }
            Activity.RESULT_OK -> {}
            else -> {
                picking = false
                invoke.reject("File picker failed")
                return
            }
        }
        val uri = result.data?.data
        if (uri == null) {
            picking = false
            invoke.reject("File picker returned no file")
            return
        }
        thread(name = "khor-pick-file") {
            var ready: String? = null
            var failure: String? = null
            val folder = File(activity.filesDir, "khor-imports/${UUID.randomUUID()}")
            try {
                val target = File(folder, safeName(displayName(uri), "file"))
                val parent = target.parentFile
                if (parent == null || (!parent.mkdirs() && !parent.isDirectory)) {
                    throw IOException("Cannot stage the selected file")
                }
                val input = activity.contentResolver.openInputStream(uri)
                    ?: throw IOException("Cannot read the selected file")
                input.use { stream ->
                    target.outputStream().use { output -> stream.copyTo(output) }
                }
                ready = target.absolutePath
            } catch (e: Exception) {
                failure = e.message ?: "Cannot read the selected file"
                folder.deleteRecursively()
            }
            val path = ready
            val error = failure
            activity.runOnUiThread {
                picking = false
                if (path != null && error == null) {
                    resolvePicked(invoke, path)
                } else {
                    invoke.reject(error ?: "Cannot read the selected file")
                }
            }
        }
    }

    /** A lightweight system haptic for selection, success, warning and bell. */
    @Command
    fun vibrate(invoke: Invoke) {
        val args = invoke.parseArgs(VibrateArgs::class.java)
        if (args.kind == "prepare" || args.kind == "end") {
            invoke.resolve(JSObject())
            return
        }
        val (duration, amplitude) = when (args.kind) {
            "selection" -> 8L to 80
            "warning" -> 24L to 180
            "success" -> 16L to 140
            "turn" -> 16L to 150
            "tick", "bell", "threshold" -> 8L to 110
            else -> 10L to 120
        }
        val vibrator: Vibrator = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            activity.getSystemService(VibratorManager::class.java).defaultVibrator
        } else {
            @Suppress("DEPRECATION")
            activity.getSystemService(Context.VIBRATOR_SERVICE) as Vibrator
        }
        activity.runOnUiThread {
            try {
                if (vibrator.hasVibrator()) {
                    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                        vibrator.vibrate(VibrationEffect.createOneShot(duration, amplitude))
                    } else {
                        @Suppress("DEPRECATION")
                        vibrator.vibrate(duration)
                    }
                }
                invoke.resolve(JSObject())
            } catch (e: Exception) {
                invoke.reject(e.message ?: "Vibration failed")
            }
        }
    }

    /** Keeps the transparent status/navigation bar glyphs readable in the app theme. */
    @Command
    fun setSystemBars(invoke: Invoke) {
        val args = invoke.parseArgs(SystemBarsArgs::class.java)
        activity.runOnUiThread {
            try {
                val night = (activity.resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK) ==
                    Configuration.UI_MODE_NIGHT_YES
                val dark = args.dark ?: night
                val controller = WindowCompat.getInsetsController(activity.window, activity.window.decorView)
                controller.isAppearanceLightStatusBars = !dark
                controller.isAppearanceLightNavigationBars = !dark
                invoke.resolve(JSObject())
            } catch (e: Exception) {
                invoke.reject(e.message ?: "Cannot update system bars")
            }
        }
    }

    private fun resolveEmpty(invoke: Invoke) {
        val response = JSObject()
        response.put("paths", JSArray())
        response.put("batches", JSArray())
        invoke.resolve(response)
    }

    private fun resolveSaved(invoke: Invoke, saved: Boolean) {
        val response = JSObject()
        response.put("saved", saved)
        invoke.resolve(response)
    }

    private fun resolvePicked(invoke: Invoke, path: String?) {
        val response = JSObject()
        response.put("path", path)
        invoke.resolve(response)
    }

    private fun displayName(uri: Uri): String {
        try {
            val projection = arrayOf(OpenableColumns.DISPLAY_NAME)
            activity.contentResolver.query(uri, projection, null, null, null)?.use { cursor ->
                if (cursor.moveToFirst()) {
                    val index = cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME)
                    if (index >= 0) {
                        val name = cursor.getString(index)
                        if (!name.isNullOrBlank()) return name
                    }
                }
            }
        } catch (_: Exception) {
        }
        return uri.lastPathSegment ?: "file"
    }

    private fun mimeFor(name: String): String {
        val extension = name.substringAfterLast('.', "").lowercase()
        return when (extension) {
            "md", "markdown" -> "text/markdown"
            "csv" -> "text/csv"
            "json" -> "application/json"
            else -> MimeTypeMap.getSingleton().getMimeTypeFromExtension(extension)
                ?: "application/octet-stream"
        }
    }

    private fun copyTree(
        source: DocumentFile,
        target: File,
        depth: Int,
        budget: TreeBudget,
        onProgress: (TreeBudget) -> Unit = {},
    ) {
        if (depth > MAX_TREE_DEPTH) {
            throw IOException("Folder is nested too deeply")
        }
        budget.entries += 1
        if (budget.entries > MAX_TREE_ENTRIES) {
            throw IOException("Folder has too many items (limit $MAX_TREE_ENTRIES)")
        }
        onProgress(budget)
        when {
            source.isDirectory -> {
                if (!target.mkdirs() && !target.isDirectory) {
                    throw IOException("Cannot create ${target.name}")
                }
                for (child in source.listFiles()) {
                    val name = safeName(child.name, "item")
                    copyTree(child, uniqueChild(target, name), depth + 1, budget, onProgress)
                }
            }
            source.isFile -> {
                onProgress(budget)
                val parent = target.parentFile
                val declared = source.length()
                if (declared > 0 && parent != null && parent.usableSpace < declared + 8L * 1024 * 1024) {
                    throw IOException("Not enough storage to copy the selected folder")
                }
                val input = activity.contentResolver.openInputStream(source.uri)
                    ?: throw IOException("Cannot read ${source.name ?: "a file"}")
                input.use { stream ->
                    target.outputStream().use { output ->
                        val buffer = ByteArray(64 * 1024)
                        while (true) {
                            val read = stream.read(buffer)
                            if (read <= 0) break
                            budget.bytes += read
                            if (budget.bytes > MAX_TREE_BYTES) {
                                throw IOException("Folder is larger than 200 MB")
                            }
                            onProgress(budget)
                            output.write(buffer, 0, read)
                        }
                    }
                }
            }
            else -> {
                // Virtual or deleted provider entries have no readable bytes.
            }
        }
    }

    private fun uniqueChild(parent: File, name: String): File {
        var candidate = File(parent, name)
        var index = 2
        while (candidate.exists()) {
            candidate = File(parent, "$name ($index)")
            index += 1
        }
        return candidate
    }

    private fun safeName(raw: String?, fallback: String): String {
        val cleaned = raw.orEmpty()
            .replace('/', '_')
            .replace('\\', '_')
            .replace('\u0000', '_')
            .trim()
        return if (cleaned.isEmpty() || cleaned == "." || cleaned == "..") {
            fallback
        } else {
            cleaned.take(200)
        }
    }
}
