// Prints the items that Silene has in the menu bar, as the window server sees
// them; with an argument, the messages the system shows for a program.
import CoreGraphics
import Foundation

let windows = CGWindowListCopyWindowInfo(.optionAll, kCGNullWindowID) as? [[String: Any]] ?? []
if CommandLine.arguments.count > 1 {
    for window in windows
    where window[kCGWindowOwnerName as String] as? String == "UserNotificationCenter"
        && window[kCGWindowIsOnscreen as String] as? Bool == true
    {
        print(window[kCGWindowBounds as String] ?? "")
    }
    exit(0)
}
let level = Int(CGWindowLevelForKey(.statusWindow))
for window in windows where window[kCGWindowLayer as String] as? Int == level {
    let owner = window[kCGWindowOwnerName as String] as? String ?? ""
    let name = window[kCGWindowName as String] as? String ?? ""
    if (owner + name).lowercased().contains("silene") {
        print(owner, name, window[kCGWindowBounds as String] ?? "")
    }
}
