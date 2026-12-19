import { createHash } from "node:crypto";
import path from "node:path";
import { readFileSync, readdirSync, realpathSync } from "node:fs";
import { defineConfig, mergeConfig, searchForWorkspaceRoot, type Plugin } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";
import { startupPreloads } from "./scripts/chunk-preload.mjs";

// In WebView2, :has(...) followed by an unqualified child invalidates
// unrelated subtrees on every selection change, even with no dialog open.
// Keep specificity and declaration order. Count action siblings from the
// end, and look for the scroll bar edge from the painted first child.
function scopeGlisseSelectors(source: string): string {
  return source
    .replace(".lg-dialog-actions:has(>:nth-child(3))>*",
      ".lg-dialog-actions>:nth-last-child(n+3),.lg-dialog-actions>:nth-last-child(n+3)~*")
    .replaceAll(":has(>.lg-scroll-edge[data-bar])>:first-child",
      ">:first-child:is(.lg-scroll-edge[data-bar],:has(~.lg-scroll-edge[data-bar]))");
}

// ResizeObserver supplies the initial laid-out state. Reading client rects
// while every newly mounted message control subscribes forces layout during
// page commits. Treat visibility as unknown until that first delivery; retry
// already deduplicates queued/running/completed/settling/stopped rehearsals.
function deferGlisseRehearsal(source: string): string {
  // React can detach a node before passive cleanup cancels the idle callback.
  // Pass the turn on before kind() touches refs cleared during that commit.
  return source
    .replace("\t\tlet was = !unseen(control);", "\t\tlet was = false;")
    .replace("const of = kind();", "if (!control?.isConnected) return pass(go);\n\t\t\tconst of = kind();");
}

// Glisse 1.0.2 keeps a 1.5s click guard after a touch hold. When the
// release lands on the portal, that guard remains armed on the source row.
// A new primary press starts a new gesture. Keep Glisse's protection for
// the old release, including when it lands back on the original row.
// Apply only to the locked ESM entry, in memory, in both Lab and the App.
const contextMenuGesture: Plugin = {
  name: "glisse-context-menu-gesture",
  enforce: "pre",
  transform(code, id) {
    // The dev server may append its dependency version to an excluded ESM
    // module. Do not transform ?raw or other non-module requests.
    if (!/\/glisse\/dist\/index\.js(?:\?v=[\da-f]+)?$/i.test(id)) return null;
    const press = "pressed.current = document.activeElement;";
    if (createHash("sha256").update(code).digest("hex") !==
        "ae5333b33858508fdfd008041da834fe42210357b1fdc79506d59ad574f6bc8f") {
      this.error("Recheck the Glisse gesture and selector fixes before updating the SDK");
    }
    return deferGlisseRehearsal(scopeGlisseSelectors(code)).replace(press, `if (event.isPrimary) held.current = -Infinity;\n\t\t\t${press}`);
  },
};

// KaTeX's sheet names three files per font (woff2, woff, ttf) and the
// bundler would ship all three — about 0.8 MB the binary carries and no
// engine this app runs in ever reads. Only the woff2 stays (lane
// md-render, `lib/md/math`).
const katexWoff2Only = {
  name: "katex-woff2-only",
  enforce: "pre" as const,
  transform(code: string, id: string) {
    if (!/katex(\.min)?\.css$/.test(id)) return null;
    return code.replace(/,\s*url\([^)]*\.(?:woff|ttf)\)\s*format\("(?:woff|truetype)"\)/g, "");
  },
};

/**
 * **Keep Windows' split chunks available after the startup burst.**
 *
 * The Windows custom asset protocol can stop answering later requests
 * (2026-11-16: a lazy terminal chunk never arrived). Keep every existing
 * preload in the document head, including the Windows-only Office list.
 * Inlining all imports would put the whole renderer graph on first paint.
 *
 * modulepreload also parses and compiles; it is not a fetch-only hint.
 * Giving every optional renderer the same priority as the entry competes
 * with the first list. Keep the entry's transitive static imports at their
 * normal priority and mark only the remaining preloads low. No request is
 * removed or moved to a later lifecycle event; engines without the hint
 * keep the previous behavior. The installed first-list and later lazy-view
 * checks must both pass before accepting a measured startup improvement.

 */
