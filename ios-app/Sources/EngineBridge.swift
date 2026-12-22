import Foundation
import CoreVideo
import GomokuCore

/// Thread-safe Swift bridge calling the compiled Rust BGRA vision core (`libgomoku_ios_core.a`)
/// and the in-process ARM64 NEON Rapfi NNUE engine (`librapfi_ios_bridge.a`).
public final class EngineBridge: @unchecked Sendable {
    private let visionLock = NSLock()
    private var visionCtx: OpaquePointer?

    private let engineLock = NSLock()
    private var rapfiLoaded: Bool = false

    public var isRapfiReady: Bool {
        engineLock.lock()
        defer { engineLock.unlock() }
        return rapfiLoaded && rapfi_ios_is_ready() != 0
    }

    public init() {
        visionCtx = gomoku_vision_new(2, 0.40)
    }

    deinit {
        visionLock.lock()
        if let ctx = visionCtx {
            gomoku_vision_free(ctx)
            visionCtx = nil
        }
        visionLock.unlock()

        engineLock.lock()
        if rapfiLoaded {
            rapfi_ios_shutdown()
            rapfiLoaded = false
        }
        engineLock.unlock()
    }

    /// Loads Rapfi Mix9sVQ NNUE weights bundled inside `Bundle.main/rapfi`.
    /// Runs completely in-process (no subprocess spawning) with ARM64 NEON+DotProd acceleration.
    @discardableResult
    public func initializeRapfi(threads: Int32 = 2, hashMB: Int32 = 64) -> Bool {
        engineLock.lock()
        defer { engineLock.unlock() }

        if rapfiLoaded && rapfi_ios_is_ready() != 0 {
            return true
        }

        let candidateDirs: [String] = [
            Bundle.main.resourceURL?.appendingPathComponent("rapfi").path,
            Bundle.main.bundleURL.appendingPathComponent("rapfi").path
        ].compactMap { $0 }

        for dir in candidateDirs {
            let configPath = (dir as NSString).appendingPathComponent("config.toml")
            if FileManager.default.fileExists(atPath: configPath) {
                let ok = dir.withCString { cPath in
                    rapfi_ios_init(cPath, threads, hashMB)
                }
                if ok != 0 {
                    rapfiLoaded = true
                    return true
                }
            }
        }
        rapfiLoaded = false
        return false
    }

    public func resetVision() {
        visionLock.lock()
        defer { visionLock.unlock() }
        if let ctx = visionCtx {
            gomoku_vision_reset(ctx)
        }
    }

    /// Zero-copy BGRA8 pixel buffer inspection directly from iOS 27 `ScreenCaptureKit`.
    /// Frame pixels are read in memory and immediately released—zero disk I/O.
    public func processPixelBuffer(_ pixelBuffer: CVPixelBuffer, rule: RuleSet) -> VisionSnapshot? {
        CVPixelBufferLockBaseAddress(pixelBuffer, .readOnly)
        defer { CVPixelBufferUnlockBaseAddress(pixelBuffer, .readOnly) }

        guard let base = CVPixelBufferGetBaseAddress(pixelBuffer) else {
            return nil
        }
        let width = UInt32(CVPixelBufferGetWidth(pixelBuffer))
        let height = UInt32(CVPixelBufferGetHeight(pixelBuffer))
        let bytesPerRow = UInt32(CVPixelBufferGetBytesPerRow(pixelBuffer))

        var cResult = GomokuVisionFrameResult()
        visionLock.lock()
        let ok: Int32
        if let ctx = visionCtx {
            ok = gomoku_vision_process_bgra(
                ctx,
                base.assumingMemoryBound(to: UInt8.self),
                width,
                height,
                bytesPerRow,
                rule.rawValue,
                &cResult
            )
        } else {
            ok = 0
        }
        visionLock.unlock()

        guard ok != 0 else { return nil }

        let cells: [Stone] = withUnsafeBytes(of: cResult.cells) { raw in
            raw.prefix(225).map { Stone(rawValue: $0) ?? .empty }
        }

        let orderedCount = max(0, min(Int(cResult.ordered_count), 225))
        let orderedXY: [Int32] = withUnsafeBytes(of: cResult.ordered_xy) { raw in
            let buf = raw.bindMemory(to: Int32.self)
            return Array(buf.prefix(orderedCount * 2))
        }

        let lastMove: BoardPoint? = (cResult.last_move_x >= 0 && cResult.last_move_y >= 0)
            ? BoardPoint(x: Int(cResult.last_move_x), y: Int(cResult.last_move_y))
            : nil

        return VisionSnapshot(
            locked: cResult.locked != 0,
            boardChanged: cResult.board_changed != 0,
            confidence: cResult.confidence,
            cells: cells,
            blackCount: Int(cResult.black_count),
            whiteCount: Int(cResult.white_count),
            sideToMove: cResult.side_to_move == 2 ? .white : .black,
            lastMove: lastMove,
            winner: cResult.winner,
            orderedXY: orderedXY,
            bgRGB: (cResult.bg_r, cResult.bg_g, cResult.bg_b)
        )
    }

