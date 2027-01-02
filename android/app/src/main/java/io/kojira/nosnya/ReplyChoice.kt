package io.kojira.nosnya

import uniffi.nosnya_core.ReplyRecipient

/**
 * Whom the reply being written notifies (iOS ReplyChoice). Kept for one post and one account:
 * closing the big composer keeps it, another post, posting or another account does not.
 * `people`: null while the post is not on the device, so nobody can tell. `picked`: what the user changed.
 */
data class ReplyChoice(
    val postId: String? = null, val owner: String? = null, val people: List<ReplyRecipient>? = null, val picked: Map<String, Boolean> = emptyMap(),
) {
    /** The post now answered, by whom, and the people as the core knows them now. */
    fun answering(id: String, owner: String?, people: List<ReplyRecipient>?): ReplyChoice =
        if (id == postId && owner == this.owner) copy(people = people) else ReplyChoice(id, owner, people)

    fun isOn(p: ReplyRecipient): Boolean = picked[p.pubkey] ?: p.initial
    fun toggled(p: ReplyRecipient): ReplyChoice = copy(picked = picked + (p.pubkey to !isOn(p)))

    /** Nobody but who wrote the post (whether or not they are on). */
    val onlyAuthor: Boolean get() = people.orEmpty().all { it.author || !isOn(it) }

    /** Everyone, or only who wrote the post. */
    fun withAll(all: Boolean): ReplyChoice = copy(picked = picked + people.orEmpty().associate { it.pubkey to (all || it.author) })

    /** not whom the reply would notify by itself */
    val changed: Boolean get() = people.orEmpty().any { isOn(it) != it.initial }

    /** The people to send a reply to `id` to; null when they are not known. */
    fun chosen(id: String): List<String>? = if (id == postId) people?.filter(::isOn)?.map { it.pubkey } else null

    /** How many people are notified, with those the text mentions. */
    fun count(mentioned: List<String>, me: String?): Int =
        (people.orEmpty().filter(::isOn).map { it.pubkey } + mentioned).filter { it != me }.toSet().size

    /** What outlives the screen (the people are read again). */
    fun saved(): List<String?> = listOf(postId, owner) + picked.flatMap { (pubkey, on) -> listOf(pubkey, on.toString()) }

    companion object {
        fun restored(saved: List<String?>): ReplyChoice =
            ReplyChoice(saved[0], saved[1], picked = saved.drop(2).chunked(2).associate { (pubkey, on) -> pubkey!! to (on == "true") })
    }
}
