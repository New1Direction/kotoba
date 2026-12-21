package com.kotoba.ime

import java.io.File

/** Exercise the Android Kotlin/JNI bridge with a real model on the host JVM. */
fun main() {
    val runtime = checkNotNull(System.getenv("ORT_DYLIB_PATH"))
    val model = "models/moonshine-tiny-streaming-en-f32"
    val h = KotobaNative.init(model, "models/silero_vad_v4.onnx", runtime, 1, "cpu")
    check(h != 0L) { KotobaNative.lastError() }
    try {
        check(KotobaNative.isStreaming(h))
        KotobaNative.polishPrepare(h)
        fun asset(name: String) = File("kotoba-core/tests/fixtures/$name").readBytes()
        val pcm = DeviceCheck.pcm(asset("fox.wav"))
        for (legacy in listOf(false, true)) {
            val check = DeviceCheck.run(h, ::asset, legacy, rounds = 1, paced = false)
            println("Host functional replay (unpaced), legacy=$legacy: " + check.summary())
            check(!check.falseSpeech && check.words == 18 && check.partials > 0)
            if (!legacy) check(check.worsened == 0)
        }
        check(!KotobaNative.isError(KotobaNative.streamBegin(h)))
        var partials = 0
        for (i in pcm.indices step 1600) {
            val p = KotobaNative.streamPush(h, pcm.copyOfRange(i, minOf(i + 1600, pcm.size)), true)
            check(!KotobaNative.isError(p))
            if (p != null) partials++
        }
        val raw = KotobaNative.streamEnd(h)
        check(!KotobaNative.isError(raw) && partials > 0 && raw.contains("fox", ignoreCase = true))
        val start = System.nanoTime()
        while (!KotobaNative.polishReady(h)) {
            check(System.nanoTime() - start < 30_000_000_000L) { "Polisher startup timeout" }
            Thread.sleep(50)
        }
        val flags = KotobaNative.COMMANDS or KotobaNative.FILLERS or KotobaNative.POLISH or
            KotobaNative.NEWLINES or KotobaNative.FORMAT
        check(KotobaNative.setDictionary(h, "fox => Kotoba") == 1)
        fun review(input: String): Transcript {
            val text = KotobaNative.refine(h, input, "", flags)
            check(!KotobaNative.isError(text))
            return Transcript.decode(input, text)
        }
        val draft = review(raw)
        check(draft.choice(true).text == raw && draft.choice(false).text.contains("Kotoba"))
        check(review("Scratch that.").choice(false).undo)
        check(!review("Scratch that.").choice(true).undo)
        check(review("New bullet. Milk. New bullet. Eggs.").cleaned == "• Milk.\n• Eggs.")
        check(review("Ready. Insert question mark.").cleaned == "Ready?")
        println("Kotlin/JNI streaming audio, dictionary, review, undo and formatting passed")
    } finally {
        KotobaNative.free(h)
    }
}
