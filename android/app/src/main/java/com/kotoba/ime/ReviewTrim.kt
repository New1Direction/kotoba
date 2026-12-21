package com.kotoba.ime

/**
 * A reversible edit on one review. Only explicit taps change the result.
 * Keep the original text and offsets intact so a second tap restores a word.
 */
internal class ReviewTrim private constructor(val source: String, val ranges: List<IntRange>) {
    private val removed = BooleanArray(ranges.size)
    fun toggle(index: Int) { removed[index] = !removed[index] }
    fun omitted(index: Int) = removed[index]
    val count get() = removed.count { it }

    fun result(): String {
        if (count == 0) return source
        if (count == ranges.size) return ""
        var offset = 0
        var i = 0
        return source.split('\n').mapNotNull { line ->
            val start = offset
            offset += line.length + 1
            val first = i
            val keep = mutableListOf<IntRange>()
            while (i < ranges.size && ranges[i].first < offset) {
                if (!removed[i]) keep.add(ranges[i])
                i++
            }
            when {
                i == first || keep.size == i - first -> line
                keep.isEmpty() -> null
                else -> buildString {
                    // Indentation and a leading bullet belong to the line.
                    append(source, start, ranges[first].first)
                    keep.forEachIndexed { j, span ->
                        if (j > 0) append(' ')
                        append(source, span.first, span.last + 1)
                    }
                    append(source, ranges[i - 1].last + 1, offset - 1)
                }
            }
        }.joinToString("\n")
    }

    companion object {
        private val word = Regex("\\S+")
        fun available(text: String) = text.length in 1..4096 && text.isNotBlank()
        fun create(text: String): ReviewTrim? {
            if (!available(text)) return null
            val ranges = word.findAll(text).filter { it.value != "•" }.take(201).map { it.range }.toList()
            return if (ranges.size in 1..200) ReviewTrim(text, ranges) else null
        }
    }
}
