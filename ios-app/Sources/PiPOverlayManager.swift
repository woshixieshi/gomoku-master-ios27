import Foundation
import AVFoundation
import AVKit
import CoreMedia
import CoreVideo
import CoreGraphics
import SwiftUI
import UIKit

/// Snapshot rendered onto the floating Picture-in-Picture window.
public struct PiPRenderState: Sendable {
    public let style: PiPStyle
    public let isCapturing: Bool
    public let locked: Bool
    public let isThinking: Bool
    public let cells: [Stone]
    public let lastMove: BoardPoint?
    public let recommendation: AIRecommendation?
    public let statusText: String
    public let engineReady: Bool

    public static let idle = PiPRenderState(
        style: .miniBoard,
        isCapturing: false,
        locked: false,
        isThinking: false,
        cells: Array(repeating: .empty, count: 225),
        lastMove: nil,
        recommendation: nil,
        statusText: "等待开启识屏 · 切到五子棋自动算步",
        engineReady: false
    )
}

/// Manages a native iOS Picture-in-Picture floating HUD backed by a real UIKit
/// `SampleBufferHostView` (`layerClass == AVSampleBufferDisplayLayer.self`).
/// Follows the battle-tested Apple / UIPiPView / Pipify lifecycle so PiP works
/// reliably across WeChat, QQ, Safari, and any other iOS game without jailbreak.
public final class PiPOverlayManager: NSObject, ObservableObject {
    @Published public private(set) var isPiPActive: Bool = false
    @Published public private(set) var isPiPPossible: Bool = false
    @Published public private(set) var pipStatusMessage: String = "画中画引擎初始化中…"
    @Published public private(set) var runtimeBgModesSummary: String = ""

    private weak var hostView: SampleBufferHostView?
    private weak var boundDisplayLayer: AVSampleBufferDisplayLayer?
    private var pipController: AVPictureInPictureController?
    private var possibleObserver: NSKeyValueObservation?
    private var silentPlayer: AVAudioPlayer?
    private var keepAliveTimer: Timer?
    private var latestState: PiPRenderState = .idle
    private var pendingStartOnPossible: Bool = false

    public override init() {
        super.init()
        runtimeBgModesSummary = Self.inspectRuntimeBackgroundModes()
        configureAudioSession()
    }

    deinit {
        keepAliveTimer?.invalidate()
        silentPlayer?.stop()
        possibleObserver?.invalidate()
    }

    /// Reads the live running process's Info.plist `UIBackgroundModes` so the user can
    /// immediately verify whether SideStore direct install (full modes) or a wrapper container is active.
    private static func inspectRuntimeBackgroundModes() -> String {
        let modes = (Bundle.main.object(forInfoDictionaryKey: "UIBackgroundModes") as? [String]) ?? []
        let ver = (Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String) ?? "?"
        let hasAudio = modes.contains("audio")
        let hasCapture = modes.contains("screen-capture")
        if hasAudio && hasCapture {
            return "v\(ver) · 权限正常 (audio + screen-capture)"
        }
        let modeList = modes.isEmpty ? "无" : modes.joined(separator: ",")
        return "⚠️ v\(ver) 缺少后台权限(当前: \(modeList))，请直接用 SideStore 安装而非 LiveContainer"
    }

    /// Configures exclusive `.playback` + `.moviePlayback` audio session (WITHOUT `.mixWithOthers`,
    /// which iOS explicitly forbids when activating `AVPictureInPictureController`).
    private func configureAudioSession() {
        do {
            let session = AVAudioSession.sharedInstance()
            try session.setCategory(.playback, mode: .moviePlayback, options: [])
            try session.setActive(true)
        } catch {
            DispatchQueue.main.async { [weak self] in
                self?.pipStatusMessage = "音频会话异常: \(error.localizedDescription)"
            }
        }
    }

    private func startSilentAudioKeepAlive() {
        configureAudioSession()
        if silentPlayer == nil {
            let wavData = Self.makeSilentWavData(durationSec: 1.0, sampleRate: 8000)
            silentPlayer = try? AVAudioPlayer(data: wavData)
            silentPlayer?.numberOfLoops = -1
            silentPlayer?.volume = 0.0
        }
        silentPlayer?.play()
    }

    private func stopSilentAudioKeepAlive() {
        silentPlayer?.stop()
    }

