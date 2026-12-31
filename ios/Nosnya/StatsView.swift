import Charts
import SwiftUI

/// Statistics about the user's own account. The core collects from the relays in
/// use while this screen is on top, and counts on the device.
struct StatsView: View {
    @EnvironmentObject private var model: AppModel
    @Environment(\.openProfile) private var openProfile
    @Environment(\.openNote) private var openNote
    @Environment(\.scenePhase) private var phase
    @Environment(\.dynamicTypeSize) private var typeSize
    @State private var period = StatsPeriod.month
    @State private var stats: OwnStats?
    @State private var allPeople = false
    @State private var visible = false
    /// back on a finished screen: news are fetched without a line that moves the cards
    @State private var quiet = false
    /// asks again after a failure
    @State private var attempt = 0

    private struct Run: Equatable { let on: Bool; let period: StatsPeriod; let attempt: Int }

    var body: some View {
        ScrollView {
            VStack(spacing: 14) {
                Picker(L("期間"), selection: $period) {
                    Text(L("30日")).tag(StatsPeriod.month)
                    Text(L("1年")).tag(StatsPeriod.year)
                    Text(L("全部")).tag(StatsPeriod.all)
                }
                .pickerStyle(.segmented)
                if let stats {
                    status(stats)
                    cards(stats)
                    if !stats.isEmpty { source(stats) }
                } else {
                    ProgressView().padding(.top, 60)
                }
            }
            .padding(16)
        }
        .background(Color(.systemGroupedBackground))
        .navigationTitle(L("自分の統計"))
        .navigationBarTitleDisplayMode(.inline)
        .toolbar(.hidden, for: .tabBar)
        .onAppear { visible = true; MemLog.shared.mark("stats") }
        .onDisappear { visible = false; model.engine.stopOwnStats() }
        .onChange(of: phase) { if phase == .background { model.engine.stopOwnStats() } }
        .onChange(of: period) { stats = nil; allPeople = false }
        .task(id: Run(on: visible && phase != .background, period: period, attempt: attempt)) {
            if visible && phase != .background { await follow(period) }
        }
    }

    /// Collects until the screen goes away; looks for news once a second.
    private func follow(_ period: StatsPeriod) async {
        let engine = model.engine
        quiet = stats.map { !$0.loading && !$0.noRelay && $0.failedRelays == 0 } ?? false
        engine.startOwnStats(period: period)
        var shown = ""
        while !Task.isCancelled {
            let version = engine.ownStatsVersion()
            // the text of a popular post may still be on its way
            if version != shown || stats?.posts.contains(where: \.text.isEmpty) == true {
                let new = await Task.detached(priority: .userInitiated) { engine.ownStats(period: period) }.value
                if Task.isCancelled { return }
                if let new {
                    shown = version
                    await show(new)
                    if Task.isCancelled { return }
                }
            }
            try? await Task.sleep(for: stats == nil ? .milliseconds(100) : .seconds(1))
        }
    }

    /// One card after the other: all of them in one frame would make scrolling stutter.
    private func show(_ new: OwnStats) async {
        guard var s = stats else { stats = new; return }
        func step(_ change: (inout OwnStats) -> Void) async {
            let before = s
            change(&s)
            if Task.isCancelled || s == before { return }
            stats = s
            try? await Task.sleep(for: .milliseconds(50))
        }
        await step { $0.people = new.people }
        await step {
            $0.bars = new.bars; $0.countedFrom = new.countedFrom
            $0.characters = new.characters; $0.textPosts = new.textPosts; $0.charactersPerPost = new.charactersPerPost
        }
        await step { $0.hours = new.hours }
        await step { $0.posts = new.posts }
        await step { $0.reactionsUsed = new.reactionsUsed; $0.reactionsReceived = new.reactionsReceived }
        await step { $0.channels = new.channels }
        await step { $0 = new }
    }

    // MARK: state

