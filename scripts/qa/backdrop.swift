// Shows a colorful borderless backdrop window for a few seconds, so glass captures
// don't depend on (or reveal) whatever is on the user's screen.
//   swift scripts/qa/backdrop.swift X Y W H SECONDS   (top-left screen points)
import AppKit

let a = CommandLine.arguments.dropFirst().compactMap { Double($0) }
let (x, y, w, h, secs) = (a[0], a[1], a[2], a[3], a.count > 4 ? a[4] : 4)
let app = NSApplication.shared
app.setActivationPolicy(.accessory)
let screenH = NSScreen.screens[0].frame.height
let rect = NSRect(x: x, y: screenH - y - h, width: w, height: h)
let win = NSWindow(contentRect: rect, styleMask: .borderless, backing: .buffered, defer: false)
win.level = .floating
win.ignoresMouseEvents = true
let view = NSView(frame: NSRect(origin: .zero, size: rect.size))
view.wantsLayer = true
let g = CAGradientLayer()
g.frame = view.bounds
g.colors = [NSColor.systemOrange, NSColor.systemPink, NSColor.systemPurple, NSColor.systemBlue, NSColor.systemTeal].map { $0.cgColor }
g.startPoint = CGPoint(x: 0, y: 0)
g.endPoint = CGPoint(x: 1, y: 1)
view.layer?.addSublayer(g)
for i in 0..<6 {
    let label = NSTextField(labelWithString: "Backdrop text behind the glass")
    label.font = .systemFont(ofSize: 22, weight: .bold)
    label.textColor = .white
    label.frame = NSRect(x: 30, y: Double(i) * 80 + 20, width: w, height: 30)
    view.addSubview(label)
}
win.contentView = view
win.orderFrontRegardless()
DispatchQueue.main.asyncAfter(deadline: .now() + secs) { app.terminate(nil) }
app.run()
