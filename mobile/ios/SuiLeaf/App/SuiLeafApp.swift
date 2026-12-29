import SwiftUI

@main
struct SuiLeafApp: App {
    @StateObject private var model = SuiModel()
    private static var hostingTests: Bool {
#if DEBUG
        let environment = ProcessInfo.processInfo.environment
        return environment["XCTestConfigurationFilePath"] != nil || environment["XCTestBundlePath"] != nil
            || NSClassFromString("XCTestCase") != nil
#else
        return false
#endif
    }

    var body: some Scene {
        WindowGroup {
            // Unit-test hosts use a temporary directory and exclusively own the process FFI.
            if !Self.hostingTests {
                RootView(model: model)
                    .environmentObject(model)
                    .environment(\.locale, Locale(identifier: "zh_Hans_CN"))
                    .leafAppearance(model.appearance)
            } else {
                Color.paper
            }
        }
    }
}

private struct RootView: View {
    @ObservedObject var model: SuiModel
    @StateObject private var privacy = PrivacyController()
    @Environment(\.scenePhase) private var phase
    @Environment(\.accessibilityReduceMotion) private var still
    @AppStorage("idleMinutes") private var idleMinutes = 5

    var body: some View {
        Group {
            if !model.ready {
                if model.startFailed { Button("重试打开本机资料库") { Task { await model.start() } } }
                else { ProgressView() }
            } else if !model.unlocked {
                Welcome()
            } else {
                WritingDesk().id(model.sessionEpoch)
                    .transition(still ? .identity : .opacity)
            }
        }
        .animation(still || !model.unlocked ? nil : .easeOut(duration: 0.18), value: model.unlocked)
        .background(SyncCoordinator(model: model))
        .background(PrivacyInstaller(controller: privacy, model: model))
        .onChange(of: phase, initial: true) { _, new in
            privacy.phase(new, model: model)
        }
        .onChange(of: idleMinutes, initial: true) { _, minutes in
            privacy.idleMinutes = min(30, max(1, minutes))
        }
        .onChange(of: model.unlocked) { _, _ in privacy.update() }
        .onChange(of: model.autoOpen) { _, _ in privacy.update() }
        .onChange(of: model.sealedFailure) { _, _ in privacy.update() }
        .onChange(of: model.locking) { _, _ in privacy.update() }
        .onReceive(NotificationCenter.default.publisher(for: UIApplication.protectedDataWillBecomeUnavailableNotification)) { _ in
            privacy.secure()
        }
        .task { await model.start() }
        .alert("操作未完成", isPresented: Binding(get: { model.message != nil && !model.sealedFailure },
            set: { if !$0 { model.message = nil } })) {
            Button("知道了", role: .cancel) {}
        } message: { Text(model.message ?? "") }
    }
}

struct WritingDesk: View {
    @EnvironmentObject private var model: SuiModel

    var body: some View {
        NoteEditor(note: model.presented?.note ?? [:], parentRevision: model.presented?.parentRevision)
            .id(model.presented?.id)
            .disabled(model.switching)
            .sheet(isPresented: $model.showLibrary) {
                NotebookView()
                    .task { await model.refresh() }
                    .presentationDragIndicator(.visible)
                    .leafAppearance(model.appearance)
            }
            .sheet(isPresented: $model.showSearch) {
                QuickSearch()
                    .task { await model.refresh() }
                    .presentationDragIndicator(.visible)
                    .leafAppearance(model.appearance)
            }
            .sheet(isPresented: Binding(get: { !model.showLibrary && !model.showSearch && model.recoveryCode != nil },
                                        set: { if !$0 { model.recoveryCode = nil } })) {
                RecoveryCard(code: model.recoveryCode ?? "")
                    .interactiveDismissDisabled()
                    .leafAppearance(model.appearance)
            }
    }
}
