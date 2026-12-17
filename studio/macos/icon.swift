import AppKit
let dir = URL(fileURLWithPath: CommandLine.arguments[1])
let source = NSImage(contentsOfFile: "brand/dukcut-icon-512.png")!
for size in [16,32,128,256,512] {
    for scale in [1,2] {
        let n = size * scale
        let bitmap = NSBitmapImageRep(bitmapDataPlanes:nil, pixelsWide:n, pixelsHigh:n, bitsPerSample:8, samplesPerPixel:4, hasAlpha:true, isPlanar:false, colorSpaceName:.deviceRGB, bytesPerRow:0, bitsPerPixel:0)!
        NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep:bitmap)
        let k = CGFloat(n)/1024
        NSGraphicsContext.current!.cgContext.scaleBy(x:k,y:k)
        let tile = NSBezierPath(roundedRect:NSRect(x:72,y:72,width:880,height:880),xRadius:205,yRadius:205)
        tile.addClip()
        NSGraphicsContext.current!.imageInterpolation = .high
        source.draw(in:tile.bounds)
        let name = "icon_\(size)x\(size)" + (scale == 2 ? "@2x" : "") + ".png"
        try bitmap.representation(using:.png,properties:[:])!.write(to:dir.appendingPathComponent(name))
    }
}
