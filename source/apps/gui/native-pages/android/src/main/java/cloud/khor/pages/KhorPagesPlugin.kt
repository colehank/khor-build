package cloud.khor.pages

import android.app.Activity
import android.content.ContentValues
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.Color
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.os.Handler
import android.os.Looper
import android.provider.MediaStore
import android.util.Log
import android.view.View
import android.view.ViewGroup
import android.webkit.WebChromeClient
import android.webkit.CookieManager
import android.webkit.WebResourceError
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import android.webkit.WebViewDatabase
import android.webkit.WebStorage
import android.webkit.ValueCallback
import android.widget.FrameLayout
import android.widget.Toast
import androidx.appcompat.app.AppCompatActivity
import androidx.core.content.ContextCompat
import androidx.webkit.ProxyConfig
import androidx.webkit.ProxyController
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import org.json.JSONObject
import java.io.ByteArrayInputStream
import java.io.File
import java.io.FileOutputStream
import java.io.InputStream
import java.net.HttpURLConnection
import java.net.InetSocketAddress
import java.net.Proxy as NetProxy
import java.net.URL
import java.net.URLDecoder
import kotlin.math.max
import kotlin.math.roundToInt

private const val TAG = "KhorPages"
private const val FILE_CHOOSER_REQUEST = 48271

@InvokeArg
class OpenPageArgs {
    lateinit var tab: String
    lateinit var url: String
    var proxy: String? = null
    var agent: String? = null
    var shim: String? = null
    var x: Double = 0.0
    var y: Double = 0.0
    var w: Double = 0.0
    var h: Double = 0.0
}

@InvokeArg
class PageTabArgs {
    lateinit var tab: String
}

@InvokeArg
class MovePageArgs {
    lateinit var tab: String
    var x: Double = 0.0
    var y: Double = 0.0
    var w: Double = 0.0
    var h: Double = 0.0
}

@InvokeArg
class PageStepArgs {
    lateinit var tab: String
    lateinit var way: String
}

private class PageRecord(
    val view: WebView,
    var proxy: String?,
    var url: String,
) {
    var visible: Boolean = false
    var failed: Boolean = false
    var reportedUrl: String = ""
    var reportedTitle: String = ""
    var reportedSteps: String = ""
}

/**
 * C2 MVP native page owner for Android.
 *
 * Android's ProxyController is process-wide, so this plugin enforces the same
 * single-exit rule as Rust/frontend: while any page is borrowed, a page with a
 * different (or direct) exit is refused; a proxy is cleared only after the
 * last borrowed page has been destroyed and the clear callback has completed.
 *
 * External pages are fresh WebViews with no Tauri JS interface. Only http(s)
 * top-level navigation is allowed; file/content subresources are blocked.
 */
@TauriPlugin
class KhorPagesPlugin(private var activity: Activity) : Plugin(activity) {
    companion object {
        @Volatile
        private var active: KhorPagesPlugin? = null

        /** MainActivity asks this before its DOM back handler. Returns true
         * only when a visible native page consumed the back as history. */
        @JvmStatic
        fun handleSystemBack(): Boolean = active?.backFromVisiblePage() ?: false

        /** Tauri keeps plugin handles across Activity recreation and only
         * calls load() once, so MainActivity.onWebViewCreate re-binds this
         * singleton to the new Activity and its main WebView. */
        @JvmStatic
        fun attachWebView(activity: Activity, webView: WebView) {
            active?.rebind(activity, webView)
        }

        /** MainActivity.onActivityResult forwards the system file picker here. */
        @JvmStatic
        fun onFileChooserResult(requestCode: Int, resultCode: Int, data: Intent?): Boolean {
            if (requestCode != FILE_CHOOSER_REQUEST) return false
            active?.completeFileChooser(resultCode, data)
            return true
        }
    }

    private var host: ViewGroup? = null
    private var mainWeb: WebView? = null
    private val records = HashMap<String, PageRecord>()
    private var activeProxy: String? = null
    private var proxyBusy = false
    private var pendingProxy: String? = null
    private val pendingOpens = ArrayList<Pair<Invoke, () -> Unit>>()
    private var storageBusy = false
    private val waitingForStorage = ArrayList<() -> Unit>()
    private var clearCacheOnNextOpen = false
    private var destroyed = false
    private var pendingFileCallback: ValueCallback<Array<Uri>>? = null
    private var pendingFileTab: String? = null

    /** Main-thread WebView callbacks cross JNI here; Rust emits to "main". */
    private external fun nativePageEvent(tab: String, kind: String, text: String)

