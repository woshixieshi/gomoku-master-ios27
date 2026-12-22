import SwiftUI

@available(iOS 27.0, *)
public struct ContentView: View {
    @StateObject private var vm = MasterViewModel()
    @State private var showHelpSheet = false

    private let bgObsidian = Color(red: 0.05, green: 0.06, blue: 0.09)
    private let cardSurface = Color(red: 0.10, green: 0.12, blue: 0.17)
    private let accentGold = Color(red: 0.95, green: 0.78, blue: 0.35)
    private let accentJade = Color(red: 0.15, green: 0.88, blue: 0.58)

    public init() {}

    public var body: some View {
        NavigationStack {
            ScrollView {
                VStack(spacing: 14) {
                    heroStatusBanner
                    twoStepLaunchCard
                    pipPreviewAndStyleCard
                    recommendationCard
                    boardSectionCard
                    engineControlsCard
                }
                .padding(.horizontal, 14)
                .padding(.vertical, 10)
            }
            .background(bgObsidian.ignoresSafeArea())
            .navigationTitle("天元五子棋 AI")
            .navigationBarTitleDisplayMode(.inline)
            .toolbarColorScheme(.dark, for: .navigationBar)
            .toolbarBackground(bgObsidian, for: .navigationBar)
            .toolbarBackground(.visible, for: .navigationBar)
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) {
                    Button {
                        showHelpSheet = true
                    } label: {
                        Image(systemName: "questionmark.circle.fill")
                            .foregroundStyle(accentGold)
                    }
                }
            }
            .sheet(isPresented: $showHelpSheet) {
                QuickGuideSheet()
            }
        }
        .preferredColorScheme(.dark)
    }

    // MARK: - 1. Top Engine & Zero-Storage Privacy Pill
    private var heroStatusBanner: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 8) {
                Circle()
                    .fill(vm.isEngineReady ? accentJade : accentGold)
                    .frame(width: 9, height: 9)
                Text(vm.engineStatusText)
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(.white.opacity(0.92))
                    .lineLimit(1)
                Spacer()
                Text("iOS 27 · v1.3")
                    .font(.caption2.weight(.bold))
                    .padding(.horizontal, 8)
                    .padding(.vertical, 3)
                    .background(accentGold.opacity(0.18), in: Capsule())
                    .foregroundStyle(accentGold)
            }

            HStack(spacing: 6) {
                Image(systemName: "memorychip")
                    .font(.caption2)
                    .foregroundStyle(accentJade)
                Text("纯内存帧流识别 · 绝不录像存相册 · 0 MB 手机空间占用")
                    .font(.caption2)
                    .foregroundStyle(.white.opacity(0.70))
            }

            HStack(spacing: 6) {
                Image(systemName: vm.pipManager.runtimeBgModesSummary.contains("⚠️") ? "exclamationmark.triangle.fill" : "checkmark.shield.fill")
                    .font(.caption2)
                    .foregroundStyle(vm.pipManager.runtimeBgModesSummary.contains("⚠️") ? .orange : accentJade)
                Text(vm.pipManager.runtimeBgModesSummary)
                    .font(.caption2)
                    .foregroundStyle(vm.pipManager.runtimeBgModesSummary.contains("⚠️") ? .orange : .white.opacity(0.76))
                    .lineLimit(2)
            }
        }
        .padding(12)
        .background(cardSurface, in: RoundedRectangle(cornerRadius: 14))
        .overlay(
            RoundedRectangle(cornerRadius: 14)
                .stroke(.white.opacity(0.08), lineWidth: 1)
        )
    }

    // MARK: - 2. Beginner-Friendly 2-Step Launch Buttons
    private var twoStepLaunchCard: some View {
        VStack(spacing: 10) {
            HStack(spacing: 10) {
                // Step 1: Picture-in-Picture Floating Window
                Button {
                    vm.togglePiP()
                } label: {
                    VStack(spacing: 5) {
                        Image(systemName: vm.pipManager.isPiPActive ? "pip.exit" : "pip.enter")
                            .font(.title3.weight(.bold))
                        Text(vm.pipManager.isPiPActive ? "关闭画中画" : "① 开启画中画浮窗")
                            .font(.subheadline.weight(.bold))
                        Text("切微信后悬浮看推荐")
                            .font(.caption2)
                            .opacity(0.82)
                    }
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 13)
                    .background(
                        vm.pipManager.isPiPActive
                            ? AnyShapeStyle(Color.orange.gradient)
                            : AnyShapeStyle(LinearGradient(colors: [Color(red: 0.16, green: 0.42, blue: 0.85), Color(red: 0.11, green: 0.28, blue: 0.65)], startPoint: .topLeading, endPoint: .bottomTrailing)),
                        in: RoundedRectangle(cornerRadius: 14)
                    )
                    .foregroundStyle(.white)
                }

                // Step 2: iOS 27 Native ScreenCaptureKit
                Button {
                    vm.toggleScreenCapture()
                } label: {
                    VStack(spacing: 5) {
                        Image(systemName: vm.isCapturing ? "stop.circle.fill" : "viewfinder.circle.fill")
                            .font(.title3.weight(.bold))
                        Text(vm.isCapturing ? "停止实时识屏" : "② 开启实时识屏")
                            .font(.subheadline.weight(.bold))
                        Text(vm.isCapturing ? "点击立即释放" : "iOS 27 零扩展直连")
                            .font(.caption2)
                            .opacity(0.82)
                    }
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 13)
                    .background(
                        vm.isCapturing
                            ? AnyShapeStyle(Color.red.gradient)
                            : AnyShapeStyle(LinearGradient(colors: [Color(red: 0.08, green: 0.72, blue: 0.46), Color(red: 0.05, green: 0.52, blue: 0.36)], startPoint: .topLeading, endPoint: .bottomTrailing)),
                        in: RoundedRectangle(cornerRadius: 14)
                    )
                    .foregroundStyle(.white)
                }
            }

            HStack(spacing: 6) {
                Image(systemName: vm.boardLocked ? "lock.fill" : "dot.radiowaves.left.and.right")
                    .font(.caption)
                    .foregroundStyle(vm.boardLocked ? accentJade : accentGold)
                Text(vm.captureStatusText)
                    .font(.caption)
                    .foregroundStyle(.white.opacity(0.84))
                    .lineLimit(2)
                Spacer()
                if vm.isCapturing {
                    Button("重新锁盘") {
                        vm.resetBoardLock()
                    }
                    .font(.caption.weight(.semibold))
                    .padding(.horizontal, 10)
                    .padding(.vertical, 5)
                    .background(.white.opacity(0.12), in: Capsule())
                    .foregroundStyle(.white)
                }
            }
        }
        .padding(12)
        .background(cardSurface, in: RoundedRectangle(cornerRadius: 16))
        .overlay(
            RoundedRectangle(cornerRadius: 16)
                .stroke(.white.opacity(0.08), lineWidth: 1)
        )
    }

    // MARK: - 3. Best Move Readout Card
    private var recommendationCard: some View {
        HStack(spacing: 12) {
            VStack(alignment: .leading, spacing: 4) {
                Text(vm.isThinking ? "Rapfi 正在深度推演…" : "当前推荐最佳落子")
                    .font(.caption)
                    .foregroundStyle(.white.opacity(0.65))

                if let rec = vm.recommendation {
                    HStack(alignment: .firstTextBaseline, spacing: 8) {
                        Text(rec.bestMove.algebraic)
                            .font(.system(size: 32, weight: .black, design: .monospaced))
                            .foregroundStyle(accentJade)
                        Text(rec.bestMove.relativeHint(from: vm.lastMove))
                            .font(.subheadline.weight(.bold))
                            .foregroundStyle(accentGold)
                    }
                    Text(rec.detailSummary)
                        .font(.caption2)
                        .foregroundStyle(.white.opacity(0.60))
                } else {
                    Text(vm.isCapturing ? "切到五子棋对局，棋盘自动锁定" : "点击下方棋盘落子，可立即离线试玩测试 AI")
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(.white.opacity(0.85))
                }
            }

            Spacer()

            if let rec = vm.recommendation {
                VStack(alignment: .trailing, spacing: 4) {
                    Text(rec.evalBadge)
                        .font(.headline.monospacedDigit().weight(.heavy))
                        .padding(.horizontal, 10)
                        .padding(.vertical, 6)
                        .background(
                            (rec.matePlies > 0 ? accentJade : Color.blue).opacity(0.24),
                            in: RoundedRectangle(cornerRadius: 10)
                        )
                        .foregroundStyle(rec.matePlies > 0 ? accentJade : .white)
                    Text("轮到 \(rec.sideToMove.displayName)")
                        .font(.caption2)
                        .foregroundStyle(.white.opacity(0.65))
                }
            }
        }
        .padding(13)
        .background(cardSurface, in: RoundedRectangle(cornerRadius: 14))
        .overlay(
            RoundedRectangle(cornerRadius: 14)
                .stroke(vm.recommendation != nil ? accentJade.opacity(0.35) : .white.opacity(0.08), lineWidth: 1)
        )
    }

    // MARK: - 4. Interactive / Live Mirror 15x15 Board
    private var boardSectionCard: some View {
        VStack(spacing: 10) {
            HStack {
                Text(vm.isCapturing ? "实时镜像棋盘" : "离线试玩 / AI 棋力测试盘")
                    .font(.caption.weight(.bold))
                    .foregroundStyle(.white.opacity(0.75))
                Spacer()
                if !vm.isCapturing {
                    Button("悔棋") { vm.undoSandboxMove() }
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(accentGold)
                    Button("清空") { vm.clearSandboxBoard() }
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(.red.opacity(0.9))
                        .padding(.leading, 8)
                }
            }

            BoardCanvasView(
                cells: vm.cells,
                lastMove: vm.lastMove,
                recommendation: vm.recommendation,
                interactive: !vm.isCapturing
            ) { pt in
                vm.handleSandboxTap(at: pt)
            }
        }
        .padding(12)
        .background(cardSurface, in: RoundedRectangle(cornerRadius: 16))
        .overlay(
            RoundedRectangle(cornerRadius: 16)
                .stroke(.white.opacity(0.08), lineWidth: 1)
        )
    }

    // MARK: - 5. Live PiP Surface Host & Style Selector
    private var pipPreviewAndStyleCard: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Text("画中画浮窗实时预览")
                    .font(.caption.weight(.bold))
                    .foregroundStyle(.white.opacity(0.75))
                Spacer()
                Text(vm.pipManager.isPiPActive ? "已悬浮" : (vm.pipManager.isPiPPossible ? "就绪可弹" : "准备中"))
                    .font(.caption2.weight(.bold))
                    .foregroundStyle(vm.pipManager.isPiPActive || vm.pipManager.isPiPPossible ? accentJade : accentGold)
            }

            Picker("画中画样式", selection: $vm.pipStyle) {
                ForEach(PiPStyle.allCases) { style in
                    Text(style.title).tag(style)
                }
            }
            .pickerStyle(.segmented)

            // Embedded live AVSampleBufferDisplayLayer host (kept visible on-screen with stable identity)
            PiPHostPreviewView(pipManager: vm.pipManager)
                .id("stable-pip-host-view")
                .frame(height: vm.pipStyle == .miniBoard ? 136 : 104)
                .clipShape(RoundedRectangle(cornerRadius: 12))
                .overlay(
                    RoundedRectangle(cornerRadius: 12)
                        .stroke(.white.opacity(0.12), lineWidth: 1)
                )

            Text(vm.pipManager.pipStatusMessage)
                .font(.caption2)
                .foregroundStyle(.white.opacity(0.68))
                .lineLimit(2)
        }
        .padding(12)
        .background(cardSurface, in: RoundedRectangle(cornerRadius: 14))
    }

    // MARK: - 6. Engine Settings Card
    private var engineControlsCard: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("对局与引擎参数")
                .font(.caption.weight(.bold))
                .foregroundStyle(.white.opacity(0.75))

            VStack(alignment: .leading, spacing: 6) {
                Text("辅助执棋方").font(.caption2).foregroundStyle(.white.opacity(0.6))
                Picker("辅助执棋方", selection: $vm.assistSide) {
                    ForEach(AssistSide.allCases) { side in
                        Text(side.title).tag(side)
                    }
                }
                .pickerStyle(.segmented)
            }

            VStack(alignment: .leading, spacing: 6) {
                Text("五子棋规则").font(.caption2).foregroundStyle(.white.opacity(0.6))
                Picker("规则", selection: $vm.rule) {
                    ForEach(RuleSet.allCases) { r in
                        Text(r.shortTitle).tag(r)
                    }
                }
                .pickerStyle(.segmented)
            }

            VStack(alignment: .leading, spacing: 6) {
                Text("每步推演时间").font(.caption2).foregroundStyle(.white.opacity(0.6))
                Picker("思考时间", selection: $vm.thinkTimeMs) {
                    Text("0.4s 极速").tag(Int32(400))
                    Text("1.0s 强力").tag(Int32(1000))
                    Text("2.0s 大师").tag(Int32(2000))
                }
                .pickerStyle(.segmented)
            }

            Toggle(isOn: $vm.hapticEnabled) {
                Text("算出新最佳落子时轻震提示")
                    .font(.subheadline)
            }
            .tint(accentJade)
        }
        .padding(12)
        .background(cardSurface, in: RoundedRectangle(cornerRadius: 14))
    }
}

