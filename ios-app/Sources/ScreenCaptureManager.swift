import Foundation
import ScreenCaptureKit
import CoreMedia
import CoreVideo
import QuartzCore
import UIKit

/// Native iOS 27 in-process ScreenCaptureKit controller.
///
/// Design highlights:
/// - **0 MB Storage Usage**: Frames are delivered as transient in-memory `CVPixelBuffer`s,
///   read directly by the Rust BGRA vision core, and released immediately. Nothing is ever
///   encoded to H.264/HEVC or written to Photos / disk.
/// - **No Broadcast Extension / No 50 MB RAM Cap**: Runs directly in the main app process
///   using iOS 27's `SCContentSharingPicker` + `SCStream` + `UIBackgroundModes = screen-capture`.
/// - **Self-Board Immunity**: Automatically skips frames whenever this app itself is active in
///   the foreground so it never locks onto its own UI board.
@available(iOS 27.0, *)
public final class ScreenCaptureManager: NSObject, @unchecked Sendable {
    public var onFrame: ((CVPixelBuffer) -> Void)?
    public var onStateChanged: ((Bool, String) -> Void)?

    private let sampleQueue = DispatchQueue(
        label: "com.gomokumaster.ios.screencapture.sample",
        qos: .userInitiated
    )
    private let stateLock = NSLock()

    private var stream: SCStream?
    private var lastFrameTimestamp: CFTimeInterval = 0
    private var minFrameIntervalSec: CFTimeInterval = 0.22 // ~4.5 FPS: snappy yet cool battery
    private var appIsForeground: Bool = true
    private var backgroundResumeTime: CFTimeInterval = 0
    private var isCapturingFlag: Bool = false

    public var isCapturing: Bool {
        stateLock.withLock { isCapturingFlag }
    }

    public override init() {
        super.init()
        observeAppLifecycle()
    }

    deinit {
        NotificationCenter.default.removeObserver(self)
        SCContentSharingPicker.shared.remove(self)
    }

    private func observeAppLifecycle() {
        NotificationCenter.default.addObserver(
            forName: UIApplication.willEnterForegroundNotification,
            object: nil,
            queue: .main
        ) { [weak self] _ in
            self?.setForeground(true)
        }
        NotificationCenter.default.addObserver(
            forName: UIApplication.didBecomeActiveNotification,
            object: nil,
            queue: .main
        ) { [weak self] _ in
            self?.setForeground(true)
        }
        NotificationCenter.default.addObserver(
            forName: UIApplication.didEnterBackgroundNotification,
            object: nil,
            queue: .main
        ) { [weak self] _ in
            // Wait 0.45s after entering background so the iOS app-switch animation finishes
            // and our own UI board is completely off screen before locking onto the target game.
            self?.setForeground(false, graceSeconds: 0.45)
        }
    }

    private func setForeground(_ active: Bool, graceSeconds: CFTimeInterval = 0) {
        stateLock.withLock {
            appIsForeground = active
            backgroundResumeTime = active ? 0 : (CACurrentMediaTime() + graceSeconds)
        }
    }

    private func shouldSkipFrame(at now: CFTimeInterval) -> Bool {
        stateLock.withLock {
            if appIsForeground { return true }
            if now < backgroundResumeTime { return true }
            return false
        }
    }

    /// Opens the native iOS 27 system ScreenCaptureKit content picker for full-display capture.
    @MainActor
    public func presentSystemPicker() {
        let picker = SCContentSharingPicker.shared
        picker.remove(self)
        picker.add(self)
        picker.isActive = true
        picker.present()
        onStateChanged?(isCapturing, "请在系统弹窗中点击「开始共享屏幕」（纯内存分析，0 MB 录像占用）")
    }

    /// Stops the active `SCStream` and releases all screen capture resources immediately.
    public func stopCapture() {
        stateLock.lock()
        let activeStream = stream
        stream = nil
        isCapturingFlag = false
        stateLock.unlock()

        Task {
            if let activeStream {
                try? await activeStream.stopCapture()
            }
            await MainActor.run {
                SCContentSharingPicker.shared.isActive = false
                self.onStateChanged?(false, "已停止识屏（内存已释放）")
            }
        }
    }

