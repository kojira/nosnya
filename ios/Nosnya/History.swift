import Foundation

/// Going back in a timeline or a channel: what is stored is shown at once. What the
/// relays have not answered for yet (core `history.rs`) is asked for behind it, and
/// rows that come are put in their place.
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

    enum Filled: Equatable {
        case done, cancelled, noAnswer
        /// there is still a hole just below this
        case tooLong(UInt64)
    }

    /// How far down from `before` there are no holes.
    static func covered(_ engine: Engine, _ name: String, _ before: UInt64) async -> UInt64 {
        await away { engine.historyCovered(name: name, before: before) }
    }

    /// Fill the holes from `top` down to the oldest row on screen, further while there
    /// are `few` rows. `merge` shows what is stored from its first argument up to the
    /// second (exclusive), after each answer. No answer: again a while later, `retries` times.
    @MainActor
    static func fill(_ engine: Engine, _ name: String, top: UInt64, retries: Int, oldest: () -> UInt64?, few: () -> Bool,
                     merge: (UInt64, UInt64) async -> Void) async -> Filled {
        var floor = await covered(engine, name, top)
        var (asked, left) = (0, retries)
        while !Task.isCancelled {
            if floor == 0 || (floor < top && floor <= oldest() ?? 0 && !few()) { return .done }
            if asked == 12 { return .tooLong(floor) }
            if await load(engine, name, before: floor) {
                asked += 1
                let next = await covered(engine, name, top)
                // (other relays are in use by now)
                guard next < floor else { return Task.isCancelled ? .cancelled : .noAnswer }
                guard !Task.isCancelled else { break }
                await merge(next, floor)
                floor = next
            } else {
                guard left > 0 else { return Task.isCancelled ? .cancelled : .noAnswer }
                left -= 1
                try? await Task.sleep(for: .seconds(10))
                floor = await covered(engine, name, top)
            }
        }
        return .cancelled
    }

    /// All stored rows from `floor` up to `before` (exclusive), page by page.
    static func stored<Row: Identifiable>(_ floor: UInt64, _ before: UInt64, at time: KeyPath<Row, UInt64>, page: (UInt64) -> [Row]) -> [Row] where Row.ID == String {
        var (all, seen, before) = ([Row](), Set<String>(), before)
        while before > floor {
            let new = page(before).filter { seen.insert($0.id).inserted }
            guard let first = new.map({ $0[keyPath: time] }).min() else { break }
            all += new
            // the rest of the same second too
            before = min(first + 1, before)
        }
        return all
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
    /// asking for the holes between the older rows shown
    var checking: Task<Void, Never>?
    /// no relay answered for what is just below this
    var unsure: UInt64?
    /// the row being read (the first on screen), set by the list
    var readingRow: (() -> String?)?
}
