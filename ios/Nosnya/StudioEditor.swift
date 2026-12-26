import SwiftUI

struct StudioEditor: View {
    let owner: String
    @State var draft: StudioDraft
    /// open the lyrics first (adding lyrics to someone else's song)
    var startWithLyrics = false
    @EnvironmentObject private var model: AppModel
    @Environment(\.scenePhase) private var phase
    @Environment(\.dismiss) private var dismiss
    @ObservedObject private var player = SongPlayer.shared
    @State private var token = UUID().uuidString
    @State private var track = 0
    /// tick at the roll's left edge; the view is one bar wide and can straddle two
    @State private var start = 0
    /// the bar at the roll's left edge
    private var bar: Int { start / StudioTime.bar }
    /// the whole song shrunk into the roll's place, instead of the roll
    @State private var overview = false
    @State private var triplets = false
    private var step: Int { StudioTime.beat / (triplets ? 3 : 4) }
    /// the piano roll's lowest row, in semitones from C0 (48 = C4)
    @State private var lowest = PianoRoll.defaultLowest
    /// while playing, the shown bar follows the playhead until the user picks a bar or scrolls
    @State private var following = true
    /// what is playing: ticks of the score, and the frames of one pass of them
    /// the BPM typed in, while the number is being edited
    @State private var bpmText: String?
    @FocusState private var bpmFocused: Bool
    @State private var playingRange: (ticks: Range<Int>, frames: UInt64, loops: Bool)?
    @State private var undo: [StudioScore] = []
    @State private var redo: [StudioScore] = []
    @State private var muted: Set<Int> = []
    @State private var hidden: Set<Int> = []
    @State private var loop = false
    @State private var through = 0
    @State private var sending = false
    @State private var message: String?
    @State private var showSettings = false
    @ProtectedChoice private var protected
    @State private var confirm = false
    @State private var showLyrics = false
    /// Bar whose scene is being chosen in the drawing picker.
    @State private var choosingScene: Int?
    private var score: StudioScore { draft.score }
    private var locked: Bool { track < score.locked }
    private var playing: Bool { player.owner == token }
    private var current: StudioTrack { score.tracks[track] }
    private var canPublish: Bool {
        !score.title.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && score.title.unicodeScalars.count <= 64 &&
        score.hasNewContent && score.lyricsPublishable && model.engine.signerKind() != "readonly"
    }

