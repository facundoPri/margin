// Synthetic mouse input for real-app QA (global screen points, origin top-left).
//   swift scripts/qa/mouse.swift click X Y
//   swift scripts/qa/mouse.swift drag X1 Y1 X2 Y2 [steps]
//   swift scripts/qa/mouse.swift move X Y
import CoreGraphics
import Foundation

func post(_ type: CGEventType, _ p: CGPoint) {
    CGEvent(mouseEventSource: nil, mouseType: type, mouseCursorPosition: p, mouseButton: .left)?.post(tap: .cghidEventTap)
}

let a = CommandLine.arguments.dropFirst().map { $0 }
let n = a.dropFirst().compactMap { Double($0) }
switch a.first {
case "click":
    let p = CGPoint(x: n[0], y: n[1])
    post(.mouseMoved, p); usleep(30_000)
    post(.leftMouseDown, p); usleep(30_000)
    post(.leftMouseUp, p)
case "move":
    post(.mouseMoved, CGPoint(x: n[0], y: n[1]))
case "drag":
    let from = CGPoint(x: n[0], y: n[1]), to = CGPoint(x: n[2], y: n[3])
    let steps = n.count > 4 ? Int(n[4]) : 20
    post(.mouseMoved, from); usleep(50_000)
    post(.leftMouseDown, from); usleep(80_000)
    for i in 1...steps {
        let t = Double(i) / Double(steps)
        post(.leftMouseDragged, CGPoint(x: from.x + (to.x - from.x) * t, y: from.y + (to.y - from.y) * t))
        usleep(15_000)
    }
    usleep(80_000)
    post(.leftMouseUp, to)
default:
    print("usage: click X Y | move X Y | drag X1 Y1 X2 Y2 [steps]")
}
