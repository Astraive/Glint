// What the macOS end-to-end test asks the window server and does as a user.
// Compiled by macos-surfaces.sh.
import AppKit

func fail(_ message: String) -> Never {
  FileHandle.standardError.write((message + "\n").data(using: .utf8)!)
  exit(1)
}

let arguments = CommandLine.arguments
guard arguments.count > 1 else { fail("usage: macos-session <command> [arguments]") }
func number(_ index: Int) -> Int {
  guard index < arguments.count, let value = Int(arguments[index]) else { fail("argument \(index) is no number") }
  return value
}
func post(_ event: CGEvent?) {
  event?.post(tap: .cghidEventTap)
  usleep(50_000)
}

switch arguments[1] {
case "windows":  // windows <pid>: level and place of each one on the screen
  let all = CGWindowListCopyWindowInfo(.optionOnScreenOnly, kCGNullWindowID) as? [[String: Any]] ?? []
  for window in all where window[kCGWindowOwnerPID as String] as? Int == number(2) {
    let bounds = CGRect(dictionaryRepresentation: window[kCGWindowBounds as String] as! CFDictionary)!
    let level = window[kCGWindowLayer as String] as! Int
    print("\(level) \(Int(bounds.width))x\(Int(bounds.height))+\(Int(bounds.minX))+\(Int(bounds.minY))")
  }
case "screen":  // width of the main display and height of its menu bar
  guard let screen = NSScreen.screens.first else { fail("no display") }
  let below = screen.visibleFrame.maxY
  print("\(Int(screen.frame.width)) \(Int(screen.frame.height - below))")
case "drawing":  // drawing <picture> <x> <y> <width> <height>: points unlike the first one
  guard let picture = NSBitmapImageRep(data: (try? Data(contentsOf: URL(fileURLWithPath: arguments[2]))) ?? Data()),
    let screen = NSScreen.screens.first
  else { fail("no picture") }
  let scale = Double(picture.pixelsWide) / Double(screen.frame.width)
  func brightness(_ x: Int, _ y: Int) -> Double {
    let color = picture.colorAt(x: Int(Double(x) * scale), y: Int(Double(y) * scale))?
      .usingColorSpace(.deviceRGB)
    guard let color else { return 0 }
    return Double(color.redComponent + color.greenComponent + color.blueComponent) / 3
  }
  let first = brightness(number(3), number(4))
  var count = 0
  for y in number(4)..<(number(4) + number(6)) {
    for x in number(3)..<(number(3) + number(5)) where abs(brightness(x, y) - first) > 0.4 {
      count += 1
    }
  }
  print(count)
case "click":  // click <x> <y>
  let place = CGPoint(x: number(2), y: number(3))
  for type in [CGEventType.mouseMoved, .leftMouseDown, .leftMouseUp] {
    post(CGEvent(mouseEventSource: nil, mouseType: type, mouseCursorPosition: place, mouseButton: .left))
  }
case "escape":
  for down in [true, false] { post(CGEvent(keyboardEventSource: nil, virtualKey: 53, keyDown: down)) }
case "front":  // the active application
  print(NSWorkspace.shared.frontmostApplication?.bundleIdentifier ?? "none")
case "quit":  // quit <pid>: as logging out asks an application
  guard let application = NSRunningApplication(processIdentifier: pid_t(number(2))) else { fail("no application") }
  print(application.terminate() ? "asked" : "refused")
default:
  fail("unknown command \(arguments[1])")
}
