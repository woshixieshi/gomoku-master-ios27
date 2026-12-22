# 天元五子棋 AI — iOS 27 原生实时识屏大师（SideStore / LiveContainer 专版）

> **核心特性**：iOS 27 原生进程内 `ScreenCaptureKit` 零存储识屏 + **画中画（PiP）悬浮发光推荐** + **GitHub 顶尖开源五子棋 AI 引擎 Rapfi 250615 (Mix9sVQ NNUE · ARM64 NEON)** 手机本地离线全速推演！

---

## 常见问题（先看这里！）

### 1. 开启「实时识屏」会一直录屏占用手机空间吗？
**完全不会！手机存储空间占用 = 0 MB！**
- 本应用使用的是 **iOS 27 原生 `ScreenCaptureKit`（`SCStream` 内存帧流）**，而不是系统「屏幕录制保存视频」。
- 系统每 0.22 秒把一帧缩小的画面放进 **内存（RAM）**，Rust 视觉引擎用 5 毫秒识别完棋盘坐标后**立刻释放内存**，全程**绝不编码成 MP4、绝不写入硬盘、连相册权限都没有申请**。
- 哪怕你连续下 3 个小时五子棋，手机相册和磁盘空间增加量依然是 **0 字节**。

### 2. 为什么 iOS 27 配合 SideStore 特别香？
- **老版本 iOS (iOS 15–26)** 必须额外挂一个 `Broadcast Upload Extension` 录屏扩展（多占 1 个 SideStore App ID、要配 App Group、还被苹果锁死 50 MB 内存上线，跑不动大型神经网络）。
- **iOS 27 原生开放了进程内 `ScreenCaptureKit`**：整个 App 只有 **1 个单一目标（只占 SideStore 1 个 App ID 名额，无扩展冲突）**，没有 50 MB 内存限制，直接在主进程本地运行完整的 **Rapfi Mix9sVQ 神经网络**！
- **关于 LiveContainer**：由于系统级 `SCStream` + 画中画后台保活需要独立的 Bundle ID 签名，建议直接通过 **SideStore 安装这一个主 App（只占 1 个名额）**，或者先试装进 LiveContainer；最稳妥体验是直接 SideStore 签名安装。

---

## 没 Mac 电脑？3 分钟用 GitHub 免费云端一键打包 `.ipa`！

本仓库自带全自动苹果云端编译流水线（`.github/workflows/build-ios-ipa.yml`），使用 GitHub 免费提供的 `xcode-27` (Apple Silicon + iOS 27 SDK) 机器，自动编译 Rust 视觉内核 + Rapfi ARM64 NEON 引擎 + 下载 Mix9sVQ 权重并打包成未签名 `.ipa`：

1. 在 GitHub 上新建一个 **公开（Public）** 仓库（公开仓库使用 GitHub Actions 完全免费）。
2. 把本目录所有文件上传 / 推送到该仓库的 `main` 分支。
3. 打开仓库顶部 **Actions** 标签页 → 左侧点 **Build iOS 27 Unsigned IPA (SideStore)** → 点击右上角 **Run workflow**。
4. 等待约 4~6 分钟绿勾完成后，点进该次运行记录，在底部 **Artifacts** 下载 **`GomokuMaster-iOS27-SideStore-IPA`**，解压即可得到 `GomokuMaster-iOS27-SideStore.ipa`！
5. 把 `.ipa` 传到你的 iPhone（AirDrop / 微信文件传输助手 / iCloud），用 **SideStore** 导入安装即可！

> 如果你有配备 Xcode 27 的 Mac，也可以直接在本目录终端执行一行命令本地出包：
> ```bash
> chmod +x scripts/build-ios-ipa.sh && ./scripts/build-ios-ipa.sh
> ```

---

## 手机端三步上手

1. 打开 **天元五子棋 AI**，可先在自带棋盘上随便点几子测试 Rapfi ARM64 棋力。
2. 点击 **「① 开启画中画浮窗」**，将悬浮小窗拖到屏幕上方角落（支持 **迷你棋盘发光定位** 与 **超大坐标方向卡片** 两种模式）。
3. 点击 **「② 开启实时识屏」**，在 iOS 27 系统弹窗点「开始共享屏幕」，然后直接切回微信五子棋小程序 / QQ / 任意五子棋 App：
   - Rust 竖屏视觉引擎自动锁定 15×15 棋盘（自动忽略顶部灵动岛和角落画中画小窗）。
   - 每当对手落子，手机轻震一下，画中画小窗立刻亮起发光靶心并显示例如 **`推荐 H8 · 相对上步: 右2 上1 · 胜率 78.4%`**！

---

## 项目架构

```text
gomoku-ios/
├── .github/workflows/build-ios-ipa.yml  # GitHub Actions 免费云端 Xcode 27 自动打 IPA
├── project.yml                          # XcodeGen 工程描述（单目标，零扩展）
├── scripts/build-ios-ipa.sh             # macOS 本地一键打包脚本
├── rust-core/                           # Rust 纯视觉竖屏锁盘 + BGRA 零拷贝 + 备用 VCF/PVS 引擎
│   ├── include/gomoku_core.h            # 纯 C ABI 头文件
│   ├── include/module.modulemap         # Swift Clang 模块映射
│   └── src/
│       ├── board.rs                     # 15x15 棋盘状态、规则判定与落子历史同步
│       ├── vision.rs                    # 竖屏 iPhone 棋盘自动锁定 + 自适应多环黑白子识别
│       ├── builtin_ai.rs                # 零依赖纯 Rust 备用 VCF+PVS 引擎
│       └── lib.rs                       # C-ABI 导出 + 抗闪烁防抖 + 竖屏模拟单元测试
├── rapfi-bridge/                        # Rapfi 250615 进程内 C++ 静态库桥接（无 fork/exec）
│   ├── CMakeLists.txt                   # iOS ARM64 NEON+DotProd / Linux AVX2 编译配置
│   ├── rapfi_ios_bridge.h               # 纯 C 接口供 Swift 直接调用
│   └── rapfi_ios_bridge.cpp             # 直连 Rapfi Search::Threads（Mix9sVQ NNUE）
└── ios-app/                             # iOS 27 原生 SwiftUI 客户端
    ├── Info.plist                       # UIBackgroundModes: screen-capture + audio（无相册写入权限）
    └── Sources/
        ├── ScreenCaptureManager.swift   # iOS 27 SCContentSharingPicker + SCStream 零存储识屏
        ├── PiPOverlayManager.swift      # AVPictureInPictureController 高清画中画悬浮窗
        ├── EngineBridge.swift           # Swift <-> Rust Vision & Rapfi NNUE 桥接层
        ├── MasterViewModel.swift        # 异步算步调度、防重入取消、震动反馈、离线试玩
        ├── BoardCanvasView.swift        # 3D 桧木高帧率 SwiftUI Canvas 棋盘
        └── ContentView.swift            # 黑金翡翠双步骤引导主界面
```
