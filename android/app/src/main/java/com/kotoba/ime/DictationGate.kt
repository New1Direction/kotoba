package com.kotoba.ime

/**
 * Identity matters twice: a replacement utterance may use the same recognizer,
 * and the allocator may reuse a native address after a model reload. Native
 * operations, including unload, stay serialized on the Engine worker. Revoke
 * access before freeing. No callbacks or JNI calls under this monitor.
 */
internal class DictationGate {
    class Session(val handle: Long, val streaming: Boolean)
    private var handle = 0L
    private var streaming = false
    private var reserved = false
    private var active: Session? = null

    @Synchronized fun setModel(address: Long, incremental: Boolean) {
        active = null
        handle = address
        streaming = incremental
    }

    @Synchronized fun begin(): Session? {
        if (reserved || handle == 0L) return null
        return Session(handle, streaming).also { active = it }
    }

    // Only the Engine worker can reserve or release an idle model for replay.
    @Synchronized fun reserve(): Boolean {
        if (reserved || active != null || handle == 0L) return false
        reserved = true
        return true
    }

    @Synchronized fun release() { reserved = false }

    @Synchronized fun accepts(session: Session) = active === session

    @Synchronized fun end(session: Session) {
        if (active === session) active = null
    }
}
