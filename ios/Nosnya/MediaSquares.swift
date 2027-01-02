import SwiftUI
import UIKit

/// The squares of `MediaListView`: a header (profile), the media, and how loading goes.
struct MediaSquares: UIViewRepresentable {
    let list: MediaListModel
    let posts: [MediaPost]
    let status: MediaListModel.Status
    let toTop: Int
    let header: AnyView?
    let headerEdge: CGFloat?
    /// posts opened from behind their warning (nil: warnings are off)
    let covered: Set<String>?
    let locale: Locale
    let onOpen: (MediaPost) -> Void
    let onPost: (MediaPost) -> Void

    private static let gap: CGFloat = 2
    /// three columns, more when each stays this wide
    private static let least: CGFloat = 150
    private static let headerId = "__header"
    private static let footerId = "__footer"

    func makeCoordinator() -> Coordinator { Coordinator(list: list) }

    func makeUIView(context: Context) -> UICollectionView {
        let co = context.coordinator
        co.update(self)
        let layout = UICollectionViewCompositionalLayout { section, space in
            guard section == 1 else {
                let size = NSCollectionLayoutSize(widthDimension: .fractionalWidth(1), heightDimension: .estimated(section == 0 ? 300 : 90))
                return NSCollectionLayoutSection(group: .vertical(layoutSize: size, subitems: [NSCollectionLayoutItem(layoutSize: size)]))
            }
            let width = space.container.effectiveContentSize.width
            let columns = max(3, Int(width / Self.least))
            let side = (width - Self.gap * CGFloat(columns - 1)) / CGFloat(columns)
            let item = NSCollectionLayoutItem(layoutSize: .init(widthDimension: .absolute(side), heightDimension: .absolute(side)))
            let row = NSCollectionLayoutGroup.horizontal(layoutSize: .init(widthDimension: .fractionalWidth(1), heightDimension: .absolute(side)), subitems: [item])
            row.interItemSpacing = .fixed(Self.gap)
            let squares = NSCollectionLayoutSection(group: row)
            squares.interGroupSpacing = Self.gap
            return squares
        }
        let cv = MediaCollectionView(frame: .zero, collectionViewLayout: layout)
        cv.backgroundColor = .systemBackground
        cv.selfSizingInvalidation = .enabledIncludingConstraints
        cv.scrollsToTop = true
        cv.delegate = co
        cv.onLayout = { [weak co] in co?.laidOut() }
        co.cv = cv
        let hosted = UICollectionView.CellRegistration<UICollectionViewCell, String> { [weak co] cell, _, id in
            guard let co else { return }
            cell.contentConfiguration = UIHostingConfiguration {
                Group {
                    if id == Self.headerId { co.view?.header } else { MediaListEnd(list: co.list) }
                }
                .environment(\.locale, Settings.shared.language.locale)
            }
            .margins(.all, 0)
        }
        let square = UICollectionView.CellRegistration<MediaSquareCell, String> { [weak co] cell, _, id in
            guard let co, let post = co.byId[id] else { return }
            cell.show(post, covered: co.isCovered(post)) { [weak co] in co?.view?.onPost(post) }
        }
        co.source = UICollectionViewDiffableDataSource<Int, String>(collectionView: cv) { cv, ip, id in
            ip.section == 1 ? cv.dequeueConfiguredReusableCell(using: square, for: ip, item: id) : cv.dequeueConfiguredReusableCell(using: hosted, for: ip, item: id)
        }
        return cv
    }

