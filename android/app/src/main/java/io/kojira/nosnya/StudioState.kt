package io.kojira.nosnya

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlin.math.max
import kotlin.math.min
import uniffi.nosnya_core.auditionScore

/** The composer open over the app: whose drafts, which draft, and whether the lyrics open first. */
class StudioSession(val owner: String, val draft: StudioDraft, val lyricsFirst: Boolean = false)

/** what is playing: ticks of the score, the frames of one pass of them, and whether it loops */
class StudioPlaying(val from: Int, val until: Int, val frames: ULong, val loops: Boolean)

/** The composer's editing state and actions (iOS StudioEditor's state and private functions). */
class StudioState(val owner: String, draft: StudioDraft) {
    val draftId = draft.id
    var score by mutableStateOf(draft.score)
    var track by mutableIntStateOf(min(draft.score.locked, draft.score.tracks.size - 1))
    /** tick at the roll's left edge; the view is one bar wide and can straddle two */
    var start by mutableIntStateOf(0)
    /** the whole song shrunk into the roll's place, instead of the roll */
    var overview by mutableStateOf(false)
    var triplets by mutableStateOf(false)
    /** the piano roll's lowest row, in semitones from C0 (48 = C4) */
    var lowest by mutableIntStateOf(PianoRollSpec.DEFAULT_LOWEST)
    /** while playing, the shown bar follows the playhead until the user picks a bar or scrolls */
    var following by mutableStateOf(true)
    var playing by mutableStateOf<StudioPlaying?>(null)
    var undo by mutableStateOf(listOf<StudioScore>())
    var redo by mutableStateOf(listOf<StudioScore>())
    var muted by mutableStateOf(setOf<Int>())
    var hidden by mutableStateOf(setOf<Int>())
    var loop by mutableStateOf(false)
    var through by mutableIntStateOf(0)
    var sending by mutableStateOf(false)
    var message by mutableStateOf<String?>(null)
    val token = java.util.UUID.randomUUID().toString()

    val bar: Int get() = start / StudioTime.BAR
    val step: Int get() = StudioTime.BEAT / (if (triplets) 3 else 4)
    val locked: Boolean get() = track < score.locked
    val current: StudioTrack get() = score.tracks[track]
    val isPlaying: Boolean get() = SongPlayer.owner == token

    fun canPublish(canPost: Boolean): Boolean = score.title.isNotBlank() && score.title.codePointCount(0, score.title.length) <= 64 &&
        score.hasNewContent && score.lyricsPublishable && canPost

    fun draft() = StudioDraft(draftId, score)

    fun edit(change: (StudioScore) -> StudioScore) { score = change(score) }
    fun editTrack(i: Int = track, change: (StudioTrack) -> StudioTrack) {
        score = score.copy(tracks = score.tracks.mapIndexed { j, t -> if (j == i) change(t) else t })
    }

    /** the roll from the head of `bar` */
    fun show(bar: Int) { start = min(max(0, score.bars - 1), max(0, bar)) * StudioTime.BAR }

    fun checkpoint() {
        stop(); undo = (undo + score).takeLast(40); redo = emptyList()
    }

    fun undoOnce() { val old = undo.lastOrNull() ?: return; undo = undo.dropLast(1); redo = redo + score; restore(old) }
    fun redoOnce() { val old = redo.lastOrNull() ?: return; redo = redo.dropLast(1); undo = undo + score; restore(old) }

    private fun restore(old: StudioScore) {
        stop(); track = min(track, old.tracks.size - 1); start = min(start, (old.bars - 1) * StudioTime.BAR)
        through = min(through, old.bars - 1); score = old
        hidden = hidden.filter { it < old.tracks.size }.toSet()
        muted = muted.filter { it < old.tracks.size }.toSet()
    }

    fun addTrack() { checkpoint(); score = score.copy(tracks = score.tracks + StudioTrack()); track = score.tracks.size - 1 }

    fun appendBar(copy: Boolean) {
        checkpoint()
        val first = bar * StudioTime.BAR
        val target = score.bars * StudioTime.BAR
        if (copy) {
            score = score.copy(tracks = score.tracks.mapIndexed { i, t ->
                if (i < score.locked) t else t.copy(notes = t.notes + t.notes.filter { it.start >= first && it.start < first + StudioTime.BAR }.map {
                    StudioNote(target + it.start - first, min(it.length, first + StudioTime.BAR - it.start), it.pitch)
                })
            })
        }
        score = score.copy(bars = score.bars + 1); show(score.bars - 1)
    }

    fun setScene(art: String, bar: Int) {
        checkpoint()
        if (score.scenes.any { it.bar == bar }) { score = score.copy(scenes = score.scenes.map { if (it.bar == bar) it.copy(art = art) else it }); return }
        if (score.scenes.size >= StudioScore.MAX_SCENES) return
        score = score.copy(scenes = (score.scenes + StudioScene(art, bar)).sortedBy { it.bar })
    }

    fun moveScene(from: Int, by: Int) {
        val target = from + by
        if (target !in 0 until score.bars || score.scenes.any { it.bar == target } || score.scenes.none { it.bar == from }) return
        checkpoint()
        score = score.copy(scenes = score.scenes.map { if (it.bar == from) it.copy(bar = target) else it }.sortedBy { it.bar })
        show(target)
    }

    fun removeScene(bar: Int) { checkpoint(); score = score.copy(scenes = score.scenes.filter { it.bar != bar }) }

    fun tap(position: Int, pitch: String) {
        if (locked) return
        checkpoint()
        // hit-test the actual note, not the grid cell: the other grid can straddle it
        if (current.notes.any { it.pitch == pitch && position >= it.start && position < it.end }) {
            editTrack { it.replace(position, position + 1, emptyList()) }
            return
        }
        val tick = position / step * step
        val note = StudioNote(tick, step, pitch)
        editTrack { it.replace(tick, note.end, listOf(note)) }
        play(tick)
    }

    fun stretch(note: StudioNote) {
        if (locked) return
        checkpoint()
        editTrack { it.replace(note.start, note.end, listOf(note)) }
    }

    fun stop() { if (isPlaying) SongPlayer.stop(); playing = null }

    /** plays the song (or the looped bars); with `note`, only that note of the selected track */
    fun play(note: Int? = null, cannotPlay: String = "") {
        stop()
        val from = note ?: if (loop) bar * StudioTime.BAR else 0
        val until = note?.let { it + step } ?: if (loop) (max(bar, through) + 1) * StudioTime.BAR else score.bars * StudioTime.BAR
        val silent = if (note == null) muted else score.tracks.indices.filter { it != track }.toSet()
        val wire = score.wire(from until until, silent, loop && note == null) ?: return
        val audio = auditionScore(wire) ?: return
        runCatching { SongPlayer.play(audio, token) }.onFailure { message = String.format(cannotPlay, it.message ?: ""); return }
        playing = if (note == null) StudioPlaying(from, until, audio.frameCount(), loop) else null
        following = true
    }

    /** score tick being heard: the player's frame within one pass of the range */
    fun playheadTick(p: StudioPlaying): Double =
        p.from + SongPlayer.position(p.frames).toDouble() / max(1uL, p.frames).toDouble() * (p.until - p.from)
}