    /// Builds a lightweight portrait-scaled `SCStreamConfiguration` for iOS 27.
    /// Note: `pixelFormat`, `queueDepth`, and `minimumFrameInterval` are macOS-only (unavailable on iOS 27);
    /// pixel format adaptation (BGRA / NV12 / HDR) is handled in `EngineBridge`, and frame throttling
    /// is performed directly inside `stream(_:didOutputSampleBuffer:of:)`.
    @MainActor
    private func makeStreamConfiguration() -> SCStreamConfiguration {
        let config = SCStreamConfiguration()
        let bounds = UIApplication.shared.connectedScenes
            .compactMap { $0 as? UIWindowScene }
            .first?.screen.bounds ?? CGRect(x: 0, y: 0, width: 393, height: 852)
        let aspect = bounds.height / max(bounds.width, 1.0)

        // Downscale on GPU to ~540px wide so each frame is lightweight and Rust CV runs in <6ms.
        let targetWidth = 540
        let rawHeight = Int((Double(targetWidth) * aspect).rounded())
        let targetHeight = max(200, rawHeight & ~1) // even pixel height

        config.width = targetWidth
        config.height = targetHeight
        config.capturesAudio = false
        return config
    }

    private func setStreamState(_ newStream: SCStream?, capturing: Bool, resetTimestamp: Bool = false) {
        stateLock.withLock {
            self.stream = newStream
            self.isCapturingFlag = capturing
            if resetTimestamp {
                self.lastFrameTimestamp = 0
            }
        }
    }

    private func takePreviousStream() -> SCStream? {
        stateLock.withLock {
            let prev = self.stream
            self.stream = nil
            return prev
        }
    }

    private func startStream(with filter: SCContentFilter) {
        Task {
            if let oldStream = takePreviousStream() {
                try? await oldStream.stopCapture()
            }

            let config = await makeStreamConfiguration()
            let newStream = SCStream(filter: filter, configuration: config, delegate: self)

            do {
                try newStream.addStreamOutput(self, type: .screen, sampleHandlerQueue: sampleQueue)
                try await newStream.startCapture()
                setStreamState(newStream, capturing: true, resetTimestamp: true)

                await MainActor.run {
                    self.onStateChanged?(true, "实时识屏运行中 · 切到微信/五子棋即可自动算步（0 MB 占用）")
                }
            } catch {
                setStreamState(nil, capturing: false)

                await MainActor.run {
                    self.onStateChanged?(false, "启动识屏失败: \(error.localizedDescription)")
                }
            }
        }
    }
}

// MARK: - SCContentSharingPickerObserver
@available(iOS 27.0, *)
extension ScreenCaptureManager: SCContentSharingPickerObserver {
    public func contentSharingPicker(_ picker: SCContentSharingPicker, didCancelFor stream: SCStream?) {
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            self.onStateChanged?(self.isCapturing, "已取消屏幕共享选择")
        }
    }

    public func contentSharingPicker(
        _ picker: SCContentSharingPicker,
        didUpdateWith filter: SCContentFilter,
        for stream: SCStream?
    ) {
        startStream(with: filter)
    }

    public func contentSharingPickerStartDidFailWithError(_ error: any Error) {
        DispatchQueue.main.async { [weak self] in
            self?.onStateChanged?(false, "系统识屏选择器错误: \(error.localizedDescription)")
        }
    }
}

// MARK: - SCStreamDelegate
@available(iOS 27.0, *)
extension ScreenCaptureManager: SCStreamDelegate {
    public func stream(_ stream: SCStream, didStopWithError error: any Error) {
        stateLock.lock()
        if self.stream === stream {
            self.stream = nil
            self.isCapturingFlag = false
        }
        stateLock.unlock()

        DispatchQueue.main.async { [weak self] in
            self?.onStateChanged?(false, "识屏流已停止: \(error.localizedDescription)")
        }
    }
}

// MARK: - SCStreamOutput
@available(iOS 27.0, *)
extension ScreenCaptureManager: SCStreamOutput {
    public func stream(
        _ stream: SCStream,
        didOutputSampleBuffer sampleBuffer: CMSampleBuffer,
        of type: SCStreamOutputType
    ) {
        guard type == .screen, sampleBuffer.isValid else { return }

        let now = CACurrentMediaTime()
        // Skip while our own app is active in foreground or still mid-transition into App Switcher
        if shouldSkipFrame(at: now) {
            return
        }

        // Verify ScreenCaptureKit frame status is `.complete`
        if let attachments = CMSampleBufferGetSampleAttachmentsArray(
            sampleBuffer,
            createIfNecessary: false
        ) as? [[SCStreamFrameInfo: Any]],
           let first = attachments.first,
           let statusRaw = first[.status] as? Int,
           let status = SCFrameStatus(rawValue: statusRaw),
           status != .complete {
            return
        }

        // Manual throttle (~4.5 FPS) — zero CPU waste and cool thermals
        if now - lastFrameTimestamp < minFrameIntervalSec {
            return
        }
        lastFrameTimestamp = now

        guard let pixelBuffer = CMSampleBufferGetImageBuffer(sampleBuffer) else {
            return
        }
        // Frame is read synchronously in memory and immediately released when this callback returns.
        onFrame?(pixelBuffer)
    }
}
