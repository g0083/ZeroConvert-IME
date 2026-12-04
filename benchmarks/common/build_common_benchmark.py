# -*- coding: utf-8 -*-
"""共通ベンチマーク正本 (canonical) を生成する。

生成元:
- conversion: data/kana_kanji_llm_testset_5x.jsonl (basic 230)
              data/kana_kanji_hard_context_testset.jsonl (hard 250)
              data/kana_kanji_ime_realistic_testset.jsonl (realistic 160)
              data/kana_kanji_colloquial_chat_testset.jsonl (colloquial 100)
              data/kana_kanji_additional_dict_testset.jsonl (additional_dict 100)
- typo: data/typo_benchmark_300.jsonl (legacy 300) + derived-clean 150
- predictive: benchmarks/research/predictive_testset.jsonl (30)

実行: python scripts/run.py benchmarks/common/build_common_benchmark.py
出力先: benchmarks/common/*.jsonl + manifest.json (+ parity_cases.jsonl は別途)
"""
from __future__ import annotations

import json
from collections import Counter, defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
OUT_DIR = Path(__file__).resolve().parent

# typo_type -> 日本語ラベル (Android assets と一致させる)
TYPO_LABELS = {
    "missing_vowel": "母音抜け",
    "nasal": "撥音 (ん)",
    "adjacent": "QWERTY隣接キー",
    "prolonged": "長音 (ー)",
    "geminate": "促音 (っ)",
    "transposition": "順序入替 (転置)",
    "flick": "フリックミス",
    "clean": "正常入力 (FP検証)",
}


def load_jsonl(path: Path) -> list[dict]:
    return [
        json.loads(line)
        for line in path.read_text(encoding="utf-8").splitlines()
        if line.strip()
    ]


def write_jsonl(path: Path, rows: list[dict]) -> None:
    path.write_text(
        "".join(json.dumps(r, ensure_ascii=False) + "\n" for r in rows),
        encoding="utf-8",
    )


def build_conversion() -> list[dict]:
    specs: list[tuple[str, str, str, str]] = [
        (
            "data/kana_kanji_llm_testset_5x.jsonl",
            "basic",
            "基本・文脈 (230問)",
            "data/kana_kanji_llm_testset_5x.jsonl",
        ),
        (
            "data/kana_kanji_hard_context_testset.jsonl",
            "hard",
            "高難度文脈 (250問)",
            "data/kana_kanji_hard_context_testset.jsonl",
        ),
        (
            "data/kana_kanji_ime_realistic_testset.jsonl",
            "realistic",
            "実IME (160問)",
            "data/kana_kanji_ime_realistic_testset.jsonl",
        ),
        (
            "data/kana_kanji_colloquial_chat_testset.jsonl",
            "colloquial",
            "口語 (100問)",
            "data/kana_kanji_colloquial_chat_testset.jsonl",
        ),
        (
            "data/kana_kanji_additional_dict_testset.jsonl",
            "additional_dict",
            "追加辞書 (100問)",
            "data/kana_kanji_additional_dict_testset.jsonl",
        ),
    ]
    rows: list[dict] = []
    next_id = 1
    for relpath, subset, label, origin in specs:
        source = load_jsonl(ROOT / relpath)
        for item in source:
            rows.append(
                {
                    "id": next_id,
                    "subset": subset,
                    "subset_label": label,
                    "category": item.get("category", ""),
                    "left_context": item.get("left_context", "なし"),
                    "target": item.get("target", ""),
                    "expected": item.get("expected", ""),
                    "acceptable": item.get("acceptable") or [],
                    "forbidden_examples": item.get("forbidden_examples") or [],
                    "focus": item.get("focus", ""),
                    "origin": origin,
                    "input_mode": "kana",
                    "expected_action": "convert",
                }
            )
            next_id += 1
    assert len(rows) == 840, len(rows)
    # 先頭 480 は従来通り basic 1..230, hard 231..480 になることを検査
    assert rows[0]["id"] == 1 and rows[229]["subset"] == "basic"
    assert rows[230]["id"] == 231 and rows[230]["subset"] == "hard"
    assert rows[479]["id"] == 480
    assert rows[480]["subset"] == "realistic"
    assert rows[640]["subset"] == "colloquial"
    assert rows[740]["subset"] == "additional_dict"
    return rows


def to_katakana(text: str) -> str:
    out = []
    for ch in text:
        if 0x3041 <= ord(ch) <= 0x3096:
            out.append(chr(ord(ch) + 0x60))
        else:
            out.append(ch)
    return "".join(out)


