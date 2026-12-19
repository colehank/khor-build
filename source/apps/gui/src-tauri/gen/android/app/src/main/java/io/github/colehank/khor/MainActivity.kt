package io.github.colehank.khor

import android.content.Intent
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.webkit.WebView
import androidx.activity.OnBackPressedCallback
import androidx.activity.enableEdgeToEdge
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import cloud.khor.pages.KhorPagesPlugin
import java.util.Locale

class MainActivity : TauriActivity() {
  private var content: WebView? = null
  private var latestInsets: Insets? = null

  private data class Insets(
    val top: Float,
    val bottom: Float,
    val left: Float,
    val right: Float,
    val ime: Float,
  )

  private val systemBack = object : OnBackPressedCallback(true) {
    override fun handleOnBackPressed() {
      // A visible embedded page owns system back first: when it has its own
      // history, go back there instead of closing the page or backgrounding
      // Khor. At its first entry fall through to the app's DOM navigation.
      if (KhorPagesPlugin.handleSystemBack()) return
      val view = content
      if (view == null) {
        moveTaskToBack(true)
        return
      }
      // The page owns the navigation model; ask it first. `true` means it
      // moved (closed a sheet, left a detail page, opened a previous tab),
      // so the task stays in front. At the root, back backgrounds the task
      // instead of destroying the WebView and its in-memory sessions.
      view.evaluateJavascript(
        "(function(){try{return !!(window.__khorAndroidBack && window.__khorAndroidBack());}catch(e){return false;}})()",
      ) { handled ->
        if (handled != "true") {
          moveTaskToBack(true)
        }
      }
    }
  }

  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
    onBackPressedDispatcher.addCallback(this, systemBack)
  }

  override fun onWebViewCreate(webView: WebView) {
    content = webView
    super.onWebViewCreate(webView)
    // Tauri's plugin handles survive Activity recreation, so re-bind the
    // native pages plugin to this new Activity/WebView before any command.
    KhorPagesPlugin.attachWebView(this, webView)
    // Edge-to-edge WebView does not reliably expose env(safe-area-inset-*)
    // and may ignore interactive-widget=resizes-content. Forward the real
    // system-bar and IME insets to viewport.ts, which owns the shell's
    // height and safe variables for both phones.
    ViewCompat.setOnApplyWindowInsetsListener(window.decorView) { _, insets ->
      val density = resources.displayMetrics.density
      val bars = insets.getInsets(
        WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout(),
      )
      val ime = insets.getInsets(WindowInsetsCompat.Type.ime())
      latestInsets = Insets(
        bars.top / density,
        bars.bottom / density,
        bars.left / density,
        bars.right / density,
        ime.bottom / density,
      )
      pushInsets()
      insets
    }
    ViewCompat.requestApplyInsets(window.decorView)
    // The first insets can arrive before the page bundle has defined the
    // callback; a few delayed pushes cover a cold or slow first load.
    val handler = Handler(Looper.getMainLooper())
    for (delay in longArrayOf(0L, 250L, 800L, 1800L, 3500L)) {
      handler.postDelayed({ pushInsets() }, delay)
    }
  }

  override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
    if (KhorPagesPlugin.onFileChooserResult(requestCode, resultCode, data)) return
    super.onActivityResult(requestCode, resultCode, data)
  }

  private fun pushInsets() {
    val view = content ?: return
    val insets = latestInsets ?: return
    val script = String.format(
      Locale.US,
      "window.__khorAndroidInsets && window.__khorAndroidInsets(%.2f,%.2f,%.2f,%.2f,%.2f)",
      insets.top,
      insets.bottom,
      insets.left,
      insets.right,
      insets.ime,
    )
    view.evaluateJavascript(script, null)
  }

}