    /// Called by `PiPHostPreviewView` once the `SampleBufferHostView` is mounted in a live `UIWindow`.
    /// Initializing `AVPictureInPictureController` AFTER the backing `AVSampleBufferDisplayLayer`
    /// is attached to a real `UIWindow` and has an enqueued frame is critical on iOS 15-27.
    @MainActor
    public func attachHostView(_ view: SampleBufferHostView) {
        self.hostView = view
        let layer = view.displayLayer
        layer.videoGravity = .resizeAspect
        layer.backgroundColor = UIColor(red: 0.06, green: 0.07, blue: 0.10, alpha: 1.0).cgColor

        // Always feed an initial frame right away so the layer has valid dimensions/content
        enqueueFrameOnMain(for: latestState, into: layer)

        guard view.window != nil else {
            pipStatusMessage = "等待视图挂载到窗口…"
            return
        }

        if pipController != nil, boundDisplayLayer === layer {
            return
        }

        guard AVPictureInPictureController.isPictureInPictureSupported() else {
            pipStatusMessage = "当前设备不支持系统画中画"
            return
        }

        configureAudioSession()
        boundDisplayLayer = layer

        let contentSource = AVPictureInPictureController.ContentSource(
            sampleBufferDisplayLayer: layer,
            playbackDelegate: self
        )
        let controller = AVPictureInPictureController(contentSource: contentSource)
        controller.delegate = self
        controller.canStartPictureInPictureAutomaticallyFromInline = true
        controller.requiresLinearPlayback = true
        self.pipController = controller

        possibleObserver?.invalidate()
        possibleObserver = controller.observe(\.isPictureInPicturePossible, options: [.initial, .new]) { [weak self] ctrl, _ in
            DispatchQueue.main.async {
                guard let self else { return }
                let possible = ctrl.isPictureInPicturePossible
                self.isPiPPossible = possible
                if possible {
                    if self.pendingStartOnPossible && !ctrl.isPictureInPictureActive {
                        self.pendingStartOnPossible = false
                        self.pipStatusMessage = "系统已就绪，正在弹出画中画…"
                        DispatchQueue.main.async {
                            ctrl.startPictureInPicture()
                        }
                    } else if !self.isPiPActive {
                        self.pipStatusMessage = "画中画已就绪 · 点上方蓝色按钮或直接切去微信即可浮出"
                    }
                } else if !self.isPiPActive {
                    self.pipStatusMessage = "画中画准备中 (等待系统视频层就绪)…"
                }
            }
        }

        controller.invalidatePlaybackState()
        startKeepAliveTimer()
    }

    @MainActor
    public func togglePiP() {
        if isPiPActive {
            stopPiP()
        } else {
            startPiP()
        }
    }

    @MainActor
    public func startPiP() {
        startSilentAudioKeepAlive()
        if let view = hostView {
            attachHostView(view)
        }

        guard let pip = pipController else {
            pipStatusMessage = "画中画控制器尚未绑定窗口，请稍等 1 秒重试"
            return
        }

        if let layer = boundDisplayLayer {
            enqueueFrameOnMain(for: latestState, into: layer)
        }
        pip.invalidatePlaybackState()
        startKeepAliveTimer()

        if pip.isPictureInPictureActive {
            return
        }

        if pip.isPictureInPicturePossible {
            pendingStartOnPossible = false
            pipStatusMessage = "正在弹出画中画浮窗…"
            // Async dispatch matches UIPiPView: synchronous start right after enqueue can be ignored by AVKit
            DispatchQueue.main.async {
                pip.startPictureInPicture()
            }
        } else {
            pendingStartOnPossible = true
            pipStatusMessage = "正在等待系统允许画中画…"
            DispatchQueue.main.asyncAfter(deadline: .now() + 1.2) { [weak self] in
                Task { @MainActor [weak self] in
                    guard let self, let pip = self.pipController, !pip.isPictureInPictureActive else { return }
                    if let layer = self.boundDisplayLayer {
                        self.enqueueFrameOnMain(for: self.latestState, into: layer)
                    }
                    pip.invalidatePlaybackState()
                    if pip.isPictureInPicturePossible {
                        self.pendingStartOnPossible = false
                        pip.startPictureInPicture()
                    } else {
                        let supported = AVPictureInPictureController.isPictureInPictureSupported()
                        let hasWin = self.hostView?.window != nil
                        let rendererStatus = self.boundDisplayLayer?.sampleBufferRenderer.status.rawValue ?? -1
                        self.pipStatusMessage = "画中画暂未就绪 (supported=\(supported), win=\(hasWin), st=\(rendererStatus)) · \(self.runtimeBgModesSummary)"
                    }
                }
            }
        }
    }

