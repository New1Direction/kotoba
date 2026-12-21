package com.kotoba.ime

fun main() {
    check(WordList.read("\uFEFFKotoba\r\nblack well => Blackwell".byteInputStream()) ==
        "Kotoba\nblack well => Blackwell")
    check(WordList.read("café\r東京\n".byteInputStream()) == "café\n東京\n")
    WordList.validate("") // clearing the list manually is allowed
    WordList.validate("# comment\n" + "🙂".repeat(200))
    for (invalid in listOf("", "=> bad", "a\u0000b", "a".repeat(201),
        "a\n".repeat(2001), "#".repeat(WordList.MAX_BYTES + 1))) {
        check(runCatching { WordList.read(invalid.byteInputStream()) }.isFailure)
    }
    check(runCatching { WordList.read(byteArrayOf(0xc3.toByte()).inputStream()) }.isFailure)
    println("Dictionary import limits, UTF-8 and invalid file checks passed")
}
