import SwiftUI

/// High-FPS 3D Hinoki Wood Gomoku Board built with native SwiftUI Canvas.
public struct BoardCanvasView: View {
    public let cells: [Stone]
    public let lastMove: BoardPoint?
    public let recommendation: AIRecommendation?
    public let interactive: Bool
    public let onTapPoint: (BoardPoint) -> Void

    public init(
        cells: [Stone],
        lastMove: BoardPoint?,
        recommendation: AIRecommendation?,
        interactive: Bool,
        onTapPoint: @escaping (BoardPoint) -> Void
    ) {
        self.cells = cells
        self.lastMove = lastMove
        self.recommendation = recommendation
        self.interactive = interactive
        self.onTapPoint = onTapPoint
    }

    public var body: some View {
        GeometryReader { geo in
            let side = min(geo.size.width, geo.size.height)
            let pad = side * 0.068
            let inner = side - pad * 2
            let step = inner / 14.0

            ZStack {
                Canvas { context, size in
                    let rect = CGRect(x: 0, y: 0, width: size.width, height: size.height)
                    let boardPath = RoundedRectangle(cornerRadius: 16).path(in: rect)

                    // Warm Hinoki wood gradient
                    let woodGrad = Gradient(colors: [
                        Color(red: 0.90, green: 0.74, blue: 0.48),
                        Color(red: 0.82, green: 0.64, blue: 0.37)
                    ])
                    context.fill(
                        boardPath,
                        with: .linearGradient(
                            woodGrad,
                            startPoint: .zero,
                            endPoint: CGPoint(x: size.width, y: size.height)
                        )
                    )

                    // Subtle inner bevel border
                    let bevelPath = RoundedRectangle(cornerRadius: 15).path(in: rect.insetBy(dx: 1.5, dy: 1.5))
                    context.stroke(
                        bevelPath,
                        with: .color(Color(red: 0.45, green: 0.29, blue: 0.14).opacity(0.65)),
                        lineWidth: 2
                    )

                    // 15x15 Grid Lines
                    var grid = Path()
                    for i in 0..<15 {
                        let offset = CGFloat(i) * step
                        grid.move(to: CGPoint(x: pad, y: pad + offset))
                        grid.addLine(to: CGPoint(x: pad + inner, y: pad + offset))
                        grid.move(to: CGPoint(x: pad + offset, y: pad))
                        grid.addLine(to: CGPoint(x: pad + offset, y: pad + inner))
                    }
                    context.stroke(
                        grid,
                        with: .color(Color(red: 0.24, green: 0.16, blue: 0.08).opacity(0.82)),
                        lineWidth: 1.05
                    )

                    // 5 Star Points (Hoshi)
                    let stars = [(3, 3), (11, 3), (7, 7), (3, 11), (11, 11)]
                    for (sx, sy) in stars {
                        let cx = pad + CGFloat(sx) * step
                        let cy = pad + CGFloat(sy) * step
                        let dot = Path(ellipseIn: CGRect(x: cx - 3.2, y: cy - 3.2, width: 6.4, height: 6.4))
                        context.fill(dot, with: .color(Color(red: 0.20, green: 0.13, blue: 0.06)))
                    }

                    // Coordinate Labels (A..O / 15..1)
                    let cols = Array("ABCDEFGHIJKLMNO")
                    for i in 0..<15 {
                        let cText = Text(String(cols[i]))
                            .font(.system(size: max(8, step * 0.33), weight: .bold, design: .monospaced))
                            .foregroundColor(Color(red: 0.28, green: 0.18, blue: 0.08).opacity(0.85))
                        context.draw(cText, at: CGPoint(x: pad + CGFloat(i) * step, y: pad * 0.42))

                        let rText = Text("\(15 - i)")
                            .font(.system(size: max(8, step * 0.33), weight: .bold, design: .monospaced))
                            .foregroundColor(Color(red: 0.28, green: 0.18, blue: 0.08).opacity(0.85))
                        context.draw(rText, at: CGPoint(x: pad * 0.42, y: pad + CGFloat(i) * step))
                    }

                    // Volumetric Black / White Stones
                    let r = step * 0.44
                    for idx in 0..<min(cells.count, 225) {
                        let st = cells[idx]
                        guard st != .empty else { continue }
                        let gx = idx % 15
                        let gy = idx / 15
                        let cx = pad + CGFloat(gx) * step
                        let cy = pad + CGFloat(gy) * step
                        let stoneRect = CGRect(x: cx - r, y: cy - r, width: r * 2, height: r * 2)

                        // Soft drop shadow
                        let shadowRect = stoneRect.offsetBy(dx: 1.4, dy: 2.0)
                        context.fill(Path(ellipseIn: shadowRect), with: .color(.black.opacity(0.28)))

                        let stonePath = Path(ellipseIn: stoneRect)
                        if st == .black {
                            let grad = Gradient(colors: [
                                Color(red: 0.30, green: 0.32, blue: 0.36),
                                Color(red: 0.06, green: 0.07, blue: 0.09)
                            ])
                            context.fill(
                                stonePath,
                                with: .radialGradient(
                                    grad,
                                    center: CGPoint(x: cx - r * 0.32, y: cy - r * 0.32),
                                    startRadius: 1,
                                    endRadius: r * 1.45
                                )
                            )
                        } else {
                            let grad = Gradient(colors: [
                                Color.white,
                                Color(red: 0.84, green: 0.85, blue: 0.88)
                            ])
                            context.fill(
                                stonePath,
                                with: .radialGradient(
                                    grad,
                                    center: CGPoint(x: cx - r * 0.30, y: cy - r * 0.30),
                                    startRadius: 1,
                                    endRadius: r * 1.4
                                )
                            )
                            context.stroke(stonePath, with: .color(.black.opacity(0.22)), lineWidth: 0.8)
                        }
                    }

                    // Last Move Ring (Sky Blue)
                    if let lm = lastMove, lm.isValid {
                        let cx = pad + CGFloat(lm.x) * step
                        let cy = pad + CGFloat(lm.y) * step
                        let ring = Path(ellipseIn: CGRect(x: cx - r * 0.48, y: cy - r * 0.48, width: r * 0.96, height: r * 0.96))
                        context.stroke(ring, with: .color(Color(red: 0.25, green: 0.72, blue: 1.0)), lineWidth: 2.4)
                    }

                    // Glowing Best-Move Reticle & Principal Variation Preview
                    if let rec = recommendation, rec.bestMove.isValid {
                        // Show PV 2..4 lightly
                        for (pvIdx, p) in rec.pv.dropFirst().prefix(3).enumerated() {
                            guard p.isValid, cells[p.index] == .empty else { continue }
                            let px = pad + CGFloat(p.x) * step
                            let py = pad + CGFloat(p.y) * step
                            let pr = r * 0.62
                            let pvCircle = Path(ellipseIn: CGRect(x: px - pr, y: py - pr, width: pr * 2, height: pr * 2))
                            context.fill(pvCircle, with: .color(Color(red: 0.96, green: 0.76, blue: 0.26).opacity(0.32)))
                            let numText = Text("\(pvIdx + 2)")
                                .font(.system(size: max(9, pr * 1.15), weight: .bold, design: .monospaced))
                                .foregroundColor(Color(red: 0.16, green: 0.11, blue: 0.04))
                            context.draw(numText, at: CGPoint(x: px, y: py))
                        }

                        // Primary Best Move glowing emerald reticle
                        let bx = pad + CGFloat(rec.bestMove.x) * step
                        let by = pad + CGFloat(rec.bestMove.y) * step
                        let outerHalo = Path(ellipseIn: CGRect(x: bx - r * 1.25, y: by - r * 1.25, width: r * 2.5, height: r * 2.5))
                        context.fill(outerHalo, with: .color(Color(red: 0.10, green: 0.92, blue: 0.56).opacity(0.28)))

                        let core = Path(ellipseIn: CGRect(x: bx - r * 0.88, y: by - r * 0.88, width: r * 1.76, height: r * 1.76))
                        context.fill(core, with: .color(Color(red: 0.07, green: 0.82, blue: 0.48).opacity(0.95)))
                        context.stroke(core, with: .color(.white), lineWidth: 2.0)

                        let star = Text("★")
                            .font(.system(size: max(11, r * 1.1), weight: .black))
                            .foregroundColor(.white)
                        context.draw(star, at: CGPoint(x: bx, y: by))
                    }
                }
                .frame(width: side, height: side)
                .contentShape(Rectangle())
                .gesture(
                    SpatialTapGesture().onEnded { value in
                        guard interactive else { return }
                        let gx = Int(((value.location.x - pad) / step).rounded())
                        let gy = Int(((value.location.y - pad) / step).rounded())
                        let pt = BoardPoint(x: gx, y: gy)
                        if pt.isValid {
                            onTapPoint(pt)
                        }
                    }
                )
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
        .aspectRatio(1, contentMode: .fit)
    }
}