    @MainActor
    public func stopPiP() {
        pendingStartOnPossible = false
        pipController?.stopPictureInPicture()
        stopSilentAudioKeepAlive()
        pipStatusMessage = "画中画已关闭"
    }

    private func startKeepAliveTimer() {
        keepAliveTimer?.invalidate()
        let timer = Timer(timeInterval: 0.75, repeats: true) { [weak self] _ in
            guard let self else { return }
            self.enqueueFrame(for: self.latestState)
        }
        RunLoop.main.add(timer, forMode: .common)
        keepAliveTimer = timer
    }

    /// Updates the floating PiP HUD immediately with the latest board state & Rapfi recommendation.
    public func render(state: PiPRenderState) {
        latestState = state
        enqueueFrame(for: state)
    }

    private func enqueueFrame(for state: PiPRenderState) {
        Task { @MainActor [weak self] in
            guard let self, let layer = self.boundDisplayLayer ?? self.hostView?.displayLayer else { return }
            self.enqueueFrameOnMain(for: state, into: layer)
        }
    }

    @MainActor
    private func enqueueFrameOnMain(for state: PiPRenderState, into layer: AVSampleBufferDisplayLayer) {
        let renderer = layer.sampleBufferRenderer
        if renderer.status == .failed {
            renderer.flush()
        }
        guard renderer.isReadyForMoreMediaData else { return }

        let size: CGSize = (state.style == .miniBoard)
            ? CGSize(width: 540, height: 616)
            : CGSize(width: 600, height: 340)

        guard let pixelBuffer = Self.renderToPixelBuffer(state: state, size: size),
              let sampleBuffer = makeSampleBuffer(from: pixelBuffer) else {
            return
        }
        renderer.enqueue(sampleBuffer)
    }

    private func makeSampleBuffer(from pixelBuffer: CVPixelBuffer) -> CMSampleBuffer? {
        var formatDesc: CMVideoFormatDescription?
        let fmtStatus = CMVideoFormatDescriptionCreateForImageBuffer(
            allocator: kCFAllocatorDefault,
            imageBuffer: pixelBuffer,
            formatDescriptionOut: &formatDesc
        )
        guard fmtStatus == noErr, let desc = formatDesc else { return nil }

        // Proven UIPiPView / Pipify timing: CACurrentMediaTime() + immediate display attachment
        let now = CMTime(seconds: CACurrentMediaTime(), preferredTimescale: 60)
        var timing = CMSampleTimingInfo(
            duration: CMTime(seconds: 1, preferredTimescale: 60),
            presentationTimeStamp: now,
            decodeTimeStamp: now
        )

        var sampleBuffer: CMSampleBuffer?
        let status = CMSampleBufferCreateReadyWithImageBuffer(
            allocator: kCFAllocatorDefault,
            imageBuffer: pixelBuffer,
            formatDescription: desc,
            sampleTiming: &timing,
            sampleBufferOut: &sampleBuffer
        )
        guard status == noErr, let buffer = sampleBuffer else { return nil }

        if let attachments = CMSampleBufferGetSampleAttachmentsArray(buffer, createIfNecessary: true) {
            let dict = unsafeBitCast(CFArrayGetValueAtIndex(attachments, 0), to: CFMutableDictionary.self)
            CFDictionarySetValue(
                dict,
                Unmanaged.passUnretained(kCMSampleAttachmentKey_DisplayImmediately).toOpaque(),
                Unmanaged.passUnretained(kCFBooleanTrue).toOpaque()
            )
        }
        return buffer
    }

    // MARK: - High-DPI CoreGraphics PiP HUD Renderer