_KANA_TO_ROMAJI_DIGRAPHS: dict[str, str] = {
    "きゃ": "kya", "きゅ": "kyu", "きょ": "kyo",
    "ぎゃ": "gya", "ぎゅ": "gyu", "ぎょ": "gyo",
    "しゃ": "sha", "しゅ": "shu", "しぇ": "she", "しょ": "sho",
    "じゃ": "ja",  "じゅ": "ju",  "じぇ": "je",  "じょ": "jo",
    "ちゃ": "cha", "ちゅ": "chu", "ちぇ": "che", "ちょ": "cho",
    "にゃ": "nya", "にゅ": "nyu", "にょ": "nyo",
    "ひゃ": "hya", "ひゅ": "hyu", "ひょ": "hyo",
    "びゃ": "bya", "びゅ": "byu", "びょ": "byo",
    "ぴゃ": "pya", "ぴゅ": "pyu", "ぴょ": "pyo",
    "みゃ": "mya", "みゅ": "myu", "みょ": "myo",
    "りゃ": "rya", "りゅ": "ryu", "りょ": "ryo",
    "てぃ": "thi", "でぃ": "dhi", "てゅ": "thu", "でゅ": "dhu",
    "ふぁ": "fa",  "ふぃ": "fi",  "ふぇ": "fe",  "ふぉ": "fo",
    "うぃ": "whi", "うぇ": "whe", "うぉ": "who",
    "ゔぁ": "va",  "ゔぃ": "vi",  "ゔぇ": "ve",  "ゔぉ": "vo",
}

_KANA_TO_ROMAJI_SINGLE: dict[str, str] = {
    "あ": "a", "い": "i", "う": "u", "え": "e", "お": "o",
    "か": "ka", "き": "ki", "く": "ku", "け": "ke", "こ": "ko",
    "さ": "sa", "し": "shi", "す": "su", "せ": "se", "そ": "so",
    "た": "ta", "ち": "chi", "つ": "tsu", "て": "te", "と": "to",
    "な": "na", "に": "ni", "ぬ": "nu", "ね": "ne", "の": "no",
    "は": "ha", "ひ": "hi", "ふ": "fu", "へ": "he", "ほ": "ho",
    "ま": "ma", "み": "mi", "む": "mu", "め": "me", "も": "mo",
    "や": "ya", "ゆ": "yu", "よ": "yo",
    "ら": "ra", "り": "ri", "る": "ru", "れ": "re", "ろ": "ro",
    "わ": "wa", "を": "wo",
    "が": "ga", "ぎ": "gi", "ぐ": "gu", "げ": "ge", "ご": "go",
    "ざ": "za", "じ": "ji", "ず": "zu", "ぜ": "ze", "ぞ": "zo",
    "だ": "da", "ぢ": "di", "づ": "du", "で": "de", "ど": "do",
    "ば": "ba", "び": "bi", "ぶ": "bu", "べ": "be", "ぼ": "bo",
    "ぱ": "pa", "ぴ": "pi", "ぷ": "pu", "ぺ": "pe", "ぽ": "po",
    "ゔ": "vu",
    "ぁ": "xa", "ぃ": "xi", "ぅ": "xu", "ぇ": "xe", "ぉ": "xo",
    "ゃ": "xya", "ゅ": "xyu", "ょ": "xyo", "ゎ": "xwa",
    "ー": "-", "！": "!", "？": "?", "、": ",", "。": ".",
}


def kana_to_romaji(text: str) -> str:
    """ひらがな読み（＋数字・長音・記号）を標準ヘボン式 QWERTY ローマ字打鍵列へ変換する。"""
    out: list[str] = []
    i = 0
    n = len(text)

    def peek(idx: int) -> str:
        if idx >= n:
            return ""
        if idx + 1 < n and text[idx : idx + 2] in _KANA_TO_ROMAJI_DIGRAPHS:
            return _KANA_TO_ROMAJI_DIGRAPHS[text[idx : idx + 2]]
        return _KANA_TO_ROMAJI_SINGLE.get(text[idx], text[idx])

    while i < n:
        ch = text[i]
        if ch == "っ":
            nxt = peek(i + 1)
            if nxt and nxt[0].isalpha() and nxt[0] not in "aeioun":
                out.append(nxt[0])
            else:
                out.append("xtu")
            i += 1
            continue
        if ch == "ん":
            nxt = peek(i + 1)
            if not nxt or not nxt[0].isalpha() or nxt[0] in "aiueoyn":
                out.append("nn")
            else:
                out.append("n")
            i += 1
            continue
        if i + 1 < n and text[i : i + 2] in _KANA_TO_ROMAJI_DIGRAPHS:
            out.append(_KANA_TO_ROMAJI_DIGRAPHS[text[i : i + 2]])
            i += 2
            continue
        out.append(_KANA_TO_ROMAJI_SINGLE.get(ch, ch))
        i += 1
    return "".join(out)


def input_mode_for(typo_type: str) -> str:
    if typo_type == "adjacent":
        return "qwerty"
    if typo_type == "flick":
        return "flick"
    return "kana"


