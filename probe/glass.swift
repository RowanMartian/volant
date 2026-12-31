import AppKit
import WebKit
class F: NSView { override var isFlipped: Bool { true } }
let out = CommandLine.arguments[1], name = CommandLine.arguments[2], live = CommandLine.arguments.count > 3
let app = NSApplication.shared
app.setActivationPolicy(.regular)
let html = try! String(contentsOfFile: "probe/page.html", encoding: .utf8)
func label(_ s: String) -> NSTextField { let t = NSTextField(labelWithString: s); t.frame = NSRect(x: 14, y: 16, width: 190, height: 18); return t }
func glass(_ y: CGFloat, _ s: String, clear: Bool = false, tint: NSColor? = nil) -> NSView {
  let g = NSGlassEffectView(frame: NSRect(x: 20, y: y, width: 220, height: 50)); g.cornerRadius = 25; g.tintColor = tint; if clear { g.style = .clear }
  let c = F(frame: g.bounds); c.addSubview(label(s)); g.contentView = c; return g
}
func web(_ r: NSRect, sys: Bool, clear: Bool = false) -> WKWebView {
  let c = WKWebViewConfiguration(); c.preferences = WKPreferences(); let w = WKWebView(frame: r, configuration: c)
  if sys { if w.responds(to: NSSelectorFromString("_setUseSystemAppearance:")) { w.setValue(true, forKey: "useSystemAppearance") } else { print("no _setUseSystemAppearance:") } }
  if clear { w.setValue(false, forKey: "drawsBackground") }
  w.loadHTMLString(html, baseURL: nil); return w
}
var keep: [NSWindow] = []
let w = NSWindow(contentRect: NSRect(x: 20, y: 40, width: 1140, height: 600), styleMask: [.titled], backing: .buffered, defer: false)
w.appearance = NSAppearance(named: name.contains("dark") ? .darkAqua : .aqua)
let root = F(frame: NSRect(x: 0, y: 0, width: 1140, height: 600)); root.wantsLayer = true; w.contentView = root
let a = web(NSRect(x: 0, y: 0, width: 370, height: 600), sys: true), b = web(NSRect(x: 380, y: 0, width: 370, height: 600), sys: false), c = web(NSRect(x: 760, y: 0, width: 370, height: 600), sys: false)
let stripes = F(frame: c.frame); stripes.wantsLayer = true; let gr = CAGradientLayer(); gr.frame = stripes.bounds; gr.colors = [NSColor.systemOrange, .systemRed, .systemTeal, .white].map { $0.cgColor }; gr.startPoint = .zero; gr.endPoint = CGPoint(x: 1, y: 1); stripes.layer!.addSublayer(gr)
for i in 0..<20 { let t = NSTextField(labelWithString: String(repeating: "The quick brown fox jumps ", count: 3)); t.font = .systemFont(ofSize: 20); t.textColor = .white; t.frame = NSRect(x: 0, y: CGFloat(i) * 28, width: 370, height: 26); stripes.addSubview(t) }
b.isHidden = true; c.isHidden = true; a.frame.origin.x = 380; for v in [a, b, c, stripes] { root.addSubview(v) }
let over = F(frame: c.frame); root.addSubview(over)
over.addSubview(glass(20, "native regular")); over.addSubview(glass(90, "native clear", clear: true)); over.addSubview(glass(160, "native tint", tint: NSColor.white.withAlphaComponent(0.6))); over.addSubview(glass(230, "native accent", tint: .controlAccentColor))
let v = NSVisualEffectView(frame: NSRect(x: 20, y: 300, width: 220, height: 50)); v.material = .popover; v.blendingMode = .withinWindow; v.state = .active; over.addSubview(v)
w.makeKeyAndOrderFront(nil)
func shot(_ n: String) { let p = Process(); p.launchPath = "/usr/sbin/screencapture"; p.arguments = ["-x", out + "/" + n + ".png"]; try! p.run(); p.waitUntilExit() }
func go(_ s: Double, _ f: @escaping () -> Void) { DispatchQueue.main.asyncAfter(deadline: .now() + s, execute: f) }

func pixel(_ x: Int, _ y: Int, _ rep: NSBitmapImageRep) -> String { let k = rep.pixelsWide / 1024; let c = rep.colorAt(x: x * k, y: y * k)!; return "(\(Int(c.redComponent * 255)),\(Int(c.greenComponent * 255)),\(Int(c.blueComponent * 255)))" }
func look(_ n: String) -> NSBitmapImageRep { shot(n); return NSBitmapImageRep(data: try! Data(contentsOf: URL(fileURLWithPath: out + "/" + n + ".png")))! }
let from = Date()
func say(_ n: String) { let r = look(n); print(n, String(format: "%.1fs", Date().timeIntervalSince(from)), "page:", pixel(720, 600, r), "page glass:", pixel(580, 135, r), "page clear:", pixel(580, 205, r), "regular:", pixel(970, 135, r), "clear:", pixel(970, 205, r), "tinted:", pixel(970, 275, r)); fflush(stdout) }
NotificationCenter.default.addObserver(forName: nil, object: nil, queue: .main) { n in if n.name.rawValue.localizedCaseInsensitiveContains("glass") { print("note here:", n.name.rawValue) } }
if live {
  DistributedNotificationCenter.default().addObserver(forName: nil, object: nil, queue: .main) { print("note from elsewhere:", $0.name.rawValue) }
  go(6) { say(name + "-a"); print("ready"); fflush(stdout) }
  go(26) { say(name + "-b behind Settings") }
  go(34) { app.activate(ignoringOtherApps: true); w.makeKeyAndOrderFront(nil) }
  go(37) { print("active:", app.isActive, "key:", w.isKeyWindow); say(name + "-c in front") }
  go(39) { for v in over.subviews where v is NSGlassEffectView { let g = v as! NSGlassEffectView; let t = g.tintColor; g.tintColor = .white; g.tintColor = t } }
  go(41) { say(name + "-d tint set again") }
  go(42) { for v in over.subviews { v.removeFromSuperview() }
    over.addSubview(glass(20, "native regular")); over.addSubview(glass(90, "native clear", clear: true)); over.addSubview(glass(160, "native tint", tint: NSColor.white.withAlphaComponent(0.6))) }
  go(44) { say(name + "-e made anew"); exit(0) }
} else {
  // Until the page has been painted, or it's clear it won't be.
  func again(_ n: Int) { let r = look(name); if pixel(720, 600, r).contains("255,255,255") && n < 6 { go(1) { again(n + 1) } } else { say(name); exit(0) } }
  go(2.5) { again(0) }
}
app.activate(ignoringOtherApps: true)
app.run()
