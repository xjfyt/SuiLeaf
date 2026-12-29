import SwiftUI

private struct DayRequest: Equatable {
    let date: String
    let generation: Int
}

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
        DayLedger(isToday: isToday, date: date)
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
        let folder = NotebookIndex.components(LibraryNote(["date": date])).joined(separator: "/")
        model.openNote(["date": date, "path": folder])
    }
}

private struct DayLedger: View {
    let isToday: Bool
    @EnvironmentObject private var model: SuiModel
    let date: String
    @State private var result: Object = [:]
    @State private var loaded: DayRequest?
    @State private var issue: String?
    @State private var expanded = false
    @State private var addOn: String?
    private var request: DayRequest { DayRequest(date: date, generation: model.generation) }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                DayHeading(title: isToday ? "今日收支" : "当日收支", icon: "wallet.pass")
                Spacer()
                Button("记一笔", systemImage: "plus") { addOn = date }
                    .font(.subheadline.weight(.medium))
                    .leafGlassAction()
            }
            if let issue {
                Text(issue).foregroundStyle(.secondary).font(.subheadline)
            } else if loaded != request {
                ProgressView()
            } else {
                let totals = result["ledger"] as? Object ?? [:]
                if totals.isEmpty {
                    Text("这一天还没有收支记录").font(.subheadline).foregroundStyle(.secondary)
                } else {
                    LedgerTotals(values: totals)
                }
                TableAlerts(result: result)
                let rows = result.items("rows")
                if !rows.isEmpty {
                    DisclosureGroup("明细 · \(rows.count) 笔", isExpanded: $expanded) {
                        ForEach(rows.indices, id: \.self) { index in
                            let row = rows[index]
                            HStack {
                                Text(verbatim: row.string("category"))
                                Spacer()
                                let sign = row.string("direction") == "expense" ? "−" : "+"
                                Text("\(sign)\(TableData.display(row["amount"])) \(row.string("currency"))")
                                    .monospacedDigit()
                            }.padding(.vertical, 4)
                        }
                    }.font(.subheadline)
                }
            }
        }
        .dayPanel()
        .privacySensitive()
        .sheet(isPresented: Binding(get: { addOn != nil }, set: { if !$0 { addOn = nil } })) {
            if let addOn { LedgerEntrySheet(date: addOn, noteID: nil) }
        }
        .task(id: request) { await load(request) }
    }

    @MainActor private func load(_ snapshot: DayRequest) async {
        if loaded?.date != date { expanded = false }
        issue = nil
        do {
            let filter = ["column":"date", "op":"eq", "value": snapshot.date]
            let response = try await model.object([
                "op":"query", "tableId":"ledger", "view":["filters":[filter]]
            ])
            guard !Task.isCancelled, request == snapshot, model.unlocked else { return }
            result = response.filter { ["rows", "ledger", "errors", "excludedLocked", "excludedConflicts"].contains($0.key) }
            loaded = snapshot
        } catch is CancellationError {
            return
        } catch {
            if !Task.isCancelled && request == snapshot { issue = error.localizedDescription }
        }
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
