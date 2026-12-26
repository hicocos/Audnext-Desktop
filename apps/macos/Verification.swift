import AppKit
import WebKit

struct Verification: Sendable {
    let step: Int32
    let prompt: String

    @MainActor
    func ask(_ window: NSWindow) async throws -> String {
        if step == 3 { return try await VerificationSheet().run(prompt, parent: window) }
        guard step == 2 else { throw ShelfError(message: "未知的登录验证方式") }
        let alert = NSAlert()
        alert.messageText = "绑定 Telegram 后登录"
        alert.informativeText = prompt
        let field = NSSecureTextField(frame: NSRect(x: 0,y: 0,width: 354,height: 28))
        field.placeholderString = "12 位绑定码"
        field.setAccessibilityLabel("Telegram 绑定码")
        alert.accessoryView = field
        alert.window.initialFirstResponder = field
        alert.addButton(withTitle: "绑定并登录")
        alert.addButton(withTitle: "取消")
        defer { field.stringValue = "" }
        guard alert.runModal() == .alertFirstButtonReturn else { throw ShelfError(message: "已取消绑定") }
        return field.stringValue
    }
}

/// An ephemeral web view displays only the isolated verification document.
/// Never grant file access, a message handler or native session cookies.
@MainActor
private final class VerificationSheet: NSObject, WKNavigationDelegate {
    private var cancelled = false
    private var failed = false
    @objc private func stopVerification() { cancelled = true }

    func run(_ html: String, parent: NSWindow) async throws -> String {
        let config = WKWebViewConfiguration()
        config.websiteDataStore = .nonPersistent()
        config.preferences.javaScriptCanOpenWindowsAutomatically = false
        let panel = NSPanel(contentRect: NSRect(x:0,y:0,width:458,height:498),
                            styleMask:[.titled],backing:.buffered,defer:false)
        panel.isReleasedWhenClosed = false
        panel.title = "人机验证"
        let web = WKWebView(frame: NSRect(x:10,y:54,width:438,height:432),configuration:config)
        web.navigationDelegate = self
        let cancel = NSButton(title:"取消验证",target:self,action:#selector(stopVerification))
        cancel.frame = NSRect(x:331,y:12,width:112,height:32)
        cancel.keyEquivalent = "\u{1b}"
        let note = NSTextField(labelWithString: "请在 2 分钟内完成极验")
        note.textColor = .secondaryLabelColor
        note.frame = NSRect(x:18,y:18,width:287,height:20)
        panel.contentView?.addSubview(web)
        panel.contentView?.addSubview(cancel)
        panel.contentView?.addSubview(note)
        parent.beginSheet(panel, completionHandler:nil)
        defer {
            web.navigationDelegate = nil
            web.stopLoading()
            if panel.sheetParent === parent { parent.endSheet(panel) }
        }
        web.loadHTMLString(html,baseURL:nil)
        let deadline = ContinuousClock.now.advanced(by: .seconds(120))
        while ContinuousClock.now < deadline {
            try await Task.sleep(nanoseconds: 240_000_000)
            guard !cancelled, panel.sheetParent === parent else { throw ShelfError(message:"已取消验证") }
            guard !failed else { throw ShelfError(message:"验证页面无法加载，请检查网络") }
            guard let result = try? await web.evaluateJavaScript("window.audnextResponse || null"),
                  !(result is NSNull) else { continue }
            if let result = result as? String {
                if result == "cancel" { throw ShelfError(message:"已取消验证") }
                if result == "mode" { throw ShelfError(message:"站点无感验证配置不匹配") }
                throw ShelfError(message:"极验加载失败，请检查网络后重试")
            }
            guard let proof = result as? [String:String],
                  let raw = try? JSONEncoder().encode(proof), raw.count <= 32768,
                  let json = String(data:raw,encoding:.utf8) else { throw ShelfError(message:"验证结果无效") }
            return json
        }
        throw ShelfError(message:"人机验证已超时，请重新登录")
    }

    func webView(_ webView: WKWebView, decidePolicyFor action: WKNavigationAction,
                 decisionHandler: @escaping (WKNavigationActionPolicy) -> Void) {
        let url = action.request.url?.absoluteString ?? ""
        decisionHandler(action.targetFrame != nil && (url=="about:blank" || url=="about:srcdoc") ? .allow : .cancel)
    }
    func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) { failed = true }
    func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error) { failed = true }
    func webViewWebContentProcessDidTerminate(_ webView: WKWebView) { failed = true }
}
