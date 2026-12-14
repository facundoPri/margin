// Synthetic key chords for real-app QA; they go to the key window, so check focus first.
//   swift scripts/qa/keys.swift cmd+v esc cmd+shift+k ...
import CoreGraphics
import Foundation

let codes: [String: CGKeyCode] = [
    "a": 0, "s": 1, "d": 2, "f": 3, "h": 4, "g": 5, "z": 6, "x": 7, "c": 8, "v": 9, "b": 11, "q": 12,
    "w": 13, "e": 14, "r": 15, "y": 16, "t": 17, "1": 18, "2": 19, "3": 20, "4": 21, "6": 22, "5": 23,
    "9": 25, "7": 26, "8": 28, "0": 29, "o": 31, "u": 32, "i": 34, "p": 35, "l": 37, "j": 38, "k": 40,
    "n": 45, "m": 46, "return": 36, "tab": 48, "space": 49, "delete": 51, "esc": 53, "left": 123,
    "right": 124, "down": 125, "up": 126, "[": 33, "]": 30, ",": 43, ".": 47, "/": 44, "home": 115, "end": 119,
]

for chord in CommandLine.arguments.dropFirst() {
    var flags: CGEventFlags = []
    var key: CGKeyCode?
    for part in chord.lowercased().split(separator: "+") {
        switch part {
        case "cmd": flags.insert(.maskCommand)
        case "shift": flags.insert(.maskShift)
        case "alt", "opt": flags.insert(.maskAlternate)
        case "ctrl": flags.insert(.maskControl)
        default: key = codes[String(part)]
        }
    }
    guard let k = key else { print("unknown key in \(chord)"); exit(2) }
    for down in [true, false] {
        let e = CGEvent(keyboardEventSource: nil, virtualKey: k, keyDown: down)
        e?.flags = flags
        e?.post(tap: .cghidEventTap)
        usleep(20_000)
    }
    usleep(60_000)
}
