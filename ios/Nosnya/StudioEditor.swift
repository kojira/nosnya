import SwiftUI

struct StudioEditor: View {
    let owner: String
    @State var draft: StudioDraft
    @EnvironmentObject private var model: AppModel
    @Environment(\.scenePhase) private var phase
    @Environment(\.dismiss) private var dismiss
    @ObservedObject private var player = SongPlayer.shared
    @State private var token = UUID().uuidString
    @State private var track = 0
    @State private var bar = 0
    @State private var octave = 4
    @State private var undo: [StudioScore] = []
    @State private var redo: [StudioScore] = []
    @State private var muted: Set<Int> = []
    @State private var loop = false
    @State private var through = 0
    @State private var sending = false
    @State private var message: String?
    @State private var showSettings = false
    @State private var confirm = false
    private var score: StudioScore { draft.score }
    private var locked: Bool { track < score.locked }
    private var playing: Bool { player.owner == token }
    private var current: StudioTrack { score.tracks[track] }
    private var canPublish: Bool {
        !score.title.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && score.title.unicodeScalars.count <= 64 &&
        score.tracks.dropFirst(score.locked).contains { !$0.notes.isEmpty } && model.engine.signerKind() != "readonly"
    }

    var body: some View {
        VStack(spacing: 6) {
            HStack {
                if let id = draft.art { StudioArtPreview(id: id) }
                Button { showSettings = true } label: {
                HStack {
                    Text(score.title.isEmpty ? L("曲名") : score.title).lineLimit(1)
                    Spacer()
                    Label("設定", systemImage: "slider.horizontal.3")
                }.frame(minHeight: 32).contentShape(Rectangle())
            }
            }
            transport
            trackControls
            barControls
            PianoRoll(track: current, bar: bar, octave: octave, tap: tap, stretch: stretch)
            Text(locked ? L("元のトラックは試聴のみです") : L("タップで入力・削除、右端をドラッグで長さを変更"))
                .font(.caption).foregroundStyle(.secondary)
            if let message { Text(message).font(.callout).lineLimit(2) }
        }
        .padding(.horizontal, 10).padding(.vertical, 6)
        .sheet(isPresented: $showSettings) { settings }
        .disabled(sending)
        .navigationTitle("作曲").navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .cancellationAction) { Button("完了") { dismiss() }.disabled(sending) }
            ToolbarItem(placement: .confirmationAction) {
                if sending { ProgressView() } else { Button("公開") { confirm = true }.disabled(!canPublish) }
            }
        }
        .confirmationDialog("この曲を公開しますか？", isPresented: $confirm, titleVisibility: .visible) {
            Button(score.previous == nil ? L("公開") : L("公開版を更新")) { publish() }
        }
        .interactiveDismissDisabled(sending)
        .onAppear { track = score.locked }
        .onChange(of: score) { _, _ in save() }
        .onChange(of: phase) { _, p in if p != .active { stop() } }
        .onDisappear { stop() }
    }

    private var settings: some View {
        NavigationStack {
            Form {
                TextField("曲名", text: $draft.score.title)
                Toggle("選んだ小節をループ", isOn: $loop)
                if loop {
                    Stepper(L("%@ 小節目まで", max(bar, through) + 1), value: Binding(get: { max(bar, through) }, set: { through = $0 }), in: bar...(score.bars - 1))
                }
                Toggle("公開曲をループ再生", isOn: $draft.score.looping)
                if score.parent == nil { Toggle("コラボを許可", isOn: $draft.score.collab) }
                Text("ミュートと小節の選択は試聴専用です。公開と共有は別の操作です。")
                    .font(.caption).foregroundStyle(.secondary)
            }
            .navigationTitle("設定").navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) { Button("完了") { showSettings = false } }
            }
        }
    }

    private var transport: some View {
        HStack {
            Button { if playing { stop() } else { play() } } label: {
                Image(systemName: playing ? "stop.circle.fill" : "play.circle.fill").font(.title)
            }.accessibilityLabel(playing ? L("曲を停止") : L("曲を再生"))
            Button { if let old = undo.popLast() { redo.append(score); restore(old) } } label: { Image(systemName: "arrow.uturn.backward") }.disabled(undo.isEmpty)
            Button { if let old = redo.popLast() { undo.append(score); restore(old) } } label: { Image(systemName: "arrow.uturn.forward") }.disabled(redo.isEmpty)
            Spacer()
            Stepper("\(score.bpm) BPM", value: $draft.score.bpm, in: 40...300).disabled(score.parent != nil)
        }
    }

    private var trackControls: some View {
        VStack {
            HStack {
                Picker("トラック", selection: $track) {
                    ForEach(score.tracks.indices, id: \.self) { i in
                        Text((i < score.locked ? "🔒" : "") + String(i + 1)).tag(i)
                    }
                }.pickerStyle(.segmented)
                Button { checkpoint(); draft.score.tracks.append(StudioTrack()); track = score.tracks.count - 1 } label: { Image(systemName: "plus") }
                    .disabled(score.tracks.count >= 4).accessibilityLabel("トラックを追加")
                Button {
                    if !muted.insert(track).inserted { muted.remove(track) }
                    if playing { play() }
                } label: { Image(systemName: muted.contains(track) ? "speaker.slash.fill" : "speaker.wave.2") }.accessibilityLabel("ミュート")
            }
            HStack {
                Picker("音色", selection: $draft.score.tracks[track].wave) {
                    Text("矩形波").tag("square"); Text("三角波").tag("triangle"); Text("正弦波").tag("sine")
                    Text("のこぎり波").tag("sawtooth"); Text("ノイズ").tag("noise")
                }
                Slider(value: $draft.score.tracks[track].volume, in: 0.01...0.3, step: 0.01).accessibilityLabel("音量")
            }.disabled(locked)
        }
    }

    private var barControls: some View {
        HStack {
            Stepper("\(bar + 1)/\(score.bars)", value: $bar, in: 0...(score.bars - 1))
            Menu {
                Button("空の小節を追加") { appendBar(copy: false) }
                Button("この小節を末尾にコピー") { appendBar(copy: true) }
            } label: { Image(systemName: "plus.square.on.square") }.disabled(score.bars >= 64)
            Stepper("C\(octave)", value: $octave, in: 1...8)
        }.font(.subheadline.monospacedDigit())
    }

    private func checkpoint() {
        stop(); undo.append(score); if undo.count > 40 { undo.removeFirst() }; redo.removeAll()
    }
    private func restore(_ old: StudioScore) {
        stop(); track = min(track, old.tracks.count - 1); bar = min(bar, old.bars - 1)
        through = min(through, old.bars - 1); draft.score = old
        muted = muted.filter { $0 < old.tracks.count }
    }
    private func appendBar(copy: Bool) {
        checkpoint()
        let first = bar * 16, target = score.bars * 16
        if copy {
            for i in score.locked..<score.tracks.count {
                let copied = score.tracks[i].notes.filter { $0.start >= first && $0.start < first + 16 }.map {
                    StudioNote(start: target + $0.start - first, length: min($0.length, first + 16 - $0.start), pitch: $0.pitch)
                }
                draft.score.tracks[i].notes.append(contentsOf: copied)
            }
        }
        draft.score.bars += 1; bar = score.bars - 1
    }
    private func tap(_ tick: Int, _ pitch: String) {
        guard !locked else { return }; checkpoint()
        let erase = current.notes.contains { $0.pitch == pitch && ($0.start..<$0.end).contains(tick) }
        let note = StudioNote(start: tick, length: 1, pitch: pitch)
        draft.score.tracks[track].replace(tick..<(tick + 1), with: erase ? [] : [note])
        if !erase { play(note: tick) }
    }
    private func stretch(_ note: StudioNote, _ end: Int) {
        guard !locked else { return }; checkpoint()
        var updated = note; updated.length = max(1, min(end - note.start, score.bars * 16 - note.start, 128))
        draft.score.tracks[track].replace(note.start..<updated.end, with: [updated])
    }
    private func stop() { if playing { player.stop() } }
    private func play(note: Int? = nil) {
        stop()
        let range = note.map { $0..<($0 + 1) } ?? (loop ? (bar * 16)..<((max(bar, through) + 1) * 16) : 0..<(score.bars * 16))
        let silent = note == nil ? muted : Set(score.tracks.indices.filter { $0 != track })
        guard let wire = score.wire(preview: range, muted: silent, repeatSelection: loop && note == nil), let audio = auditionScore(score: wire) else { return }
        do { try player.play(audio, token: token) } catch { message = L("曲を再生できません：%@", error.localizedDescription) }
    }
    private func save() {
        draft.modified = Date()
        do { try draft.save(owner) } catch { message = L("下書きを保存できませんでした") }
    }
    private func publish() {
        guard !sending, canPublish, let wire = score.wire() else { return }
        stop(); sending = true
        let engine = model.engine, song = score, account = owner, artwork = draft.art
        Task {
            defer { sending = false }
            do {
                let id = try await Task.detached {
                    try engine.publishScoreWithArt(owner: account, d: song.id, previous: song.previous, score: wire, parent: song.parent, art: artwork)
                }.value
                undo.removeAll(); redo.removeAll(); draft.score.previous = id; message = L("公開を送信しました")
            } catch { message = L("公開できませんでした。通信、最新版、コラボ許可、曲のサイズを確認してください。") }
        }
    }
}

