import Foundation

/// Going back in a timeline or a channel without holes: stored rows are shown only
/// down to where the relays have answered for (core `history.rs`).
@MainActor
enum History {
    static var now: UInt64 { UInt64(Date().timeIntervalSince1970) + 60 }

    /// Ask the relays for the part just before `before`. False: no relay answered.
    static func load(_ engine: Engine, _ name: String, before: UInt64) async -> Bool {
        await withCheckedContinuation { c in
            // blocks for seconds: not on one of Swift's few shared threads
            DispatchQueue.global(qos: .userInitiated).async { c.resume(returning: engine.loadHistory(name: name, before: before)) }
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