const preloadEveryChunk: Plugin = {
  name: "khor-preload-chunks",
  enforce: "post" as const,
  transformIndexHtml: {
    order: "post" as const,
    handler(html, ctx) {
      const bundle = ctx.bundle;
      if (!bundle) return html;
      const {office, links} = startupPreloads(bundle);
      // The Windows WebView may stop fetching from its bundled protocol
      // after startup. Other clients fetch the selected renderer on demand.
      const warmOffice = office.length === 0 ? "" : `<script>
        if (window.__KHOR_WINDOW_TRANSPORT__) {
          for (const attrs of ${JSON.stringify(office)}) {
            const link = document.createElement("link");
            Object.assign(link, { crossOrigin: "anonymous" }, attrs);
            document.head.append(link);
          }
        }
      </script>`;
      return html.replace("</head>", `${links.join("\n")}\n${warmOffice}\n</head>`);
    },
  },
};

const previewAssets: Plugin = {
  name: "khor-preview-assets",
  generateBundle() {
    for (const name of ["LICENSE", "THIRD_PARTY_NOTICES.md"]) {
      this.emitFile({
        type: "asset",
        fileName: `licenses/silurus-ooxml/${name}`,
        source: readFileSync(new URL(`./node_modules/@silurus/ooxml/${name}`, import.meta.url)),
      });
    }
    this.emitFile({type:"asset",fileName:"licenses/glisse/LICENSE",source:readFileSync(new URL("./node_modules/glisse/LICENSE",import.meta.url))});
    const pdf = new URL("./node_modules/pdfjs-dist/", import.meta.url);
    this.emitFile({ type: "asset", fileName: "licenses/pdfjs/LICENSE", source: readFileSync(new URL("LICENSE", pdf)) });
    for (const directory of ["cmaps", "standard_fonts", "wasm", "iccs"]) {
      for (const file of readdirSync(new URL(directory + "/", pdf), { withFileTypes: true })) {
        if (!file.isFile()) continue;
        const relative = directory + "/" + file.name;
        this.emitFile({ type: "asset", fileName: "assets/pdfjs/" + relative, source: readFileSync(new URL(relative, pdf)) });
      }
    }
  },
};

// 1430, not tauri's usual 1420: mandala's dev server owns 1420 on this
// machine and the two must be able to run side by side.
// Android's stock WebView can lag far behind the desktop engines: Android 10's
// google_apis image ships WebView 74, which cannot parse optional chaining or
// nullish coalescing in the default Vite 7 target. Tauri sets
// TAURI_ENV_PLATFORM=android for the beforeBuildCommand hook, so keep the
// Android bundle at a syntax level those system WebViews can parse. Devices
// with an updated WebView are unaffected; old Android 7–9 stock WebViews may
// still need a WebView update (see docs/ANDROID.md).
const androidWebView = process.env.TAURI_ENV_PLATFORM === "android";

export const sharedConfig = defineConfig({
  build: androidWebView ? { target: "chrome74" } : undefined,
  plugins: [contextMenuGesture, react(), tailwindcss(), katexWoff2Only, previewAssets],
  resolve: { alias: {
    "@": path.resolve(import.meta.dirname, "src"),
    "@office-parser": path.resolve(import.meta.dirname, "node_modules/@silurus/ooxml/dist"),
  } },
  server: { port: 1430, strictPort: true, fs: {allow: [
    searchForWorkspaceRoot(import.meta.dirname),
    // Source-only worktrees can share dependencies through symlinks. Vite
    // resolves the Office modules but their URL-loaded workers need the
    // same package's real dist directory in the development allowlist.
    realpathSync(path.resolve(import.meta.dirname, "node_modules/@silurus/ooxml/dist")),
  ]} },
  // Browser gates exercise the app. Experimental lab entry points may
  // reference retired APIs and must not restart that app mid-gesture.
  optimizeDeps: {
    // Vite 7's dev prebundle moves the viewer's worker assets away from
    // their import.meta.url paths. Build-time asset resolution is separate.
    // Keep the same context-menu fix in development and production.
    exclude: ["@silurus/ooxml", "glisse"],
    ...(process.env.KHOR_FACE_GATE ? { entries: ["index.html"] } : {}),
  },
  // **One chunk, because a second one cannot be fetched on Windows**
  // (measured 2026-11-16). The desktop window loads its page over Tauri's
  // custom asset protocol, and that protocol stops answering after the startup
  // burst: a `fetch('/assets/<anything>')` from the running page never settles,
  // exactly like the IPC `fetch` it shares a transport with. Code-splitting
  // therefore leaves most of the app unreachable — the terminal panel is lazy
  // (`views/DetailPane` `lazy(() => import("@/views/TerminalPane"))`), so
  // opening a session drew an empty pane and no `term_open` was ever sent,
  clearScreen: false,
});

export default mergeConfig(sharedConfig, { plugins: [preloadEveryChunk] });
