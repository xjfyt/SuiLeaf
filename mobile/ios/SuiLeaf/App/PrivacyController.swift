import SwiftUI
import UIKit

/// Attach to the host UIWindow. A separate scene window can cover sheets and file pickers,
/// including while the shared core finishes a write in the background.
struct PrivacyInstaller: UIViewRepresentable {
    let controller: PrivacyController
    let model: SuiModel

    func makeUIView(context: Context) -> Probe {
        let view = Probe()
        view.isUserInteractionEnabled = false
        view.controller = controller
        view.model = model
        return view
    }

    func updateUIView(_ uiView: Probe, context: Context) {}

    final class Probe: UIView {
        weak var controller: PrivacyController?
        weak var model: SuiModel?
        override func didMoveToWindow() {
            super.didMoveToWindow()
            if let window, let model { controller?.attach(to: window, model: model) }
        }
    }
}

@MainActor
final class PrivacyController: NSObject, ObservableObject {
    weak private var host: UIWindow?
    weak private var model: SuiModel?
    private var curtain: UIWindow?
    private var showingFailure = false
    private var active = false
    private var requestingLock = false
    private var idleTimer: Timer?
    private var unlockTime = Date()
    private let sensor = TouchSensor(target: nil, action: nil)
    var idleMinutes = 5 { didSet { armTimer() } }

    func attach(to window: UIWindow, model: SuiModel) {
        guard host !== window else { return }
        if let host { host.removeGestureRecognizer(sensor) }
        curtain?.isHidden = true
        curtain = nil
        self.host = window
        self.model = model
        sensor.controller = self
        sensor.cancelsTouchesInView = false
        sensor.delaysTouchesBegan = false
        sensor.delaysTouchesEnded = false
        window.addGestureRecognizer(sensor)
        let center = NotificationCenter.default
        center.removeObserver(self)
        for name in [UITextView.textDidChangeNotification, UITextField.textDidChangeNotification] {
            center.addObserver(self, selector: #selector(interaction), name: name, object: nil)
        }
        center.addObserver(self, selector: #selector(conceal),
                           name: UIApplication.willResignActiveNotification, object: nil)
        update()
    }

    @objc private func conceal() {
        active = false
        update()
    }

    func phase(_ phase: ScenePhase, model: SuiModel) {
        self.model = model
        active = phase == .active
        if active {
            interaction()
            Task { await model.resumeIfNeeded() }
        }
        if phase == .background { secure() }
        update()
    }

    func secure() {
        guard let model, !requestingLock else { return }
        requestingLock = true
        update()
        let app = UIApplication.shared
        var token = UIBackgroundTaskIdentifier.invalid
        token = app.beginBackgroundTask(withName: "Save and lock") {
            if token != .invalid {
                app.endBackgroundTask(token)
                token = .invalid
            }
        }
        Task { @MainActor in
            await model.lock(privateOnFailure: true)
            if active { await model.resumeIfNeeded() }
            if token != .invalid { app.endBackgroundTask(token) }
            requestingLock = false
            update()
        }
    }

    func update() {
        guard let model, let scene = host?.windowScene else { return }
        let covered = !active || requestingLock || model.locking || model.sealedFailure
        if covered {
            idleTimer?.invalidate()
            idleTimer = nil
            let failure = active && model.sealedFailure
            if curtain == nil || showingFailure != failure {
                showingFailure = failure
                let view = UIHostingController(rootView: PrivacyCurtain(model: model, failure: failure))
                let overlay = UIWindow(windowScene: scene)
                overlay.windowLevel = .alert + 2
                overlay.backgroundColor = UIColor(Color.paper)
                overlay.rootViewController = view
                overlay.accessibilityViewIsModal = true
                curtain?.isHidden = true
                curtain = overlay
                if failure { overlay.makeKeyAndVisible() }
                else { overlay.isHidden = false }
            }
        } else {
            let returnFocus = curtain?.isKeyWindow == true
            curtain?.isHidden = true
            curtain = nil
            if returnFocus { host?.makeKey() }
            armTimer()
        }
    }

    @objc fileprivate func interaction() {
        unlockTime = .now
        if idleTimer == nil { armTimer() }
    }

    private func armTimer() {
        idleTimer?.invalidate()
        idleTimer = nil
        guard active, model?.unlocked == true, model?.autoOpen == false,
              model?.hasPassword == true, curtain == nil else { return }
        let remaining = TimeInterval(60 * idleMinutes) - Date().timeIntervalSince(unlockTime)
        let timer = Timer(timeInterval: max(0.1, remaining), target: self,
                          selector: #selector(expired), userInfo: nil, repeats: false)
        timer.tolerance = 0.5
        idleTimer = timer
        RunLoop.main.add(timer, forMode: .common)
    }

    @objc private func expired() {
        guard model?.autoOpen == false, model?.hasPassword == true else { return }
        if Date().timeIntervalSince(unlockTime) >= TimeInterval(60 * idleMinutes) { secure() }
        else { armTimer() }
    }
}

private final class TouchSensor: UIGestureRecognizer {
    weak var controller: PrivacyController?

    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent) {
        controller?.interaction()
        state = .failed
    }

    override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent) {
        controller?.interaction()
        state = .failed
    }
}

private struct PrivacyCurtain: View {
    @ObservedObject var model: SuiModel
    let failure: Bool
    @State private var key = ""
    @State private var error: String?
    @State private var busy = false

    var body: some View {
        ZStack {
            Color.paper.ignoresSafeArea()
            ScrollView {
                VStack(spacing: 18) {
                    MistyPeaks().frame(height: 98)
                    Image(systemName: "lock.fill").font(.title3).foregroundStyle(Color.pine)
                    if failure {
                        let local = model.autoOpen && !model.hasPassword
                        Text(local ? "当前页面还有未保存内容，请继续处理后再关闭。" :
                            "当前页面还有未保存内容，或资料库暂时无法关闭。请保持应用运行，输入主密码继续。")
                            .font(.callout).foregroundStyle(.secondary)
                        if !local { SecureField("主密码", text: $key).credentialField() }
                        if let error { Text(error).font(.footnote).foregroundStyle(.red) }
                        Button("继续") {
                            busy = true
                            Task {
                                defer { busy = false; key = "" }
                                do { try await model.returnToUnsavedDraft(password: key) }
                                catch { self.error = "验证失败，请重试。" }
                            }
                        }.disabled((!local && key.isEmpty) || busy).leafGlassAction(prominent: true).controlSize(.large)
                    }
                }.frame(maxWidth: 390).padding(24)
            }
            .defaultScrollAnchor(.center)
            .scrollBounceBehavior(.basedOnSize)
        }.leafAppearance(model.appearance)
    }
}
