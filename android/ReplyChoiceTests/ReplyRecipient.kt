package uniffi.nosnya_core

/** The record of the core's bindings, which need the library to load. */
data class ReplyRecipient(val pubkey: String, val name: String, val picture: String?, val initial: Boolean, val author: Boolean, val muted: Boolean)
