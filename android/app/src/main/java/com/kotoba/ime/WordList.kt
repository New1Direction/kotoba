package com.kotoba.ime

import java.io.ByteArrayOutputStream
import java.io.InputStream
import java.nio.ByteBuffer

/** Bounded input for the document picker. No need for storage permissions. */
internal object WordList {
    const val MAX_BYTES = 2 * 1024 * 1024

    fun read(input: InputStream): String {
        val buf = ByteArray(8192)
        val out = ByteArrayOutputStream()
        while (true) {
            val n = input.read(buf)
            if (n < 0) break
            require(n <= MAX_BYTES - out.size()) { "Dictionary must fit in 2 MiB" }
            out.write(buf, 0, n)
        }
        val text = Charsets.UTF_8.newDecoder().decode(ByteBuffer.wrap(out.toByteArray()))
            .toString().removePrefix("\uFEFF").replace("\r\n", "\n").replace('\r', '\n')
        require(text.isNotBlank()) { "The file is empty" }
        validate(text)
        return text
    }

    fun validate(text: String) {
        require(text.toByteArray().size <= MAX_BYTES) { "Dictionary must fit in 2 MiB" }
        var entries = 0
        for ((index, raw) in text.lineSequence().withIndex()) {
            val line = raw.trim()
            val number = index + 1
            require(raw.none { it.isISOControl() && it != '\t' }) { "Invalid character on line $number" }
            if (line.isEmpty() || line.startsWith('#')) continue
            require(++entries <= 2000) { "Keep at most 2,000 entries" }
            require(line.codePointCount(0, line.length) <= 200) { "Line $number exceeds 200 characters" }
            require(line.substringBefore("=>").isNotBlank()) { "Missing phrase on line $number" }
        }
    }
}
