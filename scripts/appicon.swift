import AppKit
import SwiftUI

let args = CommandLine.arguments
guard args.count == 3, let source = NSImage(contentsOfFile: args[1]) else {
    FileHandle.standardError.write("usage: appicon.swift SQUARE.png OUT.png\n".data(using: .utf8)!)
    exit(2)
}

let appleIconCanvas = 1024.0
let appleIconTile = 824.0
let appleIconCornerRadius = 185.4

struct Tile: View {
    let art: NSImage
    var body: some View {
        Image(nsImage: art)
            .resizable()
            .frame(width: appleIconTile, height: appleIconTile)
            .clipShape(RoundedRectangle(cornerRadius: appleIconCornerRadius, style: .continuous))
            .shadow(color: .black.opacity(0.3), radius: 10, y: 10)
            .frame(width: appleIconCanvas, height: appleIconCanvas)
    }
}

MainActor.assumeIsolated {
    let renderer = ImageRenderer(content: Tile(art: source))
    renderer.scale = 1
    guard let cg = renderer.cgImage else { exit(1) }
    let rep = NSBitmapImageRep(cgImage: cg)
    guard let png = rep.representation(using: .png, properties: [:]) else { exit(1) }
    try! png.write(to: URL(fileURLWithPath: args[2]))
}