    public func stopSearch() {
        if rapfi_ios_is_ready() != 0 {
            rapfi_ios_stop()
        }
    }

    /// Computes the strongest move using in-process Rapfi Mix9sVQ NNUE, falling back cleanly
    /// to the built-in pure-Rust VCF+PVS engine if NNUE weights are missing.
    public func analyze(
        cells: [Stone],
        orderedXY: [Int32],
        sideToMove: Stone,
        rule: RuleSet,
        turnTimeMs: Int32,
        threads: Int32
    ) -> AIRecommendation? {
        let startTime = Date()

        // 1. Primary: Official Rapfi 250615 Mix9sVQ NNUE (in-process ARM64 NEON)
        if isRapfiReady {
            var cRes = RapfiSearchResult()
            let moveCount = Int32(orderedXY.count / 2)
            let ok: Int32 = orderedXY.withUnsafeBufferPointer { ptr in
                rapfi_ios_search(
                    ptr.baseAddress,
                    moveCount,
                    rule.rawValue,
                    turnTimeMs,
                    threads,
                    &cRes
                )
            }
            if ok != 0 && cRes.ok != 0 {
                let best = BoardPoint(x: Int(cRes.best_x), y: Int(cRes.best_y))
                if best.isValid {
                    let pvLen = min(Int(cRes.pv_len), 16)
                    let pvX = withUnsafeBytes(of: cRes.pv_x) { Array($0.bindMemory(to: Int32.self).prefix(pvLen)) }
                    let pvY = withUnsafeBytes(of: cRes.pv_y) { Array($0.bindMemory(to: Int32.self).prefix(pvLen)) }
                    let pv = (0..<pvLen).map { BoardPoint(x: Int(pvX[$0]), y: Int(pvY[$0])) }
                    let elapsed = max(1, Int(Date().timeIntervalSince(startTime) * 1000))
                    return AIRecommendation(
                        bestMove: best,
                        sideToMove: sideToMove,
                        winrate: cRes.winrate,
                        evalCP: cRes.eval,
                        matePlies: cRes.mate_plies,
                        depth: cRes.depth,
                        selDepth: cRes.seldepth,
                        nodes: cRes.nodes,
                        pv: pv,
                        engineName: "Rapfi Mix9sVQ",
                        elapsedMs: elapsed
                    )
                }
            }
        }

        // 2. Fallback: Built-in pure-Rust VCF + PVS engine
        var rawCells = cells.prefix(225).map { $0.rawValue }
        if rawCells.count < 225 {
            rawCells.append(contentsOf: repeatElement(0, count: 225 - rawCells.count))
        }
        var bRes = GomokuBuiltinResult()
        let ok = rawCells.withUnsafeBufferPointer { ptr in
            gomoku_builtin_search(
                ptr.baseAddress,
                Int32(sideToMove.rawValue),
                rule.rawValue,
                turnTimeMs,
                &bRes
            )
        }
        guard ok != 0 && bRes.ok != 0 else { return nil }
        let best = BoardPoint(x: Int(bRes.best_x), y: Int(bRes.best_y))
        guard best.isValid else { return nil }

        let pvLen = min(Int(bRes.pv_len), 16)
        let pvX = withUnsafeBytes(of: bRes.pv_x) { Array($0.bindMemory(to: Int32.self).prefix(pvLen)) }
        let pvY = withUnsafeBytes(of: bRes.pv_y) { Array($0.bindMemory(to: Int32.self).prefix(pvLen)) }
        let pv = (0..<pvLen).map { BoardPoint(x: Int(pvX[$0]), y: Int(pvY[$0])) }
        let elapsed = max(1, Int(Date().timeIntervalSince(startTime) * 1000))

        return AIRecommendation(
            bestMove: best,
            sideToMove: sideToMove,
            winrate: bRes.winrate,
            evalCP: bRes.eval_cp,
            matePlies: bRes.mate_plies,
            depth: bRes.depth,
            selDepth: bRes.depth + 2,
            nodes: bRes.nodes,
            pv: pv,
            engineName: "内置 VCF+PVS",
            elapsedMs: elapsed
        )
    }
}
