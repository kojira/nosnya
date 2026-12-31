package io.kojira.nosnya

import kotlin.math.PI
import kotlin.math.cos
import kotlin.math.max
import kotlin.math.min
import kotlin.math.sin
import kotlin.random.Random

/** Looks for the song screen's levels; the last one chosen is kept (iOS SpectrumEffect, "songSpectrumEffect"). */
enum class SpectrumEffect(val key: String, val label: Int) {
    Bars("bars", R.string.fx_bars), Mirror("mirror", R.string.fx_mirror), Circle("circle", R.string.fx_circle),
    Wave("wave", R.string.fx_wave), Particles("particles", R.string.fx_particles), Rings("rings", R.string.fx_rings);

    companion object {
        fun of(key: String?) = entries.firstOrNull { it.key == key } ?: Bars
    }
}

/** a spark in normalized space (0..1, y down); it streaks along its velocity */
class SpectrumParticle(var x: Float, var y: Float, var vx: Float, var vy: Float, val life: Float, val hue: Float, val size: Float) { var age = 0f }

/** a ring from the centre; `radius` is a fraction of the half diagonal */
class SpectrumRing(var radius: Float, val speed: Float, val life: Float, val hue: Float, val strength: Float) { var age = 0f }

/** What one frame draws: the levels and everything that lingers after them (iOS SpectrumFrame). */
class SpectrumFrame {
    var levels = FloatArray(0)
    /** the levels falling slowly: the afterimage drawn faintly behind */
    var ghost = FloatArray(0)
    /** peak marks that hold, then fall */
    var caps = FloatArray(0)
    /** recent frames, newest last */
    val history = ArrayDeque<FloatArray>()
    var bass = 0f
    /** 1 right after a low-note hit, fading to 0 */
    var kick = 0f
    var rotation = 0f
    val particles = ArrayList<SpectrumParticle>()
    val rings = ArrayList<SpectrumRing>()
    var idle = true
}

/**
 * Moves the afterimages, peak marks, sparks and rings on from frame to frame (iOS SpectrumScene).
 * Stopped, it plays a faint slow pattern instead of the song's levels.
 */
class SpectrumScene {
    val frame = SpectrumFrame()
    private var holds = FloatArray(0)
    private var bassAverage = 0f
    private var lastKick = 0.0
    private var lastIdleSpawn = 0.0
    private var last = 0.0

    private fun rnd(a: Float, b: Float) = a + Random.nextFloat() * (b - a)

    fun step(input: FloatArray, playing: Boolean, effect: SpectrumEffect, now: Double): SpectrumFrame {
        val dt = min(0.1, max(0.0, now - last)).toFloat()
        last = now
        val count = SongSpectrum.BANDS
        val levels = if (playing && input.size == count) input else idleLevels(count, now)
        val previous = if (frame.levels.size == count) frame.levels else levels
        if (frame.ghost.size != count) { frame.ghost = levels.copyOf(); frame.caps = levels.copyOf(); holds = FloatArray(count) }
        for (b in 0 until count) {
            frame.ghost[b] = max(levels[b], frame.ghost[b] - 0.35f * dt)
            if (levels[b] >= frame.caps[b]) { frame.caps[b] = levels[b]; holds[b] = 0.35f }
            else if (holds[b] > 0) holds[b] -= dt
            else frame.caps[b] = max(levels[b], frame.caps[b] - 0.45f * dt)
        }
        frame.history.addLast(levels)
        if (frame.history.size > 8) frame.history.removeFirst()
        val bass = (0 until 5).sumOf { levels[it].toDouble() }.toFloat() / 5
        bassAverage += (bass - bassAverage) * min(1f, 4 * dt)
        val hit = playing && bass > 0.35f && bass - bassAverage > 0.1f && now - lastKick > 0.12
        if (hit) lastKick = now
        frame.kick = if (hit) 1f else max(0f, frame.kick - 2.5f * dt)
        frame.bass = bass
        frame.rotation += dt * (0.12f + 0.9f * levels.average().toFloat())
        frame.levels = levels
        frame.idle = !playing
        when (effect) {
            SpectrumEffect.Particles -> stepParticles(levels, previous, hit, dt, now)
            SpectrumEffect.Rings -> stepRings(levels, previous, hit, dt, now)
            else -> { frame.particles.clear(); frame.rings.clear() }
        }
        return frame
    }

