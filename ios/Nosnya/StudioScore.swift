import Foundation

/// Integer ticks are the common subdivision for straight and triplet input.
enum StudioTime {
    static let beat = 12
    static let bar = beat * 4
    static let maxStep = beat * 32
}

/// A track has one voice, as in sfx-song v1.
struct StudioNote: Codable, Equatable {
    var start: Int
    var length: Int
    var pitch: String
    var end: Int { start + length }
}

extension StudioNote {
    private enum CodingKeys: String, CodingKey { case start = "startTick", length = "lengthTicks", pitch }
    private enum LegacyKeys: String, CodingKey { case start, length }

    // Drafts before triplet support stored sixteenths. Separate keys prevent double migration.
    init(from decoder: Decoder) throws {
        let data = try decoder.container(keyedBy: CodingKeys.self)
        pitch = try data.decode(String.self, forKey: .pitch)
        let legacy = try decoder.container(keyedBy: LegacyKeys.self)
        let old = !data.contains(.start) && !data.contains(.length)
        let offset = try old ? legacy.decode(Int.self, forKey: .start) : data.decode(Int.self, forKey: .start)
        let duration = try old ? legacy.decode(Int.self, forKey: .length) : data.decode(Int.self, forKey: .length)
        let scale = old ? StudioTime.beat / 4 : 1
        guard (0..<(64 * StudioTime.bar / scale)).contains(offset),
              (1...(StudioTime.maxStep / scale)).contains(duration) else {
            throw DecodingError.dataCorruptedError(forKey: .length, in: data, debugDescription: "Invalid note timing")
        }
        start = offset * scale
        length = duration * scale
    }
}

struct StudioTrack: Codable, Equatable {
    var wave = "square"
    var volume = 0.15
    var notes: [StudioNote] = []
    /// Retain the exact step boundaries, including rests, of signed ancestor tracks.
    var lockedJSON: Data?

    mutating func replace(_ interval: Range<Int>, with inserted: [StudioNote]) {
        guard lockedJSON == nil else { return }
        notes.removeAll { interval.overlaps($0.start..<$0.end) }
        notes.append(contentsOf: inserted)
        notes.sort { $0.start < $1.start }
    }

    func wire(_ range: Range<Int>, preview: Bool) -> [String: Any] {
        if !preview, let lockedJSON, let raw = try? JSONSerialization.jsonObject(with: lockedJSON) as? [String: Any] { return raw }
        var steps: [[Any]] = []
        var cursor = range.lowerBound
        func rest(to tick: Int) {
            while cursor < tick {
                let n = min(StudioTime.maxStep, tick - cursor)
                steps.append([0, Double(n) / Double(StudioTime.beat)])
                cursor += n
            }
        }
        for note in notes where range.overlaps(note.start..<note.end) {
            rest(to: note.start)
            let end = min(range.upperBound, note.end)
            steps.append([note.pitch, Double(end - cursor) / Double(StudioTime.beat)])
            cursor = end
        }
        rest(to: range.upperBound)
        return ["wave": wave, "volume": volume, "steps": steps]
    }
}

/// A pinned drawing version shown from the start of `bar` until the next scene.
struct StudioScene: Codable, Equatable {
    var art: String
    var bar: Int
}

/// One timed lyrics line (JP-08): shown from `beat` until the next line; empty text clears.
struct StudioLyric: Codable, Equatable {
    var beat: Double
    var text: String
}

struct StudioScore: Codable, Equatable, Identifiable {
    static let maxScenes = 8
    static let maxLyrics = 500
    static let maxLyricCharacters = 200
    var id = "sfx-song/" + UUID().uuidString.lowercased()
    var previous: String?
    var parent: String?
    var title = ""
    /// The root's value as written; a fork cannot change it.
    var bpm = 120.0
    var collab = true
    var looping = false
    var tracks = [StudioTrack()]
    var bars = 1
    /// Ordered by bar, at most one scene per bar.
    var scenes: [StudioScene] = []
    /// Space-separated tag input; normalized to `t` tags when publishing.
    var tagText = ""
    /// Timed lyrics, beats rising from 0 (JP-08).
    var lyrics: [StudioLyric] = []
    var locked: Int { tracks.prefix { $0.lockedJSON != nil }.count }
    /// A fork may publish lyrics alone, without a track of its own (JP-08).
    var hasNewContent: Bool {
        tracks.dropFirst(locked).contains { !$0.notes.isEmpty } || (parent != nil && !lyrics.isEmpty)
    }
    /// The lyrics are within JP-08's limits for this score's length.
    var lyricsPublishable: Bool {
        lyrics.count <= Self.maxLyrics && zip(lyrics, lyrics.dropFirst()).allSatisfy { $0.beat < $1.beat }
            && lyrics.allSatisfy { $0.beat >= 0 && $0.beat <= Double(bars * 4) && $0.text.count <= Self.maxLyricCharacters
                && !$0.text.unicodeScalars.contains { CharacterSet.controlCharacters.contains($0) } }
    }