    private val mainExecutor get() = ContextCompat.getMainExecutor(activity)
    private val density get() = activity.resources.displayMetrics.density

    init {
        active = this
    }

    private fun rebind(newActivity: Activity, webView: WebView) {
        val wasDestroyed = destroyed
        activity = newActivity
        mainWeb = webView
        host = webView.parent as? ViewGroup
        destroyed = false
        Log.i(TAG, "plugin rebound after Activity recreate; wasDestroyed=$wasDestroyed")
    }

    private fun findFirstWebView(view: View?): WebView? {
        if (view == null) return null
        if (view is WebView) return view
        if (view is ViewGroup) {
            for (i in 0 until view.childCount) {
                val found = findFirstWebView(view.getChildAt(i))
                if (found != null) return found
            }
        }
        return null
    }

    /**
     * Tauri's PluginHandle.loaded stays true, so load(webView) is not called
     * again when Android recreates the Activity. onResume still reaches every
     * plugin with the new Activity; re-bind to the first WebView in its window
     * (the newly created Khor main WebView). Normal resumes are no-ops.
     */
    override fun onResume(activity: AppCompatActivity) {
        super.onResume(activity)
        if (activity !== this.activity) {
            val web = findFirstWebView(activity.window?.decorView)
            if (web != null) {
                rebind(activity, web)
            } else {
                Log.w(TAG, "onResume with a new Activity but no WebView found")
            }
        }
    }

    /**
     * If the Activity is actually destroyed (configuration change not in
     * configChanges, task finish), release every native page and the
     * process-wide proxy override. Normal backgrounding does not destroy it;
     * process death is handled by the OS reclaiming the process, and the
     * next launch purges old web storage before its first page.
     */
    override fun onDestroy(activity: AppCompatActivity) {
        destroyed = true
        cancelPendingFileChooser()
        for ((invoke, _) in pendingOpens) {
            try { invoke.reject("activity destroyed") } catch (_: Exception) {}
        }
        pendingOpens.clear()
        waitingForStorage.clear()
        storageBusy = false
        val doomed = ArrayList(records.values)
        records.clear()
        for (record in doomed) {
            try {
                record.visible = false
                (record.view.parent as? ViewGroup)?.removeView(record.view)
                record.view.stopLoading()
                record.view.loadUrl("about:blank")
                record.view.destroy()
            } catch (e: Exception) {
                Log.w(TAG, "page destroy issue", e)
            }
        }
        mainWeb = null
        host = null
        val hadProxy = activeProxy != null || proxyBusy || pendingProxy != null
        Log.i(TAG, "activity destroy: pages=${doomed.size} hadProxy=$hadProxy")
        proxyBusy = true
        pendingProxy = null
        activeProxy = null
        if (hadProxy) {
            try {
                ProxyController.getInstance().clearProxyOverride(mainExecutor, Runnable {
                    proxyBusy = false
                })
            } catch (e: Exception) {
                proxyBusy = false
                Log.w(TAG, "proxy cleanup on destroy issue", e)
            }
        } else {
            proxyBusy = false
        }
        super.onDestroy(activity)
    }

    private fun backFromVisiblePage(): Boolean {
        val record = records.values.firstOrNull { it.visible && it.view.visibility == View.VISIBLE } ?: return false
        if (!record.view.canGoBack()) return false
        record.view.goBack()
        return true
    }

    override fun load(webView: WebView) {
        super.load(webView)
        Log.i(TAG, "plugin loaded")
        mainWeb = webView
        host = webView.parent as? ViewGroup
    }

    private fun px(css: Double): Int = max(0, (css * density).roundToInt())