    private fun idleLevels(count: Int, time: Double) = FloatArray(count) { b ->
        val wave = 0.5 + 0.5 * sin(time * 0.9 + b * 0.38)
        (0.05 + 0.06 * wave * (1 - b.toDouble() / count * 0.5)).toFloat()
    }

    private fun stepParticles(levels: FloatArray, previous: FloatArray, hit: Boolean, dt: Float, now: Double) {
        val count = levels.size
        val sparks = frame.particles
        for (b in 0 until count) {
            val level = levels[b]
            val rise = level - previous[b]
            val x = (b + 0.5f) / count
            val hue = b.toFloat() / count
            var n = if (rise > 0.08f && level > 0.25f) 1 + (level * 3).toInt() else 0
            if (Random.nextFloat() < level * level * dt * 5) n += 1
            repeat(n) {
                sparks.add(SpectrumParticle(x + rnd(-0.01f, 0.01f), 1 - level * 0.85f, rnd(-0.12f, 0.12f), -(0.35f + level * rnd(0.5f, 1f)), rnd(1f, 2f), hue, 1.2f + level * 2))
            }
        }
        if (hit) {
            // a low-note hit: a burst from the bottom centre, the harder the more
            repeat(30 + (frame.bass * 50).toInt()) {
                val angle = PI.toFloat() * 1.5f + rnd(-1.25f, 1.25f)
                val speed = rnd(0.5f, 1.4f) * (0.6f + frame.bass)
                sparks.add(SpectrumParticle(0.5f + rnd(-0.08f, 0.08f), 1f, cos(angle) * speed * 0.7f, sin(angle) * speed, rnd(1.2f, 2.4f), rnd(0f, 0.25f), rnd(1.5f, 3.5f)))
            }
        }
        if (frame.idle && now - lastIdleSpawn > 0.35) {
            lastIdleSpawn = now
            sparks.add(SpectrumParticle(rnd(0.05f, 0.95f), 1.02f, rnd(-0.02f, 0.02f), -rnd(0.08f, 0.16f), rnd(3f, 5f), rnd(0f, 1f), rnd(1f, 2f)))
        }
        if (sparks.size > MAX_PARTICLES) sparks.subList(0, sparks.size - MAX_PARTICLES).clear()
        val drag = max(0f, 1 - 0.7f * dt)
        for (s in sparks) {
            s.vy += 0.32f * dt
            s.vx *= drag; s.vy *= drag
            s.x += s.vx * dt; s.y += s.vy * dt
            s.age += dt
        }
        sparks.removeAll { it.age > it.life || it.y > 1.15f || it.x < -0.1f || it.x > 1.1f }
    }

    private fun stepRings(levels: FloatArray, previous: FloatArray, hit: Boolean, dt: Float, now: Double) {
        val rings = frame.rings
        if (hit) rings.add(SpectrumRing(0.06f, 0.45f + frame.bass * 0.5f, 1.8f, ((now % 20) / 20).toFloat(), 1f))
        val count = levels.size
        val rise = (count / 3 until count).maxOfOrNull { levels[it] - previous[it] } ?: 0f
        if (!frame.idle && rise > 0.15f && (rings.lastOrNull()?.let { it.age > 0.15f } != false)) {
            rings.add(SpectrumRing(0.04f, 0.3f, 1.2f, 0.15f + rnd(0f, 0.2f), 0.5f))
        }
        if (frame.idle && now - lastIdleSpawn > 2.6) {
            lastIdleSpawn = now
            rings.add(SpectrumRing(0.03f, 0.18f, 3.2f, rnd(0f, 0.3f), 0.45f))
        }
        for (r in rings) { r.radius += r.speed * dt; r.age += dt }
        rings.removeAll { it.age > it.life }
        if (rings.size > 24) rings.subList(0, rings.size - 24).clear()
    }

    companion object { const val MAX_PARTICLES = 400 }
}
