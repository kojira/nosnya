import SwiftUI

/// Looks for the song screen's levels; the last one chosen is kept.
enum SpectrumEffect: String, CaseIterable, Identifiable {
    case bars, mirror, circle, wave, particles, rings
    var id: String { rawValue }

    var name: String {
        switch self {
        case .bars: L("バー")
        case .mirror: L("ミラー")
        case .circle: L("円")
        case .wave: L("波")
        case .particles: L("粒")
        case .rings: L("リング")
        }
    }

    var symbol: String {
        switch self {
        case .bars: "chart.bar.fill"
        case .mirror: "waveform"
        case .circle: "sun.max"
        case .wave: "water.waves"
        case .particles: "sparkles"
        case .rings: "dot.radiowaves.left.and.right"
        }
    }

    private static let key = "songSpectrumEffect"
    static var saved: SpectrumEffect {
        get { UserDefaults.standard.string(forKey: key).flatMap(SpectrumEffect.init(rawValue:)) ?? .bars }
        set { UserDefaults.standard.set(newValue.rawValue, forKey: key) }
    }
}

/// A spark in normalized space (0...1, y down); it streaks along its velocity.
struct SpectrumParticle {
    var x: Float, y: Float, vx: Float, vy: Float
    var age: Float = 0
    let life: Float, hue: Float, size: Float
}

/// A ring from the centre; `radius` is a fraction of the half diagonal.
struct SpectrumRing {
    var radius: Float
    var age: Float = 0
    let speed: Float, life: Float, hue: Float, strength: Float
}

/// What one frame draws: the levels and everything that lingers after them.
struct SpectrumFrame {
    var levels: [Float] = []
    /// the levels falling slowly: the afterimage drawn faintly behind
    var ghost: [Float] = []
    /// peak marks that hold, then fall
    var caps: [Float] = []
    /// recent frames, newest last
    var history: [[Float]] = []
    var bass: Float = 0
    /// 1 right after a low-note hit, fading to 0
    var kick: Float = 0
    var rotation: Float = 0
    var particles: [SpectrumParticle] = []
    var rings: [SpectrumRing] = []
    var idle = true
    var time: Double = 0
}

/// Moves the afterimages, peak marks, sparks and rings on from frame to frame.
/// Stopped, it plays a faint slow pattern instead of the song's levels.
final class SpectrumScene {
    static let maxParticles = 400
    private static let historyLength = 8
    private var frame = SpectrumFrame()
    private var holds: [Float] = []
    private var bassAverage: Float = 0
    private var lastKick: Double = 0
    private var lastIdleSpawn: Double = 0
    private var last: Double = 0

    func step(levels input: [Float], playing: Bool, effect: SpectrumEffect, now: Double) -> SpectrumFrame {
        let dt = Float(min(0.1, max(0, now - last)))
        last = now
        let count = SongSpectrum.bands
        let levels = playing && input.count == count ? input : Self.idleLevels(count: count, time: now)
        let previous = frame.levels.count == count ? frame.levels : levels
        if frame.ghost.count != count { frame.ghost = levels; frame.caps = levels; holds = Array(repeating: 0, count: count) }
        for b in 0..<count {
            frame.ghost[b] = max(levels[b], frame.ghost[b] - 0.35 * dt)
            if levels[b] >= frame.caps[b] { frame.caps[b] = levels[b]; holds[b] = 0.35 }
            else if holds[b] > 0 { holds[b] -= dt }
            else { frame.caps[b] = max(levels[b], frame.caps[b] - 0.45 * dt) }
        }
        frame.history.append(levels)
        if frame.history.count > Self.historyLength { frame.history.removeFirst() }
        let bass = levels.prefix(5).reduce(0, +) / 5
        bassAverage += (bass - bassAverage) * min(1, 4 * dt)
        let hit = playing && bass > 0.35 && bass - bassAverage > 0.1 && now - lastKick > 0.12
        if hit { lastKick = now }
        frame.kick = hit ? 1 : max(0, frame.kick - 2.5 * dt)
        frame.bass = bass
        let energy = levels.reduce(0, +) / Float(count)
        frame.rotation += dt * (0.12 + 0.9 * energy)
        frame.levels = levels
        frame.idle = !playing
        frame.time = now
        switch effect {
        case .particles: stepParticles(levels, previous: previous, hit: hit, dt: dt, now: now)
        case .rings: stepRings(levels, previous: previous, hit: hit, dt: dt, now: now)
        default: frame.particles.removeAll(); frame.rings.removeAll()
        }
        return frame
    }