    func updateUIView(_ cv: UICollectionView, context: Context) {
        let co = context.coordinator
        guard let source = co.source, let old = co.view else { return }
        let first = source.snapshot().numberOfSections == 0
        let before = co.byId
        co.update(self)
        var snap = NSDiffableDataSourceSnapshot<Int, String>()
        snap.appendSections([0, 1, 2])
        if header != nil { snap.appendItems([Self.headerId], toSection: 0) }
        snap.appendItems(posts.map(\.id), toSection: 1)
        snap.appendItems([Self.footerId], toSection: 2)
        let changed = first ? [] : posts.filter { p in
            guard let was = before[p.id] else { return false }
            return was != p || old.isCovered(p) != isCovered(p) || old.locale != locale
        }.map(\.id)
        snap.reconfigureItems(changed)
        if !first, header != nil { snap.reconfigureItems([Self.headerId]) }
        if !first, old.locale != locale { snap.reconfigureItems([Self.footerId]) }
        let same = !first && old.posts.map(\.id) == posts.map(\.id)
        // the first one on screen stays where it is
        let anchor = same || first ? nil : co.firstOnScreen()
        source.apply(snap, animatingDifferences: false)
        if let anchor, let i = co.index[anchor.id] {
            cv.layoutIfNeeded()
            if let y = cv.layoutAttributesForItem(at: IndexPath(item: i, section: 1))?.frame.minY, abs(y - anchor.y - cv.contentOffset.y) > 0.5 {
                cv.contentOffset.y = y - anchor.y
            }
        }
        if old.toTop != toTop, cv.numberOfSections > 1 {
            cv.layoutIfNeeded()
            let to = header == nil || posts.isEmpty ? -cv.adjustedContentInset.top
                : cv.layoutAttributesForItem(at: IndexPath(item: 0, section: 1)).map { $0.frame.minY - cv.adjustedContentInset.top - 60 } ?? 0
            cv.setContentOffset(CGPoint(x: 0, y: max(-cv.adjustedContentInset.top, to)), animated: false)
        }
        if old.status != status || !same { DispatchQueue.main.async { co.goOn() } }
    }

    static func dismantleUIView(_ cv: UICollectionView, coordinator: Coordinator) {
        coordinator.list.place = coordinator.firstOnScreen()
    }

    fileprivate func isCovered(_ p: MediaPost) -> Bool {
        p.contentWarning != nil && covered.map { !$0.contains(p.id) } == true
    }

    @MainActor
    final class Coordinator: NSObject, UICollectionViewDelegate {
        let list: MediaListModel
        weak var cv: UICollectionView?
        var source: UICollectionViewDiffableDataSource<Int, String>?
        private(set) var view: MediaSquares?
        private(set) var byId: [String: MediaPost] = [:]
        private(set) var index: [String: Int] = [:]
        private var placed = false
        private var last: String??

        init(list: MediaListModel) { self.list = list }

