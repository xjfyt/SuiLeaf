import Foundation

/// The day saved with a note is a civil date. It never passes through a UTC timestamp.
struct DiaryDays {
    private(set) var calendar: Calendar

    init(timeZone: TimeZone = .current) {
        calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = timeZone
        calendar.firstWeekday = 2
    }

    func key(_ date: Date) -> String {
        let parts = calendar.dateComponents([.year, .month, .day], from: date)
        return String(format: "%04d-%02d-%02d", parts.year ?? 0, parts.month ?? 0, parts.day ?? 0)
    }

    func title(_ date: Date) -> String {
        let parts = calendar.dateComponents([.year, .month], from: date)
        return "\(parts.year ?? 0) 年 \(parts.month ?? 0) 月"
    }

    func weekday(_ date: Date) -> String {
        let offset = calendar.component(.weekday, from: date) - 1
        return ["星期日", "星期一", "星期二", "星期三", "星期四", "星期五", "星期六"][offset]
    }

    /// Monday first. Use calendar math instead of elapsed seconds across daylight savings changes.
    func month(_ date: Date) -> [Date?] {
        guard let start = calendar.dateInterval(of: .month, for: date)?.start,
              let range = calendar.range(of: .day, in: .month, for: date) else { return [] }
        let offset = (calendar.component(.weekday, from: start) + 7 - calendar.firstWeekday) % 7
        var result = [Date?](repeating: nil, count: offset)
        for number in range {
            result.append(calendar.date(byAdding: .day, value: number - 1, to: start))
        }
        return result
    }

    func moved(_ date: Date, months: Int) -> Date {
        calendar.date(byAdding: .month, value: months, to: date) ?? date
    }
}

struct DiaryIndex {
    var entries: [String: [LibraryNote]] = [:]

    init(_ records: [Object]) {
        for record in records {
            guard !record.flag("deleted"), !record.flag("locked"), !record.flag("conflict"),
                  !record.string("date").isEmpty else { continue }
            let note = LibraryNote(record)
            entries[note.date, default: []].append(note)
        }
    }

    func earlier(on day: String) -> [LibraryNote] {
        let prior = entries.keys.filter { $0 < day && $0.suffix(5) == day.suffix(5) }
        return prior.sorted(by: >).flatMap { entries[$0] ?? [] }
    }
}
