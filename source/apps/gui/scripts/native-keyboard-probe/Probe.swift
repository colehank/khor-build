import UIKit
import WebKit

#if PASTE_PROBE
@_silgen_name("read_terminal_paste_probe")
func readTerminalPasteProbe(_ path: UnsafePointer<CChar>)

final class ClipboardProbe: NSObject, WKScriptMessageHandlerWithReply {
    func userContentController(
        _ userContentController: WKUserContentController,
        didReceive message: WKScriptMessage,
        replyHandler: @escaping (Any?, String?) -> Void
    ) {
        let path = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        path.path.withCString { readTerminalPasteProbe($0) }
        Task { @MainActor in
            // UIKit may still be waiting for the person to allow the paste.
            // The host bounds the complete tap, consent and delivery check.
            while !Task.isCancelled {
                if let data = try? Data(contentsOf: path) {
                    try? FileManager.default.removeItem(at: path)
                    let value = try? JSONSerialization.jsonObject(with: data, options: .fragmentsAllowed)
                    replyHandler((value as? [String: Any])?["text"] as? String ?? "", nil)
                    return
                }
                try await Task.sleep(for: .milliseconds(100))
            }
        }
    }
}
#endif

@main
final class KeyboardProbe: UIResponder, UIApplicationDelegate, WKNavigationDelegate {
    var window: UIWindow?
    private var commandTimer: Timer?
    private var lastCommand = 0
    private var committed = false
    private let keyboardLaunch = UUID().uuidString
    private var keyboardSequence = 0
    private var keyboardObservers: [NSObjectProtocol] = []
    private var observationEvents: [[String: Any]] = []

    // Only fixed phases, native error codes and monotonic times leave this
    // disposable probe. Keep pending calls visible when WebKit cannot reply.
    private func recordObservation(_ directory: URL, serial: Int, stage: Int, error: Int = 0) {
        observationEvents.append(["serial": serial, "stage": stage, "error": error,
                                  "at_ms": ProcessInfo.processInfo.systemUptime * 1000])
        if observationEvents.count > 64 { observationEvents.removeFirst(observationEvents.count - 64) }
        let value: [String: Any] = ["schema": 1, "events": observationEvents]
        if let data = try? JSONSerialization.data(withJSONObject: value) {
            try? data.write(to: directory.appendingPathComponent("keyboard-observer.json"), options: .atomic)
        }
    }

