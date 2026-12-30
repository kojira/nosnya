// When the push settings are sent again (ios/Nosnya/PushRegistration.swift), on the Mac host.
import Foundation

var failures = 0
func check(_ ok: Bool, _ what: String, line: Int = #line) {
    if !ok { failures += 1; print("FAIL line \(line): \(what)") }
}

let suite = "nosnya-push-registration-\(UUID().uuidString)"
let start = Date(timeIntervalSince1970: 1_800_000_000)
func launch() -> PushRegistration { PushRegistration(prefs: UserDefaults(suiteName: suite)!) }
/// One launch: how many registrations it sends.
func sends(_ parts: [String], acked: Bool = true, reading: Bool = false, after: TimeInterval = 0) -> Int {
    let push = launch(), now = start.addingTimeInterval(after)
    let fingerprint = PushRegistration.fingerprint(parts)
    guard push.step(fingerprint, readingMutes: reading, declined: nil, now: now) == .send else { return 0 }
    push.forget()
    if acked { push.accept(fingerprint, now: now) }
    return 1
}
let same = ["service", "owner", "token", "ja", "mutes"]

check(sends(same) == 1, "first launch, or an update from a version that kept nothing")
check((0..<3).map { _ in sends(same) } == [0, 0, 0], "three launches, nothing changed")
for i in same.indices {
    var changed = same
    changed[i] += "x"
    check(sends(changed) == 1 && sends(changed) == 0, "\(same[i]) changed: once")
    check(sends(same) == 1, "\(same[i]) changed back: once")
}
check(sends(same, after: 7 * 86400 - 1) == 0, "just under seven days")
check(sends(same, after: 7 * 86400) == 1, "seven days")
check(sends(same, after: 7 * 86400 + 1) == 0, "and then not again")
check(sends(same) == 1, "accepted in the future: the clock was wrong")

check(sends(same + ["x"], acked: false) == 1, "sent, but the answer was lost")
check(sends(same + ["x"]) == 1, "sent again")
check(sends(same, acked: false) == 1 && sends(same + ["x"]) == 1, "the older one is forgotten before sending")

launch().forget()
check(launch().prefs.dictionary(forKey: "pushAccepted") == nil, "logout, another account or opt-out leaves nothing")
check(sends(same, reading: true) == 0, "mutes not read yet: wait")
check(sends(same) == 1, "and send once read")

let f = PushRegistration.fingerprint(["o", "secret-token"])
check(launch().step(f, readingMutes: false, declined: f) == .declined, "not signed: not asked again by itself")
check(launch().step(f, readingMutes: false, declined: "other") == .send, "other settings ask")
launch().accept(f)
check(!"\(launch().prefs.dictionary(forKey: "pushAccepted")!)".contains("secret-token") && f.count == 64, "only a hash is stored")
check(PushRegistration.fingerprint(["a\nb"]) != PushRegistration.fingerprint(["a", "b"]), "parts stay apart")

UserDefaults.standard.removePersistentDomain(forName: suite)
print(failures == 0 ? "push registration: ok" : "push registration: \(failures) failed")
exit(failures == 0 ? 0 : 1)
