import Foundation
import Combine
import CoreVideo
import UIKit

/// Central state coordinator connecting:
/// 1. iOS 27 ScreenCaptureKit (`ScreenCaptureManager`) -> 0 MB storage, pure in-memory BGRA stream
/// 2. Rust Portrait Vision Core + In-Process ARM64 NEON Rapfi NNUE (`EngineBridge`)
/// 3. Floating Picture-in-Picture Best-Move HUD (`PiPOverlayManager`)
/// 4. In-App Interactive Sandbox (tap board to test Rapfi immediately)
@available(iOS 27.0, *)
@MainActor
public final class MasterViewModel: ObservableObject {
    // MARK: - Live State
    @Published public var isEngineReady: Bool = false
    @Published public var engineStatusText: String = "正在加载 Rapfi Mix9sVQ 神经网络…"
    @Published public var isCapturing: Bool = false
    @Published public var captureStatusText: String = "未开启 · 纯内存分析 (0 MB 存储占用)"
    @Published public var boardLocked: Bool = false
    @Published public var lockConfidence: Float = 0
    @Published public var isThinking: Bool = false

    @Published public var cells: [Stone] = Array(repeating: .empty, count: 225)
    @Published public var lastMove: BoardPoint? = nil
    @Published public var sideToMove: Stone = .black
    @Published public var winner: Int32 = 0
    @Published public var recommendation: AIRecommendation? = nil

    // MARK: - User Preferences
    @Published public var rule: RuleSet = .freestyle {
        didSet {
            syncState.setRule(rule)
            triggerSandboxReanalyzeIfNeeded()
        }
    }
    @Published public var assistSide: AssistSide = .both
    @Published public var thinkTimeMs: Int32 = 1000
    @Published public var pipStyle: PiPStyle = .miniBoard {
        didSet { pushPiPUpdate() }
    }
    @Published public var hapticEnabled: Bool = true

    // MARK: - Subsystems
    public let pipManager = PiPOverlayManager()
    private let bridge = EngineBridge()
    private let captureManager = ScreenCaptureManager()

    private let searchQueue = DispatchQueue(label: "com.gomokumaster.ios.search", qos: .userInitiated)
    private let syncState = AtomicSyncState()
    private var sandboxHistory: [BoardPoint] = []
    private var cancellables = Set<AnyCancellable>()

    private final class AtomicSyncState: @unchecked Sendable {
        private let lock = NSLock()
        private var rule: RuleSet = .freestyle
        private var generation: UInt64 = 0

        func setRule(_ r: RuleSet) {
            lock.withLock { rule = r }
        }

        func getRule() -> RuleSet {
            lock.withLock { rule }
        }

        func nextGeneration() -> UInt64 {
            lock.withLock {
                generation &+= 1
                return generation
            }
        }

        func currentGeneration() -> UInt64 {
            lock.withLock { generation }
        }
    }

    public init() {
        wireSubsystems()
        bootEngine()
    }

    private func wireSubsystems() {
        // Mirror PiP active state changes into UI
        pipManager.objectWillChange
            .receive(on: DispatchQueue.main)
            .sink { [weak self] _ in
                self?.objectWillChange.send()
            }
            .store(in: &cancellables)

        captureManager.onStateChanged = { [weak self] active, msg in
            Task { @MainActor in
                guard let self else { return }
                self.isCapturing = active
                self.captureStatusText = msg
                if !active {
                    self.boardLocked = false
                }
                self.pushPiPUpdate()
            }
        }

        captureManager.onFrame = { [weak self] pixelBuffer in
            guard let self else { return }
            self.handleCapturedPixelBuffer(pixelBuffer)
        }
    }

    private func bootEngine() {
        let threads = Int32(max(2, min(ProcessInfo.processInfo.activeProcessorCount / 2, 4)))
        searchQueue.async { [weak self] in
            guard let self else { return }
            let ok = self.bridge.initializeRapfi(threads: threads, hashMB: 64)
            Task { @MainActor in
                self.isEngineReady = ok
                self.engineStatusText = ok
                    ? "Rapfi 250615 Mix9sVQ (ARM64 NEON \(threads)核) 已就绪"
                    : "未检测到 Mix9sVQ 权重，已自动启用内置 VCF+PVS 引擎"
                self.pushPiPUpdate()
            }
        }
    }

    // MARK: - Primary User Actions

    public func togglePiP() {
        pipManager.togglePiP()
        pushPiPUpdate()
    }

    public func toggleScreenCapture() {
        if isCapturing {
            captureManager.stopCapture()
        } else {
            bridge.resetVision()
            captureManager.presentSystemPicker()
        }
    }

    public func resetBoardLock() {
        bridge.resetVision()
        boardLocked = false
        lockConfidence = 0
        recommendation = nil
        captureStatusText = isCapturing ? "已重置锁定 · 正在重新扫描屏幕棋盘…" : "已重置棋盘状态"
        pushPiPUpdate()
    }

    // MARK: - In-App Interactive Sandbox (Test AI & PiP without leaving app)

