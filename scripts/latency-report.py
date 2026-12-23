#!/usr/bin/env python3
"""從聽寫歷史算出「放開快捷鍵到貼上」每一段花多久。

只讀歷史紀錄裡的計時數字與服務名稱，不讀也不輸出聽寫文字。
用法：
    python3 scripts/latency-report.py                      # 全部紀錄
    python3 scripts/latency-report.py --since 2026-12-01   # 只看這天以後
    python3 scripts/latency-report.py --since 2026-12-24 --until 2026-12-31
比較改動前後：各跑一次不同日期區間，對照同一欄。
"""

import argparse
import collections
import json
import pathlib

STAGES = [
    ("duration_s", "錄音秒數"),
    ("stop_to_stt_start_ms", "放開→開始辨識"),
    ("encode_ms", "　其後編碼等"),
    ("stt_ms", "辨識（含編碼）"),
    ("polish_ms", "AI 整理"),
    ("inject_ms", "貼上＋還原剪貼簿"),
    ("release_to_paste_ms", "放開→貼上完成"),
]


def quantile(values, q):
    values = sorted(values)
    return values[min(len(values) - 1, round(q * (len(values) - 1)))]


def load(path, since, until):
    rows = []
    for line in path.read_text(encoding="utf-8").splitlines():
        try:
            entry = json.loads(line)
        except json.JSONDecodeError:
            continue
        timings = entry.get("timings") or {}
        day = entry.get("ts", "")[:10]
        if entry.get("status") != "pasted" or timings.get("release_to_paste_ms") is None:
            continue
        if (since and day < since) or (until and day > until):
            continue
        row = {key: timings.get(key) for key, _ in STAGES}
        row["duration_s"] = entry.get("duration_s")
        # 只在一次就成功時算：換手或重試會把前幾次的等待也算進去。
        if len(timings.get("stt_attempts") or []) == 1 and None not in (
            timings.get("stop_to_request_ms"),
            timings.get("stop_to_stt_start_ms"),
        ):
            row["encode_ms"] = timings["stop_to_request_ms"] - timings["stop_to_stt_start_ms"]
        row["group"] = (timings.get("stt_provider") or "?", entry.get("polish_mode") or "?")
        row["polish_outcome"] = entry.get("polish_outcome")
        rows.append(row)
    return rows


def report(title, rows):
    print(f"\n{title}（{len(rows)} 筆）")
    print(f"  {'階段':<14}{'中位數':>8}{'p90':>8}{'p99':>8}   筆數")
    for key, label in STAGES:
        values = [row[key] for row in rows if row.get(key) is not None]
        if not values:
            continue
        unit = "s" if key == "duration_s" else "ms"
        cells = "".join(f"{quantile(values, q):>8.0f}" for q in (0.5, 0.9, 0.99))
        print(f"  {label:<14}{cells} {unit:<2} {len(values)}")


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--path", default=str(pathlib.Path.home() / ".shuotype" / "history.jsonl"))
    parser.add_argument("--since", help="YYYY-MM-DD（含）")
    parser.add_argument("--until", help="YYYY-MM-DD（含）")
    args = parser.parse_args()

    rows = load(pathlib.Path(args.path), args.since, args.until)
    if not rows:
        print("這個區間沒有已貼上的聽寫紀錄。")
        return
    report("全部", rows)
    groups = collections.defaultdict(list)
    for row in rows:
        groups[row["group"]].append(row)
    for (provider, mode), members in sorted(groups.items(), key=lambda item: -len(item[1])):
        if len(members) >= 10:
            report(f"辨識 {provider}／整理模式 {mode}", members)
    outcomes = collections.Counter(row["polish_outcome"] for row in rows if row["polish_outcome"])
    if outcomes:
        print("\nAI 整理結果：" + "、".join(f"{name} {count}" for name, count in outcomes.most_common()))


if __name__ == "__main__":
    main()
