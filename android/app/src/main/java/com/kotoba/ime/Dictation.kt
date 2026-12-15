package com.kotoba.ime

import android.annotation.SuppressLint
import android.media.AudioFormat
import android.media.AudioRecord
import android.media.MediaRecorder
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.util.Log
import java.util.concurrent.ConcurrentLinkedQueue
import java.util.concurrent.atomic.AtomicBoolean

/**
 * One hold-to-talk utterance. Capture runs on its own thread; recognition runs
 * on [Engine]'s worker, so a slow decode never drops audio.
 *
 * Streaming models get audio pushed every 100 ms and emit partials; batch
 * models get the whole buffer on release.
 */
class Dictation(
    /** If non-null, the raw capture is written here as a WAV (debugging). */
    private val debugWav: java.io.File?,
    /** Text before the cursor, for Harper's sentence-start casing; null = no polish. */
    private val polishContext: String?,
    private val onPartial: (String) -> Unit,
    private val onFinal: (text: String, stats: String) -> Unit,
    private val onError: (String) -> Unit,
) {
    private val main = Handler(Looper.getMainLooper())
    @Volatile private var stop = false
    @Volatile private var releasedAt = 0L
    private val streaming = Engine.streaming
    private val handle = Engine.handle
    private val batch = ArrayList<FloatArray>()
    private val debugAudio = ArrayList<FloatArray>()
    private val queue = ConcurrentLinkedQueue<FloatArray>()
    private val drainScheduled = AtomicBoolean(false)

    @SuppressLint("MissingPermission") // checked by the IME before start()
    fun start() {
        if (streaming) Engine.run {
            val r = KotobaNative.streamBegin(handle)
            if (KotobaNative.isError(r)) post { onError(r.substring(1)) }
        }
        Thread({ capture() }, "kotoba-mic").apply { priority = Thread.MAX_PRIORITY }.start()
    }

    /** Finger lifted. */
    fun release() {
        releasedAt = SystemClock.elapsedRealtime()
        stop = true
    }

    @SuppressLint("MissingPermission")
    private fun capture() {
        val min = AudioRecord.getMinBufferSize(RATE, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_FLOAT)
        val rec = AudioRecord(
            MediaRecorder.AudioSource.VOICE_RECOGNITION, RATE,
            AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_FLOAT,
            maxOf(min, CHUNK * 4 * 4),
        )
        if (rec.state != AudioRecord.STATE_INITIALIZED) {
            rec.release()
            post { onError("microphone unavailable") }
            return
        }
        var total = 0
        try {
            rec.startRecording()
            while (!stop) {
                val buf = FloatArray(CHUNK)
                var n = 0
                while (n < CHUNK && !stop) {
                    val r = rec.read(buf, n, CHUNK - n, AudioRecord.READ_BLOCKING)
                    if (r < 0) { post { onError("mic read error $r") }; return }
                    n += r
                }
                if (n == 0) break
                val chunk = if (n == CHUNK) buf else buf.copyOf(n)
                total += n
                if (debugWav != null) synchronized(debugAudio) { debugAudio.add(chunk) }
                if (streaming) {
                    queue.add(chunk)
                    if (drainScheduled.compareAndSet(false, true)) Engine.run { drain() }
                } else synchronized(batch) { batch.add(chunk) }
            }
        } finally {
            rec.stop()
            rec.release()
        }
        val captured = total
        debugWav?.let { f -> runCatching { writeWav(f, synchronized(debugAudio) { debugAudio.toList() }) } }
        Engine.run { drain(); finish(captured) }
    }

    /**
     * Worker: push everything captured so far in one call. If more audio
     * arrived meanwhile we are behind real time, so skip the partial decode
     * and spend the CPU on encoding instead.
     */
    private fun drain() {
        drainScheduled.set(false)
        val parts = ArrayList<FloatArray>()
        while (true) { parts.add(queue.poll() ?: break) }
        if (parts.isEmpty()) return
        val pcm = if (parts.size == 1) parts[0] else FloatArray(parts.sumOf { it.size }).also { out ->
            var o = 0
            for (c in parts) { c.copyInto(out, o); o += c.size }
        }
        val p = KotobaNative.streamPush(handle, pcm, queue.isEmpty() && !stop)
        when {
            p == null -> {}
            KotobaNative.isError(p) -> post { onError(p.substring(1)) }
            else -> post { onPartial(p) }
        }
    }

    /** Runs on the worker after the last pushed chunk. */
    private fun finish(captured: Int) {
        val text = if (streaming) {
            KotobaNative.streamEnd(handle)
        } else {
            val pcm = synchronized(batch) {
                val out = FloatArray(batch.sumOf { it.size })
                var o = 0
                for (c in batch) { c.copyInto(out, o); o += c.size }
                out
            }
            KotobaNative.transcribe(handle, pcm)
        }
        if (KotobaNative.isError(text)) { post { onError(text.substring(1)) }; return }
        val tp = SystemClock.elapsedRealtime()
        val polished = if (polishContext != null && text.isNotEmpty()) {
            KotobaNative.polish(handle, text, polishContext).let { if (KotobaNative.isError(it)) text else it }
        } else text
        val polishMs = SystemClock.elapsedRealtime() - tp
        val latency = SystemClock.elapsedRealtime() - releasedAt
        val t = KotobaNative.lastTiming().split(',')
        val stats = "${Engine.loadedModel} audio=${captured * 1000 / RATE}ms " +
            "infer_after_release=${t.getOrNull(3)}ms polish=${polishMs}ms release_to_text=${latency}ms"
        Log.i(Engine.TAG, "LATENCY $stats raw=\"$text\" text=\"$polished\"")
        post { onFinal(polished, stats) }
    }

    private fun post(f: () -> Unit) { main.post(f) }

    private fun writeWav(f: java.io.File, parts: List<FloatArray>) {
        val n = parts.sumOf { it.size }
        val b = java.nio.ByteBuffer.allocate(44 + n * 2).order(java.nio.ByteOrder.LITTLE_ENDIAN)
        b.put("RIFF".toByteArray()).putInt(36 + n * 2).put("WAVEfmt ".toByteArray())
            .putInt(16).putShort(1).putShort(1).putInt(RATE).putInt(RATE * 2).putShort(2).putShort(16)
            .put("data".toByteArray()).putInt(n * 2)
        var peak = 0f
        for (p in parts) for (x in p) {
            peak = maxOf(peak, kotlin.math.abs(x))
            b.putShort((x.coerceIn(-1f, 1f) * 32767).toInt().toShort())
        }
        f.writeBytes(b.array())
        Log.i(Engine.TAG, "debug wav ${f.path} ${n * 1000 / RATE}ms peak=$peak")
    }

    companion object {
        const val RATE = 16_000
        const val CHUNK = 1_600 // 100 ms
    }
}