    func application(
        _ application: UIApplication,
        didFinishLaunchingWithOptions options: [UIApplication.LaunchOptionsKey: Any]?
    ) -> Bool {
        #if PASTE_PROBE
        if let payload = Bundle.main.object(forInfoDictionaryKey: "KhorClipboardSeed") as? String {
            let source = UIWindow(frame: UIScreen.main.bounds)
            source.rootViewController = UIViewController()
            source.makeKeyAndVisible()
            window = source
            UIPasteboard.general.string = payload
            let documents = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
            try? Data().write(to: documents.appendingPathComponent("clipboard-seeded"))
            return true
        }
        #endif
        let origin = Bundle.main.object(forInfoDictionaryKey: "KhorProbeURL") as! String
        let controller = UIViewController()
        let configuration = WKWebViewConfiguration()
        #if PASTE_PROBE
        configuration.userContentController.addScriptMessageHandler(ClipboardProbe(), contentWorld: .page, name: "terminalPaste")
        configuration.userContentController.addUserScript(WKUserScript(source: """
            Object.defineProperty(navigator, 'clipboard', {
                value: { readText: () => window.webkit.messageHandlers.terminalPaste.postMessage(null) }
            });
            """, injectionTime: .atDocumentStart, forMainFrameOnly: true))
        #endif
        let web = WKWebView(frame: .zero, configuration: configuration)
        web.navigationDelegate = self
        web.scrollView.bounces = false
        web.scrollView.contentInsetAdjustmentBehavior = .never
        controller.view = web

        let window = UIWindow(frame: UIScreen.main.bounds)
        window.rootViewController = controller
        window.makeKeyAndVisible()
        self.window = window
        web.load(URLRequest(url: URL(string: origin)!))

        // The host can read the sandbox of this disposable simulator app.
        // Keep JavaScript observations independent of Web Inspector discovery.
        let documents = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
        // Observe UIKit independently of WebKit and accessibility-tree queries.
        // XCTest's full WK accessibility snapshot can time out while the
        // keyboard is already visible; a DOM viewport change is not its proof.
        recordKeyboard(nil, event: "initial", in: documents)
        for (name, event) in [(UIResponder.keyboardDidShowNotification, "shown"),
                              (UIResponder.keyboardDidHideNotification, "hidden"),
                              (UIResponder.keyboardDidChangeFrameNotification, "frame")] {
            keyboardObservers.append(NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) { [weak self] note in
                self?.recordKeyboard(note, event: event, in: documents)
            })
        }
        commandTimer = Timer.scheduledTimer(withTimeInterval: 0.15, repeats: true) { [weak self, weak web] _ in
            DispatchQueue.main.async {
                if let self, let web { self.observe(web, in: documents) }
            }
        }
        return true
    }

    private func recordKeyboard(_ notification: Notification?, event: String, in directory: URL) {
        guard let window else { return }
        if let local = notification?.userInfo?[UIResponder.keyboardIsLocalUserInfoKey] as? Bool, !local { return }
        let screen = notification?.object as? UIScreen ?? window.screen
        let frame = (notification?.userInfo?[UIResponder.keyboardFrameEndUserInfoKey] as? NSValue)?.cgRectValue ?? .zero
        let localFrame = window.convert(frame, from: screen.coordinateSpace)
        let overlap = window.bounds.intersection(localFrame)
        let visible = event != "initial" && event != "hidden" && !overlap.isNull && overlap.width > 0 && overlap.height > 0
        if event != "initial" { keyboardSequence += 1 }
        let value: [String: Any] = ["schema": 1, "launch": keyboardLaunch,
            "pid": ProcessInfo.processInfo.processIdentifier, "sequence": keyboardSequence,
            "event": event, "visible": visible,
            "frame": [localFrame.minX, localFrame.minY, localFrame.width, localFrame.height]]
        if let data = try? JSONSerialization.data(withJSONObject: value) {
            try? data.write(to: directory.appendingPathComponent("keyboard-native.json"), options: .atomic)
        }
    }

    deinit {
        for observer in keyboardObservers { NotificationCenter.default.removeObserver(observer) }
    }

    // Waiting for isLoading to turn false also waits for every unrelated
    // subresource. Observe the committed document instead. The host still
    // requires the real terminal prompt before it can attempt any input.
    private func recordNavigation(_ web: WKWebView, _ stage: String) {
        let directory = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
        let state: [String: Any] = ["stage": stage, "path": web.url?.path ?? "",
                                   "progress": web.estimatedProgress, "loading": web.isLoading,
                                   "serial": lastCommand, "launch": keyboardLaunch]
        if let data = try? JSONSerialization.data(withJSONObject: state) {
            try? data.write(to: directory.appendingPathComponent("keyboard-navigation.json"), options: .atomic)
        }
    }

    func webView(_ webView: WKWebView, didStartProvisionalNavigation navigation: WKNavigation!) {
        committed = false
        recordNavigation(webView, "provisional")
    }

    func webView(_ webView: WKWebView, didCommit navigation: WKNavigation!) {
        committed = true
        recordNavigation(webView, "committed")
    }

    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        recordNavigation(webView, "finished")
    }

    private func recordWebFailure(_ web: WKWebView, code: Int) {
        let documents = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
        let value: [String: Any] = ["schema": 1, "stage": 7, "error": code, "loading": web.isLoading]
        if let data = try? JSONSerialization.data(withJSONObject: value) {
            try? data.write(to: documents.appendingPathComponent("keyboard-webview.json"), options: .atomic)
        }
    }

    func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
        let directory = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
        recordObservation(directory, serial: lastCommand, stage: 6)
        recordNavigation(webView, "content-terminated")
        recordWebFailure(webView, code: 0)
    }

    func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) {
        recordWebFailure(webView, code: (error as NSError).code)
    }

    func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error) {
        recordWebFailure(webView, code: (error as NSError).code)
    }

    private func observe(_ web: WKWebView, in directory: URL) {
        guard committed,
              let data = try? Data(contentsOf: directory.appendingPathComponent("keyboard-command.json")),
              let command = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let serial = command["serial"] as? Int, serial > lastCommand,
              let script = command["script"] as? String
        else { return }
        lastCommand = serial
        recordObservation(directory, serial: serial, stage: 1)
        if serial == 1 { recordNavigation(web, "first-observation") }
        Task { @MainActor in
            var reply: [String: Any] = ["serial": serial]
            self.recordObservation(directory, serial: serial, stage: 2)
            do {
                let value = try await web.callAsyncJavaScript(script, arguments: [:], in: nil, contentWorld: .page)
                reply["value"] = value ?? NSNull()
            } catch {
                reply["error"] = error.localizedDescription
                reply["error_code"] = (error as NSError).code
                self.recordObservation(directory, serial: serial, stage: 4, error: (error as NSError).code)
            }
            if let encoded = try? JSONSerialization.data(withJSONObject: reply) {
                try? encoded.write(to: directory.appendingPathComponent("keyboard-observation.json"), options: .atomic)
                self.recordObservation(directory, serial: serial, stage: reply["error"] == nil ? 3 : 7)
            } else {
                self.recordObservation(directory, serial: serial, stage: 5)
            }
        }
    }
}
