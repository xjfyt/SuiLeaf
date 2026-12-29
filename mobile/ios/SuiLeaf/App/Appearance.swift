import SwiftUI

enum LeafMode: String, CaseIterable, Identifiable {
    case system, light, abyss
    var id: String { rawValue }

    var title: String {
        switch self {
        case .system: "跟随系统"
        case .light: "浅色"
        case .abyss: "深海 Abyss"
        }
    }

    var scheme: ColorScheme? {
        switch self {
        case .system: nil
        case .light: .light
        case .abyss: .dark
        }
    }
}

enum LeafAccent: String, CaseIterable, Identifiable {
    case blue, teal, violet, rose
    var id: String { rawValue }

    var color: Color {
        switch self {
        case .blue: .adaptive(0x1677E6, 0x409FFF)
        case .teal: .adaptive(0x007B78, 0x44DCC8)
        case .violet: .adaptive(0x7151CD, 0xB79CFF)
        case .rose: .adaptive(0xCF3B69, 0xFF82A9)
        }
    }

    var title: String {
        switch self {
        case .blue: "晴蓝"
        case .teal: "青绿"
        case .violet: "紫罗兰"
        case .rose: "玫瑰"
        }
    }
}

struct LeafAppearance: Equatable {
    var mode: LeafMode
    var accent: LeafAccent

    init(mode: LeafMode = .system, accent: LeafAccent = .blue) {
        self.mode = mode
        self.accent = accent
    }

    init(_ data: Object) {
        self.init(mode: LeafMode(rawValue: data.string("mode")) ?? .system,
                  accent: LeafAccent(rawValue: data.string("accent")) ?? .blue)
    }

    var request: Object { ["op":"setAppearance", "mode":mode.rawValue, "accent":accent.rawValue] }
}

extension View {
    func leafAppearance(_ style: LeafAppearance) -> some View {
        preferredColorScheme(style.mode.scheme)
            .accentColor(style.accent.color)
            .tint(style.accent.color)
    }
}

struct AppearanceControls: View {
    @EnvironmentObject private var model: SuiModel

    var body: some View {
        Section {
            Picker(selection: Binding(get: { model.appearance.mode }, set: { mode in
                Task { await model.setAppearance(LeafAppearance(mode: mode, accent: model.appearance.accent)) }
            })) {
                ForEach(LeafMode.allCases) { mode in Text(mode.title).tag(mode) }
            } label: { Label("外观", systemImage: "circle.lefthalf.filled") }

            LabeledContent {
                HStack(spacing: 0) {
                    ForEach(LeafAccent.allCases) { accent in
                        let selected = model.appearance.accent == accent
                        Button {
                            Task { await model.setAppearance(LeafAppearance(mode: model.appearance.mode, accent: accent)) }
                        } label: {
                            Circle().fill(accent.color).frame(width: 26, height: 26)
                                .overlay {
                                    if selected {
                                        Image(systemName: "checkmark").font(.system(size: 13, weight: .bold))
                                            .foregroundStyle(.white)
                                    }
                                }
                                .frame(width: 44, height: 44)
                                .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel(accent.title)
                        .accessibilityAddTraits(selected ? .isSelected : [])
                    }
                }
            } label: { Label("强调色", systemImage: "paintpalette") }
        }
        .listRowBackground(Color.surface)
        .disabled(model.savingAppearance)
    }
}