    private static func renderToPixelBuffer(state: PiPRenderState, size: CGSize) -> CVPixelBuffer? {
        let w = Int(size.width)
        let h = Int(size.height)
        let attrs: [CFString: Any] = [
            kCVPixelBufferCGImageCompatibilityKey: true,
            kCVPixelBufferCGBitmapContextCompatibilityKey: true,
            kCVPixelBufferIOSurfacePropertiesKey: [:]
        ]

        var pxBuf: CVPixelBuffer?
        guard CVPixelBufferCreate(
            kCFAllocatorDefault,
            w,
            h,
            kCVPixelFormatType_32ARGB,
            attrs as CFDictionary,
            &pxBuf
        ) == kCVReturnSuccess, let buffer = pxBuf else {
            return nil
        }

        CVPixelBufferLockBaseAddress(buffer, [])
        defer { CVPixelBufferUnlockBaseAddress(buffer, []) }

        guard let base = CVPixelBufferGetBaseAddress(buffer) else { return nil }
        let colorSpace = CGColorSpaceCreateDeviceRGB()
        let bitmapInfo = CGImageAlphaInfo.noneSkipFirst.rawValue

        guard let ctx = CGContext(
            data: base,
            width: w,
            height: h,
            bitsPerComponent: 8,
            bytesPerRow: CVPixelBufferGetBytesPerRow(buffer),
            space: colorSpace,
            bitmapInfo: bitmapInfo
        ) else {
            return nil
        }

        // Flip to top-left UIKit coordinates so text and board render upright
        ctx.translateBy(x: 0, y: CGFloat(h))
        ctx.scaleBy(x: 1, y: -1)

        UIGraphicsPushContext(ctx)
        defer { UIGraphicsPopContext() }

        if state.style == .miniBoard {
            drawMiniBoardHUD(ctx: ctx, state: state, width: CGFloat(w), height: CGFloat(h))
        } else {
            drawLargeCardHUD(ctx: ctx, state: state, width: CGFloat(w), height: CGFloat(h))
        }
        return buffer
    }

    private static func drawMiniBoardHUD(ctx: CGContext, state: PiPRenderState, width: CGFloat, height: CGFloat) {
        // Obsidian background
        UIColor(red: 0.06, green: 0.07, blue: 0.11, alpha: 1.0).setFill()
        ctx.fill(CGRect(x: 0, y: 0, width: width, height: height))

        // Top HUD bar (74px)
        let topBarRect = CGRect(x: 12, y: 10, width: width - 24, height: 64)
        let topPath = UIBezierPath(roundedRect: topBarRect, cornerRadius: 14)
        UIColor(red: 0.11, green: 0.13, blue: 0.19, alpha: 1.0).setFill()
        topPath.fill()

        let titleFont = UIFont.systemFont(ofSize: 28, weight: .heavy)
        let subFont = UIFont.systemFont(ofSize: 17, weight: .semibold)

        if let rec = state.recommendation {
            let coordText = "推荐 \(rec.bestMove.algebraic)"
            coordText.draw(
                at: CGPoint(x: 26, y: 16),
                withAttributes: [
                    .font: titleFont,
                    .foregroundColor: UIColor(red: 0.20, green: 0.96, blue: 0.64, alpha: 1.0)
                ]
            )
            let hintText = rec.bestMove.relativeHint(from: state.lastMove)
            hintText.draw(
                at: CGPoint(x: 26, y: 49),
                withAttributes: [
                    .font: subFont,
                    .foregroundColor: UIColor(red: 0.95, green: 0.84, blue: 0.50, alpha: 1.0)
                ]
            )

            // Right winrate pill
            let badge = rec.evalBadge
            let badgeAttr: [NSAttributedString.Key: Any] = [
                .font: UIFont.monospacedDigitSystemFont(ofSize: 21, weight: .bold),
                .foregroundColor: UIColor.white
            ]
            let badgeSize = badge.size(withAttributes: badgeAttr)
            let pillRect = CGRect(
                x: width - badgeSize.width - 42,
                y: 22,
                width: badgeSize.width + 20,
                height: 38
            )
            let pillColor = rec.matePlies > 0
                ? UIColor(red: 0.08, green: 0.68, blue: 0.42, alpha: 1.0)
                : UIColor(red: 0.17, green: 0.46, blue: 0.88, alpha: 1.0)
            pillColor.setFill()
            UIBezierPath(roundedRect: pillRect, cornerRadius: 10).fill()
            badge.draw(at: CGPoint(x: pillRect.minX + 10, y: pillRect.minY + 6), withAttributes: badgeAttr)
        } else {
            let headline = state.isThinking ? "Rapfi 正在深度推演…" : (state.locked ? "已锁定棋盘 · 等待落子" : "天元五子棋 AI 浮窗")
            headline.draw(
                at: CGPoint(x: 26, y: 18),
                withAttributes: [.font: UIFont.systemFont(ofSize: 22, weight: .bold), .foregroundColor: UIColor.white]
            )
            state.statusText.draw(
                at: CGPoint(x: 26, y: 48),
                withAttributes: [
                    .font: UIFont.systemFont(ofSize: 15, weight: .medium),
                    .foregroundColor: UIColor(white: 0.72, alpha: 1.0)
                ]
            )
        }

        // Main 15x15 Hinoki mini-board (516 x 516)
        let boardRect = CGRect(x: 12, y: 84, width: width - 24, height: width - 24)
        drawBoardSurface(ctx: ctx, rect: boardRect, state: state)
    }

