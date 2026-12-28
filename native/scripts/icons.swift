// Run with swift scripts/icons.swift from native/. An optional argument is a PNG proof path.
import AppKit

let output = URL(fileURLWithPath: "app/icons", isDirectory: true)
let fm = FileManager.default
let set = fm.temporaryDirectory.appendingPathComponent(UUID().uuidString + ".iconset")
try fm.createDirectory(at: set, withIntermediateDirectories: false)
defer { try? fm.removeItem(at: set) }

func color(_ hex: Int) -> NSColor {
    NSColor(srgbRed: CGFloat(hex >> 16)/255, green: CGFloat(hex >> 8 & 255)/255,
            blue: CGFloat(hex & 255)/255, alpha: 1)
}
func png(_ path: URL, _ width: Int, _ height: Int, draw: (CGContext) -> Void) throws {
    let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: width, pixelsHigh: height,
        bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
        colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
    NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)!
    draw(NSGraphicsContext.current!.cgContext)
    try rep.representation(using: .png, properties: [:])!.write(to: path)
}
func circle(_ x: CGFloat, _ y: CGFloat, _ radius: CGFloat) -> CGRect {
    CGRect(x: x-radius, y: y-radius, width: radius*2, height: radius*2)
}
let night = 0x17131b
let paper = 0xfff2ce
func icon(_ context: CGContext, size: Int, template: Bool = false) {
    context.saveGState()
    defer { context.restoreGState() }
    let unit = CGFloat(size)/1024
    context.scaleBy(x: unit, y: unit)
    if !template {
        let rect = NSRect(x: 100, y: 100, width: 824, height: 824)
        let tile = NSBezierPath(roundedRect: rect, xRadius: 185, yRadius: 185)
        context.saveGState()
        context.setShadow(offset: CGSize(width: 0, height: -12*unit), blur: 20*unit,
                          color: NSColor.black.withAlphaComponent(0.32).cgColor)
        color(night).setFill()
        tile.fill()
        context.restoreGState()
        tile.addClip()
        NSGradient(colors: [color(0x97223f), color(0x42202b), color(night), color(0x27242c)])!
            .draw(fromCenter: CGPoint(x: 160, y: 110), radius: 0, toCenter: CGPoint(x: 160, y: 110),
                  radius: 1060, options: .drawsAfterEndingLocation)
        NSColor.white.withAlphaComponent(0.16).setStroke()
        tile.lineWidth = 6
        tile.stroke()
    }
    let r: CGFloat = template ? 322 : (size <= 32 ? 242 : 224)
    let dx: CGFloat = template ? 0.52 : 0.46
    for (i, ink) in [0xff2859, 0xff862c, paper].enumerated() {
        let x = 512 + CGFloat(i-1)*dx*r
        let y = 512 + CGFloat(i-1)*0.27*r
        if template {
            context.setBlendMode(.clear)
            context.fillEllipse(in: circle(x, y, r*1.18))
            context.setBlendMode(.normal)
        }
        context.setFillColor(color(template ? 0 : ink).cgColor)
        context.fillEllipse(in: circle(x, y, r))
    }
    if template {context.setBlendMode(.clear)}
    context.setFillColor(color(night).cgColor)
    context.fillEllipse(in: circle(512+dx*r,512+0.27*r,r*(size <= 36 ? 0.255 : 0.20)))
}
for scale in [1,2] {
    let suffix = scale == 2 ? "@2x" : ""
    for points in [16,32,128,256,512] {
        let size = points * scale
        let file = set.appendingPathComponent("icon_\(points)x\(points)\(suffix).png")
        try png(file, size, size) { icon($0, size: size) }
        if size == 1024 {try Data(contentsOf:file).write(to:output.appendingPathComponent("icon.png"))}
    }
    let size = 16 * scale
    try png(output.appendingPathComponent("trayTemplate\(suffix).png"), size, size) {
        icon($0, size: size, template: true)
    }
}
let icns = Process()
icns.executableURL = URL(fileURLWithPath: "/usr/bin/iconutil")
icns.arguments = ["-c", "icns", "-o", output.appendingPathComponent("icon.icns").path, set.path]
try icns.run()
icns.waitUntilExit()
precondition(icns.terminationStatus == 0)
if let proof = CommandLine.arguments.dropFirst().first {
    try png(URL(fileURLWithPath: proof), 700, 246) { c in
        color(0x211f24).setFill()
        NSRect(x: 0, y: 0, width: 700, height: 246).fill()
        for (x,size) in [(8,232),(264,128),(418,64),(503,32),(552,16)] {
            c.saveGState()
            c.translateBy(x: CGFloat(x), y: 123-CGFloat(size)/2)
            icon(c,size:size)
            c.restoreGState()
        }
        color(0xedeaea).setFill()
        NSBezierPath(roundedRect:NSRect(x:600,y:92,width:76,height:62),xRadius:14,yRadius:14).fill()
        for (x,size) in [(607,16),(633,32)] {
            NSImage(contentsOf: output.appendingPathComponent(size == 16 ? "trayTemplate.png" : "trayTemplate@2x.png"))!
                .draw(in: NSRect(x:CGFloat(x),y:123-CGFloat(size)/2,width:CGFloat(size),height:CGFloat(size)))
        }
    }
}