    public func handleSandboxTap(at point: BoardPoint) {
        guard !isCapturing else { return }
        guard point.isValid, cells[point.index] == .empty, winner == 0 else { return }

        cells[point.index] = sideToMove
        sandboxHistory.append(point)
        lastMove = point
        sideToMove = sideToMove.opposite
        recommendation = nil
        pushPiPUpdate()

        let orderedXY = sandboxHistory.flatMap { [Int32($0.x), Int32($0.y)] }
        scheduleAnalysis(cells: cells, orderedXY: orderedXY, side: sideToMove)
    }

    public func undoSandboxMove() {
        guard !isCapturing, let last = sandboxHistory.popLast() else { return }
        cells[last.index] = .empty
        lastMove = sandboxHistory.last
        sideToMove = sandboxHistory.count % 2 == 0 ? .black : .white
        winner = 0
        recommendation = nil
        pushPiPUpdate()
        if !sandboxHistory.isEmpty {
            let orderedXY = sandboxHistory.flatMap { [Int32($0.x), Int32($0.y)] }
            scheduleAnalysis(cells: cells, orderedXY: orderedXY, side: sideToMove)
        }
    }

    public func clearSandboxBoard() {
        guard !isCapturing else {
            resetBoardLock()
            return
        }
        bridge.stopSearch()
        sandboxHistory.removeAll()
        cells = Array(repeating: .empty, count: 225)
        lastMove = nil
        sideToMove = .black
        winner = 0
        recommendation = nil
        isThinking = false
        pushPiPUpdate()
    }

    private func triggerSandboxReanalyzeIfNeeded() {
        guard !isCapturing, !sandboxHistory.isEmpty else { return }
        let orderedXY = sandboxHistory.flatMap { [Int32($0.x), Int32($0.y)] }
        scheduleAnalysis(cells: cells, orderedXY: orderedXY, side: sideToMove)
    }

    // MARK: - Live Frame Processing (Background Vision -> Rapfi NNUE -> PiP HUD)

    nonisolated private func handleCapturedPixelBuffer(_ pixelBuffer: CVPixelBuffer) {
        let currentRule = syncState.getRule()
        guard let snap = bridge.processPixelBuffer(pixelBuffer, rule: currentRule) else {
            return
        }

        Task { @MainActor [weak self] in
            guard let self, self.isCapturing else { return }
            self.boardLocked = snap.locked
            self.lockConfidence = snap.confidence

            if !snap.locked {
                self.captureStatusText = "正在寻找屏幕上的 15×15 五子棋盘…"
                self.pushPiPUpdate()
                return
            }

            if snap.boardChanged {
                self.cells = snap.cells
                self.lastMove = snap.lastMove
                self.sideToMove = snap.sideToMove
                self.winner = snap.winner

                if snap.winner != 0 {
                    let who = snap.winner == 1 ? "黑方五连胜" : (snap.winner == 2 ? "白方五连胜" : "平局")
                    self.captureStatusText = "对局结束：\(who)"
                    self.recommendation = nil
                    self.isThinking = false
                    self.pushPiPUpdate()
                    return
                }

                if self.assistSide.shouldAnalyze(sideToMove: snap.sideToMove) {
                    self.captureStatusText = "已识别第 \(snap.blackCount + snap.whiteCount) 手 · Rapfi 正在推演…"
                    self.scheduleAnalysis(
                        cells: snap.cells,
                        orderedXY: snap.orderedXY,
                        side: snap.sideToMove
                    )
                } else {
                    self.captureStatusText = "等待对手落子（当前轮到\(snap.sideToMove.displayName)）"
                    self.recommendation = nil
                    self.isThinking = false
                    self.pushPiPUpdate()
                }
            }
        }
    }

    private func scheduleAnalysis(cells: [Stone], orderedXY: [Int32], side: Stone) {
        let gen = syncState.nextGeneration()
        let activeRule = self.rule
        let turnMs = self.thinkTimeMs
        let threads = Int32(max(2, min(ProcessInfo.processInfo.activeProcessorCount / 2, 4)))
        let syncBox = self.syncState
        let engineBridge = self.bridge

        // Cancel any previous in-flight Rapfi search immediately when a new stone lands
        engineBridge.stopSearch()
        isThinking = true
        pushPiPUpdate()

        searchQueue.async { [weak self] in
            if syncBox.currentGeneration() != gen { return }

            let result = engineBridge.analyze(
                cells: cells,
                orderedXY: orderedXY,
                sideToMove: side,
                rule: activeRule,
                turnTimeMs: turnMs,
                threads: threads
            )

            Task { @MainActor [weak self] in
                guard let self else { return }
                guard self.syncState.currentGeneration() == gen else { return }
                self.isThinking = false
                self.recommendation = result

                if let rec = result {
                    let hint = rec.bestMove.relativeHint(from: self.lastMove)
                    self.captureStatusText = "最佳落子 \(rec.bestMove.algebraic) · \(hint) · \(rec.evalBadge)"
                    if self.hapticEnabled {
                        let generator = UIImpactFeedbackGenerator(style: .medium)
                        generator.impactOccurred()
                    }
                }
                self.pushPiPUpdate()
            }
        }
    }

    private func pushPiPUpdate() {
        let state = PiPRenderState(
            style: pipStyle,
            isCapturing: isCapturing,
            locked: boardLocked,
            isThinking: isThinking,
            cells: cells,
            lastMove: lastMove,
            recommendation: recommendation,
            statusText: captureStatusText,
            engineReady: isEngineReady
        )
        pipManager.render(state: state)
    }
}
