import "./lib/polyfills";
import {installReadPerformance} from './lib/read-performance';
import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import { isMenuFace } from "./api";
import { MenuFace } from "./components/OmniMenu";
import { Fault } from "./components/Fault";
import "./styles/tokens.css";
import "./styles/app.css";
import "./styles/glisse-theme.css";
import { followSystemTheme, mirroredPref, wearTheme } from "./theme";
import { mirroredLang, speakLang } from "./lang";
import { followWindowKey } from "./lib/window-key";
import { followVisualViewport } from "./lib/viewport";
import { wearTypeSize } from "./lib/type-size";
import { wearTermFont } from "./lib/term-font";
import { followModality } from "./lib/modality";
import { followScrollEdge } from "./lib/scroll-edge";
import { followFieldSwipe } from "./lib/field-swipe";
import { wearTermPalette } from "./lib/term-theme";
import { followWindowSurface } from "./lib/window-surface";
import { followUpdatePreparation } from "./lib/update-lifecycle";

// Android's system WebView can be arbitrarily old (the API 29 emulator image
// ships Chrome 74). The JS bundle is lowered to chrome74 and polyfilled for
// that engine, but Khor's CSS (Tailwind 4's @layer, oklch colours, :has) needs
// roughly Chrome 111. Rather than render an unstyled, unusable screen, tell an
// Android user with an old WebView exactly what to update. Other platforms
// keep whatever WebKit/WebView they already ship.
function webViewCssIsCurrent(): boolean {
  try {
    return typeof CSS !== "undefined"
      && typeof CSS.supports === "function"
      && CSS.supports("color", "oklch(50% 0.1 120)")
      && CSS.supports("color", "color-mix(in srgb, red, blue)")
      && CSS.supports("selector(:has(*))");
  } catch {
    return false;
  }
}
const androidNeedsNewWebView = /\bAndroid\b/i.test(navigator.userAgent) && !webViewCssIsCurrent();

function WebViewTooOld() {
  return (
    <div
      role="alert"
      style={{
        // Numeric fallbacks (React emits px) are deliberate: this screen is
        // shown only when the modern CSS tokens cannot be trusted.
        minHeight: "100vh",
        boxSizing: "border-box",
        paddingTop: 32,
        paddingBottom: 32,
        paddingLeft: 24,
        paddingRight: 24,
        background: "#f4f4ef",
        color: "#1a1a14",
        fontFamily: "sans-serif",
        fontSize: 16,
        lineHeight: 1.6,
      }}
    >
      <h1 style={{ marginTop: 0, marginBottom: 16, fontSize: 24 }}>需要更新 Android System WebView</h1>
      <p style={{ marginTop: 0, marginBottom: 12 }}>
        Khor 需要支持现代 CSS 的 Android System WebView。请在 Play 商店更新
        “Android System WebView”或 Chrome，然后重新打开 Khor。
      </p>
      <p style={{ margin: 0 }}>
        Khor needs a current Android System WebView. Update “Android System
        WebView” or Chrome from the Play Store, then reopen Khor.
      </p>
    </div>
  );
}

// Unified C: the browser composites live text and media behind the glass.
// Keep Glisse's material and motion without a repainted/refraction backdrop.
// This root policy also covers portaled menus and ignores old Lab URL flags.
document.documentElement.dataset.glisseRefraction = "off";
installReadPerformance();

// **The theme is stamped before React is asked for a frame** (批 D2).
//
// Every stylesheet keys its dark half off `:root[data-theme]` now
// (tokens.css says why: the alternative was a second copy of the
// palette), so an unstamped root paints light — and a dark-desktop
// machine would show one white frame before the first answer arrived.
//
// It is stamped from the **mirror** here, not from the store: the store
// is behind an async call and this has to be synchronous to be worth
// anything. `index.html` has already done exactly this before the
// bundle loaded; doing it again costs one attribute write and is what
// keeps this file honest when that frame is not there (the web face
// served from a different document, a test harness mounting the app).
// The real answer replaces it the moment `khor config` answers
// (`App.tsx`), and the two agree on every launch but the first after a
// change.
wearTheme(mirroredPref());
followSystemTheme();

// **…and the language, for the same reason and from the same kind of
// mirror** (批 D3). Every word on screen is a property read off the
// generated catalog, and a read is not reactive — so this has to be
// settled before the first render rather than corrected after it.
//
// From the mirror, not the store: the store is behind an async call.
// The real answer replaces it the moment `khor config` answers
// (`App.tsx`), and the two agree on every launch but the first after
// somebody changes it.
speakLang(mirroredLang());

followWindowKey();

// The soft keyboard takes room from the shell rather than covering it
// (`lib/viewport`, 2026-10-02).
followVisualViewport();

// 外观's two text sizes, before the first frame (`lib/type-size`).
wearTypeSize();
wearTermFont();
wearTermPalette();
followWindowSurface();

// The focus ring is the keyboard's (`lib/modality`).
followModality();

// A page scrolled under its head fades into it (`lib/scroll-edge`).
followScrollEdge();

// A drag down the page lowers the keyboard of a field outside the
// terminal (`lib/field-swipe`, UX-43 §3).
followFieldSwipe();

// The keyless screen this file used to paint is the server's job now
// (记住一次批): the page itself sits behind the key, so a browser with
// no credential gets the refusal page before one byte of this script —
// and this script running at all means the door already opened (a `?k=`
// link, or the remembered cookie that same-origin fetches carry on
// their own).
//
// **Two roots, one page.** The app's completions are drawn in a small
// window of its own when a browsing tab's page would otherwise cover them
// (`show_menu`), and that window loads this same page with `?face=menu` on
// it. A second HTML entry point was the other road and it is the worse
// one: the menu's look would then be defined in two places, and the two
// would drift the first time either was restyled.
//
// **The last seam** (`components/Fault`): the app's own seams take a
// broken part down alone; whatever reaches this one is the shell itself,
// and the window says one sentence with 重试 rather than going blank.
ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    {androidNeedsNewWebView
      ? <WebViewTooOld />
      : <Fault name="app" className="h-dvh">{isMenuFace ? <MenuFace /> : <App />}</Fault>}
  </React.StrictMode>,
);
if (!isMenuFace) followUpdatePreparation();