    @ViewBuilder private func status(_ s: OwnStats) -> some View {
        if s.loading && (!quiet || s.isEmpty) {
            HStack(spacing: 8) {
                ProgressView().controlSize(.small)
                Text(L("集めています… %@ 件", s.received)).monospacedDigit()
            }
            .font(.footnote).foregroundStyle(.secondary)
            .accessibilityElement(children: .combine)
        } else if !s.loading && (s.noRelay || s.failedRelays > 0) {
            HStack(spacing: 10) {
                Label(s.noRelay ? L("リレーにつながっていません") : L("%@ 台のリレーから取れませんでした", s.failedRelays), systemImage: "wifi.exclamationmark")
                    .font(.footnote).foregroundStyle(.secondary)
                Button { model.engine.retryRelays(); attempt += 1 } label: { Image(systemName: "arrow.clockwise").font(.footnote.bold()) }
                    .buttonStyle(.bordered)
                    .accessibilityLabel(L("取得し直す"))
            }
        }
        if s.isEmpty && !s.loading && !s.noRelay {
            VStack(spacing: 10) {
                Image(systemName: "chart.bar.xaxis").font(.largeTitle)
                Text(L("この期間の記録はありません")).font(.subheadline)
            }
            .foregroundStyle(.secondary)
            .padding(.top, 60)
            .accessibilityElement(children: .combine)
        }
    }

    private func source(_ s: OwnStats) -> some View {
        VStack(spacing: 4) {
            Text(L("リレーに残っていた分の集計"))
            if s.cut, let from = s.from { Text(L("記録が多いため %@ からの分", from)) }
        }
        .font(.caption).foregroundStyle(.secondary)
        .multilineTextAlignment(.center)
    }

    // MARK: cards

    @ViewBuilder private func cards(_ s: OwnStats) -> some View {
        if !s.people.isEmpty { StatsCard(title: L("よく絡む人"), icon: "person.2.fill", shows: [s.people, allPeople, typeSize]) { people(s.people) } }
        if !s.bars.isEmpty { StatsCard(title: L("投稿数の推移"), icon: "chart.bar.fill", note: s.from.map { L("%@ からの分", $0) }, shows: [s.bars, period, s.characters, s.charactersPerPost]) {
            totals(s)
            StatsBars(bars: s.bars, period: period)
        } }
        if !s.hours.isEmpty { StatsCard(title: L("活動時間帯"), icon: "clock.fill", shows: [s.hours]) { StatsHours(hours: s.hours) } }
        if !s.posts.isEmpty { StatsCard(title: L("人気だった投稿"), icon: "star.fill", shows: [s.posts]) { posts(s.posts) } }
        if !s.reactionsUsed.isEmpty || !s.reactionsReceived.isEmpty {
            StatsCard(title: L("リアクション"), icon: "heart.fill", shows: [s.reactionsUsed, s.reactionsReceived]) {
                VStack(alignment: .leading, spacing: 12) {
                    reactions(s.reactionsUsed, L("使った"), "arrow.up.right")
                    reactions(s.reactionsReceived, L("もらった"), "arrow.down.left")
                }
            }
        }
        if !s.channels.isEmpty { StatsCard(title: L("よくいるチャンネル"), icon: "number", shows: [s.channels]) { channels(s.channels) } }
    }

    /// What the bars add up to, and how much was written.
    private func totals(_ s: OwnStats) -> some View {
        FlowLayout(spacing: 20) {
            total(L("投稿の数"), s.bars.reduce(0) { $0 + UInt64($1.count) }, spoken: "投稿 %@ 件")
            total(L("文字"), s.characters, spoken: "%@ 文字")
            if let n = s.charactersPerPost { total(L("1投稿あたり"), UInt64(n), spoken: "1投稿あたり %@ 文字") }
        }
    }

