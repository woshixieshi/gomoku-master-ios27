import Foundation

public enum Stone: UInt8, Equatable, Sendable {
    case empty = 0
    case black = 1
    case white = 2

    public var opposite: Stone {
        switch self {
        case .black: return .white
        case .white: return .black
        case .empty: return .empty
        }
    }

    public var displayName: String {
        switch self {
        case .black: return "黑方"
        case .white: return "白方"
        case .empty: return "空"
        }
    }
}

public struct BoardPoint: Equatable, Hashable, Sendable {
    public let x: Int // 0..14 (left to right, A..O)
    public let y: Int // 0..14 (top to bottom, 15..1)

    public init(x: Int, y: Int) {
        self.x = x
        self.y = y
    }

    public var isValid: Bool {
        (0..<15).contains(x) && (0..<15).contains(y)
    }

    public var index: Int {
        y * 15 + x
    }

    /// Standard algebraic Gomoku coordinate (A15 at top-left, H8 at center, O1 at bottom-right).
    public var algebraic: String {
        guard isValid else { return "--" }
        let letters = Array("ABCDEFGHIJKLMNO")
        let col = letters[x]
        let row = 15 - y
        return "\(col)\(row)"
    }

    /// Human-friendly relative direction hint from `anchor` (e.g. opponent's last move)
    /// so the player can locate the best move in 0.5 seconds on any phone screen!
    public func relativeHint(from anchor: BoardPoint?) -> String {
        guard isValid else { return "" }
        let ref = anchor ?? BoardPoint(x: 7, y: 7)
        let refLabel = anchor != nil ? "上步" : "天元"
        let dx = x - ref.x
        let dy = y - ref.y // positive = down on screen, negative = up on screen
        if dx == 0 && dy == 0 {
            return "正中天元 (H8)"
        }
        var parts: [String] = []
        if dx > 0 { parts.append("右\(dx)") }
        else if dx < 0 { parts.append("左\(-dx)") }
        if dy > 0 { parts.append("下\(dy)") }
        else if dy < 0 { parts.append("上\(-dy)") }
        return "相对\(refLabel): " + parts.joined(separator: " ")
    }
}

public enum RuleSet: Int32, CaseIterable, Identifiable, Sendable {
    case freestyle = 0
    case standard = 1
    case renju = 4

    public var id: Int32 { rawValue }

    public var title: String {
        switch self {
        case .freestyle: return "无禁手 (长连胜)"
        case .standard: return "标准五连"
        case .renju: return "专业禁手 (Renju)"
        }
    }

    public var shortTitle: String {
        switch self {
        case .freestyle: return "无禁手"
        case .standard: return "标准"
        case .renju: return "禁手"
        }
    }
}

public enum AssistSide: Int, CaseIterable, Identifiable, Sendable {
    case both = 0
    case blackOnly = 1
    case whiteOnly = 2

    public var id: Int { rawValue }

    public var title: String {
        switch self {
        case .both: return "双方都算"
        case .blackOnly: return "仅帮黑棋"
        case .whiteOnly: return "仅帮白棋"
        }
    }

    public func shouldAnalyze(sideToMove: Stone) -> Bool {
        switch self {
        case .both: return true
        case .blackOnly: return sideToMove == .black
        case .whiteOnly: return sideToMove == .white
        }
    }
}

public enum PiPStyle: Int, CaseIterable, Identifiable, Sendable {
    case miniBoard = 0
    case largeCard = 1

    public var id: Int { rawValue }

    public var title: String {
        switch self {
        case .miniBoard: return "迷你棋盘 + 发光定位"
        case .largeCard: return "超大坐标 + 方向卡片"
        }
    }
}

public struct VisionSnapshot: Sendable {
    public let locked: Bool
    public let boardChanged: Bool
    public let confidence: Float
    public let cells: [Stone]
    public let blackCount: Int
    public let whiteCount: Int
    public let sideToMove: Stone
    public let lastMove: BoardPoint?
    public let winner: Int32 // 0=ongoing, 1=black, 2=white, 3=draw
    public let orderedXY: [Int32] // [x0,y0, x1,y1, ...] for Rapfi
    public let bgRGB: (UInt8, UInt8, UInt8)

    public static let empty = VisionSnapshot(
        locked: false,
        boardChanged: false,
        confidence: 0,
        cells: Array(repeating: .empty, count: 225),
        blackCount: 0,
        whiteCount: 0,
        sideToMove: .black,
        lastMove: nil,
        winner: 0,
        orderedXY: [],
        bgRGB: (222, 184, 126)
    )
}

public struct AIRecommendation: Equatable, Sendable {
    public let bestMove: BoardPoint
    public let sideToMove: Stone
    public let winrate: Float       // [0, 1] for sideToMove
    public let evalCP: Int32
    public let matePlies: Int32     // >0 forced win in N, <0 forced loss in N, 0 normal
    public let depth: UInt32
    public let selDepth: UInt32
    public let nodes: UInt64
    public let pv: [BoardPoint]
    public let engineName: String
    public let elapsedMs: Int

    public var evalBadge: String {
        if matePlies > 0 {
            return "必胜 M\(matePlies)"
        } else if matePlies < 0 {
            return "被杀 -M\(-matePlies)"
        }
        return String(format: "胜率 %.1f%%", min(max(winrate * 100.0, 0.1), 99.9))
    }

    public var detailSummary: String {
        let kNodes = nodes >= 1000 ? String(format: "%.1fk", Double(nodes) / 1000.0) : "\(nodes)"
        return "\(engineName) · D\(depth)/\(selDepth) · \(kNodes)节点 · \(elapsedMs)ms"
    }
}