        func update(_ v: MediaSquares) {
            if view?.posts != v.posts {
                byId = Dictionary(v.posts.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
                index = Dictionary(v.posts.enumerated().map { ($1.id, $0) }, uniquingKeysWith: { a, _ in a })
            }
            view = v
        }

        func isCovered(_ p: MediaPost) -> Bool { view?.isCovered(p) == true }

        private var squaresOnScreen: [IndexPath] { (cv?.indexPathsForVisibleItems ?? []).filter { $0.section == 1 }.sorted() }

        func firstOnScreen() -> (id: String, y: CGFloat)? {
            guard let cv, let ip = squaresOnScreen.first, let id = source?.itemIdentifier(for: ip),
                  let a = cv.layoutAttributesForItem(at: ip) else { return nil }
            return (id, a.frame.minY - cv.contentOffset.y)
        }

        /// The first layout with something in it: where the list was left, or with
        /// the header where it was among the posts.
        func laidOut() {
            guard let cv, let view, cv.bounds.height > 0, cv.numberOfSections > 1 else { return }
            if !placed {
                if view.header != nil {
                    guard let edge = view.headerEdge, let a = cv.layoutAttributesForItem(at: IndexPath(item: 0, section: 0)) else { return }
                    let y = a.frame.maxY - (edge - cv.convert(cv.bounds, to: nil).minY)
                    let end = cv.contentSize.height - cv.bounds.height + cv.adjustedContentInset.bottom
                    if view.posts.isEmpty, view.status == .loading || view.status == .idle, y > end { return }
                    placed = true
                    cv.contentOffset.y = max(-cv.adjustedContentInset.top, min(y, end))
                } else if !view.posts.isEmpty {
                    placed = true
                    if let place = list.place, let i = index[place.id], let a = cv.layoutAttributesForItem(at: IndexPath(item: i, section: 1)) {
                        cv.contentOffset.y = max(-cv.adjustedContentInset.top, a.frame.minY - place.y)
                    }
                }
            }
            tellPlace()
            goOn()
        }

        /// What comes in above the last one on screen has to wait.
        private func tellPlace() {
            guard let cv else { return }
            let full = cv.contentSize.height > cv.bounds.height
            let now = full ? squaresOnScreen.last.flatMap { source?.itemIdentifier(for: $0) } : nil
            if last != .some(now) { last = .some(now); list.looking(at: now) }
        }

        private var nearEnd: Bool {
            guard let cv, cv.bounds.height > 0 else { return false }
            return cv.contentOffset.y + cv.bounds.height * 2.5 > cv.contentSize.height
        }

        func goOn() { if list.status == .idle, nearEnd, !list.posts.isEmpty { list.loadMore() } }

        func scrollViewDidScroll(_ sv: UIScrollView) { tellPlace(); goOn() }

        func scrollViewDidEndDragging(_ sv: UIScrollView, willDecelerate: Bool) {
            // stopped for now: another pull goes on
            if nearEnd, list.status != .idle { list.loadMore() }
        }

        func collectionView(_ cv: UICollectionView, shouldHighlightItemAt ip: IndexPath) -> Bool { ip.section == 1 }
        func collectionView(_ cv: UICollectionView, didSelectItemAt ip: IndexPath) {
            cv.deselectItem(at: ip, animated: false)
            guard ip.section == 1, let id = source?.itemIdentifier(for: ip), let post = byId[id] else { return }
            view?.onOpen(post)
        }

        func collectionView(_ cv: UICollectionView, didEndDisplaying cell: UICollectionViewCell, forItemAt ip: IndexPath) {
            (cell as? MediaSquareCell)?.letGo()
        }
        func collectionView(_ cv: UICollectionView, willDisplay cell: UICollectionViewCell, forItemAt ip: IndexPath) {
            (cell as? MediaSquareCell)?.load()
        }

        func collectionView(_ cv: UICollectionView, contextMenuConfigurationForItemsAt paths: [IndexPath], point: CGPoint) -> UIContextMenuConfiguration? {
            guard let ip = paths.first, ip.section == 1, let id = source?.itemIdentifier(for: ip), let post = byId[id] else { return nil }
            return UIContextMenuConfiguration(actionProvider: { _ in
                UIMenu(children: [UIAction(title: L("元の投稿を開く"), image: UIImage(systemName: "text.bubble")) { [weak self] _ in self?.view?.onPost(post) }])
            })
        }
    }
}

/// Tells when it was laid out (size, rotation, first content).
private final class MediaCollectionView: UICollectionView {
    var onLayout: (() -> Void)?
    private var laidOut = CGSize.zero
    override func layoutSubviews() {
        super.layoutSubviews()
        let size = CGSize(width: bounds.width, height: contentSize.height + bounds.height)
        guard size != laidOut else { return }
        laidOut = size
        DispatchQueue.main.async { [weak self] in self?.onLayout?() }
    }
}

/// Below the squares: loading, stopped, the end, or why there is nothing.
private struct MediaListEnd: View {
    @ObservedObject var list: MediaListModel

    var body: some View {
        VStack(spacing: 10) {
            switch list.status {
            case .idle, .loading: ProgressView().accessibilityLabel("読み込み中")
            case .end: Text(list.posts.isEmpty ? "写真や動画はありません" : "これで全部です")
            case .paused: Text("ここまで探しました"); again("続きを探す")
            case .noAnswer: Text("リレーから返事がありません"); again("もう一度")
            case .offline: Text("リレーにつながっていません"); again("もう一度")
            }
        }
        .font(.subheadline).foregroundStyle(.secondary)
        .multilineTextAlignment(.center)
        .frame(maxWidth: .infinity, minHeight: list.posts.isEmpty ? 220 : 90)
        .padding(.horizontal, 16)
    }

    private func again(_ title: LocalizedStringKey) -> some View {
        Button(title) { list.loadMore() }.buttonStyle(.bordered).tint(Theme.accent)
    }
}

/// One post: its first picture or the first frame of its video, nothing else.
final class MediaSquareCell: UICollectionViewCell {
    /// sharp enough for a third of the screen
    private static let px = 360
    private let picture = UIImageView()
    private let play = UIImageView()
    private let several = UIImageView()
    private let notice = UIImageView()
    private let spinner = UIActivityIndicatorView(style: .medium)
    private var post: MediaPost?
    private var covered = false
    private var loading: Task<Void, Never>?
    private var openPost: (() -> Void)?

