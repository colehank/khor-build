package io.github.colehank.khor

import android.app.Application
import android.content.Context
import android.os.Build
import android.provider.Settings
import android.system.Os
import android.util.Log

/**
 * Installs the process environment before any Activity, ContentProvider or
 * Tauri/Wry entry point can start Rust. Activity.onCreate was already too late
 * in the first emulator run: khor's store fell back to the read-only root and
 * the session list failed with EROFS.
 */
class KhorApplication : Application() {
  override fun attachBaseContext(base: Context) {
    super.attachBaseContext(base)
    installEnvironment(base)
  }

  private fun installEnvironment(base: Context) {
    try {
      val home = base.filesDir.absolutePath
      Os.setenv("HOME", home, true)
      Os.setenv("KHOR_HOME", home, true)
      // Rust's temp_dir() otherwise points at the read-only /tmp on Android.
      Os.setenv("TMPDIR", base.cacheDir.absolutePath, true)
      val language = base.resources.configuration.locales[0].toLanguageTag().replace('-', '_')
      if (language.isNotEmpty()) {
        Os.setenv("LANG", language, true)
      }
      val device = Build.MODEL.trim().take(64)
      if (device.isNotEmpty()) {
        Os.setenv("KHOR_NAME", device, true)
      }
      val androidId = try {
        Settings.Secure.getString(base.contentResolver, Settings.Secure.ANDROID_ID)
      } catch (_: Throwable) {
        null
      }
      if (!androidId.isNullOrBlank()) {
        Os.setenv("KHOR_ANDROID_ID", androidId, true)
      }
      Log.i("KhorApplication", "installed env: home=$home tmp=${base.cacheDir.absolutePath} lang=$language model=${Build.MODEL}")
    } catch (error: Throwable) {
      Log.e("KhorApplication", "failed to install process environment", error)
    }
  }
}