    private static func drawLargeCardHUD(ctx: CGContext, state: PiPRenderState, width: CGFloat, height: CGFloat) {
        UIColor(red: 0.05, green: 0.07, blue: 0.11, alpha: 1.0).setFill()
        ctx.fill(CGRect(x: 0, y: 0, width: width, height: height))

        // Left square mini-board (312 x 312)
        let boardRect = CGRect(x: 14, y: 14, width: height - 28, height: height - 28)
        drawBoardSurface(ctx: ctx, rect: boardRect, state: state)

        // Right high-contrast info panel
        let rx = boardRect.maxX + 18
        let rw = width - rx - 14

        if let rec = state.recommendation {
            let sideLabel = rec.sideToMove == .black ? "● 黑棋最佳落子" : "○ 白棋最佳落子"
            sideLabel.draw(
                at: CGPoint(x: rx, y: 24),
                withAttributes: [
                    .font: UIFont.systemFont(ofSize: 20, weight: .bold),
                    .foregroundColor: UIColor(white: 0.85, alpha: 1.0)
                ]
            )

            // Massive glowing algebraic coordinate
            rec.bestMove.algebraic.draw(
                at: CGPoint(x: rx, y: 58),
                withAttributes: [
                    .font: UIFont.monospacedSystemFont(ofSize: 78, weight: .black),
                    .foregroundColor: UIColor(red: 0.22, green: 0.98, blue: 0.66, alpha: 1.0)
                ]
            )

            // Relative offset from opponent's last move
            let hint = rec.bestMove.relativeHint(from: state.lastMove)
            hint.draw(
                in: CGRect(x: rx, y: 158, width: rw, height: 64),
                withAttributes: [
                    .font: UIFont.systemFont(ofSize: 25, weight: .heavy),
                    .foregroundColor: UIColor(red: 0.98, green: 0.84, blue: 0.42, alpha: 1.0)
                ]
            )

            // Winrate progress bar
            let barY: CGFloat = 242
            let barRect = CGRect(x: rx, y: barY, width: rw, height: 14)
            UIColor(white: 0.2, alpha: 1.0).setFill()
            UIBezierPath(roundedRect: barRect, cornerRadius: 7).fill()

            let clampedWR = CGFloat(min(max(rec.winrate, 0.03), 1.0))
            let fillRect = CGRect(x: rx, y: barY, width: rw * clampedWR, height: 14)
            UIColor(red: 0.18, green: 0.88, blue: 0.58, alpha: 1.0).setFill()
            UIBezierPath(roundedRect: fillRect, cornerRadius: 7).fill()

            rec.evalBadge.draw(
                at: CGPoint(x: rx, y: 266),
                withAttributes: [
                    .font: UIFont.monospacedDigitSystemFont(ofSize: 24, weight: .bold),
                    .foregroundColor: UIColor.white
                ]
            )
            rec.detailSummary.draw(
                at: CGPoint(x: rx, y: 300),
                withAttributes: [
                    .font: UIFont.systemFont(ofSize: 13, weight: .medium),
                    .foregroundColor: UIColor(white: 0.62, alpha: 1.0)
                ]
            )
        } else {
            let label = state.isThinking ? "深度算步中…" : (state.isCapturing ? "正在实时识盘" : "等待开始")
            label.draw(
                at: CGPoint(x: rx, y: 90),
                withAttributes: [.font: UIFont.systemFont(ofSize: 28, weight: .heavy), .foregroundColor: UIColor.white]
            )
            state.statusText.draw(
                in: CGRect(x: rx, y: 142, width: rw, height: 120),
                withAttributes: [
                    .font: UIFont.systemFont(ofSize: 18, weight: .medium),
                    .foregroundColor: UIColor(white: 0.72, alpha: 1.0)
                ]
            )
        }
    }

