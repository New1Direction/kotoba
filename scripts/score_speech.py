#!/usr/bin/env python3
"""Reproducible LibriSpeech word error rate through the desktop streaming API.

Use the unpacked test-clean or test-other directory from https://openslr.org/12/.
Set ORT_DYLIB_PATH to the local runtime. Neither transcripts nor audio are logged.
"""
import argparse
import ctypes as c
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import time


def words(text):
    return re.findall(r"[a-z0-9]+(?:'[a-z0-9]+)*", text.lower().replace("’", "'"))


def errors(reference, hypothesis):
    row = list(range(len(hypothesis) + 1))
    for i, a in enumerate(reference, 1):
        prev, row = row, [i]
        for j, b in enumerate(hypothesis, 1):
            row.append(min(prev[j] + 1, row[-1] + 1, prev[j - 1] + (a != b)))
    return row[-1]


def sample(root, count, offset=0):
    refs = {}
    for file in root.rglob("*.trans.txt"):
        for line in file.read_text().splitlines():
            key, label = line.split(maxsplit=1)
            if key in refs:
                raise ValueError(f"Duplicate clip {key}")
            refs[key] = (file.with_name(key + ".flac"), words(label))
    if offset < 0 or not 0 < count <= len(refs) - offset:
        raise ValueError(f"Requested {count} clips from offset {offset}, found {len(refs)}")
    keys = sorted(refs, key=lambda k: hashlib.sha256(k.encode()).digest())
    return [refs[k] for k in keys[offset:offset + count]]


def bind(lib):
    ptr, string, number = c.c_void_p, c.c_char_p, c.c_uint32
    err = c.POINTER(ptr)
    token = c.c_uint64

    def declare(name, ret, *args):
        f = getattr(lib, 'kotoba_' + name)
        f.argtypes, f.restype = args, ret

    declare("load", ptr, string, string, number, err)
    declare("stream_begin", token, ptr, number, err)
    declare("stream_push", c.c_bool, ptr, token, ptr, c.c_size_t, c.c_bool, err, err)
    declare("stream_end", ptr, ptr, token, err)
    declare("refine", ptr, ptr, string, string, number, c.POINTER(c.c_bool), err)
    declare("polish_prepare", None, ptr)
    declare("polish_ready", c.c_bool, ptr)
    declare("free", None, ptr)
    declare("string_free", None, ptr)


def score(args):
    clips = sample(args.directory, args.count, args.offset)
    lib = c.CDLL(str(args.library.resolve()))
    bind(lib)

    def take(p):
        try:
            return c.string_at(p).decode()
        finally:
            lib.kotoba_string_free(p)

    def checked(f, *params):
        err = c.c_void_p()
        result = f(*params, c.byref(err))
        if err.value:
            raise RuntimeError(take(err))
        if not result:
            raise RuntimeError(f.__name__ + " failed")
        return result

    handle = checked(lib.kotoba_load, b"models/moonshine-tiny-streaming-en-f32",
                     b"models/silero_vad_v4.onnx", 1)
    try:
        lib.kotoba_polish_prepare(handle)
        start = time.monotonic()
        while not lib.kotoba_polish_ready(handle):
            if time.monotonic() - start > 45:
                raise RuntimeError("Harper setup timed out")
            time.sleep(0.05)
        # Identical decoder output for every text pass. No influence from
        # resampling, CPU contention or scheduling between alternatives.
        profiles = {"commands": 0x1A, "fillers": 0x04, "grammar": 0x01,
                    "commands_fillers": 0x1E, "beta1": 0x1F}
        results = {p: dict(errors=0, improved=0, worsened=0, undos=0, changed_words=0)
                   for p in profiles}
        total = raw_errors = samples = 0
        for index, (path, reference) in enumerate(clips, 1):
            pcm = subprocess.check_output(["ffmpeg", "-nostdin", "-v", "error", "-i", str(path),
                                           "-ac", "1", "-ar", "16000", "-f", "f32le", "-"])
            samples += len(pcm) // 4
            session = checked(lib.kotoba_stream_begin, handle, 600)
            for pos in range(0, len(pcm), 6400):
                block = pcm[pos:pos + 6400]
                partial = c.c_void_p()
                checked(lib.kotoba_stream_push, handle, session, block, len(block) // 4,
                        True, c.byref(partial))
                if partial.value:
                    lib.kotoba_string_free(partial)
            raw = take(checked(lib.kotoba_stream_end, handle, session))
            total += len(reference)
            original = words(raw)
            baseline = errors(reference, original)
            raw_errors += baseline
            for profile, flags in profiles.items():
                undo = c.c_bool()
                final = take(checked(lib.kotoba_refine, handle, raw.encode(), b"", flags, c.byref(undo)))
                measured = words(final)
                n = errors(reference, measured)
                record = results[profile]
                record["errors"] += n
                record["improved"] += int(n < baseline)
                record["worsened"] += int(n > baseline)
                record["changed_words"] += int(measured != original)
                record["undos"] += int(undo.value)
            if index % 10 == 0:
                print(f"{args.directory.name} {index}/{len(clips)}", file=sys.stderr, flush=True)
    finally:
        lib.kotoba_free(handle)
    for record in results.values():
        record["wer"] = record["errors"] / total
    return dict(split=args.directory.name, clips=len(clips), offset=args.offset, seconds=samples / 16000,
                speakers=len({p.stem.split("-")[0] for p, _ in clips}), reference_words=total,
                raw_errors=raw_errors, raw_wer=raw_errors / total, profiles=results)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("--count", type=int, default=100)
    parser.add_argument("--offset", type=int, default=0, help="Skip this many deterministic clip IDs")
    suffix = "dylib" if sys.platform == "darwin" else "so"
    parser.add_argument("--library", type=Path, default=Path("target/release/libkotoba_core." + suffix))
    args = parser.parse_args()
    if not Path(os.environ.get("ORT_DYLIB_PATH", "")).is_file():
        parser.error("Set ORT_DYLIB_PATH to a local ONNX Runtime library.")
    if sys.byteorder != "little":
        parser.error("The audio decoder requires a little-endian host.")
    print(json.dumps(score(args), indent=2))
