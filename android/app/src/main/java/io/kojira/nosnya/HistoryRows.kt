package io.kojira.nosnya

/**
 * `list` (oldest first) with the rows of `add` it does not have, in time order (iOS
 * inserting). Rows of the same second keep the order they had (shown rows first).
 */
fun <T> inserting(add: List<T>, list: List<T>, id: (T) -> String, at: (T) -> ULong): List<T> {
    val seen = list.mapTo(HashSet(), id)
    val new = add.filter { seen.add(id(it)) }
    return if (new.isEmpty()) list else (list + new).sortedBy(at)
}

/**
 * Which of `count` rows stay when a list holds `most`: those around the row being read
 * (`reading`, its place), the newest ones when that is near the end or unknown.
 */
fun rowsToKeep(count: Int, most: Int, reading: Int?): IntRange {
    if (count <= most) return 0 until count
    val start = minOf(maxOf(0, (reading ?: count) - most / 2), count - most)
    return start until start + most
}