private struct QuickGuideSheet: View {
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            List {
                Section("会不会一直录屏占手机空间？") {
                    Label(
                        "完全不会！占用空间为 0 MB。",
                        systemImage: "checkmark.shield.fill"
                    )
                    .foregroundStyle(.green)
                    Text("本应用调用 iOS 27 原生 ScreenCaptureKit 内存帧流（SCStream），每一帧画面直接在内存中由 Rust 视觉引擎识别棋子坐标后立刻释放，绝不编码 MP4，也不申请相册写入权限。")
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                }

                Section("三步上手（适合微信/QQ/任意五子棋）") {
                    Text("1. 点「① 开启画中画浮窗」，把小窗口拖到屏幕顶部不影响下棋的角落。")
                    Text("2. 点「② 开启实时识屏」，在苹果系统弹窗里点「开始共享屏幕」。")
                    Text("3. 切回你的五子棋游戏正常对局！每次落子后约 0.5~1 秒，画中画浮窗会自动高亮闪烁最佳落点，并提示「相对上步：右2 上1」。")
                }

                Section("为什么 iOS 27 比旧版更稳？") {
                    Text("iOS 27 原生支持进程内 ScreenCaptureKit，无需旧版 ReplayKit 录屏扩展，彻底摆脱了旧版 50 MB 内存上限和 SideStore 多扩展签名限制，可以在手机本地全速运行 GitHub 顶尖开源引擎 Rapfi Mix9sVQ (ARM64 NEON)！")
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                }
            }
            .navigationTitle("使用说明")
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("知道了") { dismiss() }
                }
            }
        }
        .preferredColorScheme(.dark)
    }
}