    private static func drawBoardSurface(ctx: CGContext, rect: CGRect, state: PiPRenderState) {
        let boardPath = UIBezierPath(roundedRect: rect, cornerRadius: 14)
        UIColor(red: 0.86, green: 0.70, blue: 0.45, alpha: 1.0).setFill()
        boardPath.fill()

        let pad = rect.width * 0.068
        let inner = rect.width - pad * 2
        let step = inner / 14.0
        let ox = rect.minX + pad
        let oy = rect.minY + pad

        // Grid lines
        ctx.setStrokeColor(UIColor(red: 0.25, green: 0.17, blue: 0.09, alpha: 0.85).cgColor)
        ctx.setLineWidth(1.3)
        for i in 0..<15 {
            let p = CGFloat(i) * step
            ctx.move(to: CGPoint(x: ox, y: oy + p))
            ctx.addLine(to: CGPoint(x: ox + inner, y: oy + p))
            ctx.move(to: CGPoint(x: ox + p, y: oy))
            ctx.addLine(to: CGPoint(x: ox + p, y: oy + inner))
        }
        ctx.strokePath()

        // Star points
        let stars = [(3, 3), (11, 3), (7, 7), (3, 11), (11, 11)]
        UIColor(red: 0.22, green: 0.15, blue: 0.08, alpha: 1.0).setFill()
        for (sx, sy) in stars {
            let cx = ox + CGFloat(sx) * step
            let cy = oy + CGFloat(sy) * step
            ctx.fillEllipse(in: CGRect(x: cx - 3.2, y: cy - 3.2, width: 6.4, height: 6.4))
        }

        // Compact edge coordinates (A..O and 15..1)
        let coordAttr: [NSAttributedString.Key: Any] = [
            .font: UIFont.monospacedSystemFont(ofSize: max(9, step * 0.34), weight: .bold),
            .foregroundColor: UIColor(red: 0.24, green: 0.16, blue: 0.08, alpha: 0.9)
        ]
        let cols = Array("ABCDEFGHIJKLMNO")
        for i in 0..<15 {
            let colStr = String(cols[i])
            let cs = colStr.size(withAttributes: coordAttr)
            colStr.draw(
                at: CGPoint(x: ox + CGFloat(i) * step - cs.width / 2, y: rect.minY + 3),
                withAttributes: coordAttr
            )
            let rowStr = "\(15 - i)"
            let rs = rowStr.size(withAttributes: coordAttr)
            rowStr.draw(
                at: CGPoint(x: rect.minX + 4, y: oy + CGFloat(i) * step - rs.height / 2),
                withAttributes: coordAttr
            )
        }

        // Existing Black/White stones
        let r = step * 0.43
        for idx in 0..<min(state.cells.count, 225) {
            let stone = state.cells[idx]
            guard stone != .empty else { continue }
            let gx = idx % 15
            let gy = idx / 15
            let cx = ox + CGFloat(gx) * step
            let cy = oy + CGFloat(gy) * step
            let sRect = CGRect(x: cx - r, y: cy - r, width: r * 2, height: r * 2)

            if stone == .black {
                UIColor(red: 0.09, green: 0.10, blue: 0.12, alpha: 1.0).setFill()
                ctx.fillEllipse(in: sRect)
                UIColor(white: 0.35, alpha: 0.65).setFill()
                ctx.fillEllipse(in: CGRect(x: cx - r * 0.45, y: cy - r * 0.45, width: r * 0.45, height: r * 0.45))
            } else {
                UIColor(white: 0.97, alpha: 1.0).setFill()
                ctx.fillEllipse(in: sRect)
                UIColor(white: 0.55, alpha: 0.8).setStroke()
                ctx.setLineWidth(1.2)
                ctx.strokeEllipse(in: sRect)
            }
        }

        // Last detected move highlight (sky-blue ring)
        if let last = state.lastMove, last.isValid {
            let cx = ox + CGFloat(last.x) * step
            let cy = oy + CGFloat(last.y) * step
            UIColor(red: 0.25, green: 0.68, blue: 1.0, alpha: 0.95).setStroke()
            ctx.setLineWidth(3.0)
            ctx.strokeEllipse(in: CGRect(x: cx - r * 0.55, y: cy - r * 0.55, width: r * 1.1, height: r * 1.1))
        }

        // Glowing Emerald-Gold AI Recommendation Crosshair + Target Marker
        if let rec = state.recommendation, rec.bestMove.isValid {
            let bx = ox + CGFloat(rec.bestMove.x) * step
            let by = oy + CGFloat(rec.bestMove.y) * step

            // Subtle alignment laser guides across row & column so user's eye snaps immediately!
            ctx.setStrokeColor(UIColor(red: 0.12, green: 0.96, blue: 0.60, alpha: 0.42).cgColor)
            ctx.setLineWidth(2.2)
            ctx.move(to: CGPoint(x: ox, y: by))
            ctx.addLine(to: CGPoint(x: ox + inner, y: by))
            ctx.move(to: CGPoint(x: bx, y: oy))
            ctx.addLine(to: CGPoint(x: bx, y: oy + inner))
            ctx.strokePath()

            // Outer glowing halo
            UIColor(red: 0.12, green: 0.96, blue: 0.60, alpha: 0.34).setFill()
            ctx.fillEllipse(in: CGRect(x: bx - r * 1.38, y: by - r * 1.38, width: r * 2.76, height: r * 2.76))

            // Core glowing target disk
            UIColor(red: 0.08, green: 0.88, blue: 0.52, alpha: 0.96).setFill()
            ctx.fillEllipse(in: CGRect(x: bx - r * 0.95, y: by - r * 0.95, width: r * 1.90, height: r * 1.90))

            UIColor.white.setStroke()
            ctx.setLineWidth(2.6)
            ctx.strokeEllipse(in: CGRect(x: bx - r * 0.95, y: by - r * 0.95, width: r * 1.90, height: r * 1.90))

            // Star/dot center label
            let mark = "★"
            let mAttr: [NSAttributedString.Key: Any] = [
                .font: UIFont.systemFont(ofSize: max(11, r * 1.15), weight: .black),
                .foregroundColor: UIColor.white
            ]
            let ms = mark.size(withAttributes: mAttr)
            mark.draw(at: CGPoint(x: bx - ms.width / 2, y: by - ms.height / 2), withAttributes: mAttr)
        }
    }