    /// The studio can show and edit a song only when every note is a studio pitch
    /// (C1...B8, equal temperament) on the 1/12-beat grid. Other songs still play.
    static func open(_ history: [StudioVersion], fork: Bool) -> StudioScore? {
        guard let last = history.last, !last.detached || !fork,
              let body = try? JSONSerialization.jsonObject(with: Data(last.score.utf8)) as? [String: Any],
              let source = body["tracks"] as? [[String: Any]], let bpm = body["bpm"] as? Double, !source.isEmpty else { return nil }
        let base = fork ? last : history.dropLast().last
        guard source.count - Int(base?.count ?? 0) <= (fork ? 0 : 4) else { return nil }
        var score = StudioScore(parent: base?.signed, title: last.title, bpm: bpm, collab: !fork && last.allowed,
                                looping: body["loop"] as? Bool ?? false, tracks: [])
        if !fork {
            score.id = last.identifier; score.previous = last.id; score.tagText = last.tags.joined(separator: " ")
            // only this version's own lyrics; lyrics shown from a version below stay there
            if last.lyricist == last.owner, let lines = body["lyrics"] as? [[Any]] {
                score.lyrics = lines.compactMap { l in
                    guard l.count == 2, let beat = l[0] as? Double, let text = l[1] as? String else { return nil }
                    return StudioLyric(beat: beat, text: text)
                }
            }
        }
        for (index, row) in source.enumerated() {
            guard let wave = row["wave"] as? String, let volume = row["volume"] as? Double,
                  let steps = row["steps"] as? [[Any]] else { return nil }
            var track = StudioTrack(wave: wave, volume: volume)
            var tick = 0
            for step in steps {
                guard step.count == 2, let beats = step[1] as? Double, beats.isFinite, beats > 0, beats <= 32 else { return nil }
                let scaled = beats * Double(StudioTime.beat)
                let n = Int(scaled.rounded())
                guard n > 0, abs(scaled - Double(n)) <= 1e-9 else { return nil }
                if let pitch = step[0] as? String {
                    track.notes.append(StudioNote(start: tick, length: n, pitch: pitch))
                } else if let hz = step[0] as? Double, hz != 0 {
                    // Noise hits are `1`; they sit on the C4 row.
                    let name: String? = wave == "noise" ? "C4" : studioPitchName(hz: hz)
                    guard hz > 0, let pitch = name, studioRange(pitch) else { return nil }
                    track.notes.append(StudioNote(start: tick, length: n, pitch: pitch))
                }
                tick += n
            }
            guard tick <= 64 * StudioTime.bar else { return nil }
            score.bars = max(score.bars, (tick + StudioTime.bar - 1) / StudioTime.bar)
            if index < Int(base?.count ?? 0) { track.lockedJSON = try? JSONSerialization.data(withJSONObject: row) }
            score.tracks.append(track)
        }
        // a fork, or a lyrics-only fork being edited, gets a track to write into
        if fork || score.locked == score.tracks.count { score.tracks.append(StudioTrack()) }
        return score
    }

    func wire(preview: Range<Int>? = nil, muted: Set<Int> = [], repeatSelection: Bool = false) -> String? {
        let rows = tracks.enumerated().compactMap { i, track -> [String: Any]? in
            if preview != nil && muted.contains(i) { return nil }
            // a fork does not publish an added track left empty (lyrics only)
            if preview == nil && parent != nil && track.lockedJSON == nil && track.notes.isEmpty { return nil }
            return track.wire(preview ?? 0..<(bars * StudioTime.bar), preview: preview != nil)
        }
        var body: [String: Any] = ["version": 1, "title": title, "bpm": bpm, "loop": preview == nil ? looping : repeatSelection,
                                    "collab": collab, "tracks": rows]
        if !lyrics.isEmpty { body["lyrics"] = lyrics.map { [$0.beat, $0.text] as [Any] } }
        guard !rows.isEmpty, let data = try? JSONSerialization.data(withJSONObject: body) else { return nil }
        return String(data: data, encoding: .utf8)
    }
}

