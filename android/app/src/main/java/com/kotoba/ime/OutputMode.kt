package com.kotoba.ime

/** Immutable plan captured once when the mic opens. Raw never runs the text pass. */
internal enum class OutputMode(val label: String) {
    FORMAT("Format"), ORIGINAL("Original"), POLISH("Polish");

    fun next() = entries[(ordinal + 1) % entries.size]

    fun flags(multiline: Boolean, fieldMode: Int, commands: Boolean, grammar: Boolean, fillers: Boolean): Int {
        if (this == ORIGINAL) return RAW
        var flags = fieldMode shl KotobaNative.MODE_SHIFT
        if (commands) {
            flags = flags or KotobaNative.COMMANDS or KotobaNative.FORMAT
            if (multiline) flags = flags or KotobaNative.NEWLINES
        }
        if (this == POLISH) {
            if (grammar) flags = flags or KotobaNative.POLISH
            if (fillers) flags = flags or KotobaNative.FILLERS
        }
        return flags
    }

    /** Proposed rewrites are always optional. Never preview these in the editor. */
    fun needsReview(always: Boolean, selected: Boolean, result: Transcript) =
        always || selected || (this == POLISH && (result.raw != result.cleaned || result.undo))

    companion object {
        const val RAW = -1 // local sentinel only, never a native bit mask
        fun fromName(name: String?) = entries.firstOrNull { it.name == name } ?: FORMAT

        fun apply(handle: Long, raw: String, before: String, flags: Int): String {
            if (flags == RAW || raw.isEmpty()) return raw
            return KotobaNative.refine(handle, raw, before, flags)
        }
    }
}
