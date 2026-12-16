import Foundation

/// `list` (oldest first) with each row replaced by its fresh copy, plus the fresh
/// rows dated no later than `last` that `list` did not have yet, in time order.
/// Rows of the same second keep the order they had (shown rows first).
func mergedInRange<Row: Identifiable>(_ list: [Row], _ fresh: [Row], last: UInt64, at time: KeyPath<Row, UInt64>) -> [Row] where Row.ID == String {
    let byId = Dictionary(fresh.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
    var rows = list.map { byId[$0.id] ?? $0 }
    var seen = Set(rows.map(\.id))
    let added = fresh.filter { $0[keyPath: time] <= last && seen.insert($0.id).inserted }
    guard !added.isEmpty else { return rows }
    rows += added
    return rows.enumerated()
        .sorted { ($0.element[keyPath: time], $0.offset) < ($1.element[keyPath: time], $1.offset) }
        .map(\.element)
}

extension Message42: Identifiable {}
extension FeedRow: Identifiable {}