/// Rows of the piano roll: octaves 1 to 8.
private func studioRange(_ name: String) -> Bool {
    Int(String(name.drop { !$0.isNumber && $0 != "-" })).map { (1...8).contains($0) } ?? false
}

extension StudioScore {
    private enum CodingKeys: String, CodingKey { case id, previous, parent, title, bpm, collab, looping, tracks, bars, scenes, tagText, lyrics }

    // Drafts saved before scenes, tags or lyrics have no "scenes", "tagText" or "lyrics" key.
    init(from decoder: Decoder) throws {
        let data = try decoder.container(keyedBy: CodingKeys.self)
        self.init()
        id = try data.decode(String.self, forKey: .id)
        previous = try data.decodeIfPresent(String.self, forKey: .previous)
        parent = try data.decodeIfPresent(String.self, forKey: .parent)
        title = try data.decode(String.self, forKey: .title)
        bpm = try data.decode(Double.self, forKey: .bpm)
        collab = try data.decode(Bool.self, forKey: .collab)
        looping = try data.decode(Bool.self, forKey: .looping)
        tracks = try data.decode([StudioTrack].self, forKey: .tracks)
        bars = try data.decode(Int.self, forKey: .bars)
        scenes = try data.decodeIfPresent([StudioScene].self, forKey: .scenes) ?? []
        tagText = try data.decodeIfPresent(String.self, forKey: .tagText) ?? ""
        lyrics = try data.decodeIfPresent([StudioLyric].self, forKey: .lyrics) ?? []
    }
}

/// Only locally generated UUIDs are used as file names, never relay-supplied identifiers.
struct StudioDraft: Codable, Identifiable {
    var id = UUID()
    var score: StudioScore
    var modified = Date()
    private static func folder(_ owner: String) -> URL {
        URL.applicationSupportDirectory.appending(path: "Scores").appending(path: owner)
    }
    func save(_ owner: String) throws {
        let dir = Self.folder(owner)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        // readable again after the first unlock: saving in the background must not fail on a locked phone
        try JSONEncoder().encode(self).write(to: dir.appending(path: id.uuidString), options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])
    }
    static func load(_ owner: String, id: UUID) -> Self? {
        try? JSONDecoder().decode(Self.self, from: Data(contentsOf: folder(owner).appending(path: id.uuidString)))
    }

    /// The draft open in the editor, so that it opens again when the system
    /// ended the app in the background: "<owner>/<id>", cleared when the editor closes.
    private static let openKey = "studioOpenDraft"
    static func markOpen(_ owner: String, id: UUID?) {
        if let id { UserDefaults.standard.set("\(owner)/\(id.uuidString)", forKey: openKey) }
        else { UserDefaults.standard.removeObject(forKey: openKey) }
    }
    /// The draft that was open when the app last ended, for this account.
    static func reopened(_ owner: String) -> Self? {
        guard !owner.isEmpty, let mark = UserDefaults.standard.string(forKey: openKey) else { return nil }
        let parts = mark.split(separator: "/")
        guard parts.count == 2, parts[0] == owner, let id = UUID(uuidString: String(parts[1])) else { return nil }
        return load(owner, id: id)
    }
    static func load(_ owner: String) -> [Self] {
        let files = try? FileManager.default.contentsOfDirectory(at: folder(owner), includingPropertiesForKeys: nil)
        return (files ?? []).compactMap { url in
            try? JSONDecoder().decode(Self.self, from: Data(contentsOf: url))
        }.sorted { $0.modified > $1.modified }
    }
    func remove(_ owner: String) throws {
        try FileManager.default.removeItem(at: Self.folder(owner).appending(path: id.uuidString))
    }
}

extension StudioDraft {
    private enum CodingKeys: String, CodingKey { case id, score, modified }
    private enum LegacyKeys: String, CodingKey { case art }

    // Drafts before scenes kept one drawing beside the score; it becomes the first-bar scene.
    init(from decoder: Decoder) throws {
        let data = try decoder.container(keyedBy: CodingKeys.self)
        id = try data.decode(UUID.self, forKey: .id)
        score = try data.decode(StudioScore.self, forKey: .score)
        modified = try data.decode(Date.self, forKey: .modified)
        if score.scenes.isEmpty, let art = try decoder.container(keyedBy: LegacyKeys.self).decodeIfPresent(String.self, forKey: .art) {
            score.scenes = [StudioScene(art: art, bar: 0)]
        }
    }
}
