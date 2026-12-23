import { describe, expect, it } from "vitest";
import { textDiff } from "./textDiff";

describe("textDiff", () => {
  it("diffs CJK characters and whole English words", () => {
    expect(textDiff("用 Cloude 禮拜三", "用 Claude 禮拜四")).toEqual([
      { kind: "equal", text: "用 " }, { kind: "delete", text: "Cloude" }, { kind: "insert", text: "Claude" },
      { kind: "equal", text: " 禮拜" }, { kind: "delete", text: "三" }, { kind: "insert", text: "四" },
    ]);
  });
  it("preserves whitespace, emoji, repeated words and empty inputs", () => {
    for (const [raw, final] of [["", "😀"], ["😀", ""], ["一 一 二", "一 二"], ["same\n", "same\n"], ["我不刪\nproduction", "我不刪 production"]]) {
      const diff = textDiff(raw, final);
      expect(diff.filter((p) => p.kind !== "insert").map((p) => p.text).join("")).toBe(raw);
      expect(diff.filter((p) => p.kind !== "delete").map((p) => p.text).join("")).toBe(final);
    }
  });
  it("bounds work for long rewrites without losing either version", () => {
    const raw = "前" + "甲".repeat(2000) + "後", final = "前" + "乙".repeat(2000) + "後";
    const diff = textDiff(raw, final);
    expect(diff.map((part) => part.kind)).toEqual(["equal", "delete", "insert", "equal"]);
    expect(diff.filter((p) => p.kind !== "delete").map((p) => p.text).join("")).toBe(final);
  });
});
