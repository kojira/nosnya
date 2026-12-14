#include "SongRing.h"

#include <stdatomic.h>
#include <stdlib.h>
#include <string.h>

struct SongRing {
    float *samples;
    uint32_t capacity;
    // Monotonic positions; the producer owns `written`, the render thread owns `read`.
    _Atomic uint64_t written;
    _Atomic uint64_t read;
    _Atomic uint64_t missing;
    _Atomic bool finished;
};

SongRing *song_ring_create(uint32_t capacity) {
    SongRing *ring = calloc(1, sizeof(SongRing));
    if (!ring) return NULL;
    ring->samples = calloc(capacity, sizeof(float));
    if (!ring->samples) {
        free(ring);
        return NULL;
    }
    ring->capacity = capacity;
    atomic_init(&ring->written, 0);
    atomic_init(&ring->read, 0);
    atomic_init(&ring->missing, 0);
    atomic_init(&ring->finished, false);
    return ring;
}

void song_ring_destroy(SongRing *ring) {
    if (!ring) return;
    free(ring->samples);
    free(ring);
}

uint32_t song_ring_write(SongRing *ring, const float *source, uint32_t count) {
    uint64_t written = atomic_load_explicit(&ring->written, memory_order_relaxed);
    uint64_t read = atomic_load_explicit(&ring->read, memory_order_acquire);
    uint64_t space = ring->capacity - (written - read);
    uint32_t n = count < space ? count : (uint32_t)space;
    for (uint32_t i = 0; i < n; i++) {
        ring->samples[(written + i) % ring->capacity] = source[i];
    }
    atomic_store_explicit(&ring->written, written + n, memory_order_release);
    return n;
}

void song_ring_finish(SongRing *ring) {
    atomic_store_explicit(&ring->finished, true, memory_order_release);
}

void song_ring_render(SongRing *ring, float *destination, uint32_t count) {
    // Read `finished` first: if it was set, every sample is already published.
    bool finished = atomic_load_explicit(&ring->finished, memory_order_acquire);
    uint64_t read = atomic_load_explicit(&ring->read, memory_order_relaxed);
    uint64_t written = atomic_load_explicit(&ring->written, memory_order_acquire);
    uint64_t available = written - read;
    uint32_t n = count < available ? count : (uint32_t)available;
    for (uint32_t i = 0; i < n; i++) {
        destination[i] = ring->samples[(read + i) % ring->capacity];
    }
    if (n < count) {
        memset(destination + n, 0, (count - n) * sizeof(float));
        if (!finished) atomic_fetch_add_explicit(&ring->missing, count - n, memory_order_relaxed);
    }
    atomic_store_explicit(&ring->read, read + n, memory_order_release);
}

uint64_t song_ring_played(const SongRing *ring) {
    return atomic_load_explicit(&((SongRing *)ring)->read, memory_order_acquire);
}

uint64_t song_ring_missing(const SongRing *ring) {
    return atomic_load_explicit(&((SongRing *)ring)->missing, memory_order_relaxed);
}

bool song_ring_drained(const SongRing *ring) {
    SongRing *r = (SongRing *)ring;
    return atomic_load_explicit(&r->finished, memory_order_acquire)
        && atomic_load_explicit(&r->read, memory_order_acquire) == atomic_load_explicit(&r->written, memory_order_acquire);
}
