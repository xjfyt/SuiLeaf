import SwiftUI

struct DayPages: View {
    @EnvironmentObject private var model: SuiModel
    let date: String
    let notes: [LibraryNote]
    let anniversaries: [LibraryNote]
    let isToday: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack(spacing: 8) {
                DayHeading(title: isToday ? "今天的笔记" : date, icon: "doc.text")
                Spacer(minLength: 4)
                if !notes.isEmpty {
                    Button("再写一篇", systemImage: "plus") { newNote() }
                        .font(.subheadline.weight(.medium))
                        .leafGlassAction()
                }
            }
            if notes.isEmpty {
                Button { newNote() } label: {
                    Label(isToday ? "写今天的笔记" : "写这天的笔记", systemImage: "square.and.pencil")
                        .font(.headline).frame(maxWidth: .infinity, minHeight: 34)
                }
                .controlSize(.large)
                .leafGlassAction(prominent: true)
            } else {
                noteList(notes)
            }
        }
        .dayPanel()
        if !anniversaries.isEmpty {
            VStack(alignment: .leading, spacing: 14) {
                DayHeading(title: isToday ? "往年今日" : "历年同日", icon: "clock.arrow.circlepath")
                noteList(anniversaries)
            }
            .dayPanel()
        }
    }

    private func noteList(_ pages: [LibraryNote]) -> some View {
        VStack(spacing: 6) {
            ForEach(pages) { note in
                if note.id != pages.first?.id {
                    Divider().padding(.leading, 46)
                }
                LibraryNoteRow(note: note)
            }
        }
    }

    private func newNote() {
        model.openNote(["date": date])
    }
}

private struct DayHeading: View {
    let title: String
    let icon: String

    var body: some View {
        HStack(spacing: 9) {
            Image(systemName: icon).font(.body.weight(.medium)).foregroundStyle(Color.pine)
                .accessibilityHidden(true)
            Text(verbatim: title).font(.headline).foregroundStyle(Color.ink)
        }
        .accessibilityAddTraits(.isHeader)
    }
}

private extension View {
    func dayPanel() -> some View {
        padding(18)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(Color.surface, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
    }
}
