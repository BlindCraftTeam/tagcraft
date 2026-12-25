// Waits up to a minute for TagCraft's window to be on the screen of a Mac and prints its place
// and size. Fails if none comes. Usage: swift mac-window.swift
import CoreGraphics
import Foundation

for _ in 0..<60 {
    let all = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] ?? []
    for window in all {
        let owner = window[kCGWindowOwnerName as String] as? String ?? ""
        let bounds = window[kCGWindowBounds as String] as? [String: Any] ?? [:]
        let width = (bounds["Width"] as? NSNumber)?.intValue ?? 0
        let height = (bounds["Height"] as? NSNumber)?.intValue ?? 0
        if owner.lowercased() == "tagcraft" && width >= 600 && height >= 400 {
            print("ok: TagCraft's window is open, \(width) by \(height)")
            exit(0)
        }
    }
    Thread.sleep(forTimeInterval: 1)
}
print("NOT AS IT SHOULD BE: TagCraft's window didn't open")
exit(1)