def build_typo(conversion_rows: list[dict]) -> list[dict]:
    legacy = load_jsonl(ROOT / "data/typo_benchmark_300.jsonl")
    rows: list[dict] = []
    for item in legacy:
        typo_type = item.get("typo_type", "clean")
        is_clean = bool(item.get("is_clean", False))
        input_reading = item.get("input_reading", "")
        raw_romaji = item.get("raw_romaji", "")
        rows.append(
            {
                "id": int(item["id"]),
                "category": item.get("category", ""),
                "typo_type": typo_type,
                "typo_type_label": TYPO_LABELS.get(typo_type, typo_type),
                "is_clean": is_clean,
                "context": item.get("context", ""),
                "input_reading": input_reading,
                "target_reading": item.get("target_reading", ""),
                "expected": item.get("expected", ""),
                "acceptable": item.get("acceptable") or [],
                "raw_romaji": raw_romaji,
                "raw_input": input_reading,
                "input_mode": input_mode_for(typo_type),
                "origin": "legacy300",
                "expected_action": "preserve" if is_clean else "repair",
                "source_subset": "",
            }
        )
    assert len(rows) == 300
    assert sum(1 for r in rows if r["is_clean"]) == 45

    # derived-clean: colloquial 100 問すべて + realistic 50 問 (カテゴリ横断)
    colloquial = [r for r in conversion_rows if r["subset"] == "colloquial"]
    realistic = [r for r in conversion_rows if r["subset"] == "realistic"]
    # realistic: カテゴリごとに id 順、各カテゴリから均等に (50問 -> 8カテゴリで各 6..7)
    by_cat: dict[str, list[dict]] = defaultdict(list)
    for r in realistic:
        by_cat[r["category"]].append(r)
    for items in by_cat.values():
        items.sort(key=lambda x: x["id"])
    realistic_picked: list[dict] = []
    # round-robin: カテゴリ順を固定 (辞書順) として均等に引く
    cats = sorted(by_cat.keys())
    idx = {c: 0 for c in cats}
    while len(realistic_picked) < 50:
        progressed = False
        for c in cats:
            if len(realistic_picked) >= 50:
                break
            if idx[c] < len(by_cat[c]):
                realistic_picked.append(by_cat[c][idx[c]])
                idx[c] += 1
                progressed = True
        assert progressed, "realistic が枯渇した"

    derived_sources = colloquial + realistic_picked
    assert len(derived_sources) == 150
    next_id = 301
    for conv in derived_sources:
        target_hira = conv["target"]
        input_kata = to_katakana(target_hira)
        rows.append(
            {
                "id": next_id,
                "category": conv["category"],
                "typo_type": "clean",
                "typo_type_label": TYPO_LABELS["clean"],
                "is_clean": True,
                "context": conv["left_context"] if conv["left_context"] != "なし" else "",
                "input_reading": input_kata,
                "target_reading": target_hira,
                "expected": conv["expected"],
                "acceptable": conv["acceptable"],
                "raw_romaji": kana_to_romaji(target_hira),
                "raw_input": input_kata,
                "input_mode": "kana",
                "origin": "derived-clean",
                "expected_action": "preserve",
                "source_subset": conv["subset"],
            }
        )
        next_id += 1
    assert len(rows) == 450
    assert sum(1 for r in rows if r["is_clean"]) == 195  # 45 + 150
    assert Counter(r["input_mode"] for r in rows)["qwerty"] == 60
    assert Counter(r["input_mode"] for r in rows)["flick"] == 40
    assert sum(1 for r in rows if r["raw_romaji"]) == 410  # 450 - flick 40
    return rows


def build_predictive() -> list[dict]:
    source = load_jsonl(ROOT / "benchmarks/research/predictive_testset.jsonl")
    rows: list[dict] = []
    for item in source:
        rows.append(
            {
                "id": int(item["id"]),
                "category": item.get("category", ""),
                "context": item.get("context", ""),
                "partial_input": item.get("partial_input", ""),
                "expected_continuation": item.get("expected_continuation", ""),
                "acceptable_continuations": item.get("acceptable_continuations") or [],
                "full_sentence": item.get("full_sentence", ""),
                "origin": "benchmarks/research/predictive_testset.jsonl",
            }
        )
    assert len(rows) == 30
    return rows


def main() -> None:
    conversion = build_conversion()
    typo = build_typo(conversion)
    predictive = build_predictive()
    write_jsonl(OUT_DIR / "conversion.jsonl", conversion)
    write_jsonl(OUT_DIR / "typo.jsonl", typo)
    write_jsonl(OUT_DIR / "predictive.jsonl", predictive)

    manifest = {
        "schema": "zerocon-common-benchmark/v1",
        "conversion": {
            "count": len(conversion),
            "by_subset": dict(Counter(r["subset"] for r in conversion)),
        },
        "typo": {
            "count": len(typo),
            "clean": sum(1 for r in typo if r["is_clean"]),
            "repair": sum(1 for r in typo if not r["is_clean"]),
            "by_input_mode": dict(Counter(r["input_mode"] for r in typo)),
            "by_type": dict(Counter(r["typo_type"] for r in typo)),
        },
        "predictive": {"count": len(predictive)},
    }
    (OUT_DIR / "manifest.json").write_text(
        json.dumps(manifest, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
    )
    print(json.dumps(manifest, ensure_ascii=False, indent=2))


if __name__ == "__main__":
    main()
