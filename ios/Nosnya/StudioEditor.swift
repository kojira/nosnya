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
    @State private var triplets = false
    private var step: Int { StudioTime.beat / (triplets ? 3 : 4) }
    @State private var octave = 4
    @State private var undo: [StudioScore] = []
    @State private var redo: [StudioScore] = []
    @State private var muted: Set<Int> = []
    @State private var hidden: Set<Int> = []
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
                Picker("入力グリッド", selection: $triplets) {
                    Text("通常").tag(false)
                    Text("三連符").tag(true)
                }.pickerStyle(.segmented).frame(width: 144)
            }
            transport
            trackControls
            barControls
            PianoRoll(step: step, tracks: score.tracks, selected: track, hidden: hidden, bars: score.bars, bar: bar, octave: octave, tap: tap, stretch: stretch)
            Text(hidden.contains(track) ? L("非表示のトラックです") : locked ? L("元のトラックは試聴のみです") : L("タップで入力・削除、右端をドラッグで長さを変更"))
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
            HStack(spacing: 4) {
                ForEach(score.tracks.indices, id: \.self) { i in
                    layerButton(i)
                }
                if score.tracks.count < 4 {
                    Button {
                        checkpoint(); draft.score.tracks.append(StudioTrack()); track = score.tracks.count - 1
                    } label: { Image(systemName: "plus").frame(width: 32, height: 36) }
                    .accessibilityLabel("トラックを追加")
                }
            }
            HStack {
                Button {
                    if !hidden.insert(track).inserted { hidden.remove(track) }
                } label: {
                    Image(systemName: hidden.contains(track) ? "eye.slash" : "eye").frame(width: 32, height: 36)
                }.accessibilityLabel(hidden.contains(track) ? L("トラックを表示") : L("トラックを隠す"))
                Button {
                    if !muted.insert(track).inserted { muted.remove(track) }
                    if playing { play() }
                } label: {
                    Image(systemName: muted.contains(track) ? "speaker.slash.fill" : "speaker.wave.2").frame(width: 32, height: 36)
                }.accessibilityLabel(muted.contains(track) ? L("ミュートを解除") : L("ミュート"))
                Picker("音色", selection: $draft.score.tracks[track].wave) {
                    Text("矩形波").tag("square"); Text("三角波").tag("triangle"); Text("正弦波").tag("sine")
                    Text("のこぎり波").tag("sawtooth"); Text("ノイズ").tag("noise")
                }.disabled(locked)
                Slider(value: $draft.score.tracks[track].volume, in: 0.01...0.3, step: 0.01).accessibilityLabel("音量")
                    .disabled(locked)
            }
        }
    }

    private func layerButton(_ i: Int) -> some View {
        let color = layerColors[i]
        let selected = track == i
        let name = switch score.tracks[i].wave {
        case "triangle": L("三角波")
        case "sine": L("正弦波")
        case "sawtooth": L("のこぎり波")
        case "noise": L("ノイズ")
        default: L("矩形波")
        }
        return Button { track = i } label: {
            VStack(spacing: 1) {
                HStack(spacing: 3) {
                    Text(String(i + 1)).bold()
                    if i < score.locked { Image(systemName: "lock.fill") }
                    if hidden.contains(i) { Image(systemName: "eye.slash") }
                    if muted.contains(i) { Image(systemName: "speaker.slash.fill") }
                }
                Text(name).lineLimit(1).minimumScaleFactor(0.7)
            }
            .font(.caption).foregroundStyle(.primary)
            .frame(maxWidth: .infinity, minHeight: 40)
            .background(color.opacity(selected ? 0.28 : 0.08), in: RoundedRectangle(cornerRadius: 8))
            .overlay(RoundedRectangle(cornerRadius: 8).strokeBorder(color, lineWidth: selected ? 3 : 1))
        }.buttonStyle(.plain).accessibilityAddTraits(selected ? .isSelected : [])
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
        hidden = hidden.filter { $0 < old.tracks.count }
        muted = muted.filter { $0 < old.tracks.count }
    }
    private func appendBar(copy: Bool) {
        checkpoint()
        let first = bar * StudioTime.bar, target = score.bars * StudioTime.bar
        if copy {
            for i in score.locked..<score.tracks.count {
                let copied = score.tracks[i].notes.filter { $0.start >= first && $0.start < first + StudioTime.bar }.map {
                    StudioNote(start: target + $0.start - first, length: min($0.length, first + StudioTime.bar - $0.start), pitch: $0.pitch)
                }
                draft.score.tracks[i].notes.append(contentsOf: copied)
            }
        }
        draft.score.bars += 1; bar = score.bars - 1
    }
    private func tap(_ position: Int, _ pitch: String) {
        guard !locked else { return }; checkpoint()
        // Hit-test the actual note, not the grid cell: the other grid can straddle it.
        if current.notes.contains(where: { $0.pitch == pitch && ($0.start..<$0.end).contains(position) }) {
            draft.score.tracks[track].replace(position..<(position + 1), with: [])
            return
        }
        let tick = position / step * step
        let note = StudioNote(start: tick, length: step, pitch: pitch)
        draft.score.tracks[track].replace(tick..<note.end, with: [note])
        play(note: tick)
    }
    private func stretch(_ note: StudioNote) {
        guard !locked else { return }; checkpoint()
        draft.score.tracks[track].replace(note.start..<note.end, with: [note])
    }
    private func stop() { if playing { player.stop() } }
    private func play(note: Int? = nil) {
        stop()
        let range = note.map { $0..<($0 + step) } ?? (loop ? (bar * StudioTime.bar)..<((max(bar, through) + 1) * StudioTime.bar) : 0..<(score.bars * StudioTime.bar))
        let silent = note == nil ? muted : Set(score.tracks.indices.filter { $0 != track })
        guard let wire = score.wire(preview: range, muted: silent, repeatSelection: loop && note == nil), let audio = auditionScore(score: wire) else { return }
        do { try player.play(audio, token: token, mixWithOthers: note != nil) } catch { message = L("曲を再生できません：%@", error.localizedDescription) }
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

private let layerColors: [Color] = [.blue, .orange, .green, .purple]

private struct PianoRoll: View {
    let step: Int
    let tracks: [StudioTrack]
    let selected: Int
    let hidden: Set<Int>
    let bars: Int
    @GestureState private var preview: StudioNote?
    private var track: StudioTrack { tracks[selected] }
    let bar: Int
    let octave: Int
    let tap: (Int, String) -> Void
    let stretch: (StudioNote) -> Void
    private let names = ["B", "A#", "A", "G#", "G", "F#", "F", "E", "D#", "D", "C#", "C"]
    var body: some View {
        GeometryReader { geo in
            let height = geo.size.height / CGFloat(names.count)
            let width = max(1, (geo.size.width - 30) / CGFloat(StudioTime.bar))
            let first = bar * StudioTime.bar
            ZStack(alignment: .topLeading) {
                ForEach(names.indices, id: \.self) { row in
                    HStack(spacing: 0) {
                        Text(names[row]).font(.caption.monospaced()).frame(width: 30)
                        ForEach(0..<(StudioTime.bar / step), id: \.self) { col in
                            Rectangle().fill(Color.secondary.opacity(col * step % StudioTime.beat == 0 ? 0.24 : 0.09))
                                .border(Color.secondary.opacity(0.16)).frame(width: width * CGFloat(step), height: height)
                        }
                    }.offset(y: CGFloat(row) * height)
                }
                Canvas { context, _ in
                    // Give simultaneous voices stable bands, even when a note spans several ticks.
                    let visible = tracks.indices.filter { !hidden.contains($0) }
                    let notes = visible.map { i in
                        var voice = tracks[i]
                        if i == selected, let preview { voice.replace(preview.start..<preview.end, with: [preview]) }
                        return voice.notes.filter { $0.start < first + StudioTime.bar && $0.end > first }
                    }
                    for (lane, i) in visible.enumerated() {
                        for n in notes[lane] {
                            guard let row = names.firstIndex(where: { $0 + String(octave) == n.pitch }) else { continue }
                            let overlaps = notes.indices.contains { other in
                                other != lane && notes[other].contains { $0.pitch == n.pitch && $0.start < n.end && $0.end > n.start }
                            }
                            let band = height / CGFloat(overlaps ? visible.count : 1)
                            let rect = CGRect(x: 30 + CGFloat(max(0, n.start - first)) * width,
                                              y: CGFloat(row) * height + (overlaps ? CGFloat(lane) * band : 0) + 0.5,
                                              width: CGFloat(min(n.end, first + StudioTime.bar) - max(first, n.start)) * width - 1,
                                              height: max(1, band - 1))
                            let color = layerColors[i].opacity(selected == i ? 1 : 0.5)
                            context.fill(Path(roundedRect: rect, cornerRadius: min(4, band / 3)), with: .color(color))
                            if selected == i && n.end <= first + StudioTime.bar {
                                let h = min(12, rect.height * 0.65)
                                context.fill(Path(CGRect(x: rect.maxX - 5, y: rect.midY - h / 2, width: 2, height: h)), with: .color(.white))
                            }
                        }
                    }
                }
            }
            // Offsets move the rows visually without increasing the stack's hit area.
            .frame(width: geo.size.width, height: height * CGFloat(names.count), alignment: .topLeading)
            .contentShape(Rectangle())
            .highPriorityGesture(DragGesture(minimumDistance: 0)
                .updating($preview) { gesture, state, _ in
                    state = resized(gesture, width: width, height: height)
                }
                .onEnded { gesture in
                    guard !hidden.contains(selected), track.lockedJSON == nil else { return }
                    if let note = resized(gesture, width: width, height: height) {
                        stretch(note)
                    } else if abs(gesture.translation.width) < 10, abs(gesture.translation.height) < 10,
                              let (tick, pitch) = cell(at: gesture.startLocation, width: width, height: height) {
                        tap(tick, pitch)
                    }
                })
        }
    }

    // Preview and commit use the same snapped end. Gesture cancellation drops only the preview.
    private func resized(_ gesture: DragGesture.Value, width: CGFloat, height: CGFloat) -> StudioNote? {
        let dx = abs(gesture.translation.width)
        guard !hidden.contains(selected), track.lockedJSON == nil, dx >= 10, dx > abs(gesture.translation.height),
              let (tick, pitch) = cell(at: gesture.startLocation, width: width, height: height),
              var note = track.notes.first(where: { $0.pitch == pitch && tick >= max($0.start, $0.end - step) && tick < $0.end }) else { return nil }
        let end = bar * StudioTime.bar + Int(((gesture.location.x - 30) / (width * CGFloat(step))).rounded()) * step
        let length = max(step - note.start % step, min(end - note.start, bars * StudioTime.bar - note.start, StudioTime.maxStep))
        guard length != note.length else { return nil }
        note.length = length
        return note
    }

    private func cell(at point: CGPoint, width: CGFloat, height: CGFloat) -> (Int, String)? {
        let x = (point.x - 30) / width, y = point.y / height
        guard (0..<CGFloat(StudioTime.bar)).contains(x), (0..<CGFloat(names.count)).contains(y) else { return nil }
        return (bar * StudioTime.bar + Int(x), names[Int(y)] + String(octave))
    }
}