    /**
     * Android WebView keeps one CookieManager/WebStorage/cache for the whole
     * process, so single-exit isolation means clearing the previous exit's
     * web data before the first page of the next exit loads. Cookies, form
     * data, HTTP auth and WebStorage (localStorage/IndexedDB) are global.
     * WebStorage.deleteAllData also wipes Khor's own tauri.localhost UI prefs,
     * so snapshot those first and restore them immediately after the wipe.
     * (Targeted WebStorage.deleteOrigin was tested on the Huawei WebView 114
     * and did not clear example.com localStorage, hence the full wipe.)
     */
    private fun purgeExitStorage(after: () -> Unit) {
        val main = mainWeb
        if (main == null) {
            finishStoragePurge(after)
            return
        }
        val snapshotScript = "(function(){try{const o={};for(let i=0;i<localStorage.length;i++){const k=localStorage.key(i);o[k]=localStorage.getItem(k);}return o;}catch(e){return {};}})()"
        main.evaluateJavascript(snapshotScript) { raw ->
            val snapshot = if (raw.isNullOrBlank() || raw == "null") "{}" else raw
            val cookies = CookieManager.getInstance()
            cookies.removeAllCookies { removed ->
                if (removed != true) Log.w(TAG, "cookie purge returned $removed")
                try {
                    cookies.flush()
                    val db = WebViewDatabase.getInstance(activity)
                    db.clearFormData()
                    db.clearHttpAuthUsernamePassword()
                } catch (e: Exception) {
                    Log.w(TAG, "cookie/db cleanup issue", e)
                }
                try {
                    WebStorage.getInstance().deleteAllData()
                } catch (e: Exception) {
                    Log.w(TAG, "web storage cleanup issue", e)
                }
                restoreMainPrefs(main, snapshot, 0, after)
            }
        }
    }

    /** deleteAllData can still be settling after it returns on this WebView;
     * write the saved Khor prefs back immediately and again after short beats,
     * and only then let the first page of the new exit open. */
    private fun restoreMainPrefs(main: WebView, snapshot: String, attempt: Int, after: () -> Unit) {
        if (destroyed) return
        val restore = "(function(){try{const o=$snapshot;localStorage.clear();let n=0;for(const k of Object.keys(o)){if(typeof o[k]==='string'){localStorage.setItem(k,o[k]);n++;}}return n+'/'+localStorage.length;}catch(e){return 'ERR:'+e;}})()"
        main.evaluateJavascript(restore) { raw ->
            Log.i(TAG, "storage restore attempt=$attempt snapshotLen=${snapshot.length} result=$raw")
            if (attempt < 2) {
                Handler(Looper.getMainLooper()).postDelayed({ restoreMainPrefs(main, snapshot, attempt + 1, after) }, if (attempt == 0) 250L else 600L)
            } else {
                finishStoragePurge(after)
            }
        }
    }

    private fun finishStoragePurge(after: () -> Unit) {
        if (destroyed) return
        clearCacheOnNextOpen = true
        activity.runOnUiThread { after() }
    }

    private fun isHostUrl(raw: String): Boolean {
        val uri = Uri.parse(raw)
        val scheme = uri.scheme?.lowercase()
        if (scheme != "http" && scheme != "https") return false
        val host = uri.host?.lowercase() ?: return false
        return host != "tauri.localhost" && host != "ipc.localhost" && !host.endsWith(".tauri.localhost")
    }

    private fun isAllowedNavigation(raw: String?): Boolean {
        if (raw.isNullOrBlank() || raw == "about:blank") return true
        return isHostUrl(raw)
    }

    private fun pageHost(): ViewGroup? {
        val parent = host ?: (mainWeb?.parent as? ViewGroup)
        if (parent != null) host = parent
        return parent
    }

    private fun newLayout(parent: ViewGroup, x: Int, y: Int, w: Int, h: Int): ViewGroup.MarginLayoutParams {
        val lp: ViewGroup.MarginLayoutParams = if (parent is FrameLayout) FrameLayout.LayoutParams(w, h) else ViewGroup.MarginLayoutParams(w, h)
        lp.width = w
        lp.height = h
        lp.leftMargin = x
        lp.topMargin = y
        return lp
    }

    private fun place(record: PageRecord, x: Double, y: Double, w: Double, h: Double) {
        val parent = record.view.parent as? ViewGroup ?: return
        val lp = newLayout(parent, px(x), px(y), px(w), px(h))
        record.view.layoutParams = lp
        record.view.requestLayout()
    }

    private fun reportUrl(tab: String, record: PageRecord, url: String) {
        if (url.isEmpty() || url == "about:blank" || url == record.reportedUrl) return
        record.reportedUrl = url
        nativePageEvent(tab, "went", url)
    }

    private fun reportSteps(tab: String, record: PageRecord) {
        val text = (if (record.view.canGoBack()) "1" else "0") + (if (record.view.canGoForward()) "1" else "0")
        if (text == record.reportedSteps) return
        record.reportedSteps = text
        nativePageEvent(tab, "steps", text)
    }

