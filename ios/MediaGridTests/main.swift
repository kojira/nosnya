// Columns, squares and height of a post's pictures (ios/Nosnya/MediaGridLayout.swift), on the Mac host.
import Foundation

var failures = 0
func check(_ ok: Bool, _ what: String, line: Int = #line) {
    if !ok { failures += 1; print("FAIL line \(line): \(what)") }
}
func near(_ a: CGFloat, _ b: CGFloat) -> Bool { abs(a - b) < 0.001 }
func grid(_ width: CGFloat?, _ count: Int = 10) -> MediaGridLayout { MediaGridLayout(width: width, count: count) }

// columns
check(grid(277.9).columns == 2, "just too narrow for three")
check(grid(278).columns == 3, "three from 278")
check(grid(531.9).columns == 3, "just too narrow for four")
check(grid(532).columns == 4, "four squares of 130")
check(grid(666).columns == 5, "five squares of 130")

// squares
check(near(grid(200).side, 98), "two columns fill a narrow place")
check(near(grid(277).side, 118) && near(grid(277).size.width, 240), "two columns stop at 118")
check(near(grid(278).side, 90) && grid(278).size.width == 278, "three fill the width")
check(near(grid(532).side, 130), "four fill the width")

// how many
for n in 5...10 { check(grid(343, n).shown == n && grid(343, n).hidden == 0, "\(n): all") }
check(grid(343, 11).shown == 11 && grid(343, 11).hidden == 0, "11 fit in 12 squares")
check(grid(343, 13).shown == 12 && grid(343, 13).hidden == 1, "13 in three columns")
check(grid(200, 13).shown == 12 && grid(200, 13).hidden == 1, "13 in two columns")
check(grid(666, 13).shown == 10 && grid(666, 13).hidden == 3, "13 in five columns: two full rows")
check(grid(666, 11).shown == 10 && grid(666, 11).hidden == 1, "11 in five columns")
check(grid(3000, 40).columns > 12 && grid(3000, 40).shown == grid(3000, 40).columns, "wider than 12: one row")

// height
check(near(grid(343, 5).size.height, 2 * 335 / 3 + 4), "5: two rows")
check(near(grid(343, 7).size.height, 335 + 8), "7: three rows")
check(near(grid(200, 5).size.height, 3 * 98 + 8), "5 in two columns: three rows")

// asked without a width, or with a useless one
for w: CGFloat? in [nil, .infinity, .nan] { check(grid(w).columns == 2 && near(grid(w).size.width, 240), "no width") }
for w: CGFloat in [-10, 0, 1, 3] { check(grid(w).side == 0 && grid(w).size.height >= 0, "no room") }

// every width: the same again in its own width, whole rows when some are hidden, sharp pictures
for w in stride(from: CGFloat(8), through: 1400, by: 1.0 / 3) {
    for n in [5, 10, 11, 13, 30] {
        let g = grid(w, n), again = grid(g.size.width, n)
        check(again.columns == g.columns && again.side == g.side && again.shown == g.shown, "\(w): stable")
        check(g.size.width <= w, "\(w): inside")
        check(g.shown > 0 && g.shown + g.hidden == n && (g.hidden == 0 || g.shown % g.columns == 0), "\(w): \(n)")
        check(g.pictureSide >= g.side, "\(w): sharp")
    }
}

if failures > 0 { print("\(failures) failed"); exit(1) }
print("media grid: ok")
