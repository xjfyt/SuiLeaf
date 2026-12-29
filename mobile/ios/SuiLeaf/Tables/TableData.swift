import Foundation
import CoreFoundation

/// Values sent to Rust remain decimal strings. Formatting totals is independent of arithmetic.
enum TableData {
    enum Problem: String, LocalizedError {
        case stale = "记录缺少版本，请刷新后再试。"
        case changed = "表格在编辑时发生了变化。请保留修改内容，重新打开后核对。"
        case amount = "请填写有效的金额，收支类型单独选择。"
        case currency = "币种需填写三位英文字母，例如 CNY。"
        case date = "请填写有效的日期。"
        case empty = "请至少填写一个单元格。"
        case invalidFile = "请选择不超过 16 MiB 的 UTF-8 表格文件。"
        var errorDescription: String? { rawValue }
    }

    static func title(_ table: Object) -> String {
        let title = table.string("title")
        if table.string("id") == "ledger", title.isEmpty || title == "收支流水" {
            return "收支账本"
        }
        return title.isEmpty ? "未命名表格" : title
    }

    static func noteTables(_ tables: [Object], matching query: String) -> [Object] {
        let term = query.trimmingCharacters(in: .whitespacesAndNewlines)
        return tables.filter { table in
            guard !table.string("id").isEmpty, table.string("id") != "ledger",
                  !table.flag("deleted"), !table.flag("locked"),
                  !table.flag("conflict") else { return false }
            return term.isEmpty || title(table).localizedStandardContains(term)
                || table.string("title").localizedStandardContains(term)
        }
    }

    /// Both notebook creation and Markdown insertion use the same persisted table ID.
    @MainActor static func createNoteTable(model: SuiModel) async throws -> Object {
        try Task.checkCancellation()
        guard model.unlocked, !model.locking, !model.sealedFailure else { throw CancellationError() }
        let epoch = model.sessionEpoch
        let columns: [Object] = [
            ["id": "item", "name": "项目", "kind": "text"],
            ["id": "quantity", "name": "数量", "kind": "number", "summary": "sum"],
            ["id": "memo", "name": "备注", "kind": "text"]
        ]
        let draft: Object = ["title": "未命名表格", "columns": columns, "views": [Object]()]
        let saved = try await model.object(save(draft, kind: "table"))
        let id = saved.string("id")
        guard saved.string("kind") == "table", !id.isEmpty, id != "ledger",
              !saved.string("rev").isEmpty else { throw Problem.changed }
        await model.refresh()
        try Task.checkCancellation()
        guard epoch == model.sessionEpoch, model.unlocked, !model.locking, !model.sealedFailure else {
            throw CancellationError()
        }
        guard let table = model.tables.first(where: { $0.string("id") == id }),
              table.string("rev") == saved.string("rev"),
              !table.flag("locked"), !table.flag("conflict"), !table.flag("deleted") else {
            throw HostError("表格已保存，请刷新笔记列表后核对。")
        }
        return table
    }

    static func dateFormat() -> DateFormatter {
        let format = DateFormatter()
        format.locale = Locale(identifier: "en_US_POSIX")
        format.calendar = Calendar(identifier: .gregorian)
        format.timeZone = .current
        format.dateFormat = "yyyy-MM-dd"
        format.isLenient = false
        return format
    }

    static func day(_ date: Date = .now) -> String { dateFormat().string(from: date) }

    static func date(_ text: String) -> Date? {
        let formatter = dateFormat()
        guard let date = formatter.date(from: text), formatter.string(from: date) == text else { return nil }
        return date
    }

    static func thisMonth(_ today: Date = .now) -> Object {
        let calendar = Calendar(identifier: .gregorian)
        guard let range = calendar.dateInterval(of: .month, for: today),
              let end = calendar.date(byAdding: .day, value: -1, to: range.end) else { return [:] }
        return [
            "filters": [["column": "date", "op": "between", "value": [day(range.start), day(end)]]],
            "sort": [["column": "date", "desc": true]]
        ]
    }

    static func display(_ field: Any?) -> String {
        switch field {
        case let value as String: return value
        case let value as NSNumber:
            return CFGetTypeID(value) == CFBooleanGetTypeID() ? (value.boolValue ? "是" : "否") : value.stringValue
        case let values as [Any]: return values.map(display).joined(separator: "、")
        case let values as Object:
            return values.keys.sorted().map { "\($0) \(display(values[$0]))" }.joined(separator: " · ")
        default: return ""
        }
    }

    static func save(_ source: Object, kind: String, table: Object = [:]) throws -> Object {
        let metadata: Set<String> = ["id", "rev", "kind", "locked", "deleted", "conflict"]
        var data = source.filter { !metadata.contains($0.key) }
        if kind == "row" {
            let columns = table.items("columns")
            data["tableId"] = table.string("id")
            for column in columns {
                let id = column.string("id")
                if column.string("kind") == "formula" || !column.string("formula").isEmpty { data[id] = nil }
                if column.string("kind") == "multiSelect", let values = data[id] as? [String] {
                    data[id] = values.filter { !$0.isEmpty }
                }
            }
            if table.string("id") == "ledger" {
                let amount = data.string("amount").trimmingCharacters(in: .whitespacesAndNewlines)
                guard amount.range(of: "^[0-9]+(?:\\.[0-9]+)?$", options: .regularExpression) != nil
                else { throw Problem.amount }
                data["amount"] = amount
                guard date(data.string("date")) != nil else { throw Problem.date }
            } else if !columns.contains(where: {
                !display(data[$0.string("id")]).trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            }) { throw Problem.empty }
            if table.string("id") == "ledger" || columns.contains(where: { $0.string("kind") == "money" }) {
                let currency = data.string("currency").trimmingCharacters(in: .whitespacesAndNewlines).uppercased()
                guard currency.range(of: "^[A-Z]{3}$", options: .regularExpression) != nil
                else { throw Problem.currency }
                data["currency"] = currency
            }
        }
        var command: Object = ["op": "save", "kind": kind, "data": data]
        if !source.string("id").isEmpty {
            command["id"] = source.string("id")
            if !source.string("rev").isEmpty {
                command["rev"] = source.string("rev")
            } else if kind != "table" || source.string("id") != "ledger" {
                throw Problem.stale
            }
        }
        return command
    }
}
