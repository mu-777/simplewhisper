"""Character error rate (CER) and a character diff for showing where a result went wrong."""

from __future__ import annotations

import unicodedata


def normalize(text: str) -> str:
    """NFKC, lower case, without spaces and punctuation: compare the words, not the formatting."""
    text = unicodedata.normalize("NFKC", text).lower()
    return "".join(c for c in text if not unicodedata.category(c).startswith(("P", "Z", "C")))


def align(ref: str, hyp: str) -> list[tuple[str, str, str]]:
    """Levenshtein alignment as (op, ref_char, hyp_char), op in eq/sub/del/ins."""
    n, m = len(ref), len(hyp)
    # dp[i][j]: edits to turn ref[:i] into hyp[:j]
    dp = [list(range(m + 1))]
    for i in range(1, n + 1):
        row = [i] + [0] * m
        prev = dp[-1]
        rc = ref[i - 1]
        for j in range(1, m + 1):
            row[j] = min(prev[j - 1] + (rc != hyp[j - 1]), prev[j] + 1, row[j - 1] + 1)
        dp.append(row)
    ops = []
    i, j = n, m
    while i > 0 or j > 0:
        if i > 0 and j > 0 and dp[i][j] == dp[i - 1][j - 1] + (ref[i - 1] != hyp[j - 1]):
            ops.append(("eq" if ref[i - 1] == hyp[j - 1] else "sub", ref[i - 1], hyp[j - 1]))
            i, j = i - 1, j - 1
        elif i > 0 and dp[i][j] == dp[i - 1][j] + 1:
            ops.append(("del", ref[i - 1], ""))
            i -= 1
        else:
            ops.append(("ins", "", hyp[j - 1]))
            j -= 1
    ops.reverse()
    return ops


def cer(reference: str, hypothesis: str) -> dict:
    """CER over normalized text, with the diff grouped into runs for display."""
    ref, hyp = normalize(reference), normalize(hypothesis)
    ops = align(ref, hyp)
    counts = {"sub": 0, "del": 0, "ins": 0}
    runs: list[dict] = []
    for op, r, h in ops:
        if op != "eq":
            counts[op] += 1
        if runs and runs[-1]["op"] == op:
            runs[-1]["ref"] += r
            runs[-1]["hyp"] += h
        else:
            runs.append({"op": op, "ref": r, "hyp": h})
    errors = sum(counts.values())
    return {
        "cer": errors / len(ref) if ref else (0.0 if not hyp else 1.0),
        "errors": errors,
        "ref_chars": len(ref),
        **counts,
        "diff": runs,
    }
