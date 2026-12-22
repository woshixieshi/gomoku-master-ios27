import SwiftUI
import AVFoundation

@main
struct GomokuMasterApp: App {
    init() {
        let session = AVAudioSession.sharedInstance()
        try? session.setCategory(.playback, mode: .moviePlayback, options: [])
        try? session.setActive(true)
    }

    var body: some Scene {
        WindowGroup {
            if #available(iOS 27.0, *) {
                ContentView()
            } else {
                VStack(spacing: 12) {
                    Image(systemName: "exclamationmark.triangle.fill")
                        .font(.largeTitle)
                        .foregroundStyle(.yellow)
                    Text("此版本需要 iOS 27.0 及以上系统")
                        .font(.headline)
                    Text("本应用采用 iOS 27 原生 ScreenCaptureKit 进程内零存储识屏技术。")
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                        .multilineTextAlignment(.center)
                }
                .padding(24)
            }
        }
    }
}
