package io.kojira.nosnya

/**
 * Tells the core which posts are on screen (iOS ShownPosts): those looked at lately are
 * kept the longest when the post database gets full. `look` is called about once a second
 * and asks what is really visible then, instead of following each row while scrolling:
 * rows only prepared, or flicked past in between, do not count. Stays on this device.
 * Main thread only.
 */
class ShownPosts(private val report: (List<String>) -> Unit) {
    private val sources = LinkedHashSet<() -> List<String>>()

    /** reported since `since` */
    private val reported = HashSet<String>()
    private var since: Long? = null

    /** `source`: ids of the events a screen shows at the moment it is asked */
    fun add(source: () -> List<String>) { sources.add(source) }

    fun remove(source: () -> List<String>) { sources.remove(source) }

    /** `now`: milliseconds of a clock that only goes forward */
    fun look(now: Long) {
        if (since.let { it == null || now - it > AGAIN }) {
            reported.clear()
            since = now
        }
        val new = sources.flatMap { it() }.filter(reported::add)
        if (new.isNotEmpty()) report(new)
    }

    companion object {
        /** between two looks, in milliseconds */
        const val EVERY = 1_000L

        /** what stays on screen is reported again after this */
        const val AGAIN = 60_000L
    }
}