    private func total(_ name: String, _ n: UInt64, spoken: String) -> some View {
        let number = n.formatted(.number.locale(AppLanguage.current.locale))
        return VStack(alignment: .leading, spacing: 1) {
            Text(number).font(.subheadline.monospacedDigit().weight(.semibold))
            Text(name).font(.caption).foregroundStyle(.secondary)
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(L(spoken, number))
    }

    private func people(_ all: [StatsPerson]) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            FlowLayout(spacing: 12) {
                Label(L("自分から"), systemImage: "arrow.up.right").foregroundStyle(Theme.accent)
                Label(L("相手から"), systemImage: "arrow.down.left").foregroundStyle(Theme.ok)
            }
            .font(.caption)
            .accessibilityHidden(true)
            ForEach(Array(all.prefix(allPeople ? all.count : 10)), id: \.pubkey) { p in
                Button { openProfile(p.pubkey) } label: { person(p) }
                    .buttonStyle(.plain)
                    .accessibilityElement(children: .ignore)
                    .accessibilityAddTraits(.isButton)
                    .accessibilityLabel(L("%@、自分から %@、相手から %@", p.name, p.fromMe, p.fromThem))
            }
            if all.count > 10 {
                Button { allPeople.toggle() } label: {
                    Image(systemName: allPeople ? "chevron.up" : "chevron.down").font(.footnote.bold())
                        .frame(maxWidth: .infinity, minHeight: 32).contentShape(Rectangle())
                }
                .accessibilityLabel(allPeople ? L("閉じる") : L("ほかの人も表示"))
            }
        }
    }

    private func person(_ p: StatsPerson) -> some View {
        let layout = typeSize.isAccessibilitySize ? AnyLayout(VStackLayout(alignment: .leading, spacing: 4)) : AnyLayout(HStackLayout(spacing: 8))
        return HStack(spacing: 10) {
            RemoteImage(url: p.picture, size: 36) {
                Theme.color(for: p.pubkey).overlay(Text(String(p.name.prefix(1))).font(.system(size: 15, weight: .bold)).foregroundStyle(.white))
            }
            .clipShape(Circle())
            layout {
                Text(p.name).font(.subheadline).lineLimit(1).frame(maxWidth: .infinity, alignment: .leading)
                HStack(spacing: 10) {
                    HStack(spacing: 2) { Image(systemName: "arrow.up.right").imageScale(.small); Text(String(p.fromMe)) }.foregroundStyle(Theme.accent)
                    HStack(spacing: 2) { Image(systemName: "arrow.down.left").imageScale(.small); Text(String(p.fromThem)) }.foregroundStyle(Theme.ok)
                }
                .font(.footnote.monospacedDigit().weight(.semibold))
                .fixedSize()
            }
        }
        .contentShape(Rectangle())
    }

    private func posts(_ all: [StatsPost]) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            ForEach(all, id: \.id) { p in
                if p.id != all.first?.id { Divider() }
                Button { openNote(p.id) } label: {
                    VStack(alignment: .leading, spacing: 5) {
                        if p.text.isEmpty {
                            Image(systemName: p.icon).foregroundStyle(.secondary)
                        } else {
                            Text(p.text).font(.subheadline).lineLimit(2).multilineTextAlignment(.leading)
                        }
                        FlowLayout(spacing: 12) {
                            ForEach(p.numbers, id: \.icon) { n in
                                HStack(spacing: 3) { Image(systemName: n.icon).foregroundStyle(n.color); Text(String(n.count)).monospacedDigit() }
                            }
                            Text(p.date.formatted(.dateTime.year().month().day().locale(AppLanguage.current.locale)))
                        }
                        .font(.caption).foregroundStyle(.secondary)
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityElement(children: .ignore)
                .accessibilityAddTraits(.isButton)
                .accessibilityLabel(([p.text.isEmpty ? L("投稿") : p.text] + p.numbers.map { "\($0.name) " + L("%@ 人", $0.count) }).joined(separator: ", "))
            }
        }
    }

    @ViewBuilder private func reactions(_ all: [ReactionCount], _ title: String, _ icon: String) -> some View {
        if !all.isEmpty {
            VStack(alignment: .leading, spacing: 6) {
                Label(title, systemImage: icon).font(.caption).foregroundStyle(.secondary)
                FlowLayout(spacing: 6) {
                    ForEach(all, id: \.key) { r in
                        HStack(spacing: 5) {
                            ReactionContent(content: r.content, url: r.url, size: 22)
                            Text(String(r.count)).font(.footnote.monospacedDigit().weight(.semibold)).foregroundStyle(.secondary)
                        }
                        .padding(.horizontal, 9).padding(.vertical, 5)
                        .background(Capsule().fill(Color(.tertiarySystemFill)))
                        .accessibilityElement(children: .ignore)
                        .accessibilityLabel((r.content == "+" ? L("いいね") : r.content) + " " + String(r.count))
                    }
                }
            }
        }
    }

    private func channels(_ all: [StatsChannel]) -> some View {
        VStack(spacing: 10) {
            ForEach(all, id: \.id) { c in
                NavigationLink(value: StatsChannelRoute(id: c.id, name: c.name, picture: c.picture)) {
                    HStack(spacing: 10) {
                        RemoteImage(url: c.picture, size: 32) {
                            Theme.color(for: c.id).overlay(Image(systemName: "number").font(.system(size: 14, weight: .bold)).foregroundStyle(.white))
                        }
                        .clipShape(RoundedRectangle(cornerRadius: 8))
                        Text(c.name.isEmpty ? String(c.id.prefix(8)) : c.name).font(.subheadline).lineLimit(1)
                            .frame(maxWidth: .infinity, alignment: .leading)
                        Text(String(c.count)).font(.footnote.monospacedDigit().weight(.semibold)).foregroundStyle(.secondary)
                    }
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityElement(children: .combine)
            }
        }
    }
}

