import { useMemo, useRef, useState } from "react";
import { calendarDays, type UsageStats } from "../usageStats";
import { dayText, monthText } from "../dayText";

export default function ActivityCalendar({ stats }: { stats: UsageStats }) {
  const [page, setPage] = useState(0);
  const days = useMemo(() => {
    const end = new Date(`${stats.today}T12:00:00Z`);
    end.setUTCDate(end.getUTCDate() - page * 26 * 7);
    return calendarDays(end.toISOString().slice(0, 10), stats.daily).map((day) => ({ ...day, future: day.date > stats.today }));
  }, [page, stats.today, stats.daily]);
  const [selected, setSelected] = useState(stats.today);
  const buttons = useRef<(HTMLButtonElement | null)[]>([]);
  const active = days.find((day) => day.date === selected) ?? days[days.filter((day) => !day.future).length - 1];
  // 滑過格子時，下方讀數先顯示那一天；不另外浮一個提示框蓋住旁邊的格子。
  const [hovered, setHovered] = useState<string | null>(null);
  const shown = days.find((day) => day.date === hovered && !day.future) ?? active;
  const max = Math.max(1, ...stats.daily.map((day) => day.count));
  return <section className="card activity-card" aria-labelledby="activity-title">
    <h2 id="activity-title" className="sr-only">活躍日曆</h2>
    <dl className="streak-stats">
      <div><dd>{stats.active_days}<span>天</span></dd><dt>活躍天數</dt></div>
      <div><dd>{stats.current_streak}<span>天</span></dd><dt>目前連續天數</dt></div>
      <div><dd>{stats.longest_streak}<span>天</span></dd><dt>最長連續天數</dt></div>
    </dl>
    <div className="activity-scroll">
      <div className="activity-calendar">
        <div className="activity-months" aria-hidden="true">{Array.from({ length: 26 }, (_, week) => {
          const firstDay = days[week * 7];
          const monthStart = days.slice(week * 7, week * 7 + 7).find((day) => day.date.slice(-2) === "01");
          const label = week === 0 ? firstDay.month : monthStart?.month;
          return <span key={firstDay.date}>{label ? `${label}月` : ""}</span>;
        })}</div>
        <div className="activity-weekdays" aria-hidden="true">{["日", "一", "二", "三", "四", "五", "六"].map((day) => <span key={day}>{day}</span>)}</div>
        <div className="activity-grid" role="group" aria-label="每日聽寫次數；方向鍵移動，左右切換週，上下切換日" onMouseLeave={() => setHovered(null)}>
          {days.map((day, index) => <button
            key={day.date}
            ref={(element) => { buttons.current[index] = element; }}
            className={`activity-day level-${day.count === 0 ? 0 : Math.max(1, Math.ceil(day.count / max * 4))}`}
            disabled={day.future}
            aria-label={`${dayText(day.date)}，${day.future ? "尚未到來" : `${day.count} 次聽寫`}`}
            aria-pressed={day.date === active.date}
            tabIndex={day.date === active.date ? 0 : -1}
            onMouseEnter={() => setHovered(day.date)}
            onFocus={() => setSelected(day.date)}
            onClick={() => setSelected(day.date)}
            onKeyDown={(event) => {
              const offset = { ArrowLeft: -7, ArrowRight: 7, ArrowUp: -1, ArrowDown: 1 }[event.key];
              if (offset === undefined) return;
              event.preventDefault();
              const next = Math.max(0, Math.min(days.filter((item) => !item.future).length - 1, index + offset));
              buttons.current[next]?.focus();
            }}
          />)}
        </div>
      </div>
    </div>
    <div className="calendar-navigation">
      <button className="calendar-arrow" aria-label="較早的 26 週" disabled={!stats.first_day || days[0].date <= stats.first_day} onClick={() => setPage(page + 1)}>‹</button>
      <span>{monthText(days[0].date)} – {monthText(days[days.length - 1].date)}</span>
      <button className="calendar-arrow" aria-label="較新的 26 週" disabled={page === 0} onClick={() => setPage(page - 1)}>›</button>
    </div>
    <div className="activity-footer">
      <p aria-live="polite">{dayText(shown.date)}<b>{shown.count} 次聽寫</b></p>
      <div className="activity-legend" aria-label="顏色越亮，聽寫次數越多"><span>較少</span>{[1, 2, 3, 4].map((level) => <i className={`level-${level}`} key={level} />)}<span>較多</span></div>
    </div>
  </section>;
}
