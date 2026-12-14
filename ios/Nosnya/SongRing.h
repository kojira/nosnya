#ifndef SONG_RING_H
#define SONG_RING_H

#include <stdbool.h>
#include <stdint.h>

/// Single-producer, single-consumer sample ring for song playback.
/// The producer thread writes mixed samples; the audio render thread reads them
/// without locks or allocation. Frames the render thread needed but could not
/// get (before the producer finished) are counted as missing.
typedef struct SongRing SongRing;

SongRing *song_ring_create(uint32_t capacity);
void song_ring_destroy(SongRing *ring);

/// Producer: copies up to `count` samples; returns how many fit.
uint32_t song_ring_write(SongRing *ring, const float *source, uint32_t count);
/// Producer: no more samples will be written.
void song_ring_finish(SongRing *ring);

/// Render thread: fills `count` frames, padding with zeros when the ring is empty.
void song_ring_render(SongRing *ring, float *destination, uint32_t count);

/// Song frames handed to the render thread so far.
uint64_t song_ring_played(const SongRing *ring);
/// Frames the render thread had to pad while more samples were still expected.
uint64_t song_ring_missing(const SongRing *ring);
/// True once the producer finished and every written sample was rendered.
bool song_ring_drained(const SongRing *ring);

#endif
