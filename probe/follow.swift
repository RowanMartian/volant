import AppKit
import WebKit
// What tells an app that's running that the slider has been moved?
class F: NSView { override var isFlipped: Bool { true } }
let key = "NSGlassTintAmount", app = NSApplication.shared
app.setActivationPolicy(.regular)
let t0 = Date()
func say(_ s: String) { print(String(format: "%5.1f ", Date().timeIntervalSince(t0)) + s); fflush(stdout) }
class See: NSObject {
  override func observeValue(forKeyPath k: String?, of o: Any?, change: [NSKeyValueChangeKey: Any]?, context: UnsafeMutableRawPointer?) { say("KVO \(k ?? "") \(UserDefaults.standard.object(forKey: key) ?? "nil")") }
  @objc func note(_ n: Notification) { say("note \(n.name.rawValue)") }
}
let see = See()
UserDefaults.standard.addObserver(see, forKeyPath: key, options: [.new], context: nil)
NotificationCenter.default.addObserver(forName: nil, object: nil, queue: .main) { n in let r = n.name.rawValue; if r.localizedCaseInsensitiveContains("glass") || r.contains("Defaults") || r.contains("SystemColors") || r.contains("DisplayOptions") { say("note here: \(r)") } }
NSWorkspace.shared.notificationCenter.addObserver(forName: nil, object: nil, queue: .main) { n in if n.name.rawValue.contains("Display") || n.name.rawValue.localizedCaseInsensitiveContains("glass") { say("note workspace: \(n.name.rawValue)") } }
DistributedNotificationCenter.default().addObserver(see, selector: #selector(See.note(_:)), name: nil, object: nil, suspensionBehavior: .deliverImmediately)
for n in ["NSGlassTintAmountChanged", "AppleGlassSettingsChangedNotification", "NSGlassEffectDiffusionDidChangeNotification"] { DistributedNotificationCenter.default().addObserver(see, selector: #selector(See.note(_:)), name: .init(n), object: nil, suspensionBehavior: .deliverImmediately) }
let w = NSWindow(contentRect: NSRect(x: 560, y: 60, width: 460, height: 560), styleMask: [.titled], backing: .buffered, defer: false)
w.appearance = NSAppearance(named: .aqua)
let root = F(frame: NSRect(x: 0, y: 0, width: 460, height: 560)); root.wantsLayer = true; w.contentView = root
root.layer!.backgroundColor = NSColor(srgbRed: 0.9, green: 0.2, blue: 0.15, alpha: 1).cgColor
let c = WKWebViewConfiguration(); c.preferences = WKPreferences()
let page = WKWebView(frame: NSRect(x: 0, y: 0, width: 230, height: 560), configuration: c)
page.setValue(true, forKey: "useSystemAppearance"); page.setValue(false, forKey: "drawsBackground")
page.loadHTMLString("<body style='margin:0;background:none'><style>div{margin:20px;height:70px;border-radius:35px}</style><div style='-apple-visual-effect:-apple-system-glass-material'></div><div style='-apple-visual-effect:-apple-system-glass-material;background:rgba(255,255,255,.6)'></div>", baseURL: nil)
root.addSubview(page)
for (i, a) in [0.0, 0.1, 0.3, 0.6].enumerated() {
  let g = NSGlassEffectView(frame: NSRect(x: 250, y: 20 + CGFloat(i) * 90, width: 190, height: 70)); g.cornerRadius = 35
  if a > 0 { g.tintColor = NSColor.white.withAlphaComponent(a) }; root.addSubview(g)
}
w.makeKeyAndOrderFront(nil); app.activate(ignoringOtherApps: true)
func look(_ n: String) {
  let f = "out/f-\(n).png", p = Process(); p.launchPath = "/usr/sbin/screencapture"; p.arguments = ["-x", f]; try! p.run(); p.waitUntilExit()
  let r = NSBitmapImageRep(data: try! Data(contentsOf: URL(fileURLWithPath: f)))!, k = CGFloat(r.pixelsWide) / NSScreen.main!.frame.width
  let top = NSScreen.main!.frame.height - w.contentRect(forFrameRect: w.frame).maxY, left = w.frame.minX
  func px(_ x: CGFloat, _ y: CGFloat) -> String { let c = r.colorAt(x: Int((left + x) * k), y: Int((top + y) * k))!; return "\(Int(c.redComponent * 255)),\(Int(c.greenComponent * 255)),\(Int(c.blueComponent * 255))" }
  say("LOOK \(n) read: \(UserDefaults.standard.object(forKey: key) ?? "nil") page glass \(px(115, 55)) page glass+white \(px(115, 145)) native \(px(345, 55)) +.1 \(px(345, 145)) +.3 \(px(345, 235)) +.6 \(px(345, 325)) behind \(px(230, 500))")
}
func go(_ s: Double, _ f: @escaping () -> Void) { DispatchQueue.main.asyncAfter(deadline: .now() + s, execute: f) }
if CommandLine.arguments.count > 1 { go(4) { look(CommandLine.arguments[1]); exit(0) } }
else { for s in [5, 11, 17, 29] { go(Double(s)) { look("\(s)s") } }; go(30) { exit(0) } }
app.run()
