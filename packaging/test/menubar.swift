// Prints the items that Silene has in the menu bar, as the window server sees
// them.
import CoreGraphics
import Foundation

let windows = CGWindowListCopyWindowInfo(.optionAll, kCGNullWindowID) as? [[String: Any]] ?? []
let level = Int(CGWindowLevelForKey(.statusWindow))
for window in windows where window[kCGWindowLayer as String] as? Int == level {
    let owner = window[kCGWindowOwnerName as String] as? String ?? ""
    let name = window[kCGWindowName as String] as? String ?? ""
    if (owner + name).lowercased().contains("silene") {
        print(owner, name, window[kCGWindowBounds as String] ?? "")
    }
}
