package com.kotoba.ime

fun main() {
    val source = "  Send the the report.\n• Next step\n\n• 例 🎧  "
    val t = checkNotNull(ReviewTrim.create(source))
    check(t.result() == source && t.count == 0 && t.ranges.size == 8)
    t.toggle(1)
    check(t.result() == "  Send the report.\n• Next step\n\n• 例 🎧  ")
    t.toggle(4)
    check(t.result().contains("• step\n"))
    t.toggle(5)
    check(t.result() == "  Send the report.\n\n• 例 🎧  ")
    t.toggle(6)
    check(t.result().endsWith("• 🎧  "))
    for (i in t.ranges.indices) if (t.omitted(i)) t.toggle(i)
    check(t.result() == source)
    for (i in t.ranges.indices) t.toggle(i)
    check(t.result().isEmpty())
    check(ReviewTrim.create(" ") == null && ReviewTrim.create("•") == null)
    check(ReviewTrim.create("word ".repeat(201)) == null && ReviewTrim.create("x".repeat(4097)) == null)
    println("Reversible word removal, whitespace, Unicode, bullets and review limits passed")
}
