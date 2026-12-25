import SwiftUI
import UIKit

/// Crop screen like the Photos app: the frame stays on screen while the photo
/// moves and zooms under it; corners and edges resize the frame, which then
/// grows back to fill the screen. Works in the turned photo's space.
final class PhotoCropView: UIView {
    /// called after each gesture with the new crop
    var onChange: ((PhotoCrop) -> Void)?
    private(set) var rect: CGRect = .zero
    private(set) var turns = 0
    var aspect: CGFloat?
    private var photoSize: CGSize = .zero
    /// the photo with its markup (no crop), drawn under the frame
    private var image: UIImage?

    /// turned space → view: view = p * zoom + pan
    private var zoom: CGFloat = 1
    private var pan: CGPoint = .zero
    private var interacting = false

    private enum Drag { case handle(CropHandle), move }
    private var drag: Drag?
    private var dragStart: CGPoint = .zero
    private var startRect: CGRect = .zero
    private var startPan: CGPoint = .zero
    private var animation: CADisplayLink?
    private var animFrom: (CGFloat, CGPoint) = (1, .zero)
    private var animTo: (CGFloat, CGPoint) = (1, .zero)
    private var animStart: CFTimeInterval = 0

    private let margin: CGFloat = 28
    private var bounded: CGRect { CGRect(origin: .zero, size: turnedSize) }
    private var turnedSize: CGSize { turns % 2 == 0 ? photoSize : CGSize(width: photoSize.height, height: photoSize.width) }
    private var frameOnScreen: CGRect { CGRect(x: rect.minX * zoom + pan.x, y: rect.minY * zoom + pan.y, width: rect.width * zoom, height: rect.height * zoom) }

