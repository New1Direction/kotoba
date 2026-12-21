#!/usr/bin/env python3
"""Paired host CPU cost of the two text passes. No microphone or speech inference."""
import argparse
import ctypes as c
import json
import math
import statistics
import sys
import time
from pathlib import Path

sys.dont_write_bytecode = True
from score_speech import bind, sample


def pss():
    try:
        for line in Path("/proc/self/smaps_rollup").read_text().splitlines():
            if line.startswith("Pss:"):
                return int(line.split()[1])
    except OSError:
        return None


def run(root, library):
    phrases = [" ".join(words).capitalize().encode() + b"." for split in ("test-clean", "test-other")
               for _, words in sample(root / split, 200)]
    lib = c.CDLL(str(library.resolve()))
    bind(lib)
    lib.kotoba_set_dictionary.argtypes = (c.c_void_p, c.c_char_p, c.POINTER(c.c_void_p))
    lib.kotoba_set_dictionary.restype = c.c_int32
    err = c.c_void_p()
    h = lib.kotoba_load(b"models/moonshine-tiny-streaming-en-f32", b"models/silero_vad_v4.onnx", 1, c.byref(err))
    if not h:
        raise RuntimeError("Check models and ORT_DYLIB_PATH")
    try:
        data = "\n".join(f"customterm{i}" for i in range(2000)).encode()
        if lib.kotoba_set_dictionary(h, data, c.byref(err)) != 2000:
            raise RuntimeError("Dictionary setup failed")
        undo = c.c_bool()

        def measure(phrase, mask):
            start = time.thread_time_ns()
            text = lib.kotoba_refine(h, phrase, b"", mask, c.byref(undo), c.byref(err))
            if not text or err.value:
                raise RuntimeError("Text processing failed")
            lib.kotoba_string_free(text)
            return (time.thread_time_ns() - start) / 1000

        for phrase in phrases[:20]:
            measure(phrase, 0x1A)
        before = pss()
        lib.kotoba_polish_prepare(h)
        start = time.monotonic()
        while not lib.kotoba_polish_ready(h):
            if time.monotonic() - start > 90:
                raise RuntimeError("Grammar setup timeout")
            time.sleep(.05)
        for phrase in phrases[:20]:
            measure(phrase, 0x1F)
        ready = pss()
        masks = [("format", 0x1A), ("beta1", 0x1F)]
        timings = {key: [] for key, _ in masks}
        for i, phrase in enumerate(phrases):
            # Alternate order to balance cache effects.
            for key, flags in (masks if i % 2 else reversed(masks)):
                timings[key].append(measure(phrase, flags))
        results = dict(sentences=len(phrases), dictionary=2000, warm_format_pss_kib=before,
                       with_grammar_pss_kib=ready)
        for key, values in timings.items():
            results[key] = dict(median_cpu_us=round(statistics.median(values), 2),
                                p95_cpu_us=round(sorted(values)[math.ceil(.95 * len(values)) - 1], 2))
        return results
    finally:
        lib.kotoba_free(h)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path, help="Unpacked LibriSpeech directory")
    suffix = "dylib" if sys.platform == "darwin" else "so"
    parser.add_argument("--library", type=Path, default=Path("target/release/libkotoba_core." + suffix))
    args = parser.parse_args()
    print(json.dumps(run(args.root, args.library), indent=2))