private struct StatsCard<Content: View>: View {
    let title: String
    let icon: String
    /// beside the title, where it does not move what is below
    var note: String?
    /// everything `content` depends on: drawn again only when it changes
    let shows: [AnyHashable]
    @ViewBuilder let content: () -> Content

    var body: some View {
        StatsCardBody(title: title, icon: icon, note: note, shows: Shown(values: shows), content: content).equatable()
    }
}

/// Values only, compared wherever SwiftUI likes.
private struct Shown: Equatable, @unchecked Sendable { let values: [AnyHashable] }

private struct StatsCardBody<Content: View>: View, Equatable {
    let title: String
    let icon: String
    let note: String?
    let shows: Shown
    let content: () -> Content

    nonisolated static func == (a: Self, b: Self) -> Bool { a.title == b.title && a.icon == b.icon && a.note == b.note && a.shows == b.shows }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            if let note {
                ViewThatFits(in: .horizontal) {
                    HStack(alignment: .firstTextBaseline) { heading.fixedSize(); Spacer(minLength: 8); small(note).fixedSize() }
                    VStack(alignment: .leading, spacing: 4) { heading; small(note) }
                }
            } else {
                heading
            }
            content()
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(14)
        .background(RoundedRectangle(cornerRadius: 14).fill(Color(.secondarySystemGroupedBackground)))
    }

    private var heading: some View { Label(title, systemImage: icon).font(.headline).accessibilityAddTraits(.isHeader) }

    private func small(_ t: String) -> some View { Text(t).font(.caption).monospacedDigit().foregroundStyle(.secondary) }
}

/// Posts per day, week or month.
private struct StatsBars: View {
    let bars: [StatsBar]
    let period: StatsPeriod

    var body: some View {
        // by place, not by time: the core has already cut the days in this time zone
        Chart {
            // grey where posts may be missing: not the same as none
            ForEach(missing, id: \.lowerBound) { r in
                RectangleMark(xStart: .value("", Double(r.lowerBound)), xEnd: .value("", Double(r.upperBound)))
                    .foregroundStyle(Color(.systemFill))
                    .accessibilityHidden(true)
            }
            ForEach(Array(bars.enumerated()), id: \.offset) { i, b in
                mark(i, b)
            }
        }
        .chartXScale(domain: 0...Double(bars.count))
        .chartXAxis {
            AxisMarks(values: ticks.map { Double($0) + 0.5 }) { v in
                AxisValueLabel {
                    if let x = v.as(Double.self), bars.indices.contains(Int(x)) { Text(name(bars[Int(x)], full: false)).fixedSize() }
                }
            }
        }
        .chartYAxis { AxisMarks(values: .automatic(desiredCount: 3)) }
        .frame(height: 150)
        // the axis has no room to grow; every bar is read aloud with its date
        .dynamicTypeSize(...DynamicTypeSize.xxLarge)
    }

    private func mark(_ i: Int, _ b: StatsBar) -> some ChartContent {
        let left = Double(i) + 0.1, right = Double(i) + 0.9
        let posts = L("投稿"), count = Int(b.count)
        return RectangleMark(xStart: .value("", left), xEnd: .value("", right), yStart: .value(posts, 0), yEnd: .value(posts, count))
            .foregroundStyle(Theme.accent)
            .cornerRadius(2)
            .accessibilityLabel(name(b, full: true))
            .accessibilityValue(b.missing ? "\(count), " + L("取れていない分あり") : String(count))
    }

    /// Bars next to each other in one piece.
    private var missing: [Range<Int>] {
        bars.indices.filter { bars[$0].missing }.reduce(into: []) { all, i in
            if let last = all.last, last.upperBound == i { all[all.count - 1] = last.lowerBound..<(i + 1) } else { all.append(i..<(i + 1)) }
        }
    }

    private var ticks: [Int] {
        let n = min(4, bars.count)
        return (0..<n).map { (2 * $0 + 1) * bars.count / (2 * n) }
    }

    private func name(_ b: StatsBar, full: Bool) -> String {
        var c = Calendar(identifier: .gregorian)
        c.timeZone = .gmt
        guard let d = c.date(from: DateComponents(year: Int(b.year), month: Int(b.month), day: Int(b.day))) else { return "" }
        var f = Date.FormatStyle(locale: AppLanguage.current.locale, calendar: c, timeZone: .gmt)
        switch period {
        case .month: f = full ? f.month(.wide).day() : f.month(.defaultDigits).day()
        case .year: f = full ? f.year().month(.wide).day() : f.month(.defaultDigits).day()
        case .all: f = full ? f.year().month(.wide) : f.year().month(.defaultDigits)
        }
        return d.formatted(f)
    }
}

