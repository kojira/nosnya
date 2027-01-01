import Foundation

/// Going back in a timeline or a channel without holes: stored rows are shown only
/// down to where the relays have answered for (core `history.rs`).
@MainActor
enum History {
    /// for showing: posts from slightly fast clocks too
    static var now: UInt64 { UInt64(Date().timeIntervalSince1970) + 60 }
    /// for asking: relays can only answer up to this moment
    static var present: UInt64 { UInt64(Date().timeIntervalSince1970) + 1 }

    /// Ask the relays for the part just before `before`. False: no relay answered.
    static func load(_ engine: Engine, _ name: String, before: UInt64) async -> Bool {
        await away { engine.loadHistory(name: name, before: before) }
    }

    /// Run a blocking core call without holding up scrolling (nor one of Swift's
    /// few shared threads: some of them take seconds).
    static func away<T>(_ work: @escaping () -> T) async -> T {
        await withCheckedContinuation { c in
            DispatchQueue.global(qos: .userInitiated).async { c.resume(returning: work()) }
        }
    }

    /// Fill the holes from `top` down to the oldest row on screen. `enough` may stop
    /// it earlier. Returns how far down there are no holes, nil when no relay answered.
    static func fill(_ engine: Engine, _ name: String, top: UInt64, oldest: () -> UInt64?, enough: (UInt64) -> Bool) async -> UInt64? {
        var floor = engine.historyCovered(name: name, before: top)
        for _ in 0..<12 {
            if floor == 0 || (floor < top && (floor <= oldest() ?? 0 || enough(floor))) { return floor }
            guard await load(engine, name, before: floor), !Task.isCancelled else { return nil }
            floor = engine.historyCovered(name: name, before: top)
        }
        return floor
    }
}

/// Which end of a list is being extended. Not observed: changing it draws nothing.
final class Paging {
    var older = false
    var newer: Task<Void, Never>?
    /// tells a cancelled run from the one that replaced it
    var newerRun = 0
    /// the user scrolled since the last step back in time
    var touched = false
    /// time travel: rows up to here have no holes (nil: all of them)
    var solid: UInt64?
    /// the authors on screen now, set by the list
    var visibleAuthors: (() -> [String])?
    /// the row being read (the first on screen), set by the list
    var readingRow: (() -> String?)?
}