    override init(frame: CGRect) {
        super.init(frame: frame)
        contentView.backgroundColor = .tertiarySystemFill
        contentView.clipsToBounds = true
        picture.contentMode = .scaleAspectFill
        picture.clipsToBounds = true
        func mark(_ v: UIImageView, _ symbol: String, _ size: CGFloat) {
            v.image = UIImage(systemName: symbol, withConfiguration: UIImage.SymbolConfiguration(pointSize: size, weight: .semibold))
            v.tintColor = .white
            v.layer.shadowOpacity = 0.6; v.layer.shadowRadius = 3; v.layer.shadowOffset = .zero
        }
        mark(play, "play.fill", 24)
        mark(several, "square.on.square.fill", 14)
        mark(notice, "photo", 24)
        for v in [picture, spinner, notice, play, several] {
            v.translatesAutoresizingMaskIntoConstraints = false
            contentView.addSubview(v)
        }
        NSLayoutConstraint.activate([
            picture.topAnchor.constraint(equalTo: contentView.topAnchor), picture.bottomAnchor.constraint(equalTo: contentView.bottomAnchor),
            picture.leadingAnchor.constraint(equalTo: contentView.leadingAnchor), picture.trailingAnchor.constraint(equalTo: contentView.trailingAnchor),
            several.topAnchor.constraint(equalTo: contentView.topAnchor, constant: 6), several.trailingAnchor.constraint(equalTo: contentView.trailingAnchor, constant: -6),
        ] + [play, notice, spinner].flatMap { [$0.centerXAnchor.constraint(equalTo: contentView.centerXAnchor), $0.centerYAnchor.constraint(equalTo: contentView.centerYAnchor)] })
        isAccessibilityElement = true
    }
    required init?(coder: NSCoder) { fatalError() }

    func show(_ p: MediaPost, covered: Bool, openPost: @escaping () -> Void) {
        let other = post?.files.first != p.files.first || self.covered != covered
        post = p
        self.covered = covered
        self.openPost = openPost
        let video = p.files[0].video
        play.isHidden = !video || covered
        several.isHidden = p.files.count < 2
        accessibilityTraits = [.button, .image]
        accessibilityLabel = L(video ? "%@ さんの動画" : "%@ さんの写真", p.author)
        accessibilityValue = [covered ? L("注意書きのある投稿") : nil, p.files.count > 1 ? L("全部で %@ 件", p.files.count) : nil].compactMap { $0 }.joined(separator: ", ")
        accessibilityCustomActions = [UIAccessibilityCustomAction(name: L("元の投稿を開く")) { [weak self] _ in self?.openPost?(); return true }]
        if other { letGo(); load() }
    }

    override func prepareForReuse() {
        super.prepareForReuse()
        letGo()
        post = nil
    }

    /// Off screen: neither the picture nor its download is needed.
    func letGo() {
        loading?.cancel(); loading = nil
        picture.image = nil
    }

    func load() {
        guard let file = post?.files.first, loading == nil, picture.image == nil else { return }
        if !file.video, let here = ImageLoader.shared.cached(file.url, px: Self.px, square: true) { put(here, file); return }
        notice.isHidden = true
        spinner.startAnimating()
        loading = Task { [weak self] in
            let image = file.video ? await VideoPoster.shared.square(file.url, px: Self.px)
                : await ImageLoader.shared.image(file.url, px: Self.px, few: true, square: true, patient: false)
            guard !Task.isCancelled else { return }
            self?.put(image, file)
        }
    }

    private func put(_ image: UIImage?, _ file: MediaFile) {
        loading = nil
        spinner.stopAnimating()
        picture.image = covered ? image.flatMap(Self.blurred) : image
        // a video without a first frame has its own mark
        notice.isHidden = !(covered || (image == nil && !file.video))
        notice.image = UIImage(systemName: covered ? "eye.slash" : "photo.badge.exclamationmark", withConfiguration: UIImage.SymbolConfiguration(pointSize: 24, weight: .semibold))
        if image == nil, !covered { accessibilityValue = L("読み込めませんでした") }
    }

    /// A few pixels, drawn large: only colours are left.
    private static func blurred(_ image: UIImage) -> UIImage? {
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        return UIGraphicsImageRenderer(size: CGSize(width: 6, height: 6), format: format).image { _ in
            image.draw(in: CGRect(x: 0, y: 0, width: 6, height: 6))
        }
    }
}
