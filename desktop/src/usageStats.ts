export interface UsageDay { date: string; count: number }
export interface UsageStats {
  total_dictations: number;
  total_characters: number;
  total_duration_s: number;
  timed_characters: number;
  active_days: number;
  current_streak: number;
  longest_streak: number;
  skipped_records: number;
  missing_duration: number;
  first_day: string | null;
  daily: UsageDay[];
  today: string;
}

export function typingSpeed(value?: number): number {
  return value !== undefined && Number.isFinite(value) && value > 0 ? value : 40;
}

// Missing recording durations cannot support a time-saving estimate.
export function savedMinutes(stats: Pick<UsageStats, "total_characters" | "total_duration_s" | "missing_duration">, speed?: number): number | null {
  if (stats.total_characters === 0) return 0;
  if (stats.missing_duration > 0 || !Number.isFinite(stats.total_duration_s) || stats.total_duration_s <= 0) return null;
  return Math.max(0, stats.total_characters / typingSpeed(speed) - stats.total_duration_s / 60);
}

export function compactCharacters(value: number): string {
  return value >= 1000 ? `${(value / 1000).toFixed(1)}K` : value.toLocaleString("zh-TW");
}

// Calendar arithmetic uses UTC date-only values, independent of DST and local offsets.
export function calendarDays(today: string, daily: UsageDay[], weeks = 26) {
  const end = new Date(`${today}T12:00:00Z`);
  end.setUTCDate(end.getUTCDate() + 6 - end.getUTCDay());
  const start = new Date(end);
  start.setUTCDate(start.getUTCDate() - weeks * 7 + 1);
  const counts = new Map(daily.map((day) => [day.date, day.count]));
  return Array.from({ length: weeks * 7 }, (_, index) => {
    const date = new Date(start);
    date.setUTCDate(date.getUTCDate() + index);
    const key = date.toISOString().slice(0, 10);
    return { date: key, count: counts.get(key) ?? 0, future: key > today, month: date.getUTCMonth() + 1 };
  });
}

export function durationParts(seconds: number): { value: string; unit: string }[] {
  const whole = Math.max(0, Math.floor(seconds));
  if (whole === 0) return [{ value: "0", unit: "分鐘" }];
  if (whole < 60) return [{ value: String(whole), unit: "秒" }];
  if (whole < 3600) return [{ value: String(Math.floor(whole / 60)), unit: "分鐘" }];
  return [
    { value: Math.floor(whole / 3600).toLocaleString("zh-TW"), unit: "小時" },
    { value: String(Math.floor((whole % 3600) / 60)), unit: "分" },
  ];
}
