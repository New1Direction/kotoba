package com.kotoba.ime

/** JNI surface of libkotoba_core.so (Rust). Call only from [Engine]'s worker thread. */
object KotobaNative {
    init {
        System.loadLibrary("kotoba_core")
    }

    /** Strings starting with this char are errors, not transcripts. */
    const val ERR = '\u0001'
    /** A [refine] result starting with this char: undo the last dictation, then type the rest. */
    const val UNDO = '\u0002'

    // refine flags; values match FLAG_* / MODE_SHIFT in kotoba-core/src/refine.rs
    const val POLISH = 1
    const val COMMANDS = 1 shl 1
    const val FILLERS = 1 shl 2
    const val NEWLINES = 1 shl 3
    const val FORMAT = 1 shl 4
    const val MODE_SHIFT = 8

    /** Returns a handle, or 0 on failure (see [lastError]). */
    /** [accel]: "cpu" or "xnnpack". */
    external fun init(modelDir: String, vadPath: String, ortLibPath: String, threads: Int, accel: String): Long
    external fun lastError(): String
    external fun isStreaming(handle: Long): Boolean

    /** One-shot: VAD-trim + transcribe 16 kHz mono float PCM. */
    external fun transcribe(handle: Long, pcm16k: FloatArray): String

    /**
     * Incremental (streaming models). [streamPush] returns new partial text or
     * null; pass allowPartial=false when behind real time to skip the decode.
     */
    external fun streamBegin(handle: Long): String
    external fun streamPush(handle: Long, pcm16k: FloatArray, allowPartial: Boolean): String?
    external fun streamEnd(handle: Long): String

    /** Harper grammar/casing pass; [before] = text before the cursor. */
    external fun polish(handle: Long, text: String, before: String): String
    /** Replace the personal dictionary (one entry per line). Returns entries kept, -1 on error. */
    external fun setDictionary(handle: Long, text: String): Int
    /**
     * The whole text pass on a final transcript: fillers, dictionary, spoken
     * commands, Harper, field mode. [flags]: [POLISH] etc. plus a
     * [WritingMode] shifted by [MODE_SHIFT]. See [UNDO].
     */
    external fun refine(handle: Long, text: String, before: String, flags: Int): String
    /** Start building Harper in the background (only when polish is on). */
    external fun polishPrepare(handle: Long)
    external fun polishReady(handle: Long): Boolean

    /** "audioMs,speechMs,vadMs,inferMs" of the last finished utterance. */
    external fun lastTiming(): String
    external fun free(handle: Long)

    fun isError(s: String?) = s != null && s.isNotEmpty() && s[0] == ERR
}
