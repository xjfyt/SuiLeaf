import SwiftUI

/// A translucent mountain wash. Canvas keeps the illustration resolution-independent
/// from the compact diary header up to an iPad welcome screen.
struct MistyPeaks: View {
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        Canvas { context, size in
            let dark = scheme == .dark
            let scale = min(size.width / 320, size.height / 150)
            context.translateBy(x: (size.width - 320 * scale) / 2, y: (size.height - 150 * scale) / 2)
            context.scaleBy(x: scale, y: scale)
            let sun = CGRect(x: 175, y: 21, width: 48, height: 48)
            context.fill(Path(ellipseIn: sun.insetBy(dx: -20, dy: -20)), with: .radialGradient(
                Gradient(colors: [.orange.opacity(0.22), .orange.opacity(0)]),
                center: CGPoint(x: 199, y: 45), startRadius: 18, endRadius: 44))
            context.fill(Path(ellipseIn: sun), with: .linearGradient(
                Gradient(colors: [Color(red: 1, green: 0.64, blue: 0.39),
                                  Color(red: 1, green: 0.84, blue: 0.57)]),
                startPoint: CGPoint(x: 199, y: 21), endPoint: CGPoint(x: 199, y: 69)))

            func ridge(_ points: [(CGFloat, CGFloat)], color: Color) {
                var path = Path()
                let line = points.map { CGPoint(x: $0.0, y: $0.1) }
                path.move(to: line[0])
                for index in 1..<line.count {
                    let a = line[index - 1], b = line[index], dx = (b.x - a.x) * 0.42
                    path.addCurve(to: b, control1: CGPoint(x: a.x + dx, y: a.y),
                                   control2: CGPoint(x: b.x - dx, y: b.y))
                }
                path.addLine(to: CGPoint(x: line.last?.x ?? 320, y: 148))
                path.addLine(to: CGPoint(x: line[0].x, y: 148))
                path.closeSubpath()
                context.fill(path, with: .linearGradient(Gradient(colors: [color, color.opacity(0)]),
                    startPoint: CGPoint(x: 160, y: (line.map(\.y).min() ?? 60) + 1),
                    endPoint: CGPoint(x: 160, y: 139)))
            }

            let teal = Color(red: 0.20, green: 0.55, blue: 0.89)
            let sky = Color(red: 0.44, green: 0.77, blue: 1.00)
            ridge([(5,119),(49,85),(75,82),(145,40),(180,65),(194,63),(237,80),(277,93),(310,123)],
                  color: sky.opacity(dark ? 0.48 : 0.45))
            ridge([(6,129),(92,89),(132,84),(165,73),(185,78),(241,55),(267,77),(291,79),(315,113)],
                  color: teal.opacity(dark ? 0.65 : 0.54))
            ridge([(0,112),(35,88),(71,65),(87,70),(144,95),(164,98),(221,129)],
                  color: Color.pine.opacity(dark ? 0.42 : 0.74))
            ridge([(140,130),(187,103),(222,96),(274,81),(297,92),(319,116)],
                  color: Color.pine.opacity(dark ? 0.59 : 0.87))
            ridge([(0,123),(35,101),(75,96),(131,113),(172,130)],
                  color: (dark ? sky : Color.ink).opacity(0.52))
            for (x, y, width): (CGFloat, CGFloat, CGFloat) in [(95,121,48),(146,128,54),(111,134,61)] {
                let ripple = Path(ellipseIn: CGRect(x: x, y: y, width: width, height: 1.4))
                context.fill(ripple, with: .color(Color.pine.opacity(0.24)))
            }
            for (x, y, width): (CGFloat, CGFloat, CGFloat) in [(87,34,12),(106,26,8)] {
                let bird = Path { path in
                    path.move(to: CGPoint(x: x, y: y))
                    path.addQuadCurve(to: CGPoint(x: x + width * 0.5, y: y + 3),
                                      control: CGPoint(x: x + width * 0.3, y: y))
                    path.addQuadCurve(to: CGPoint(x: x + width, y: y - 1),
                                      control: CGPoint(x: x + width * 0.66, y: y - 1))
                }
                context.stroke(bird, with: .color(Color.ink.opacity(0.54)), lineWidth: 1.35)
            }
        }
        .mask {
            GeometryReader { proxy in
                LinearGradient(stops: [
                    .init(color: .clear, location: 0), .init(color: .black, location: 0.15),
                    .init(color: .black, location: 0.85), .init(color: .clear, location: 1)
                ], startPoint: .leading, endPoint: .trailing)
                .frame(width: min(proxy.size.width, proxy.size.height * 320 / 150))
                .frame(maxWidth: .infinity)
            }
        }
        .allowsHitTesting(false).accessibilityHidden(true)
    }
}
