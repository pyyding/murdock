import AppKit
import AVFoundation
import CoreMedia
import Foundation
import ScreenCaptureKit

let args = CommandLine.arguments
guard args.count >= 3, let wid = UInt32(args[1]) else {
  FileHandle.standardError.write("usage: winrec WINDOW_ID OUT.mp4 [FPS]\n".data(using: .utf8)!)
  exit(2)
}
// ScreenCaptureKit needs a window-server connection, which a bare command line does not have.
_ = NSApplication.shared
let out = URL(fileURLWithPath: args[2])
let fps = Int32(args.count > 3 ? args[3] : "30") ?? 30

func fail(_ msg: String) -> Never {
  FileHandle.standardError.write("winrec: \(msg)\n".data(using: .utf8)!)
  exit(1)
}

final class Recorder: NSObject, SCStreamOutput, SCStreamDelegate {
  let writer: AVAssetWriter
  let input: AVAssetWriterInput
  var started = false
  var stream: SCStream?

  init(width: Int, height: Int) throws {
    try? FileManager.default.removeItem(at: out)
    writer = try AVAssetWriter(outputURL: out, fileType: .mp4)
    input = AVAssetWriterInput(mediaType: .video, outputSettings: [
      AVVideoCodecKey: AVVideoCodecType.h264,
      AVVideoWidthKey: width,
      AVVideoHeightKey: height,
      AVVideoCompressionPropertiesKey: [AVVideoAverageBitRateKey: width * height * 4],
    ])
    input.expectsMediaDataInRealTime = true
    writer.add(input)
  }

  func stream(_ stream: SCStream, didOutputSampleBuffer buffer: CMSampleBuffer, of type: SCStreamOutputType) {
    guard type == .screen, buffer.isValid else { return }
    // Frames whose status is not `complete` carry no new picture (idle or blank).
    guard let info = CMSampleBufferGetSampleAttachmentsArray(buffer, createIfNecessary: false) as? [[SCStreamFrameInfo: Any]],
      let raw = info.first?[.status] as? Int, SCFrameStatus(rawValue: raw) == .complete
    else { return }
    if !started {
      writer.startWriting()
      writer.startSession(atSourceTime: buffer.presentationTimeStamp)
      started = true
    }
    if input.isReadyForMoreMediaData { input.append(buffer) }
  }

  func stream(_ stream: SCStream, didStopWithError error: Error) {
    fail("the capture stopped: \(error.localizedDescription)")
  }

  func finish() async {
    try? await stream?.stopCapture()
    guard started else { fail("no frame was captured") }
    input.markAsFinished()
    await writer.finishWriting()
    if writer.status != .completed { fail("writing \(out.path): \(String(describing: writer.error))") }
    exit(0)
  }
}

var recorder: Recorder?
var sources: [DispatchSourceSignal] = []
for sig in [SIGINT, SIGTERM] {
  signal(sig, SIG_IGN)
  let s = DispatchSource.makeSignalSource(signal: sig, queue: .main)
  s.setEventHandler {
    guard let rec = recorder else { exit(1) }
    Task { await rec.finish() }
  }
  s.resume()
  sources.append(s)
}

Task {
  do {
    let content = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: false)
    guard let window = content.windows.first(where: { $0.windowID == wid }) else { fail("no window \(wid)") }
    let filter = SCContentFilter(desktopIndependentWindow: window)
    let scale = Double(filter.pointPixelScale)
    // Even sizes, which H.264 wants.
    let width = Int(window.frame.width * scale) & ~1
    let height = Int(window.frame.height * scale) & ~1
    let config = SCStreamConfiguration()
    config.width = width
    config.height = height
    config.minimumFrameInterval = CMTime(value: 1, timescale: fps)
    config.pixelFormat = kCVPixelFormatType_32BGRA
    config.showsCursor = true
    config.queueDepth = 6
    let rec = try Recorder(width: width, height: height)
    let stream = SCStream(filter: filter, configuration: config, delegate: rec)
    try stream.addStreamOutput(rec, type: .screen, sampleHandlerQueue: DispatchQueue(label: "winrec"))
    rec.stream = stream
    recorder = rec
    try await stream.startCapture()
    print("recording window \(wid) at \(width)x\(height), \(fps) fps")
    fflush(stdout)
  } catch {
    fail("\(error.localizedDescription) — Screen Recording must be allowed for the app this runs in")
  }
}

dispatchMain()
