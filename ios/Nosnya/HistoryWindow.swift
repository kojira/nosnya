import Foundation

/// `list` (oldest first) with the rows of `add` it does not have, in time order.
/// Rows of the same second keep the order they had (shown rows first).
func inserting<Row: Identifiable>(_ add: [Row], into list: [Row], at time: KeyPath<Row, UInt64>) -> [Row] where Row.ID == String {
    var seen = Set(list.map(\.id))
    let new = add.filter { seen.insert($0.id).inserted }
    guard !new.isEmpty else { return list }
    return (list + new).enumerated()
        .sorted { ($0.element[keyPath: time], $0.offset) < ($1.element[keyPath: time], $1.offset) }
        .map(\.element)
}

/// Which of `count` rows stay when a list holds `most`: those around the row being
/// read (`reading`, its place), the newest ones when that is near the end or unknown.
func rowsToKeep(count: Int, most: Int, reading: Int?) -> Range<Int> {
    guard count > most else { return 0..<count }
    let start = min(max(0, (reading ?? count) - most / 2), count - most)
    return start..<(start + most)
}