    var body: some View {
        VStack(spacing: 6) {
            HStack {
                Button { showSettings = true } label: {
                HStack {
                    Text(score.title.isEmpty ? L("曲名") : score.title).lineLimit(1)
                    Spacer()
                    Label("設定", systemImage: "slider.horizontal.3")
                }.frame(minHeight: 32).contentShape(Rectangle())
            }
                Button { stop(); showLyrics = true } label: {
                    Image(systemName: score.lyrics.isEmpty ? "text.bubble" : "text.bubble.fill").frame(minWidth: 32, minHeight: 32)
                }.accessibilityLabel(L("歌詞"))
                Picker("入力グリッド", selection: $triplets) {
                    Text("通常").tag(false)
                    Text("三連符").tag(true)
                }.pickerStyle(.segmented).frame(width: 144)
            }
            transport
            trackControls
            barControls
            SceneStrip(scenes: score.scenes, bars: score.bars, bar: bar, select: { following = false; show(bar: $0) },
                       choose: { choosingScene = $0 }, move: moveScene, remove: removeScene)
            Group {
                if overview {
                    SongOverview(tracks: score.tracks, selected: track, hidden: hidden, bars: score.bars) { tick, semitone in
                        // back to the roll around the tapped place
                        following = false
                        start = min((score.bars - 1) * StudioTime.bar, max(0, (tick - StudioTime.bar / 2) / step * step))
                        lowest = min(PianoRoll.lowestRange.upperBound, max(PianoRoll.lowestRange.lowerBound, semitone - PianoRoll.rows / 2))
                        overview = false
                    }
                } else {
                    PianoRoll(step: step, tracks: score.tracks, selected: track, hidden: hidden, bars: score.bars,
                              start: Binding(get: { start }, set: { following = false; start = $0 }), lowest: $lowest, tap: tap, stretch: stretch)
                }
            }
            .overlay { playhead }
            Text(overview ? L("タップした場所を表示") : hidden.contains(track) ? L("非表示のトラックです") : locked ? L("元のトラックは試聴のみです") : L("タップで入力・削除、右端をドラッグで長さを変更"))
                .font(.caption).foregroundStyle(.secondary)
            if !score.lyricsPublishable { Text("歌詞が曲より長いため公開できません。歌詞の時刻を直してください。").font(.caption).foregroundStyle(.red) }
            if let message { Text(message).font(.callout).lineLimit(2) }
            ProtectedChip(isOn: $protected)
        }
        .padding(.horizontal, 10).padding(.vertical, 6)
        // the BPM keyboard covers the roll instead of squeezing it
        .ignoresSafeArea(.keyboard)
        .sheet(isPresented: $showSettings) { settings }
        .sheet(isPresented: $showLyrics) { LyricsEditor(lyrics: $draft.score.lyrics, score: score) }
        .sheet(item: Binding(get: { choosingScene.map(SceneTarget.init) }, set: { choosingScene = $0?.bar })) { target in
            ScenePicker(owner: owner) { art in choosingScene = nil; setScene(art, at: target.bar) }
        }
        .disabled(sending)
        .showsToast(model)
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
        .onAppear { track = min(score.locked, score.tracks.count - 1); StudioDraft.markOpen(owner, id: draft.id) }
        .task {
            // a sheet cannot open while the editor itself is still being presented
            guard startWithLyrics else { return }
            try? await Task.sleep(for: .milliseconds(600))
            showLyrics = true
        }
        .onChange(of: score) { _, _ in save() }
        // leaving the app: save now, the system may end it while away
        .onChange(of: phase) { _, p in if p != .active { stop(); save() } }
        .onDisappear { stop(); StudioDraft.markOpen(owner, id: nil) }
    }

