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
    @State private var bar = 0
    @State private var triplets = false
    private var step: Int { StudioTime.beat / (triplets ? 3 : 4) }
    /// the piano roll's lowest row, in semitones from C0 (48 = C4)
    @State private var lowest = PianoRoll.defaultLowest
    /// while playing, the shown bar follows the playhead until the user picks a bar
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
            SceneStrip(scenes: score.scenes, bars: score.bars, bar: bar, select: { following = false; bar = $0 },
                       choose: { choosingScene = $0 }, move: moveScene, remove: removeScene)
            PianoRoll(step: step, tracks: score.tracks, selected: track, hidden: hidden, bars: score.bars, bar: bar, lowest: $lowest, tap: tap, stretch: stretch)
                .overlay { playhead }
            Text(hidden.contains(track) ? L("非表示のトラックです") : locked ? L("元のトラックは試聴のみです") : L("タップで入力・削除、右端をドラッグで長さを変更"))
                .font(.caption).foregroundStyle(.secondary)
            if !score.lyricsPublishable { Text("歌詞が曲より長いため公開できません。歌詞の時刻を直してください。").font(.caption).foregroundStyle(.red) }
            if let message { Text(message).font(.callout).lineLimit(2) }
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
                iconButton("chevron.left", L("前の小節")) { following = false; bar -= 1 }.disabled(bar == 0)
                Text("\(bar + 1)/\(score.bars)").lineLimit(1).fixedSize()
                iconButton("chevron.right", L("次の小節")) { following = false; bar += 1 }.disabled(bar >= score.bars - 1)
            }.groupBox()
            Menu {
                Button("空の小節を追加") { appendBar(copy: false) }
                Button("この小節を末尾にコピー") { appendBar(copy: true) }
            } label: { Image(systemName: "plus.rectangle").frame(minHeight: 22) }
                .buttonStyle(.bordered).disabled(score.bars >= 64).accessibilityLabel(L("小節を追加"))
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

    /// The playing position as a thin line over the piano roll; the shown bar
    /// follows it until the user picks a bar by hand.
    @ViewBuilder private var playhead: some View {
        if playing, let range = playingRange {
            SwiftUI.TimelineView(.animation) { _ in
                GeometryReader { geo in
                    let tick = playheadTick(range)
                    let width = max(1, (geo.size.width - 30) / CGFloat(StudioTime.bar))
                    if Int(tick) / StudioTime.bar == bar {
                        Rectangle().fill(Color.accentColor).frame(width: 2)
                            .offset(x: 30 + CGFloat(tick - Double(bar * StudioTime.bar)) * width - 1)
                    }
                }
                .onChange(of: Int(playheadTick(range)) / StudioTime.bar) { _, shown in
                    // the player's position wraps at the end; only a loop goes back to its start
                    if following, shown < score.bars, shown > bar || (range.loops && shown != bar) { bar = shown }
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
        self.bar = target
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
        let engine = model.engine, song = score, account = owner
        let scenes = score.scenes.map { SceneLink(art: $0.art, bar: UInt32($0.bar)) }
        let tags = normalizeCreativeTags(text: score.tagText)
        Task {
            defer { sending = false }
            do {
                let id = try await Task.detached {
                    try engine.publishScoreWithScenes(owner: account, d: song.id, previous: song.previous, score: wire, parent: song.parent, scenes: scenes, tags: tags)
                }.value
                undo.removeAll(); redo.removeAll(); draft.score.previous = id; message = L("公開を送信しました")
            } catch { message = L("公開できませんでした。通信、最新版、コラボ許可、曲のサイズ、シーンの絵を確認してください。") }
        }
    }
}

private let layerColors: [Color] = [.blue, .orange, .green, .purple]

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

private struct PianoRoll: View {
    let step: Int
    let tracks: [StudioTrack]
    let selected: Int
    let hidden: Set<Int>
    let bars: Int
    @GestureState private var preview: StudioNote?
    private var track: StudioTrack { tracks[selected] }
    let bar: Int
    /// lowest row in semitones from C0; the roll shows `rows` semitones up from it
    @Binding var lowest: Int
    let tap: (Int, String) -> Void
    let stretch: (StudioNote) -> Void

    static let rows = 12
    static let defaultLowest = 48
    /// C1 at the bottom up to B8 at the top (the studio's pitches)
    static let lowestRange = 12...(8 * 12 + 11 - (rows - 1))

    /// semitone shown in `row`, counted from the top
    private func semitone(_ row: Int) -> Int { lowest + Self.rows - 1 - row }

    /// The shown bar's notes (visible tracks) above and below the shown rows.
    private var outside: (above: Int?, below: Int?) {
        let first = bar * StudioTime.bar
        let shown = tracks.indices.filter { !hidden.contains($0) }.flatMap { tracks[$0].notes }
            .filter { $0.start < first + StudioTime.bar && $0.end > first }.compactMap { pianoSemitone($0.pitch) }
        return (shown.filter { $0 > semitone(0) }.min(), shown.filter { $0 < lowest }.max())
    }

    var body: some View {
        GeometryReader { geo in
            let height = geo.size.height / CGFloat(Self.rows)
            let width = max(1, (geo.size.width - 30) / CGFloat(StudioTime.bar))
            let first = bar * StudioTime.bar
            let outside = outside
            ZStack(alignment: .topLeading) {
                ForEach(0..<Self.rows, id: \.self) { row in
                    let note = semitone(row)
                    let black = [1, 3, 6, 8, 10].contains(note % 12)
                    HStack(spacing: 0) {
                        rowLabel(row, note: note, outside: outside).frame(width: 30, height: height)
                        ForEach(0..<(StudioTime.bar / step), id: \.self) { col in
                            Rectangle().fill(Color.secondary.opacity((col * step % StudioTime.beat == 0 ? 0.24 : 0.09) + (black ? 0.12 : 0)))
                                .border(Color.secondary.opacity(0.16)).frame(width: width * CGFloat(step), height: height)
                        }
                    }
                    // a stronger line under each C: where an octave starts
                    .overlay(alignment: .bottom) {
                        if note % 12 == 0 { Rectangle().fill(Color.secondary.opacity(0.6)).frame(height: 1.5) }
                    }
                    .offset(y: CGFloat(row) * height)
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
                            guard let semi = pianoSemitone(n.pitch), case let row = semitone(0) - semi, (0..<Self.rows).contains(row) else { continue }
                            let overlaps = notes.indices.contains { other in
                                other != lane && notes[other].contains { $0.pitch == n.pitch && $0.start < n.end && $0.end > n.start }
                            }
                            let band = height / CGFloat(overlaps ? visible.count : 1)
                            let rect = CGRect(x: 30 + CGFloat(max(0, n.start - first)) * width,
                                              y: CGFloat(row) * height + (overlaps ? CGFloat(lane) * band : 0) + 0.5,
                                              width: CGFloat(min(n.end, first + StudioTime.bar) - max(first, n.start)) * width - 1,
                                              height: max(1, band - 1))
                            let color = layerColors[i % layerColors.count].opacity(selected == i ? 1 : 0.5)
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
            .frame(width: geo.size.width, height: height * CGFloat(Self.rows), alignment: .topLeading)
            .contentShape(Rectangle())
            .highPriorityGesture(DragGesture(minimumDistance: 0)
                .updating($preview) { gesture, state, _ in
                    state = resized(gesture, width: width, height: height)
                }
                .onEnded { gesture in
                    // the ▲ / ▼ marks in the label column: bring the nearest note outside into view
                    if gesture.startLocation.x < 30, abs(gesture.translation.width) < 10, abs(gesture.translation.height) < 10 {
                        let row = Int(gesture.startLocation.y / height)
                        if row == 0, let above = outside.above { lowest = min(Self.lowestRange.upperBound, above - (Self.rows - 1)) }
                        if row == Self.rows - 1, let below = outside.below { lowest = max(Self.lowestRange.lowerBound, below) }
                        return
                    }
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
        guard (0..<CGFloat(StudioTime.bar)).contains(x), (0..<CGFloat(Self.rows)).contains(y) else { return nil }
        return (bar * StudioTime.bar + Int(x), pianoNoteName(semitone(Int(y))))
    }

    /// Note name with octave; C rows bold. The top and bottom rows carry ▲ / ▼
    /// when the shown bar has notes beyond them.
    @ViewBuilder private func rowLabel(_ row: Int, note: Int, outside: (above: Int?, below: Int?)) -> some View {
        let mark = row == 0 && outside.above != nil ? "chevron.up" : row == Self.rows - 1 && outside.below != nil ? "chevron.down" : nil
        VStack(spacing: 0) {
            if let mark, row == 0 { Image(systemName: mark).font(.caption2.weight(.heavy)) }
            Text(verbatim: pianoNoteName(note)).font(.caption2.monospaced().weight(note % 12 == 0 || mark != nil ? .bold : .regular))
                .lineLimit(1).minimumScaleFactor(0.6)
            if let mark, row != 0 { Image(systemName: mark).font(.caption2.weight(.heavy)) }
        }
        .foregroundStyle(mark != nil ? Color.white : Color.primary)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(mark != nil ? Color.accentColor : Color.clear, in: RoundedRectangle(cornerRadius: 4))
    }
}

private let pianoPitchClasses = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"]

/// "C#4" for 49 (semitones from C0)
func pianoNoteName(_ semitone: Int) -> String {
    pianoPitchClasses[((semitone % 12) + 12) % 12] + String(semitone / 12)
}

/// 49 for "C#4"; nil for anything else
func pianoSemitone(_ name: String) -> Int? {
    let letters = name.prefix { !$0.isNumber && $0 != "-" }
    guard let pc = pianoPitchClasses.firstIndex(of: String(letters)), let octave = Int(name.dropFirst(letters.count)) else { return nil }
    return octave * 12 + pc
}

private extension View {
    /// a light rounded box that shows which controls belong together
    func groupBox() -> some View {
        padding(.horizontal, 2).background(Color.secondary.opacity(0.12), in: RoundedRectangle(cornerRadius: 8))
    }
}