/// Weekday × hour. The size of a square tells the number as well as its colour.
private struct StatsHours: View {
    let hours: [UInt32]

    private var calendar: Calendar {
        var c = Calendar(identifier: .gregorian)
        c.locale = AppLanguage.current.locale
        return c
    }

    var body: some View {
        let most = max(1, hours.max() ?? 1)
        let c = calendar
        // the week begins as it does in the region of the device
        let first = Calendar.current.firstWeekday - 1
        VStack(alignment: .leading, spacing: 8) {
            // one drawing: 168 views would take megabytes
            Canvas { g, size in
                let step = (size.width - Self.names) / 24
                for row in 0..<7 {
                    let day = (row + first) % 7
                    let y = CGFloat(row) * step
                    g.draw(small(c.veryShortStandaloneWeekdaySymbols[day]), at: CGPoint(x: Self.names / 2 - 2, y: y + step / 2))
                    for h in 0..<24 {
                        let box = CGRect(x: Self.names + CGFloat(h) * step, y: y, width: step - 2, height: step - 2)
                        g.fill(Path(roundedRect: box, cornerRadius: 2), with: .color(Color(.tertiarySystemFill)))
                        let share = Double(hours[day * 24 + h]) / Double(most)
                        guard share > 0 else { continue }
                        let inset = box.width * (0.55 - 0.55 * share.squareRoot()) / 2
                        g.fill(Path(roundedRect: box.insetBy(dx: inset, dy: inset), cornerRadius: 2), with: .color(Theme.accent.opacity(0.35 + 0.65 * share)))
                    }
                }
                for h in stride(from: 0, to: 24, by: 6) {
                    g.draw(small(String(h)), at: CGPoint(x: Self.names + CGFloat(h) * step, y: 7 * step + 2), anchor: .topLeading)
                }
            }
            .aspectRatio(CGSize(width: 24 + 1.5, height: 7 + 1.3), contentMode: .fit)
            .accessibilityChildren {
                ForEach(0..<7, id: \.self) { row in
                    Rectangle().accessibilityLabel(spoken((row + first) % 7, c))
                }
            }
            if let top = hours.indices.max(by: { hours[$0] < hours[$1] }) {
                Label(L("%@ %@時台がいちばん多い", c.standaloneWeekdaySymbols[top / 24], top % 24), systemImage: "crown.fill")
                    .font(.caption).foregroundStyle(.secondary)
            }
        }
    }

    private static let names: CGFloat = 18

    private func small(_ t: String) -> Text {
        Text(t).font(.system(size: 11).monospacedDigit()).foregroundStyle(.secondary)
    }

    private func spoken(_ day: Int, _ c: Calendar) -> String {
        let row = Array(hours[(day * 24)..<(day * 24 + 24)])
        let total = row.reduce(0, +)
        let name = c.standaloneWeekdaySymbols[day]
        guard total > 0, let top = row.indices.max(by: { row[$0] < row[$1] }) else { return "\(name) 0" }
        return L("%@ %@ 件、%@時台がいちばん多い", name, total, top)
    }
}

private extension OwnStats {
    var isEmpty: Bool {
        people.isEmpty && bars.isEmpty && posts.isEmpty && reactionsUsed.isEmpty && reactionsReceived.isEmpty && channels.isEmpty
    }

    /// the date from which posts are counted, when that is not the whole period
    var from: String? {
        countedFrom.map { Date(timeIntervalSince1970: TimeInterval($0)).formatted(.dateTime.year().month().day().locale(AppLanguage.current.locale)) }
    }
}

private extension StatsPost {
    var date: Date { Date(timeIntervalSince1970: TimeInterval(createdAt)) }

    /// in place of a text
    var icon: String {
        switch kind {
        case 30078: "music.note"
        case 31892: "paintbrush.pointed.fill"
        case 30023: "doc.text"
        case 1068: "chart.bar.doc.horizontal"
        default: "photo"
        }
    }

    var numbers: [(icon: String, color: Color, name: String, count: UInt32)] {
        [("heart.fill", .pink, L("リアクション"), reactions), ("bubble.left.fill", Theme.accent, L("返信"), replies),
         ("arrow.2.squarepath", Theme.ok, L("リポスト"), reposts), ("bolt.fill", Theme.zap, "Zap", zaps)].filter { $0.3 > 0 }
    }
}