    private var settings: some View {
        NavigationStack {
            Form {
                TextField("曲名", text: $draft.score.title)
                Toggle("選んだ小節をループ", isOn: $loop)
                if loop {
                    Stepper(L("%@ 小節目まで", max(bar, through) + 1), value: Binding(get: { max(bar, through) }, set: { through = $0 }), in: bar...(score.bars - 1))
                }
                Section {
                    TextField("タグ（空白で区切る）", text: $draft.score.tagText).textInputAutocapitalization(.never).autocorrectionDisabled()
                } footer: { Text("タグは10個まで。公開後に変えるときは公開版を更新します。") }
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
            tempo.disabled(score.parent != nil)
        }
    }

    /// − 120 ＋: the number can be typed in; the buttons repeat while held.
    private var tempo: some View {
        HStack(spacing: 0) {
            iconButton("minus", L("テンポを下げる")) { draft.score.bpm = max(40, (score.bpm - 1).rounded()) }
                .disabled(score.bpm <= 40).buttonRepeatBehavior(.enabled)
            VStack(spacing: 0) {
                if bpmText != nil {
                    TextField("", text: Binding(get: { bpmText ?? "" }, set: { bpmText = $0 }))
                        .keyboardType(.numberPad).multilineTextAlignment(.center).focused($bpmFocused)
                        .frame(width: 44).onSubmit(commitBPM)
                } else {
                    Button { bpmText = score.bpm.formatted(); bpmFocused = true } label: {
                        Text(score.bpm.formatted()).frame(minWidth: 44)
                    }.accessibilityLabel(L("テンポ")).accessibilityValue("\(score.bpm.formatted()) BPM")
                }
                Text(verbatim: "BPM").font(.caption2).foregroundStyle(.secondary)
            }.font(.body.monospacedDigit())
            iconButton("plus", L("テンポを上げる")) { draft.score.bpm = min(300, (score.bpm + 1).rounded()) }
                .disabled(score.bpm >= 300).buttonRepeatBehavior(.enabled)
        }
        .groupBox()
        .onChange(of: bpmFocused) { _, focused in if !focused { commitBPM() } }
        .toolbar {
            if bpmText != nil {
                ToolbarItemGroup(placement: .keyboard) { Spacer(); Button("完了") { bpmFocused = false } }
            }
        }
    }

    /// The typed BPM, kept within 40...300; anything not a number leaves it as it was.
    private func commitBPM() {
        guard let text = bpmText else { return }
        bpmText = nil
        if let value = Double(text.trimmingCharacters(in: .whitespaces)), value.isFinite { draft.score.bpm = min(300, max(40, value.rounded())) }
    }

    private var trackControls: some View {
        VStack {
            HStack(spacing: 4) {
                ForEach(score.tracks.indices, id: \.self) { i in
                    layerButton(i)
                }
                // A version adds at most 4 tracks of its own (JP-03, JP-04).
                if score.tracks.count - score.locked < 4 {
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
        let color = layerColors[i % layerColors.count]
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
        HStack(spacing: 8) {
            // which bar is shown: arrows, so they are not mistaken for adding one
            HStack(spacing: 0) {
                // to the head of the bar at the left edge, or of the one before it
                iconButton("chevron.left", L("前の小節")) {
                    following = false; show(bar: start % StudioTime.bar == 0 ? bar - 1 : bar)
                }.disabled(start == 0)
                Text("\(bar + 1)/\(score.bars)").lineLimit(1).fixedSize()
                iconButton("chevron.right", L("次の小節")) { following = false; show(bar: bar + 1) }.disabled(bar >= score.bars - 1)
            }.groupBox()
            Menu {
                Button("空の小節を追加") { appendBar(copy: false) }
                Button("この小節を末尾にコピー") { appendBar(copy: true) }
            } label: { Image(systemName: "plus.rectangle").frame(minHeight: 22) }
                .buttonStyle(.bordered).disabled(score.bars >= 64).accessibilityLabel(L("小節を追加"))
            Button { overview.toggle() } label: {
                Image(systemName: overview ? "rectangle.arrowtriangle.2.inward" : "rectangle.arrowtriangle.2.outward").frame(minWidth: 32, minHeight: 32)
            }.accessibilityLabel(L("全体表示")).accessibilityAddTraits(overview ? .isSelected : [])
            Spacer(minLength: 4)
            HStack(spacing: 0) {
                // one semitone per press, repeating while held
                iconButton("chevron.down", L("半音下げる")) { lowest -= 1 }
                    .disabled(lowest <= PianoRoll.lowestRange.lowerBound).buttonRepeatBehavior(.enabled)
                Text(verbatim: "\(pianoNoteName(lowest))–\(pianoNoteName(lowest + PianoRoll.rows - 1))")
                    .lineLimit(1).fixedSize()
                iconButton("chevron.up", L("半音上げる")) { lowest += 1 }
                    .disabled(lowest >= PianoRoll.lowestRange.upperBound).buttonRepeatBehavior(.enabled)
            }.groupBox()
        }.font(.subheadline.monospacedDigit())
    }

    /// The playing position as a thin line over the piano roll (or the whole song);
    /// the roll shows the playing bar until the user picks a bar or scrolls.
    @ViewBuilder private var playhead: some View {
        if playing, let range = playingRange {
            SwiftUI.TimelineView(.animation) { _ in
                GeometryReader { geo in
                    let tick = playheadTick(range)
                    if overview {
                        Rectangle().fill(Color.accentColor).frame(width: 2)
                            .offset(x: CGFloat(tick / Double(score.bars * StudioTime.bar)) * geo.size.width - 1)
                    } else if tick >= Double(start), tick < Double(start + StudioTime.bar) {
                        let width = max(1, (geo.size.width - PianoRoll.labelWidth) / CGFloat(StudioTime.bar))
                        Rectangle().fill(Color.accentColor).frame(width: 2)
                            .offset(x: PianoRoll.labelWidth + CGFloat(tick - Double(start)) * width - 1)
                    }
                }
                .onChange(of: Int(playheadTick(range)) / StudioTime.bar) { _, shown in
                    // the player's position wraps at the end; only a loop goes back to its start
                    if following, shown < score.bars, shown > bar || (range.loops && shown != bar) { show(bar: shown) }
                }
            }
            .allowsHitTesting(false).accessibilityHidden(true)
        }
    }

    /// Score tick being heard: the player's frame within one pass of the range.
    private func playheadTick(_ range: (ticks: Range<Int>, frames: UInt64, loops: Bool)) -> Double {
        let frame = player.position(frames: range.frames)
        return Double(range.ticks.lowerBound) + Double(frame) / Double(max(1, range.frames)) * Double(range.ticks.count)
    }

    private func iconButton(_ symbol: String, _ label: String, action: @escaping () -> Void) -> some View {
        Button(action: action) { Image(systemName: symbol).frame(minWidth: 32, minHeight: 32) }
            .accessibilityLabel(label)
    }

    /// the roll from the head of `bar`
    private func show(bar: Int) { start = min(max(0, score.bars - 1), max(0, bar)) * StudioTime.bar }

    private func checkpoint() {
        stop(); undo.append(score); if undo.count > 40 { undo.removeFirst() }; redo.removeAll()
    }
    private func restore(_ old: StudioScore) {
        stop(); track = min(track, old.tracks.count - 1); start = min(start, (old.bars - 1) * StudioTime.bar)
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
        draft.score.bars += 1; show(bar: score.bars - 1)
    }
    private func setScene(_ art: String, at bar: Int) {
        checkpoint()
        if let i = score.scenes.firstIndex(where: { $0.bar == bar }) { draft.score.scenes[i].art = art; return }
        guard score.scenes.count < StudioScore.maxScenes else { return }
        draft.score.scenes.append(StudioScene(art: art, bar: bar))
        draft.score.scenes.sort { $0.bar < $1.bar }
    }
    private func moveScene(from bar: Int, by offset: Int) {
        let target = bar + offset
        guard (0..<score.bars).contains(target), !score.scenes.contains(where: { $0.bar == target }),
              let i = score.scenes.firstIndex(where: { $0.bar == bar }) else { return }
        checkpoint()
        draft.score.scenes[i].bar = target
        draft.score.scenes.sort { $0.bar < $1.bar }
        show(bar: target)
    }
    private func removeScene(at bar: Int) {
        checkpoint()
        draft.score.scenes.removeAll { $0.bar == bar }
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
        do {
            try player.play(audio, token: token, mixWithOthers: true)
            playingRange = note == nil ? (range, audio.frameCount(), loop) : nil
            following = true
        } catch { message = L("曲を再生できません：%@", error.localizedDescription) }
    }
    private func save() {
        draft.modified = Date()
        do { try draft.save(owner) } catch { message = L("下書きを保存できませんでした：%@", error.localizedDescription) }
    }
    private func publish() {
        guard !sending, canPublish, let wire = score.wire() else { return }
        stop(); sending = true
        let engine = model.engine, song = score, account = owner, protect = protected
        let scenes = score.scenes.map { SceneLink(art: $0.art, bar: UInt32($0.bar)) }
        let tags = normalizeCreativeTags(text: score.tagText)
        Task {
            defer { sending = false }
            do {
                let id = try await Task.detached {
                    try engine.publishScoreWithScenes(owner: account, d: song.id, previous: song.previous, score: wire, parent: song.parent, scenes: scenes, tags: tags, protected: protect)
                }.value
                undo.removeAll(); redo.removeAll(); draft.score.previous = id; _protected.reset(); message = L("公開を送信しました")
            } catch { message = L("公開できませんでした。通信、最新版、コラボ許可、曲のサイズ、シーンの絵を確認してください。") }
        }
    }
}

let layerColors: [Color] = [.blue, .orange, .green, .purple]

private struct SceneTarget: Identifiable { let bar: Int; var id: Int { bar } }

/// One cell per bar. A scene starts at a bar with a thumbnail and lasts until the next one.
private struct SceneStrip: View {
    let scenes: [StudioScene]
    let bars: Int
    let bar: Int
    let select: (Int) -> Void
    let choose: (Int) -> Void
    let move: (Int, Int) -> Void
    let remove: (Int) -> Void

    var body: some View {
        ScrollViewReader { proxy in
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 3) {
                    ForEach(0..<bars, id: \.self) { i in cell(i).id(i) }
                }.padding(.horizontal, 2)
            }
            .onChange(of: bar) { _, b in withAnimation { proxy.scrollTo(b, anchor: .center) } }
        }
        .frame(height: 44)
    }

    @ViewBuilder private func cell(_ i: Int) -> some View {
        let start = scenes.first { $0.bar == i }
        let index = scenes.lastIndex { $0.bar <= i }
        let label = start != nil ? L("%@ 小節目：シーン %@", i + 1, (index ?? 0) + 1)
            : index != nil ? L("%@ 小節目：シーン %@ の続き", i + 1, index! + 1) : L("%@ 小節目：シーンなし", i + 1)
        Menu {
            if start != nil {
                Button("絵を差し替え", systemImage: "photo.on.rectangle") { choose(i) }
                Button("前の小節から始める", systemImage: "arrow.left") { move(i, -1) }
                    .disabled(i == 0 || scenes.contains { $0.bar == i - 1 })
                Button("次の小節から始める", systemImage: "arrow.right") { move(i, 1) }
                    .disabled(i + 1 >= bars || scenes.contains { $0.bar == i + 1 })
                Button("シーンを削除", systemImage: "trash", role: .destructive) { remove(i) }
            } else {
                Button("この小節から絵を表示", systemImage: "photo.badge.plus") { choose(i) }
                    .disabled(scenes.count >= StudioScore.maxScenes)
            }
        } label: {
            ZStack {
                if let start { SceneThumb(id: start.art) }
                else if let index { Color.accentColor.opacity(0.12); Text(String(index + 1)).font(.caption2).foregroundStyle(.secondary) }
                else { Image(systemName: "photo.badge.plus").font(.caption).foregroundStyle(.secondary) }
            }
            .frame(width: 40, height: 40)
            .clipShape(RoundedRectangle(cornerRadius: 6))
            .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(i == bar ? Color.accentColor : Color.secondary.opacity(0.3), lineWidth: i == bar ? 2 : 1))
        } primaryAction: {
            if i == bar { if start == nil, scenes.count < StudioScore.maxScenes { choose(i) } } else { select(i) }
        }
        .accessibilityLabel(label)
    }
}

/// Every drawing of mine, and other people's drawings that allow me to add to them.
private struct ScenePicker: View {
    let owner: String
    let pick: (String) -> Void
    @EnvironmentObject private var model: AppModel
    @Environment(\.dismiss) private var dismiss
    @State private var rows: [DrawingRow] = []
    @State private var loaded = false
    @State private var query = WorkQuery()
    private let grid = [GridItem(.flexible(), spacing: 10), GridItem(.flexible(), spacing: 10), GridItem(.flexible(), spacing: 10)]