private struct PianoRoll: View {
    let track: StudioTrack
    let bar: Int
    let octave: Int
    let tap: (Int, String) -> Void
    let stretch: (StudioNote, Int) -> Void
    private let names = ["B", "A#", "A", "G#", "G", "F#", "F", "E", "D#", "D", "C#", "C"]
    var body: some View {
        GeometryReader { geo in
            let height = geo.size.height / CGFloat(names.count)
            let width = max(1, (geo.size.width - 30) / 16)
            let first = bar * 16
            ZStack(alignment: .topLeading) {
                ForEach(names.indices, id: \.self) { row in
                    HStack(spacing: 0) {
                        Text(names[row]).font(.caption.monospaced()).frame(width: 30)
                        ForEach(0..<16, id: \.self) { col in
                            Rectangle().fill(Color.secondary.opacity(col % 4 == 0 ? 0.24 : 0.09))
                                .border(Color.secondary.opacity(0.16)).frame(width: width, height: height)
                        }
                    }.offset(y: CGFloat(row) * height)
                }
                ForEach(track.notes, id: \.start) { n in
                    if n.start < first + 16, n.end > first, let row = names.firstIndex(where: { $0 + String(octave) == n.pitch }) {
                        RoundedRectangle(cornerRadius: 4).fill(Theme.accent)
                            .frame(width: max(1, CGFloat(min(n.end, first + 16) - max(first, n.start)) * width - 1), height: max(1, height - 2))
                            .overlay(alignment: .trailing) { Capsule().fill(.white).frame(width: 2, height: min(12, height * 0.6)).padding(3) }
                            .offset(x: 30 + CGFloat(max(0, n.start - first)) * width, y: CGFloat(row) * height + 1)
                    }
                }
            }
            // Offsets move the rows visually without increasing the stack's hit area.
            .frame(width: geo.size.width, height: height * CGFloat(names.count), alignment: .topLeading)
            .contentShape(Rectangle())
            .highPriorityGesture(DragGesture(minimumDistance: 0).onEnded { g in
                guard track.lockedJSON == nil, let (tick, pitch) = cell(at: g.startLocation, width: width, height: height) else { return }
                let dx = abs(g.translation.width), dy = abs(g.translation.height)
                if dx < 10 && dy < 10 {
                    tap(tick, pitch)
                } else if dx > dy, let note = track.notes.first(where: { $0.pitch == pitch && tick == $0.end - 1 }) {
                    stretch(note, first + Int(((g.location.x - 30) / width).rounded()))
                }
            })
        }
    }

    private func cell(at point: CGPoint, width: CGFloat, height: CGFloat) -> (Int, String)? {
        let x = (point.x - 30) / width, y = point.y / height
        guard (0..<16).contains(x), (0..<CGFloat(names.count)).contains(y) else { return nil }
        return (bar * 16 + Int(x), names[Int(y)] + String(octave))
    }
}