    private fun createView(tab: String, agent: String?, shim: String?): WebView {
        val view = WebView(activity)
        val settings = view.settings
        settings.javaScriptEnabled = true
        settings.domStorageEnabled = true
        settings.javaScriptCanOpenWindowsAutomatically = false
        settings.setSupportMultipleWindows(false)
        settings.allowFileAccess = false
        settings.allowContentAccess = false
        settings.mixedContentMode = WebSettings.MIXED_CONTENT_NEVER_ALLOW
        settings.mediaPlaybackRequiresUserGesture = true
        if (!agent.isNullOrBlank()) settings.userAgentString = agent
        view.setBackgroundColor(Color.WHITE)
        view.webChromeClient = object : WebChromeClient() {
            override fun onReceivedTitle(view: WebView, title: String) {
                val record = records[tab]
                if (record?.view !== view || title.isBlank() || title == record.reportedTitle) return
                record.reportedTitle = title
                nativePageEvent(tab, "title", title)
            }

            override fun onShowFileChooser(
                view: WebView,
                filePathCallback: ValueCallback<Array<Uri>>,
                fileChooserParams: WebChromeClient.FileChooserParams,
            ): Boolean {
                if (records[tab]?.view !== view || destroyed) {
                    filePathCallback.onReceiveValue(null)
                    return false
                }
                cancelPendingFileChooser()
                val accepts = (fileChooserParams.acceptTypes ?: emptyArray())
                    .filter { it.isNotBlank() && it != "*/*" && (it.contains("/") || it.startsWith(".")) }
                    .map { if (it.startsWith(".")) "*/*" else it }
                    .distinct()
                val intent = Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
                    addCategory(Intent.CATEGORY_OPENABLE)
                    type = if (accepts.size == 1) accepts[0] else "*/*"
                    if (accepts.size > 1) putExtra(Intent.EXTRA_MIME_TYPES, accepts.toTypedArray())
                    putExtra(Intent.EXTRA_ALLOW_MULTIPLE, fileChooserParams.mode == WebChromeClient.FileChooserParams.MODE_OPEN_MULTIPLE)
                }
                pendingFileCallback = filePathCallback
                pendingFileTab = tab
                return try {
                    activity.startActivityForResult(intent, FILE_CHOOSER_REQUEST)
                    true
                } catch (e: Exception) {
                    Log.w(TAG, "file chooser unavailable", e)
                    cancelPendingFileChooser()
                    false
                }
            }
        }
        view.webViewClient = object : WebViewClient() {
            override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
                val allowed = isAllowedNavigation(request.url.toString())
                if (!allowed) Log.w(TAG, "blocked navigation ${request.url}")
                return !allowed
            }

            override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse? {
                val scheme = request.url.scheme?.lowercase()
                if (scheme == "file" || scheme == "content" || scheme == "android.resource") {
                    Log.w(TAG, "blocked resource ${request.url}")
                    return WebResourceResponse("text/plain", "utf-8", ByteArrayInputStream(ByteArray(0)))
                }
                return null
            }

            override fun onPageFinished(view: WebView, url: String) {
                val record = records[tab]
                if (record?.view !== view) return
                if (url.isNotBlank()) record.url = url
                nativePageEvent(tab, "finish", url)
                reportUrl(tab, record, url)
                reportSteps(tab, record)
            }

            override fun doUpdateVisitedHistory(view: WebView, url: String?, isReload: Boolean) {
                val record = records[tab]
                if (record?.view !== view) return
                if (!url.isNullOrBlank()) reportUrl(tab, record, url)
                if (!url.isNullOrBlank()) record.url = url
                reportSteps(tab, record)
            }

            override fun onPageStarted(view: WebView, url: String?, favicon: Bitmap?) {
                val record = records[tab]
                if (record?.view !== view) return
                if (!url.isNullOrBlank()) record.url = url
                record.failed = false
                if (record.visible) view.visibility = View.VISIBLE
                nativePageEvent(tab, "begin", url ?: "")
            }

            override fun onPageCommitVisible(view: WebView, url: String?) {
                if (records[tab]?.view !== view) return
                nativePageEvent(tab, "commit", url ?: "")
            }