    var body: some View {
        NavigationStack {
            let shown = rows.filter { query.matches(title: $0.title, tags: $0.tags) }
            ScrollView {
                WorkQueryBar(query: $query, suggestions: WorkQuery.frequent(rows.map(\.tags))).padding(.horizontal, 12).padding(.top, 8)
                LazyVGrid(columns: grid, spacing: 10) {
                    ForEach(shown, id: \.id) { row in
                        Button { pick(row.id) } label: { DrawingCell(row: row) }.buttonStyle(.plain)
                    }
                }.padding(12)
                if loaded && shown.isEmpty { Text("使える絵がありません").foregroundStyle(.secondary).padding() }
            }
            .navigationTitle("シーンの絵").navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("やめる") { dismiss() } } }
        }
        .task {
            model.engine.openDrawings()
            let engine = model.engine, me = owner
            rows = await Task.detached {
                var seen = Set<String>()
                return (engine.drawings(section: "mine", limit: 200) + engine.drawings(section: "new", limit: 200)).filter { row in
                    seen.insert(row.address).inserted && (row.pubkey == me || engine.canAddToDrawing(address: row.address))
                        && engine.pinnedDrawing(id: row.id) != nil
                }
            }.value
            loaded = true
        }
    }
}

private extension View {
    /// a light rounded box that shows which controls belong together
    func groupBox() -> some View {
        padding(.horizontal, 2).background(Color.secondary.opacity(0.12), in: RoundedRectangle(cornerRadius: 8))
    }
}
