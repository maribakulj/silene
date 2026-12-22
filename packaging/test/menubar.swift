// Prints the items that Silene has in the menu bar, as the window server sees
// them. With "notice", the messages the system shows for a program; with "all",
// every item of the bar and what Silene says of its own, to understand why ours
// is not found.
import AppKit
import ApplicationServices

let windows = CGWindowListCopyWindowInfo(.optionAll, kCGNullWindowID) as? [[String: Any]] ?? []
let asked = CommandLine.arguments.dropFirst().first

func text(_ window: [String: Any], _ key: CFString) -> String {
    window[key as String] as? String ?? ""
}

func frame(_ window: [String: Any]) -> CGRect {
    let bounds = window[kCGWindowBounds as String] as? NSDictionary
    return bounds.flatMap { CGRect(dictionaryRepresentation: $0) } ?? .null
}

// Since macOS 26, every item is a window of Control Center. The program still
// says where its own is, and the window there must exist.
func placesSaid() -> [CGRect] {
    func read(_ element: AXUIElement, _ name: String) -> CFTypeRef? {
        var value: CFTypeRef?
        AXUIElementCopyAttributeValue(element, name as CFString, &value)
        return value
    }
    var places: [CGRect] = []
    for program in NSRunningApplication.runningApplications(
        withBundleIdentifier: "io.github.maribakulj.silene")
    {
        let element = AXUIElementCreateApplication(program.processIdentifier)
        guard let bar = read(element, "AXExtrasMenuBar") else { continue }
        for item in read(bar as! AXUIElement, "AXChildren") as? [AXUIElement] ?? [] {
            var place = CGRect.zero
            if let origin = read(item, "AXPosition"), let size = read(item, "AXSize") {
                AXValueGetValue(origin as! AXValue, .cgPoint, &place.origin)
                AXValueGetValue(size as! AXValue, .cgSize, &place.size)
                places.append(place)
            }
        }
    }
    return places
}

if asked == "notice" {
    for window in windows
    where text(window, kCGWindowOwnerName) == "UserNotificationCenter"
        && window[kCGWindowIsOnscreen as String] as? Bool == true
    {
        print(frame(window))
    }
    exit(0)
}

let places = placesSaid()
if asked == "all" {
    print("may ask programs:", AXIsProcessTrusted(), "Silene says:", places)
}
let level = Int(CGWindowLevelForKey(.statusWindow))
for window in windows where window[kCGWindowLayer as String] as? Int == level {
    let (owner, name) = (text(window, kCGWindowOwnerName), text(window, kCGWindowName))
    let shown = window[kCGWindowIsOnscreen as String] as? Bool == true
    let isThere = places.contains { place in
        shown && !place.isEmpty && abs(place.midX - frame(window).midX) < 3
    }
    if asked == "all" || isThere || (owner + name).lowercased().contains("silene") {
        print(owner, name, frame(window), shown ? "" : "hidden")
    }
}
