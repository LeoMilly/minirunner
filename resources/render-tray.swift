import AppKit
import Foundation

let args = CommandLine.arguments
guard args.count == 3 else {
    fputs("usage: render-tray.swift input.svg output.rgba\n", stderr)
    exit(1)
}

let pixels = 22
let svgURL = URL(fileURLWithPath: args[1])
let outURL = URL(fileURLWithPath: args[2])
guard let image = NSImage(contentsOf: svgURL) else {
    fputs("could not load svg\n", stderr)
    exit(1)
}

guard let rep = NSBitmapImageRep(
    bitmapDataPlanes: nil,
    pixelsWide: pixels,
    pixelsHigh: pixels,
    bitsPerSample: 8,
    samplesPerPixel: 4,
    hasAlpha: true,
    isPlanar: false,
    colorSpaceName: .deviceRGB,
    bytesPerRow: pixels * 4,
    bitsPerPixel: 32
) else {
    fputs("bitmap failed\n", stderr)
    exit(1)
}

rep.size = NSSize(width: pixels, height: pixels)
NSGraphicsContext.saveGraphicsState()
NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
NSColor.clear.setFill()
NSRect(x: 0, y: 0, width: pixels, height: pixels).fill()
image.draw(in: NSRect(x: 0, y: 0, width: pixels, height: pixels), from: .zero, operation: .copy, fraction: 1)
NSGraphicsContext.restoreGraphicsState()

var bytes = Data(capacity: pixels * pixels * 4)
var opaque = 0
for y in 0..<pixels {
    for x in 0..<pixels {
        let color = (rep.colorAt(x: x, y: y) ?? .clear).usingColorSpace(.deviceRGB) ?? .clear
        var r: CGFloat = 0
        var g: CGFloat = 0
        var b: CGFloat = 0
        var a: CGFloat = 0
        color.getRed(&r, green: &g, blue: &b, alpha: &a)
        if a > 0.05 { opaque += 1 }
        bytes.append(UInt8(max(0, min(255, Int((r * 255).rounded())))))
        bytes.append(UInt8(max(0, min(255, Int((g * 255).rounded())))))
        bytes.append(UInt8(max(0, min(255, Int((b * 255).rounded())))))
        bytes.append(UInt8(max(0, min(255, Int((a * 255).rounded())))))
    }
}
guard opaque > 20 else {
    fputs("tray icon is empty (\(opaque) opaque pixels)\n", stderr)
    exit(1)
}
try bytes.write(to: outURL)
fputs("tray rgba \(bytes.count) bytes, \(opaque) opaque pixels\n", stderr)
