import Foundation
import UIKit

/// Lightweight memory log for finding growth on a real device: every 10 s while
/// the app is active, appends one CSV line (time, screen, phys_footprint, malloc
/// in use) to Documents/memlog.csv. Capped at ~1 MB (older half dropped).
/// No network, no per-allocation tracing.
@MainActor
final class MemLog {
    static let shared = MemLog()
    /// what is on screen now, set by screens on appear ("timeline:home", "channel:<name>", ...)
    var screen = "start"
    private var timer: Timer?
    private let url = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0].appendingPathComponent("memlog.csv")

    func start() {
        guard timer == nil else { return }
        if !FileManager.default.fileExists(atPath: url.path) {
            try? "time,state,screen,footprint_mb,malloc_in_use_mb,malloc_allocated_mb,note\n".write(to: url, atomically: true, encoding: .utf8)
        }
        write(note: "launch \(Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? "?")(\(Bundle.main.infoDictionary?["CFBundleVersion"] as? String ?? "?"))")
        timer = Timer.scheduledTimer(withTimeInterval: 10, repeats: true) { _ in
            Task { @MainActor in MemLog.shared.write(note: "") }
        }
        let nc = NotificationCenter.default
        nc.addObserver(forName: UIApplication.didReceiveMemoryWarningNotification, object: nil, queue: .main) { _ in
            Task { @MainActor in MemLog.shared.write(note: "memory-warning") }
        }
        nc.addObserver(forName: UIApplication.didEnterBackgroundNotification, object: nil, queue: .main) { _ in
            Task { @MainActor in MemLog.shared.write(note: "background") }
        }
        nc.addObserver(forName: UIApplication.willEnterForegroundNotification, object: nil, queue: .main) { _ in
            Task { @MainActor in MemLog.shared.write(note: "foreground") }
        }
    }

    func mark(_ screen: String) {
        self.screen = screen
    }

    private func write(note: String) {
        var stats = malloc_statistics_t()
        malloc_zone_statistics(nil, &stats)
        let state: String
        switch UIApplication.shared.applicationState {
        case .active: state = "active"
        case .inactive: state = "inactive"
        default: state = "background"
        }
        let f = ISO8601DateFormatter()
        f.timeZone = .current
        let clean = screen.replacingOccurrences(of: ",", with: " ").replacingOccurrences(of: "\n", with: " ")
        let line = String(format: "%@,%@,%@,%.1f,%.1f,%.1f,%@\n", f.string(from: Date()), state, clean,
                          MemoryRow.footprintMB(), Double(stats.size_in_use) / 1_048_576, Double(stats.size_allocated) / 1_048_576, note)
        guard let h = try? FileHandle(forWritingTo: url) else { return }
        defer { try? h.close() }
        _ = try? h.seekToEnd()
        try? h.write(contentsOf: Data(line.utf8))
        if let size = try? h.offset(), size > 1_000_000 { trim() }
    }

    /// keep the newer half
    private func trim() {
        guard let s = try? String(contentsOf: url, encoding: .utf8) else { return }
        let lines = s.split(separator: "\n", omittingEmptySubsequences: false)
        let keep = [lines.first.map(String.init) ?? ""] + lines.suffix(lines.count / 2).map(String.init)
        try? keep.joined(separator: "\n").write(to: url, atomically: true, encoding: .utf8)
    }
}
