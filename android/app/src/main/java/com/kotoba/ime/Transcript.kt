package com.kotoba.ime

/** Only the current input view owns these strings. No clipboard or disk history. */
internal data class Transcript(val raw: String, val cleaned: String, val undo: Boolean) {
    fun choice(original: Boolean) = if (original) Edit(raw, false) else Edit(cleaned, undo)

    data class Edit(val text: String, val undo: Boolean) {
        fun insertion(before: Char?): String {
            if (text.isEmpty()) return ""
            val join = before == null || before.isWhitespace() || before in "([{“" ||
                text.first().isWhitespace() || text.first() in ",.?!:;)]}”"
            return if (join) text else " $text"
        }

        fun preview() = when {
            undo && text.isEmpty() -> "Remove the previous dictation"
            undo -> "Replace the previous dictation with\n$text"
            text == "\n" -> "New line"
            text == "\n\n" -> "New paragraph"
            text.isEmpty() -> "No text to insert"
            else -> text
        }
    }

    companion object {
        fun decode(raw: String, refined: String): Transcript {
            val undo = refined.startsWith('\u0002')
            return Transcript(raw, if (undo) refined.substring(1) else refined, undo)
        }
    }
}

/** Capture deadlines also bound the batch buffer if the UI thread stalls. */
internal object CaptureLimit {
    const val TAP_SECONDS = 30
    const val HOLD_SECONDS = 60
    fun seconds(tap: Boolean) = if (tap) TAP_SECONDS else HOLD_SECONDS
}