    /// Synthesizes a valid 1-second silent 16-bit mono PCM WAV in memory (no bundled audio file needed).
    private static func makeSilentWavData(durationSec: Double, sampleRate: Int) -> Data {
        let numSamples = Int(durationSec * Double(sampleRate))
        let dataSize = UInt32(numSamples * 2)
        var wav = Data(capacity: 44 + Int(dataSize))

        func appendLE<T: FixedWidthInteger>(_ v: T) {
            var le = v.littleEndian
            withUnsafeBytes(of: &le) { wav.append(contentsOf: $0) }
        }

        wav.append(contentsOf: "RIFF".utf8)
        appendLE(UInt32(36) + dataSize)
        wav.append(contentsOf: "WAVE".utf8)
        wav.append(contentsOf: "fmt ".utf8)
        appendLE(UInt32(16))       // PCM subchunk size
        appendLE(UInt16(1))        // AudioFormat = PCM
        appendLE(UInt16(1))        // Channels = 1
        appendLE(UInt32(sampleRate))
        appendLE(UInt32(sampleRate * 2))
        appendLE(UInt16(2))        // BlockAlign
        appendLE(UInt16(16))       // BitsPerSample
        wav.append(contentsOf: "data".utf8)
        appendLE(dataSize)
        wav.append(Data(count: Int(dataSize)))
        return wav
    }
}

// MARK: - AVPictureInPictureControllerDelegate
extension PiPOverlayManager: AVPictureInPictureControllerDelegate {
    public func pictureInPictureControllerDidStartPictureInPicture(
        _ pictureInPictureController: AVPictureInPictureController
    ) {
        DispatchQueue.main.async { [weak self] in
            self?.isPiPActive = true
            self?.pipStatusMessage = "画中画已悬浮 · 现在可直接切到微信/五子棋"
        }
    }

