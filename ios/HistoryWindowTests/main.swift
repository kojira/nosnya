// Rows that come in between, and which ones a full list lets go (scripts/history-window-test.sh).
import Foundation

struct Row: Identifiable { let id: String; let at: UInt64 }

func check(_ ok: Bool, _ what: String) {
    guard !ok else { return }
    print("FAILED: \(what)")
    exit(1)
}

let list = [Row(id: "a", at: 10), Row(id: "b", at: 20), Row(id: "c", at: 30)]
func ids(_ add: [Row]) -> String { inserting(add, into: list, at: \.at).map(\.id).joined() }
check(ids([]) == "abc", "nothing new")
check(ids([Row(id: "b", at: 20)]) == "abc", "known rows do not come twice")
check(ids([Row(id: "y", at: 25), Row(id: "x", at: 15), Row(id: "x", at: 15)]) == "axbyc", "in between")
check(ids([Row(id: "x", at: 20)]) == "abxc", "the same second: after the one shown")
check(ids([Row(id: "x", at: 5), Row(id: "y", at: 40)]) == "xabcy", "both ends")

check(rowsToKeep(count: 600, most: 600, reading: 3) == 0..<600, "fits")
check(rowsToKeep(count: 900, most: 600, reading: nil) == 300..<900, "the newest")
check(rowsToKeep(count: 900, most: 600, reading: 890) == 300..<900, "reading the newest")
check(rowsToKeep(count: 900, most: 600, reading: 2) == 0..<600, "reading the oldest")
check(rowsToKeep(count: 2000, most: 600, reading: 1000) == 700..<1300, "in the middle")
for reading in 0..<2000 { check(rowsToKeep(count: 2000, most: 600, reading: reading).contains(reading), "the row being read stays: \(reading)") }
print("OK")
