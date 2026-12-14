// Lists on-screen windows: `swift scripts/qa/windows.swift [owner-substring]`.
// Prints `id<TAB>owner<TAB>name<TAB>x,y,w,h` for use with `screencapture -l <id>`.
import CoreGraphics
import Foundation

let filter = CommandLine.arguments.dropFirst().first?.lowercased()
let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as! [[String: Any]]
for w in list {
    let owner = w[kCGWindowOwnerName as String] as? String ?? ""
    if let f = filter, !owner.lowercased().contains(f) { continue }
    let id = w[kCGWindowNumber as String] as? Int ?? 0
    let name = w[kCGWindowName as String] as? String ?? ""
    let layer = w[kCGWindowLayer as String] as? Int ?? 0
    let b = w[kCGWindowBounds as String] as? [String: CGFloat] ?? [:]
    print("\(id)\t\(owner)\t\(name)\tlayer=\(layer)\t\(Int(b["X"] ?? 0)),\(Int(b["Y"] ?? 0)),\(Int(b["Width"] ?? 0)),\(Int(b["Height"] ?? 0))")
}
