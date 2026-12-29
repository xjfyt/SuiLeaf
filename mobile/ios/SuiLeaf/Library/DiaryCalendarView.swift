import SwiftUI

struct DiaryCalendarView: View {
    @EnvironmentObject private var model: SuiModel
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.scenePhase) private var phase
    @State private var days = DiaryDays()
    @State private var today = Date.now
    @State private var selection = Date.now
    @State private var index = DiaryIndex([])
    @State private var choosing = false
    @State private var draftDate = Date.now
    @Namespace private var marker

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 18) {
                monthGrid
                let key = days.key(selection)
                DayPages(date: key, notes: index.entries[key] ?? [],
                         anniversaries: index.earlier(on: key), isToday: key == days.key(today))
            }
            .frame(maxWidth: 680).padding(.horizontal, 18).padding(.top, 10).padding(.bottom, 36)
            .frame(maxWidth: .infinity)
        }
        .background(Color.paper)
        .navigationTitle("日历")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Button("今天") { select(.now) }
            }
        }
        .refreshable { await model.refresh() }
        .onChange(of: model.generation, initial: true) { _, _ in index = DiaryIndex(model.notes) }
        .onChange(of: phase) { _, phase in
            if phase == .active { refreshClock() }
        }
        .onReceive(NotificationCenter.default.publisher(for: .NSCalendarDayChanged)) { _ in refreshClock() }
        .onReceive(NotificationCenter.default.publisher(for: .NSSystemTimeZoneDidChange)) { _ in refreshClock() }
        .sheet(isPresented: $choosing) { jumpToDate }
    }

    private var monthGrid: some View {
        VStack(spacing: 12) {
            ViewThatFits(in: .horizontal) {
                HStack {
                    monthTitle.fixedSize(horizontal: true, vertical: false)
                    Spacer(minLength: 10)
                    monthArrows
                }
                VStack(spacing: 8) {
                    monthTitle
                    monthArrows
                }
            }
            .padding(.horizontal, 8)
            Divider().padding(.horizontal, 10)
            LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 0), count: 7), spacing: 3) {
                ForEach(["一","二","三","四","五","六","日"], id: \.self) { title in
                    Text(title).font(.caption.weight(.medium)).foregroundStyle(.secondary).frame(minHeight: 22)
                }
                let cells = days.month(selection)
                ForEach(cells.indices, id: \.self) { offset in
                    if let date = cells[offset] { calendarButton(date) }
                    else { Color.clear.frame(height: 44).accessibilityHidden(true) }
                }
            }
        }
        .padding(.vertical, 14).padding(.horizontal, 8)
        .background(Color.surface, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
    }

    private var monthTitle: some View {
        Button {
            draftDate = selection
            choosing = true
        } label: {
            HStack(spacing: 8) {
                Text(days.title(selection)).font(.title3.weight(.semibold)).foregroundStyle(Color.ink)
                    .contentTransition(.numericText())
                Image(systemName: "chevron.down").font(.caption.weight(.bold))
            }.frame(minHeight: 44)
        }
        .accessibilityHint("选择年份、月份和日期")
    }

    private var monthArrows: some View {
        HStack(spacing: 0) {
            Button { select(days.moved(selection, months: -1)) } label: {
                Image(systemName: "chevron.left").frame(width: 44, height: 44).contentShape(Rectangle())
            }.accessibilityLabel("上个月")
            Divider().frame(height: 16)
            Button { select(days.moved(selection, months: 1)) } label: {
                Image(systemName: "chevron.right").frame(width: 44, height: 44).contentShape(Rectangle())
            }.accessibilityLabel("下个月")
        }
        .font(.callout.weight(.semibold))
        .foregroundStyle(Color.pine)
        .buttonStyle(LeafPressStyle())
        .leafGlassSurface(radius: 22, interactive: true)
    }

    private func select(_ date: Date) {
        withAnimation(reduceMotion ? nil : LeafMotion.selection) { selection = date }
    }

    private func calendarButton(_ date: Date) -> some View {
        let selected = days.calendar.isDate(date, inSameDayAs: selection)
        let current = days.calendar.isDate(date, inSameDayAs: today)
        let count = index.entries[days.key(date)]?.count ?? 0
        let day = days.calendar.component(.day, from: date)
        return Button { select(date) } label: {
            VStack(spacing: 3) {
                Text("\(day)").font(.body.monospacedDigit().weight(selected || current ? .bold : .regular))
                    .lineLimit(1).minimumScaleFactor(0.55)
                    .contentTransition(.numericText())
                HStack(spacing: 2) {
                    ForEach(0..<min(3, count), id: \.self) { _ in Circle().frame(width: 4, height: 4) }
                }.frame(height: 4)
            }
            .foregroundStyle(selected ? Color.paper : current || count > 0 ? Color.pine : Color.ink)
            .padding(.top, 5).frame(maxWidth: .infinity, minHeight: 44)
            .background {
                if selected {
                    Circle().fill(Color.pine)
                        .matchedGeometryEffect(id: "day", in: marker)
                        .allowsHitTesting(false)
                }
            }
            .overlay { if current { Circle().stroke(Color.pine, lineWidth: 1) } }
            .contentShape(Rectangle())
        }
        .buttonStyle(LeafPressStyle())
        .accessibilityLabel("\(day) 日，\(count) 篇笔记")
        .accessibilityValue(current ? "今天" : "")
        .accessibilityAddTraits(selected ? .isSelected : [])
    }

    private var jumpToDate: some View {
        NavigationStack {
            DatePicker("选择日期", selection: $draftDate, displayedComponents: .date)
                .datePickerStyle(.wheel).labelsHidden()
                .environment(\.calendar, days.calendar)
                .environment(\.locale, Locale(identifier: "zh_CN"))
                .navigationTitle("跳到日期").navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) { Button("取消") { choosing = false } }
                    ToolbarItem(placement: .confirmationAction) {
                        Button("确定") { select(draftDate); choosing = false }
                    }
                }
        }.presentationDetents([.medium, .large])
    }

    private func refreshClock() {
        let selected = days.calendar.dateComponents([.year, .month, .day], from: selection)
        days = DiaryDays()
        selection = days.calendar.date(from: selected) ?? selection
        today = .now
    }
}
