package com.kotoba.ime

/** JNI surface of libkotoba_core.so (Rust). Call only from [Engine]'s worker thread. */
object KotobaNative {
    init {
        System.loadLibrary("kotoba_core")
    }

    /** Strings starting with this char are errors, not transcripts. */
    const val ERR = '\u0001'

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
    /** Start building Harper in the background (only when polish is on). */
    external fun polishPrepare(handle: Long)
    external fun polishReady(handle: Long): Boolean

    /** "audioMs,speechMs,vadMs,inferMs" of the last finished utterance. */
    external fun lastTiming(): String
    external fun free(handle: Long)

    fun isError(s: String?) = s != null && s.isNotEmpty() && s[0] == ERR
}
