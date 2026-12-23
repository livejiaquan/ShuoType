import { describe, expect, it } from "vitest";
import { compactCharacters, calendarDays, durationParts, savedMinutes, typingSpeed } from "./usageStats";

describe("usage presentation", () => {
  it("builds Sunday-first weeks across leap days and marks only future days unavailable", () => {
    const days = calendarDays("2024-03-01", [{ date: "2024-02-29", count: 4 }], 2);
    expect(days).toHaveLength(14);
    expect(days[0].date).toBe("2024-02-18");
    expect(days.find((day) => day.date === "2024-02-29")?.count).toBe(4);
    expect(days.filter((day) => day.future).map((day) => day.date)).toEqual(["2024-03-02"]);
  });
  it("shows short recordings honestly and never rounds minutes into 60", () => {
    expect(durationParts(0)).toEqual([{ value: "0", unit: "分鐘" }]);
    expect(durationParts(59.9)).toEqual([{ value: "59", unit: "秒" }]);
    expect(durationParts(3599)).toEqual([{ value: "59", unit: "分鐘" }]);
    expect(durationParts(7199)).toEqual([{ value: "1", unit: "小時" }, { value: "59", unit: "分" }]);
  });
});

describe("time saved estimate", () => {
  const stats = { total_characters: 400, total_duration_s: 120, missing_duration: 0 };
  it("subtracts dictation time from typing time with default and configured speeds", () => {
    expect(savedMinutes(stats)).toBe(8);
    expect(savedMinutes(stats, 80)).toBe(3);
  });
  it("shows zero for no words and clamps negative savings to zero", () => {
    expect(savedMinutes({ ...stats, total_characters: 0, total_duration_s: 0, missing_duration: 1 })).toBe(0);
    expect(savedMinutes({ ...stats, total_duration_s: 900 })).toBe(0);
  });
  it("does not estimate from missing or invalid durations", () => {
    expect(savedMinutes({ ...stats, missing_duration: 1 })).toBeNull();
    expect(savedMinutes({ ...stats, total_duration_s: 0 })).toBeNull();
    expect(savedMinutes({ ...stats, total_duration_s: NaN })).toBeNull();
  });
  it("falls back to 40 for invalid typing speeds", () => {
    for (const value of [undefined, 0, -5, NaN, Infinity]) expect(typingSpeed(value)).toBe(40);
  });
  it("formats thousands with one decimal", () => {
    expect(compactCharacters(0)).toBe("0");
    expect(compactCharacters(999)).toBe("999");
    expect(compactCharacters(1000)).toBe("1.0K");
    expect(compactCharacters(57728)).toBe("57.7K");
  });
});
