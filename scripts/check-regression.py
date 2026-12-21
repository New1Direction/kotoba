#!/usr/bin/env python3
"""Gate the fixed English read-speech samples. Only aggregate counts are required."""
import argparse
import json
from pathlib import Path


# Raw word errors and reference sizes with the existing streaming engine.
# Changing these limits requires an independent, paired comparison.
LIMITS = {
    ("test-clean", 0): (2084, 103),
    ("test-other", 0): (1645, 248),
    ("test-clean", 100): (2168, 126),
    ("test-other", 100): (1806, 279),
}


def verify(results):
    seen = set()
    problems = []
    for r in results:
        key = (r["split"], r["offset"])
        if key in seen or key not in LIMITS:
            raise ValueError(f"Unexpected or duplicate sample: {key}")
        seen.add(key)
        words, errors = LIMITS[key]
        if r["clips"] != 100 or r["reference_words"] != words:
            problems.append(f"{key}: reference sample differs")
        if not 0 <= r["raw_errors"] <= errors:
            problems.append(f"{key}: raw errors above baseline")
        profile = r["profiles"]["commands"]
        if profile["errors"] != r["raw_errors"] or any(
            profile[k] != 0 for k in ("worsened", "changed_words", "undos")
        ):
            problems.append(f"{key}: default formatting changed spoken words or requested undo")
    if seen != LIMITS.keys():
        problems.append(f"Missing samples: {sorted(LIMITS.keys() - seen)}")
    return problems


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("reports", nargs="+", type=Path)
    args = parser.parse_args()
    try:
        problems = verify(json.loads(p.read_text()) for p in args.reports)
    except (KeyError, TypeError, OSError, ValueError) as exc:
        parser.error(str(exc))
    if problems:
        raise SystemExit("\n".join(problems))
    print("Raw error limits, word preservation and false undo checks passed.")