    private static func idleLevels(count: Int, time: Double) -> [Float] {
        (0..<count).map { b in
            let wave = 0.5 + 0.5 * sin(time * 0.9 + Double(b) * 0.38)
            return Float(0.05 + 0.06 * wave * (1 - Double(b) / Double(count) * 0.5))
        }
    }

    private func stepParticles(_ levels: [Float], previous: [Float], hit: Bool, dt: Float, now: Double) {
        let count = levels.count
        var sparks = frame.particles
        for b in 0..<count {
            let level = levels[b], rise = level - previous[b]
            let x = (Float(b) + 0.5) / Float(count), hue = Float(b) / Float(count)
            var n = rise > 0.08 && level > 0.25 ? 1 + Int(level * 3) : 0
            if Float.random(in: 0...1) < level * level * dt * 5 { n += 1 }
            for _ in 0..<n {
                sparks.append(SpectrumParticle(x: x + .random(in: -0.01...0.01), y: 1 - level * 0.85,
                                               vx: .random(in: -0.12...0.12), vy: -(0.35 + level * .random(in: 0.5...1.0)),
                                               life: .random(in: 1.0...2.0), hue: hue, size: 1.2 + level * 2))
            }
        }
        if hit {
            // a low-note hit: a burst from the bottom centre, the harder the more
            for _ in 0..<(30 + Int(frame.bass * 50)) {
                let angle = Float.pi * 1.5 + .random(in: -1.25...1.25), speed = Float.random(in: 0.5...1.4) * (0.6 + frame.bass)
                sparks.append(SpectrumParticle(x: 0.5 + .random(in: -0.08...0.08), y: 1, vx: cos(angle) * speed * 0.7, vy: sin(angle) * speed,
                                               life: .random(in: 1.2...2.4), hue: .random(in: 0...0.25), size: .random(in: 1.5...3.5)))
            }
        }
        if frame.idle, now - lastIdleSpawn > 0.35 {
            lastIdleSpawn = now
            sparks.append(SpectrumParticle(x: .random(in: 0.05...0.95), y: 1.02, vx: .random(in: -0.02...0.02), vy: -.random(in: 0.08...0.16),
                                           life: .random(in: 3...5), hue: .random(in: 0...1), size: .random(in: 1...2)))
        }
        if sparks.count > Self.maxParticles { sparks.removeFirst(sparks.count - Self.maxParticles) }
        let drag = max(0, 1 - 0.7 * dt)
        for i in sparks.indices {
            sparks[i].vy += 0.32 * dt
            sparks[i].vx *= drag; sparks[i].vy *= drag
            sparks[i].x += sparks[i].vx * dt; sparks[i].y += sparks[i].vy * dt
            sparks[i].age += dt
        }
        sparks.removeAll { $0.age > $0.life || $0.y > 1.15 || $0.x < -0.1 || $0.x > 1.1 }
        frame.particles = sparks
    }

    private func stepRings(_ levels: [Float], previous: [Float], hit: Bool, dt: Float, now: Double) {
        var rings = frame.rings
        if hit {
            rings.append(SpectrumRing(radius: 0.06, speed: 0.45 + frame.bass * 0.5, life: 1.8, hue: Float(now.truncatingRemainder(dividingBy: 20) / 20), strength: 1))
        }
        let count = levels.count, mid = levels[(count / 3)..<count]
        let rise = zip(mid, previous[(count / 3)..<count]).map { $0 - $1 }.max() ?? 0
        if !frame.idle, rise > 0.15, rings.last.map({ $0.age > 0.15 }) ?? true {
            rings.append(SpectrumRing(radius: 0.04, speed: 0.3, life: 1.2, hue: 0.15 + .random(in: 0...0.2), strength: 0.5))
        }
        if frame.idle, now - lastIdleSpawn > 2.6 {
            lastIdleSpawn = now
            rings.append(SpectrumRing(radius: 0.03, speed: 0.18, life: 3.2, hue: .random(in: 0...0.3), strength: 0.45))
        }
        for i in rings.indices { rings[i].radius += rings[i].speed * dt; rings[i].age += dt }
        rings.removeAll { $0.age > $0.life }
        if rings.count > 24 { rings.removeFirst(rings.count - 24) }
        frame.rings = rings
    }
}