            override fun onReceivedError(view: WebView, request: WebResourceRequest, error: WebResourceError) {
                val record = records[tab]
                if (!request.isForMainFrame || record?.view !== view) return
                // Chromium's built-in error document is not khor's failure UI.
                // Hide only the native overlay; the DOM failure deck/retry stays.
                record.failed = true
                if (record.visible) view.visibility = View.INVISIBLE
                val payload = JSONObject()
                    .put("url", request.url.toString())
                    .put("code", error.errorCode)
                    .put("description", error.description?.toString() ?: "page load failed")
                    .toString()
                nativePageEvent(tab, "fail", payload)
            }
        }
        view.setDownloadListener { url, userAgent, contentDisposition, mimetype, _ ->
            handleDownload(url, userAgent, contentDisposition, mimetype)
        }
        // The shim is only ever supplied by Rust for a borrowed page, after
        // the borrow and its loopback lease exist. It is injected without any
        // native JS interface so the page cannot reach Tauri commands.
        if (!shim.isNullOrBlank() && WebViewFeature.isFeatureSupported(WebViewFeature.DOCUMENT_START_SCRIPT)) {
            try {
                WebViewCompat.addDocumentStartJavaScript(view, shim, setOf("*"))
            } catch (e: Exception) {
                Log.w(TAG, "document-start shim was not installed", e)
            }
        }
        return view
    }

    private fun cancelPendingFileChooser() {
        val callback = pendingFileCallback ?: return
        pendingFileCallback = null
        pendingFileTab = null
        try { callback.onReceiveValue(null) } catch (_: Exception) {}
    }

    private fun completeFileChooser(resultCode: Int, data: Intent?) {
        val callback = pendingFileCallback ?: return
        val tab = pendingFileTab
        pendingFileCallback = null
        pendingFileTab = null
        if (destroyed || tab == null || records[tab] == null || resultCode != Activity.RESULT_OK || data == null) {
            callback.onReceiveValue(null)
            return
        }
        val clip = data.clipData
        val uris: Array<Uri>? = when {
            clip != null && clip.itemCount > 0 -> Array(clip.itemCount) { clip.getItemAt(it).uri }
            data.data != null -> arrayOf(data.data!!)
            else -> null
        }
        callback.onReceiveValue(if (uris.isNullOrEmpty()) null else uris)
    }

    private fun toastDownload(message: String) {
        try {
            activity.runOnUiThread {
                try { Toast.makeText(activity, message, Toast.LENGTH_LONG).show() } catch (_: Exception) {}
            }
        } catch (_: Exception) {}
    }

    /**
     * Android WebView has no default download UI. Fetch the attachment in a
     * worker through the active borrow proxy (or directly), using the page's
     * cookies/UA, and publish it into Downloads via MediaStore on API 29+.
     * Blob/data URLs and non-HTTP links are rejected with a visible message.
     */
    private fun handleDownload(rawUrl: String, agent: String?, contentDisposition: String?, mimetype: String?) {
        val scheme = Uri.parse(rawUrl).scheme?.lowercase()
        Log.i(TAG, "download requested url=$rawUrl mime=$mimetype disposition=$contentDisposition proxied=${activeProxy != null}")
        if (scheme != "http" && scheme != "https") {
            toastDownload("暂不支持此类型下载")
            return
        }
        val proxyRaw = activeProxy
        val fallbackAgent = try { WebSettings.getDefaultUserAgent(activity) } catch (_: Exception) { null }
        Thread {
            try {
                val proxy = proxyRaw?.let { downloadProxy(it) }
                val saved = downloadThroughProxy(rawUrl, agent ?: fallbackAgent, proxy, mimetype, contentDisposition)
                Log.i(TAG, "download saved: $saved")
                toastDownload("已下载：${saved.substringAfterLast('/')}")
            } catch (e: Exception) {
                Log.e(TAG, "download failed", e)
                toastDownload("下载失败：${e.message ?: "未知错误"}")
            }
        }.start()
    }

    private fun downloadProxy(raw: String): NetProxy {
        val hp = raw.removePrefix("http://").trimEnd('/')
        val colon = hp.lastIndexOf(':')
        if (colon <= 0 || colon == hp.length - 1) throw IllegalStateException("invalid download proxy")
        val port = hp.substring(colon + 1).toIntOrNull() ?: throw IllegalStateException("invalid download proxy port")
        var host = hp.substring(0, colon)
        if (host.startsWith("[") && host.endsWith("]")) host = host.substring(1, host.length - 1)
        return NetProxy(NetProxy.Type.HTTP, InetSocketAddress(host, port))
    }

    private fun downloadName(disposition: String?, url: String): String {
        var picked: String? = null
        if (!disposition.isNullOrBlank()) {
            val star = Regex("filename\\*\\s*=\\s*([^;]+)", RegexOption.IGNORE_CASE).find(disposition)?.groupValues?.get(1)?.trim()?.trim('"')
            if (!star.isNullOrBlank()) {
                val encoded = if (star.contains("''")) star.substringAfter("''") else star
                picked = try { URLDecoder.decode(encoded, "UTF-8") } catch (_: Exception) { encoded }
            } else {
                val plain = Regex("filename\\s*=\\s*\"([^\"]+)\"|filename\\s*=\\s*([^;]+)", RegexOption.IGNORE_CASE).find(disposition)
                if (plain != null) picked = plain.groupValues[1].ifBlank { plain.groupValues[2] }.trim().trim('"')
            }
        }
        if (picked.isNullOrBlank()) picked = Uri.parse(url).lastPathSegment?.substringBefore('?') ?: "download.bin"
        val safe = picked.replace(Regex("[\\\\/:*?\"<>|\\u0000-\\u001f]"), "_").trim().trimEnd('.').take(120)
        return if (safe.isBlank() || safe == "." || safe == "..") "download.bin" else safe
    }

    private fun saveDownload(name: String, mime: String, input: InputStream): String {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            val resolver = activity.contentResolver
            val values = ContentValues().apply {
                put(MediaStore.Downloads.DISPLAY_NAME, name)
                put(MediaStore.Downloads.MIME_TYPE, mime)
                put(MediaStore.Downloads.RELATIVE_PATH, Environment.DIRECTORY_DOWNLOADS)
                put(MediaStore.Downloads.IS_PENDING, 1)
            }
            val item = resolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values)
                ?: throw IllegalStateException("cannot create download")
            try {
                val out = resolver.openOutputStream(item) ?: throw IllegalStateException("no download stream")
                out.use { output -> input.use { source -> source.copyTo(output, 64 * 1024) } }
                val done = ContentValues().apply { put(MediaStore.Downloads.IS_PENDING, 0) }
                resolver.update(item, done, null, null)
                return "Downloads/$name"
            } catch (e: Exception) {
                try { resolver.delete(item, null, null) } catch (_: Exception) {}
                throw e
            }
        }
        val dir = (activity.getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS) ?: activity.filesDir).also { it.mkdirs() }
        val file = File(dir, name)
        FileOutputStream(file).use { output -> input.use { source -> source.copyTo(output, 64 * 1024) } }
        return file.absolutePath
    }

    private fun downloadThroughProxy(
        rawUrl: String,
        agent: String?,
        proxy: NetProxy?,
        fallbackMime: String?,
        fallbackDisposition: String?,
    ): String {
        var current = rawUrl
        for (hop in 0..5) {
            val opened = if (proxy == null) URL(current).openConnection() else URL(current).openConnection(proxy)
            val conn = opened as? HttpURLConnection ?: throw IllegalStateException("unsupported download URL")
            try {
                conn.connectTimeout = 20_000
                conn.readTimeout = 30_000
                conn.instanceFollowRedirects = false
                conn.useCaches = false
                if (!agent.isNullOrBlank()) conn.setRequestProperty("User-Agent", agent)
                conn.setRequestProperty("Accept", "*/*")
                val hopCookie = try { CookieManager.getInstance().getCookie(current) } catch (_: Exception) { null }
                if (!hopCookie.isNullOrBlank()) conn.setRequestProperty("Cookie", hopCookie)
                val code = conn.responseCode
                if (code in 300..399) {
                    val location = conn.getHeaderField("Location") ?: throw IllegalStateException("HTTP $code")
                    if (hop == 5) throw IllegalStateException("too many redirects")
                    current = URL(URL(current), location).toString()
                    continue
                }
                if (code !in 200..299) throw IllegalStateException("HTTP $code")
                val mime = (conn.contentType ?: "").substringBefore(';').trim().ifEmpty { fallbackMime ?: "application/octet-stream" }
                val name = downloadName(conn.getHeaderField("Content-Disposition") ?: fallbackDisposition, current)
                val input = conn.inputStream ?: throw IllegalStateException("no response body")
                return saveDownload(name, mime, input)
            } finally {
                try { conn.disconnect() } catch (_: Exception) {}
            }
        }
        throw IllegalStateException("too many redirects")
    }

    private fun installProxy(proxy: String?, after: () -> Unit) {
        proxyBusy = true
        pendingProxy = proxy
        val controller = ProxyController.getInstance()
        val callback = Runnable {
            if (destroyed) {
                proxyBusy = false
                activeProxy = null
                pendingProxy = null
                try {
                    if (proxy != null) ProxyController.getInstance().clearProxyOverride(mainExecutor, Runnable {})
                } catch (_: Exception) {}
                return@Runnable
            }
            proxyBusy = false
            activeProxy = proxy
            val ready = ArrayList(pendingOpens)
            pendingOpens.clear()
            pendingProxy = null
            after()
            for ((invoke, op) in ready) {
                try {
                    op()
                } catch (e: Exception) {
                    invoke.reject(e.message ?: "page open failed")
                }
            }
        }
        try {
            if (proxy == null) {
                controller.clearProxyOverride(mainExecutor, callback)
            } else {
                val config = ProxyConfig.Builder()
                    .addProxyRule("http://$proxy")
                    .build()
                controller.setProxyOverride(config, mainExecutor, callback)
            }
        } catch (e: Exception) {
            proxyBusy = false
            pendingProxy = null
            pendingOpens.clear()
            throw e
        }
    }

    private fun openRecord(invoke: Invoke, args: OpenPageArgs, proxy: String?, url: String) {
        if (records.isEmpty()) {
            waitingForStorage.add { openRecordNow(invoke, args, proxy, url) }
            if (storageBusy) return
            storageBusy = true
            purgeExitStorage {
                storageBusy = false
                val ready = ArrayList(waitingForStorage)
                waitingForStorage.clear()
                for (op in ready) {
                    try {
                        op()
                    } catch (e: Exception) {
                        Log.e(TAG, "queued page open failed", e)
                    }
                }
            }
            return
        }
        openRecordNow(invoke, args, proxy, url)
    }

    private fun openRecordNow(invoke: Invoke, args: OpenPageArgs, proxy: String?, url: String) {
        try {
            val parent = pageHost()
            if (parent == null) {
                invoke.reject("main webview is not attached")
                return
            }
            val existing = records[args.tab]
            if (existing != null) {
                if (existing.proxy != proxy) {
                    invoke.reject("page exit mismatched; close pages before switching proxy")
                    return
                }
                place(existing, args.x, args.y, args.w, args.h)
                if (existing.url != url || existing.failed) {
                    existing.url = url
                    existing.failed = false
                    existing.reportedUrl = ""
                    existing.reportedTitle = ""
                    existing.view.loadUrl(url)
                }
                invoke.resolve(JSObject())
                return
            }
            val view = createView(args.tab, args.agent, args.shim)
            if (clearCacheOnNextOpen) {
                clearCacheOnNextOpen = false
                try { view.clearCache(true) } catch (e: Exception) { Log.w(TAG, "cache clear issue", e) }
            }
            val record = PageRecord(view, proxy, url)
            records[args.tab] = record
            view.visibility = View.INVISIBLE
            parent.addView(view, newLayout(parent, px(args.x), px(args.y), px(args.w), px(args.h)))
            view.loadUrl(url)
            invoke.resolve(JSObject())
        } catch (e: Exception) {
            Log.e(TAG, "page record open failed", e)
            records.remove(args.tab)?.let { record ->
                (record.view.parent as? ViewGroup)?.removeView(record.view)
                record.view.destroy()
            }
            invoke.reject(e.message ?: "page open failed")
        }
    }

    @Command
    fun openPage(invoke: Invoke) {
        val args = invoke.parseArgs(OpenPageArgs::class.java)
        activity.runOnUiThread {
            try {
                if (!isHostUrl(args.url)) {
                    invoke.reject("only http(s) pages are allowed")
                    return@runOnUiThread
                }
                // Rust passes borrow.addr as host:port; older callers may
                // include the scheme. Normalize to host:port and accept only
                // a loopback address before handing it to ProxyController.
                val rawProxy = args.proxy?.trim()?.takeIf { it.isNotEmpty() }
                val wanted = rawProxy?.removePrefix("http://")
                if (wanted != null && !Regex("^(127\\.0\\.0\\.1|localhost|\\[::1\\]):\\d+$").matches(wanted)) {
                    invoke.reject("page proxy must be an http loopback address")
                    return@runOnUiThread
                }
                val existing = records[args.tab]
                if (existing != null && existing.proxy != wanted) {
                    invoke.reject("page exit mismatched; close pages before switching proxy")
                    return@runOnUiThread
                }
                if (proxyBusy) {
                    if (pendingProxy != wanted) {
                        invoke.reject("page exit mismatched while a proxy is being installed")
                        return@runOnUiThread
                    }
                    pendingOpens.add(invoke to { openRecord(invoke, args, wanted, args.url) })
                    return@runOnUiThread
                }
                if (wanted != activeProxy) {
                    if (records.isNotEmpty()) {
                        invoke.reject("page exit mismatched; close pages before switching proxy")
                        return@runOnUiThread
                    }
                    installProxy(wanted) { openRecord(invoke, args, wanted, args.url) }
                    return@runOnUiThread
                }
                openRecord(invoke, args, wanted, args.url)
            } catch (e: Exception) {
                Log.e(TAG, "openPage failed", e)
                invoke.reject(e.message ?: "page open failed")
            }
        }
    }

    @Command
    fun movePage(invoke: Invoke) {
        val args = invoke.parseArgs(MovePageArgs::class.java)
        activity.runOnUiThread {
            try {
                records[args.tab]?.let { place(it, args.x, args.y, args.w, args.h) }
                invoke.resolve(JSObject())
            } catch (e: Exception) {
                invoke.reject(e.message ?: "page move failed")
            }
        }
    }

    @Command
    fun hidePage(invoke: Invoke) {
        val args = invoke.parseArgs(PageTabArgs::class.java)
        activity.runOnUiThread {
            try {
                records[args.tab]?.let {
                    it.visible = false
                    it.view.visibility = View.GONE
                }
                mainWeb?.requestFocus()
                invoke.resolve(JSObject())
            } catch (e: Exception) {
                invoke.reject(e.message ?: "page hide failed")
            }
        }
    }

    @Command
    fun showPage(invoke: Invoke) {
        val args = invoke.parseArgs(PageTabArgs::class.java)
        activity.runOnUiThread {
            try {
                records[args.tab]?.let {
                    it.visible = true
                    if (!it.failed) {
                        it.view.visibility = View.VISIBLE
                        it.view.bringToFront()
                        it.view.requestFocus()
                    }
                }
                invoke.resolve(JSObject())
            } catch (e: Exception) {
                invoke.reject(e.message ?: "page show failed")
            }
        }
    }

    @Command
    fun closePage(invoke: Invoke) {
        val args = invoke.parseArgs(PageTabArgs::class.java)
        activity.runOnUiThread {
            try {
                val record = records.remove(args.tab)
                if (pendingFileTab == args.tab) cancelPendingFileChooser()
                if (record != null) {
                    record.visible = false
                    (record.view.parent as? ViewGroup)?.removeView(record.view)
                    record.view.stopLoading()
                    record.view.loadUrl("about:blank")
                    record.view.destroy()
                }
                val borrowedLeft = records.values.any { it.proxy != null }
                if (!borrowedLeft && activeProxy != null) {
                    if (proxyBusy) {
                        invoke.reject("page proxy is busy")
                        return@runOnUiThread
                    }
                    proxyBusy = true
                    ProxyController.getInstance().clearProxyOverride(mainExecutor, Runnable {
                        proxyBusy = false
                        activeProxy = null
                        invoke.resolve(JSObject())
                    })
                } else {
                    invoke.resolve(JSObject())
                }
            } catch (e: Exception) {
                invoke.reject(e.message ?: "page close failed")
            }
        }
    }

    @Command
    fun pageSteps(invoke: Invoke) {
        val args = invoke.parseArgs(PageTabArgs::class.java)
        activity.runOnUiThread {
            try {
                val out = JSObject()
                val record = records[args.tab]
                out.put("present", record != null)
                if (record != null) {
                    out.put("back", record.view.canGoBack())
                    out.put("forward", record.view.canGoForward())
                } else {
                    out.put("back", false)
                    out.put("forward", false)
                }
                invoke.resolve(out)
            } catch (e: Exception) {
                invoke.reject(e.message ?: "page steps failed")
            }
        }
    }

    @Command
    fun pageStep(invoke: Invoke) {
        val args = invoke.parseArgs(PageStepArgs::class.java)
        activity.runOnUiThread {
            try {
                val record = records[args.tab]
                if (record == null) {
                    invoke.reject("no page for tab")
                    return@runOnUiThread
                }
                val view = record.view
                when (args.way) {
                    "back" -> if (view.canGoBack()) view.goBack()
                    "forward" -> if (view.canGoForward()) view.goForward()
                    "reload", "retry", "pass" -> view.reload()
                    "stop" -> {
                        view.stopLoading()
                        nativePageEvent(args.tab, "cancel", "")
                    }
                    else -> {
                        invoke.reject("no such native navigation control: ${args.way}")
                        return@runOnUiThread
                    }
                }
                invoke.resolve(JSObject())
            } catch (e: Exception) {
                invoke.reject(e.message ?: "page step failed")
            }
        }
    }
}