    public func pictureInPictureControllerDidStopPictureInPicture(
        _ pictureInPictureController: AVPictureInPictureController
    ) {
        DispatchQueue.main.async { [weak self] in
            self?.isPiPActive = false
            self?.stopSilentAudioKeepAlive()
            self?.pipStatusMessage = "画中画已关闭"
        }
    }

    public func pictureInPictureController(
        _ pictureInPictureController: AVPictureInPictureController,
        failedToStartPictureInPictureWithError error: any Error
    ) {
        DispatchQueue.main.async { [weak self] in
            self?.isPiPActive = false
            self?.pendingStartOnPossible = false
            self?.pipStatusMessage = "画中画启动失败: \(error.localizedDescription)"
        }
    }

    public func pictureInPictureController(
        _ pictureInPictureController: AVPictureInPictureController,
        restoreUserInterfaceForPictureInPictureStopWithCompletionHandler completionHandler: @escaping (Bool) -> Void
    ) {
        completionHandler(true)
    }

    public func pictureInPictureControllerShouldProhibitBackgroundAudioPlayback(
        _ pictureInPictureController: AVPictureInPictureController
    ) -> Bool {
        false
    }
}

// MARK: - AVPictureInPictureSampleBufferPlaybackDelegate
extension PiPOverlayManager: AVPictureInPictureSampleBufferPlaybackDelegate {
    public func pictureInPictureController(
        _ pictureInPictureController: AVPictureInPictureController,
        setPlaying playing: Bool
    ) {
        // Always live HUD
    }

    public func pictureInPictureControllerTimeRangeForPlayback(
        _ pictureInPictureController: AVPictureInPictureController
    ) -> CMTimeRange {
        // Finite 24-hour time range suppresses AVKit timer overhead on iOS 16-27 (UIPiPView fix #17)
        CMTimeRange(start: .zero, duration: CMTime(value: 3600 * 24, timescale: 1))
    }

    public func pictureInPictureControllerIsPlaybackPaused(
        _ pictureInPictureController: AVPictureInPictureController
    ) -> Bool {
        false
    }

    public func pictureInPictureController(
        _ pictureInPictureController: AVPictureInPictureController,
        didTransitionToRenderSize newRenderSize: CMVideoDimensions
    ) {
        enqueueFrame(for: latestState)
    }

    public func pictureInPictureController(
        _ pictureInPictureController: AVPictureInPictureController,
        skipByInterval skipInterval: CMTime,
        completion completionHandler: @escaping () -> Void
    ) {
        completionHandler()
    }
}

/// UIKit backing view whose `layerClass` IS `AVSampleBufferDisplayLayer` (Apple-recommended pattern).
public final class SampleBufferHostView: UIView {
    public override class var layerClass: AnyClass {
        AVSampleBufferDisplayLayer.self
    }

    public var displayLayer: AVSampleBufferDisplayLayer {
        layer as! AVSampleBufferDisplayLayer
    }

    public var onMovedToWindow: (@MainActor (SampleBufferHostView) -> Void)?

    public override func didMoveToWindow() {
        super.didMoveToWindow()
        if window != nil {
            onMovedToWindow?(self)
        }
    }
}

/// Embeds `SampleBufferHostView` in SwiftUI and binds `PiPOverlayManager` once mounted in a `UIWindow`.
public struct PiPHostPreviewView: UIViewRepresentable {
    public let pipManager: PiPOverlayManager

    public init(pipManager: PiPOverlayManager) {
        self.pipManager = pipManager
    }

    public func makeUIView(context: Context) -> SampleBufferHostView {
        let view = SampleBufferHostView()
        view.backgroundColor = UIColor(red: 0.06, green: 0.07, blue: 0.10, alpha: 1.0)
        view.onMovedToWindow = { [weak pipManager] mountedView in
            pipManager?.attachHostView(mountedView)
        }
        pipManager.attachHostView(view)
        return view
    }

    public func updateUIView(_ uiView: SampleBufferHostView, context: Context) {
        if uiView.window != nil {
            pipManager.attachHostView(uiView)
        }
    }
}
