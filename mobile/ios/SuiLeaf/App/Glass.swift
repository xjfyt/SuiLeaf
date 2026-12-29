import SwiftUI

extension Color {
    static func adaptive(_ day: UInt32, _ night: UInt32) -> Color {
        Color(uiColor: UIColor { traits in
            let value = traits.userInterfaceStyle == .dark ? night : day
            return UIColor(red: CGFloat((value >> 16) & 255) / 255,
                           green: CGFloat((value >> 8) & 255) / 255,
                           blue: CGFloat(value & 255) / 255, alpha: 1)
        })
    }

    static let paper = adaptive(0xF3F8FF, 0x051336)
    static let surface = adaptive(0xFFFFFF, 0x000C18)
    static let pine = Color.accentColor
    static let ink = adaptive(0x172B44, 0xCED5DF)
}

enum LeafMotion {
    static let selection = Animation.spring(duration: 0.30, bounce: 0.14)
}

/// A single press target inside a glass group. Keep its original hit area and
/// let the button own cancellation when a finger turns a tap into a scroll.
struct LeafPressStyle: ButtonStyle {
    @Environment(\.accessibilityReduceMotion) private var still
    @Environment(\.isEnabled) private var enabled
    let row: Bool

    init(row: Bool = false) { self.row = row }

    func makeBody(configuration: Configuration) -> some View {
        let down = enabled && configuration.isPressed
        let scale: CGFloat = row ? 0.985 : 0.91
        let motion = down ? Animation.easeOut(duration: 0.08) : LeafMotion.selection
        return configuration.label
            .background {
                RoundedRectangle(cornerRadius: row ? 12 : 24, style: .continuous)
                    .fill(Color.pine.opacity(down ? 0.13 : 0))
                    .allowsHitTesting(false)
            }
            .scaleEffect(down && !still ? scale : 1)
            .opacity(enabled ? 1 : 0.45)
            .animation(still ? nil : motion, value: down)
            .contentShape(Rectangle())
    }
}

/// Keep glass on controls above content. The reading surface stays opaque.
struct LeafGlassGroup<Content: View>: View {
    @Environment(\.accessibilityReduceTransparency) private var opaque
    let spacing: CGFloat
    let content: Content

    init(spacing: CGFloat = 12, @ViewBuilder content: () -> Content) {
        self.spacing = spacing
        self.content = content()
    }

    @ViewBuilder var body: some View {
#if compiler(>=6.2)
        if #available(iOS 26.0, *), !opaque {
            GlassEffectContainer(spacing: spacing) { content }
        } else {
            content
        }
#else
        content
#endif
    }
}

private struct LeafAction: ViewModifier {
    @Environment(\.accessibilityReduceTransparency) private var opaque
    let prominent: Bool

    @ViewBuilder func body(content: Content) -> some View {
#if compiler(>=6.2)
        if #available(iOS 26.0, *), !opaque {
            if prominent { content.buttonStyle(.glassProminent) }
            else { content.buttonStyle(.glass) }
        } else {
            fallback(content)
        }
#else
        fallback(content)
#endif
    }

    @ViewBuilder private func fallback(_ content: Content) -> some View {
        if prominent { content.buttonStyle(.borderedProminent) }
        else { content.buttonStyle(.bordered) }
    }
}

private struct LeafSurface: ViewModifier {
    @Environment(\.accessibilityReduceTransparency) private var opaque
    @Environment(\.accessibilityReduceMotion) private var still
    let radius: CGFloat
    let interactive: Bool

    @ViewBuilder func body(content: Content) -> some View {
        let shape = RoundedRectangle(cornerRadius: radius, style: .continuous)
#if compiler(>=6.2)
        if #available(iOS 26.0, *), !opaque {
            content.glassEffect(.regular.interactive(interactive && !still), in: shape)
        } else {
            fallback(content, in: shape)
        }
#else
        fallback(content, in: shape)
#endif
    }

    @ViewBuilder private func fallback(_ content: Content, in shape: RoundedRectangle) -> some View {
        if opaque { content.background(Color.surface, in: shape).overlay(shape.stroke(.quaternary)) }
        else { content.background(.regularMaterial, in: shape) }
    }
}

private struct LeafGlassIdentity: ViewModifier {
    @Environment(\.accessibilityReduceTransparency) private var opaque
    @Environment(\.accessibilityReduceMotion) private var still
    let id: String
    let namespace: Namespace.ID

    @ViewBuilder func body(content: Content) -> some View {
#if compiler(>=6.2)
        if #available(iOS 26.0, *), !opaque, !still {
            content.glassEffectID(id, in: namespace)
                .glassEffectTransition(.matchedGeometry)
        } else {
            content
        }
#else
        content
#endif
    }
}

extension View {
    func leafGlassAction(prominent: Bool = false) -> some View {
        modifier(LeafAction(prominent: prominent)).buttonBorderShape(.capsule)
    }

    func leafGlassSurface(radius: CGFloat = 22, interactive: Bool = false) -> some View {
        modifier(LeafSurface(radius: radius, interactive: interactive))
    }

    func leafGlassID(_ id: String, in namespace: Namespace.ID) -> some View {
        modifier(LeafGlassIdentity(id: id, namespace: namespace))
    }
}