    override init(frame: CGRect) {
        super.init(frame: frame)
        backgroundColor = .black
        contentMode = .redraw
        isMultipleTouchEnabled = true
        addGestureRecognizer(UIPinchGestureRecognizer(target: self, action: #selector(onPinch(_:))))
        isAccessibilityElement = true
        accessibilityIdentifier = "photoCrop"
        accessibilityLabel = L("切り抜き")
    }
    required init?(coder: NSCoder) { fatalError() }

    func set(image: UIImage, photo: CGSize, crop: PhotoCrop) {
        self.image = image
        photoSize = photo
        load(crop)
    }

    /// the markup under the frame changed (an undo or redo here)
    func show(_ image: UIImage) {
        guard image !== self.image else { return }
        self.image = image
        setNeedsDisplay()
    }

    /// show `crop` (after an undo, a turn or a reset) unless a gesture is running
    func load(_ crop: PhotoCrop) {
        guard drag == nil, !interacting else { return }
        let r = crop.turnedRect(photo: photoSize)
        let same = abs(r.minX - rect.minX) < 0.5 && abs(r.minY - rect.minY) < 0.5 && abs(r.width - rect.width) < 0.5 && abs(r.height - rect.height) < 0.5
        guard !same || crop.turns != turns else { return }
        turns = crop.turns
        rect = r
        fitNow()
    }

    var crop: PhotoCrop { PhotoCrop.fromTurned(rect, turns: turns, photo: photoSize) }

    private var placedSize: CGSize = .zero
    override func layoutSubviews() {
        super.layoutSubviews()
        guard bounds.size != placedSize else { return }
        placedSize = bounds.size
        animation?.invalidate(); animation = nil // it was heading for the old size
        fitNow()
    }

    private func fitted() -> (CGFloat, CGPoint) {
        let area = bounds.insetBy(dx: margin, dy: margin)
        guard rect.width > 0, rect.height > 0, area.width > 0 else { return (zoom, pan) }
        let z = min(area.width / rect.width, area.height / rect.height)
        return (z, CGPoint(x: area.midX - rect.midX * z, y: area.midY - rect.midY * z))
    }
    private func fitNow() { (zoom, pan) = fitted(); updateValue(); setNeedsDisplay() }

    /// grow the frame back to fill the screen (Photos does this after a resize)
    private func fitAnimated() {
        animation?.invalidate()
        animFrom = (zoom, pan)
        animTo = fitted()
        animStart = CACurrentMediaTime()
        let link = CADisplayLink(target: self, selector: #selector(step))
        link.add(to: .main, forMode: .common)
        animation = link
    }
    @objc private func step() {
        let t = min(1, (CACurrentMediaTime() - animStart) / 0.25)
        let e = 1 - pow(1 - t, 3)
        zoom = animFrom.0 + (animTo.0 - animFrom.0) * e
        pan = CGPoint(x: animFrom.1.x + (animTo.1.x - animFrom.1.x) * e, y: animFrom.1.y + (animTo.1.y - animFrom.1.y) * e)
        setNeedsDisplay()
        if t >= 1 { animation?.invalidate(); animation = nil }
    }

    private func updateValue() {
        let c = crop
        accessibilityValue = String(format: "%.0f,%.0f,%.0f,%.0f,%d", c.rect.minX, c.rect.minY, c.rect.width, c.rect.height, c.turns)
    }

    private func finish() {
        interacting = false
        updateValue()
        onChange?(crop)
        fitAnimated()
    }

    // MARK: touches

    private func handle(at p: CGPoint) -> Drag? {
        let f = frameOnScreen
        let reach: CGFloat = 26
        var h: CropHandle = []
        let nearX = p.x > f.minX - reach && p.x < f.maxX + reach
        let nearY = p.y > f.minY - reach && p.y < f.maxY + reach
        if nearY && abs(p.x - f.minX) < reach { h.insert(.left) } else if nearY && abs(p.x - f.maxX) < reach { h.insert(.right) }
        if nearX && abs(p.y - f.minY) < reach { h.insert(.top) } else if nearX && abs(p.y - f.maxY) < reach { h.insert(.bottom) }
        if !h.isEmpty { return .handle(h) }
        return f.contains(p) ? .move : nil
    }

    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard event?.allTouches?.count == 1, let t = touches.first else { cancelDrag(); return }
        animation?.invalidate(); animation = nil
        drag = handle(at: t.location(in: self))
        guard drag != nil else { return }
        interacting = true
        dragStart = t.location(in: self)
        startRect = rect
        startPan = pan
        setNeedsDisplay()
    }

    override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard let drag, let t = touches.first, event?.allTouches?.count == 1 else { return }
        let p = t.location(in: self)
        let d = CGPoint(x: (p.x - dragStart.x) / zoom, y: (p.y - dragStart.y) / zoom)
        switch drag {
        case .handle(let h):
            rect = CropGeometry.resize(startRect, handle: h, by: d, bounds: bounded, aspect: aspect, minSide: 60 / zoom)
        case .move:
            // the photo follows the finger under a fixed frame
            var r = startRect
            r.origin = CGPoint(x: r.minX - d.x, y: r.minY - d.y)
            rect = CropGeometry.clamp(r, in: bounded)
            pan = CGPoint(x: startPan.x + (startRect.minX - rect.minX) * zoom, y: startPan.y + (startRect.minY - rect.minY) * zoom)
        }
        setNeedsDisplay()
    }

    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard drag != nil else { return }
        drag = nil
        finish()
    }
    override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) { cancelDrag() }

    private func cancelDrag() {
        guard drag != nil else { return }
        drag = nil
        finish()
    }

    /// zoom the photo under the fixed frame (keeps the point under the fingers)
    @objc private func onPinch(_ g: UIPinchGestureRecognizer) {
        switch g.state {
        case .began:
            drag = nil
            animation?.invalidate(); animation = nil
            interacting = true
        case .changed:
            let f = frameOnScreen
            let c = g.location(in: self)
            let under = CGPoint(x: (c.x - pan.x) / zoom, y: (c.y - pan.y) / zoom)
            // no smaller than the whole photo, no closer than 60 pt per 8 px
            let least = max(f.width / bounded.width, f.height / bounded.height)
            let most = max(least, 60 / 8)
            let z = min(max(zoom * g.scale, least), most)
            g.scale = 1
            var p = CGPoint(x: c.x - under.x * z, y: c.y - under.y * z)
            var r = CGRect(x: (f.minX - p.x) / z, y: (f.minY - p.y) / z, width: f.width / z, height: f.height / z)
            r = CropGeometry.clamp(r, in: bounded)
            p = CGPoint(x: f.minX - r.minX * z, y: f.minY - r.minY * z)
            zoom = z; pan = p; rect = r
            setNeedsDisplay()
        default:
            finish()
        }
    }

    // MARK: drawing

    override func draw(_ area: CGRect) {
        guard let ctx = UIGraphicsGetCurrentContext(), let image else { return }
        ctx.saveGState()
        ctx.translateBy(x: pan.x, y: pan.y)
        ctx.scaleBy(x: zoom, y: zoom)
        ctx.concatenate(PhotoCrop(rect: CGRect(origin: .zero, size: photoSize), turns: turns).outputTransform())
        image.draw(in: CGRect(origin: .zero, size: photoSize))
        ctx.restoreGState()

        let f = frameOnScreen
        // dim outside the frame
        ctx.addRect(bounds)
        ctx.addRect(f)
        ctx.setFillColor(UIColor.black.withAlphaComponent(interacting ? 0.45 : 0.62).cgColor)
        ctx.fillPath(using: .evenOdd)
        // rule of thirds while moving
        if interacting {
            ctx.setStrokeColor(UIColor.white.withAlphaComponent(0.7).cgColor)
            ctx.setLineWidth(0.5)
            for i in 1...2 {
                let x = f.minX + f.width * CGFloat(i) / 3, y = f.minY + f.height * CGFloat(i) / 3
                ctx.move(to: CGPoint(x: x, y: f.minY)); ctx.addLine(to: CGPoint(x: x, y: f.maxY))
                ctx.move(to: CGPoint(x: f.minX, y: y)); ctx.addLine(to: CGPoint(x: f.maxX, y: y))
            }
            ctx.strokePath()
        }
        ctx.setStrokeColor(UIColor.white.cgColor)
        ctx.setLineWidth(1)
        ctx.stroke(f)
        // corner handles
        let l = min(22, f.width / 3, f.height / 3), w: CGFloat = 3
        ctx.setFillColor(UIColor.white.cgColor)
        for (x, y, sx, sy) in [(f.minX, f.minY, 1.0, 1.0), (f.maxX, f.minY, -1.0, 1.0), (f.minX, f.maxY, 1.0, -1.0), (f.maxX, f.maxY, -1.0, -1.0)] {
            ctx.fill(CGRect(x: sx > 0 ? x - w : x - l + w, y: sy > 0 ? y - w : y, width: l, height: w).standardized)
            ctx.fill(CGRect(x: sx > 0 ? x - w : x, y: sy > 0 ? y - w : y - l + w, width: w, height: l).standardized)
        }
    }
}

struct PhotoCropRepresentable: UIViewRepresentable {
    @ObservedObject var doc: DrawDocument
    /// photo with markup and stamps, without the crop
    let image: UIImage

    func makeUIView(context: Context) -> PhotoCropView {
        let v = PhotoCropView()
        v.set(image: image, photo: doc.photoSize, crop: doc.cropOrFull)
        v.aspect = doc.cropAspect.ratio(photo: turned(doc.cropOrFull.turns))
        v.onChange = { [weak doc] c in doc?.setCrop(c) }
        return v
    }

    func updateUIView(_ v: PhotoCropView, context: Context) {
        v.show(image)
        v.load(doc.cropOrFull)
        v.aspect = doc.cropAspect.ratio(photo: turned(doc.cropOrFull.turns))
    }

    private func turned(_ turns: Int) -> CGSize {
        turns % 2 == 0 ? doc.photoSize : CGSize(width: doc.photoSize.height, height: doc.photoSize.width)
    }
}
