//! The timeline above "what's next" on the status page.

use super::*;
use crate::auth;

/// The timeline above "what's next": one long strip from the day of birth
/// to the hours ahead, wider than the screen. It opens with "now" at
/// TL_NOW_AT of the width (or on the day shown); the script loads the days
/// that scroll into view from `/timeline` and swaps the log below for the
/// day in view.
pub(super) const TL_PAST: i64 = 48 * 3600;
const TL_FUTURE: i64 = 12 * 3600;
const TL_NOW_AT: f64 = 0.7;
/// Night in the timeline's band: from midnight until this hour.
const TL_NIGHT_UNTIL: i8 = 8;
const TL_PAD: f64 = 24.0;
const TL_H: f64 = 92.0;
/// Room under the strip for the bar marking the day the log shows.
const TL_ON_H: f64 = 6.0;

/// A zoom level (pinch): pixels per hour, and hours between hour labels and
/// between hour lines. The two widest levels summarise each day, and each
/// week (of life), instead.
struct Zoom {
    pxh: f64,
    label: i8,
    line: i8,
}
const TL_ZOOM: [Zoom; 4] = [
    Zoom {
        pxh: 38.0,
        label: 2,
        line: 1,
    },
    Zoom {
        pxh: 12.0,
        label: 6,
        line: 3,
    },
    Zoom {
        pxh: 3.0,
        label: 24,
        line: 24,
    },
    Zoom {
        pxh: 0.5,
        label: 24,
        line: 24,
    },
];
const TL_Z: usize = 0;
pub(super) const TL_SUMMARY: usize = 2;
pub(super) const TL_WEEK: usize = 3;
/// The cookie keeping the zoom level (so the page opens at it).
const TL_Z_COOKIE: &str = "tlz2";

/// The whole strip: from midnight of the first day to the hours ahead.
pub(super) struct Track {
    pub from: i64,
    pub to: i64,
    pub z: usize,
}

impl Track {
    fn pxh(&self) -> f64 {
        TL_ZOOM[self.z].pxh
    }
    fn x(&self, t: i64) -> f64 {
        TL_PAD + (t - self.from) as f64 / 3600.0 * self.pxh()
    }
    fn width(&self) -> f64 {
        self.x(self.to) + TL_PAD
    }
}

/// A zoom level as given in the cookie or a request, or else the closest.
pub(super) fn level(z: Option<&str>) -> usize {
    z.and_then(|z| z.parse().ok())
        .filter(|z| *z < TL_ZOOM.len())
        .unwrap_or(TL_Z)
}

pub(super) fn zoom(headers: &HeaderMap) -> usize {
    level(auth::cookie(headers, TL_Z_COOKIE).as_deref())
}

/// From the day of birth (or the first entry, or two days back), to the hours ahead.
pub(super) fn track(
    c: &rusqlite::Connection,
    clock: &Clock,
    baby: &en::Baby,
    now: i64,
    z: usize,
) -> Result<Track, String> {
    let first: Option<i64> = c
        .query_row("SELECT MIN(at) FROM entry WHERE deleted = 0", [], |r| {
            r.get(0)
        })
        .map_err(en::err)?;
    let start = [baby.birth, first, Some(now - TL_PAST)]
        .into_iter()
        .flatten()
        .min()
        .unwrap_or(now);
    Ok(Track {
        from: clock.day_start(start),
        to: now + TL_FUTURE,
        z,
    })
}

/// The days of a track, as (start, end); today's runs on to the hours ahead.
fn tl_days(clock: &Clock, tr: &Track, now: i64) -> Vec<(i64, i64)> {
    let today = clock.day_start(now);
    let mut out = vec![];
    let mut d = tr.from;
    while d < tr.to {
        if d >= today {
            out.push((d, tr.to));
            break;
        }
        let next = clock.next_day_start(d);
        out.push((d, next));
        d = next;
    }
    out
}

/// The days of a track overlapping `from..to`, rendered (today's with what's
/// expected, from the status `s`).
pub(super) fn tl_render(
    clock: &Clock,
    tr: &Track,
    entries: &[en::Entry],
    s: &Status,
    now: i64,
    from: i64,
    to: i64,
) -> String {
    let today = clock.day_start(now);
    tl_days(clock, tr, now)
        .into_iter()
        .filter(|(a, b)| *b > from && *a < to)
        .map(|(a, b)| tl_day(clock, tr, entries, (a >= today).then_some(s), now, a, b))
        .collect()
}

pub(super) fn timeline(
    clock: &Clock,
    tr: &Track,
    days: &str,
    now: i64,
    focus: Option<i64>,
) -> String {
    let list: Vec<String> = tl_days(clock, tr, now)
        .iter()
        .map(|(a, _)| format!("{}:{a}", clock.day(*a)))
        .collect();
    let pxh: Vec<String> = TL_ZOOM.iter().map(|z| z.pxh.to_string()).collect();
    format!(
        r#"<div class="card timeline"><div class="tl-zoom"><button type="button" data-zoom="-1" aria-label="Zoom out" title="Zoom out">−</button><button type="button" data-zoom="1" aria-label="Zoom in" title="Zoom in">+</button></div><div class="tl-scroll" id="tl" data-from="{}" data-to="{}" data-now="{now}" data-today="{}" data-at="{TL_NOW_AT}" data-z="{}" data-pxh="{}" data-pad="{TL_PAD}" data-week-z="{TL_WEEK}" data-days="{}" data-focus="{}"><svg class="tl" width="{:.0}" height="{}" role="img" aria-label="Timeline: feeds, diapers and the rest, by day">{days}</svg></div></div>"#,
        tr.from,
        tr.to,
        clock.day(now),
        tr.z,
        pxh.join(","),
        list.join(","),
        focus.map(|f| f.to_string()).unwrap_or_default(),
        tr.width(),
        TL_H + TL_ON_H
    )
}

/// One day of the timeline, as an svg at its place in the track: emojis on
/// three lanes (feeds, diapers, the rest) over a day/night band with the
/// hours. Today's (`s` given) runs on into the hours ahead with what's
/// expected: faded, or overdue just after "now" with an orange ring. The
/// expected feed is when to start (diaper first). At the widest zoom, a
/// summary of the day instead.
fn tl_day(
    clock: &Clock,
    tr: &Track,
    entries: &[en::Entry],
    s: Option<&Status>,
    now: i64,
    from: i64,
    to: i64,
) -> String {
    let zoom = &TL_ZOOM[tr.z];
    let h = TL_H;
    let x = |t: i64| (t - from) as f64 / 3600.0 * zoom.pxh;
    let w = x(to);
    let lanes = [26.0, 50.0, 74.0]; // feeds, diapers, other (text baselines)
    let hm = |t: i64| clock.fmt_time(t);
    let today = s.is_some();
    let mut svg = format!(
        r#"<svg x="{:.1}" width="{w:.1}" height="{h}" overflow="visible" data-day="{}">"#,
        tr.x(from),
        clock.day(from)
    );
    if today {
        svg += &format!(
            r#"<rect x="{:.1}" y="4" width="{:.1}" height="{:.1}" class="future"/>"#,
            x(now),
            x(to) - x(now),
            h - 22.0
        );
    }
    // Night (00–08) and day as a band under the hour numbers (by week: the
    // week's first day draws it plain, under its label).
    let night = |t: i64| clock.zoned(t).hour() < TL_NIGHT_UNTIL;
    let mut seg = from;
    while seg < to && tr.z != TL_WEEK {
        let n = night(seg);
        let mut end = seg - seg.rem_euclid(3600) + 3600;
        while end < to && night(end) == n {
            end += 3600;
        }
        let end = end.min(to);
        svg += &format!(
            r#"<rect x="{:.1}" y="{:.1}" width="{:.1}" height="17" class="{}"/>"#,
            x(seg),
            h - 17.0,
            x(end) - x(seg),
            if n { "night" } else { "day" }
        );
        seg = end;
    }
    let shown: Vec<&en::Entry> = entries
        .iter()
        .filter(|e| e.at >= from && e.at < to && e.at <= now)
        .collect();
    let now_line = |svg: &mut String| {
        if today {
            *svg += &format!(
                r#"<line x1="{0:.1}" x2="{0:.1}" y1="2" y2="{1:.1}" class="now"/>"#,
                x(now),
                h - 16.0
            );
        }
    };

    if tr.z == TL_WEEK {
        // Weeks of life, drawn by their first day over the whole week: a
        // line at its start, "week N" in the band, and the averages per day
        // over its complete days (today's isn't over yet).
        now_line(&mut svg);
        let idx = ((from - tr.from) as f64 / 86400.0).round() as i64;
        if idx % 7 != 0 {
            return svg + "</svg>";
        }
        let mut end = from;
        for _ in 0..7 {
            end = clock.next_day_start(end);
        }
        let label = format!("week {}", idx / 7 + 1);
        let band_end = end.min(tr.to);
        svg += &format!(
            r#"<rect x="0" y="{:.1}" width="{:.1}" height="17" class="day"/>"#,
            h - 17.0,
            x(band_end)
        );
        svg += &format!(
            r#"<line x1="0" x2="0" y1="6" y2="{:.1}" class="hour"/>"#,
            h - 18.0
        );
        // This week: over what has passed of it.
        let mid = x(from + (end.min(now) - from) / 2);
        svg += &format!(
            r#"<text x="{mid:.1}" y="{}" text-anchor="middle" class="hd">{label}</text>"#,
            h - 4.0
        );
        let (_, sum, n) = day_totals(clock, entries, from, end, now);
        let (feeds, ml, wet, dirty) = (
            sum.feeds as f64,
            sum.total_ml,
            sum.wet as f64,
            sum.dirty as f64,
        );
        if n == 0 {
            return svg + "</svg>";
        }
        let k = n as f64;
        let one = |v: f64| format!("{:.1}", v / k).trim_end_matches(".0").to_string();
        let title = format!(
            "{label}, per day over {n} day{}: {} feeds, {:.0} ml bottle, {} wet, {} dirty",
            if n == 1 { "" } else { "s" },
            one(feeds),
            ml / k,
            one(wet),
            one(dirty)
        );
        for (lane, text) in [
            (0, format!("🍼{}", one(feeds))),
            (1, format!("💧{:.0} 💩{:.0}", wet / k, dirty / k)),
            (2, format!("{:.0} ml", ml / k)),
        ] {
            // This week: kept left of "now" (about 6 px a character, emojis 2).
            let half = text
                .chars()
                .map(|ch| if ch.is_ascii() { 3.1 } else { 6.0 })
                .sum::<f64>();
            let cx = if end > now {
                mid.min(x(now) - 4.0 - half)
            } else {
                mid
            };
            svg += &format!(
                r#"<text x="{cx:.1}" y="{}" text-anchor="middle" class="sum w"><title>{}</title>{text}</text>"#,
                lanes[lane] - 3.0,
                esc(&title)
            );
        }
        return svg + "</svg>";
    }

    if tr.z == TL_SUMMARY {
        // The day: a line at midnight, the date in the band, and its totals.
        let date = clock.zoned(from).strftime("%a %-d").to_string();
        svg += &format!(
            r#"<line x1="0" x2="0" y1="6" y2="{:.1}" class="hour"/>"#,
            h - 18.0
        );
        let noon = x(from + 12 * 3600).min(w / 2.0);
        svg += &format!(
            r#"<text x="{noon:.1}" y="{}" text-anchor="middle" class="hd">{date}</text>"#,
            h - 4.0
        );
        now_line(&mut svg);
        let t = en::totals_from(entries.iter().filter(|e| e.at < to && e.at <= now), from);
        let cx = if today {
            x(from + (now - from) / 2)
        } else {
            noon
        };
        let mut lines = vec![];
        if t.feeds > 0 {
            lines.push((0, format!("🍼{}", t.feeds)));
        }
        let diapers: Vec<String> = [(t.wet, "💧"), (t.dirty, "💩")]
            .iter()
            .filter(|(n, _)| *n > 0)
            .map(|(n, e)| format!("{e}{n}"))
            .collect();
        if !diapers.is_empty() {
            lines.push((1, diapers.join(" ")));
        }
        if t.total_ml > 0.0 {
            lines.push((2, format!("{:.0} ml", t.total_ml)));
        }
        let title = format!(
            "{date}: {} feeds, {:.0} ml bottle, {} wet, {} dirty",
            t.feeds, t.total_ml, t.wet, t.dirty
        );
        for (lane, text) in lines {
            svg += &format!(
                r#"<text x="{cx:.1}" y="{}" text-anchor="middle" class="sum"><title>{}</title>{text}</text>"#,
                lanes[lane] - 3.0,
                esc(&title)
            );
        }
        return svg + "</svg>";
    }

    // Hour lines and labels; midnight with the day ("Sun 9") instead of 00,
    // and an hour label that would overlap a day left out.
    let mut labels: Vec<(f64, String, bool, &str)> = vec![]; // x, text, is a day, class
    let mut hr = from + (3600 - from.rem_euclid(3600)) % 3600;
    while hr < to {
        let z = clock.zoned(hr);
        if z.hour() % zoom.line == 0 {
            svg += &format!(
                r#"<line x1="{0:.1}" x2="{0:.1}" y1="6" y2="{1:.1}" class="hour"/>"#,
                x(hr),
                h - 18.0
            );
        }
        if z.hour() % zoom.label == 0 {
            let day = z.hour() == 0;
            let text = if day {
                z.strftime("%a %-d").to_string()
            } else {
                z.strftime("%H").to_string()
            };
            labels.push((x(hr), text, day, if night(hr) { "hn" } else { "hd" }));
        }
        hr += 3600;
    }
    let half = |t: &str| t.chars().count() as f64 * 3.5; // about 7 px a character
    for (lx, text, day, class) in &labels {
        let overlaps = !day
            && labels
                .iter()
                .any(|(dx, dt, d, _)| *d && (lx - dx).abs() < half(text) + half(dt) + 4.0);
        if !overlaps {
            svg += &format!(
                r#"<text x="{lx:.1}" y="{}" text-anchor="middle" class="{class}">{text}</text>"#,
                h - 4.0
            );
        }
    }
    now_line(&mut svg);
    // Smaller emojis when zoomed out.
    let (k, emo) = if zoom.pxh < 20.0 {
        (0.72, "emo s")
    } else {
        (1.0, "emo")
    };
    // The day before as a ghost in the hours ahead: each kind replayed from
    // its last one (a feed from the last feed, a wet diaper from the last wet
    // one, …), a day later and moved so that the one about a day before
    // lands on it (ghost_shift).
    let shift = |kind: fn(&en::Entry) -> bool| {
        let times: Vec<i64> = entries
            .iter()
            .filter(|e| e.at <= now && kind(e))
            .map(|e| e.at)
            .collect();
        ghost_shift(&times)
    };
    let (feed, wet, dirty) = (
        shift(|e| e.is_feed()),
        shift(|e| e.is("wet")),
        shift(|e| e.is("dirty")),
    );
    // Wet and dirty at once: the poo with a small drop at its top right.
    let both = |t: i64| {
        format!(
            r#"💩<tspan x="{:.1}" y="{:.1}" class="badge">💧</tspan>"#,
            x(t) + 7.0 * k,
            lanes[1] - 8.0 * k
        )
    };
    let ahead = |t: i64| t > now && t >= from && t < to;
    let mut feed_ghosts = 0;
    for e in entries.iter().filter(|e| e.at <= now) {
        let title = format!(
            "{} (the day before) {}",
            clock.zoned(e.at).strftime("%a %H:%M"),
            entry_summary(e)
        );
        let mut ghost = |lane: usize, t: i64, emoji: &str| {
            svg += &format!(
                r#"<text x="{:.1}" y="{}" text-anchor="middle" class="{emo} ghost"><title>{}</title>{emoji}</text>"#,
                x(t),
                lanes[lane],
                esc(&title)
            );
        };
        if e.is_feed() && ahead(e.at + feed) {
            ghost(0, e.at + feed, "🍼");
            feed_ghosts += 1;
        }
        let (w, d) = (
            Some(e.at + wet).filter(|t| e.is("wet") && ahead(*t)),
            Some(e.at + dirty).filter(|t| e.is("dirty") && ahead(*t)),
        );
        match (w, d) {
            (Some(w), Some(d)) if w == d => ghost(1, d, &both(d)),
            (w, d) => {
                if let Some(w) = w {
                    ghost(1, w, "💧");
                }
                if let Some(d) = d {
                    ghost(1, d, "💩");
                }
            }
        }
    }
    let mut put = |lane: usize,
                   emoji: &str,
                   t: i64,
                   opacity: Option<&str>,
                   ring: bool,
                   title: String| {
        let (cx, cy) = (x(t), lanes[lane]);
        if ring {
            svg += &format!(
                r#"<circle cx="{cx:.1}" cy="{:.1}" r="{:.0}" class="ring"/>"#,
                cy - 6.0 * k,
                11.0 * k
            );
        }
        svg += &format!(
            r#"<text x="{cx:.1}" y="{cy}" text-anchor="middle" class="{emo}"{}><title>{}</title>{emoji}</text>"#,
            opacity
                .map(|o| format!(r#" opacity="{o}""#))
                .unwrap_or_default(),
            esc(&title)
        );
    };
    for e in shown {
        let title = format!("{} {}", hm(e.at), entry_summary(e));
        if e.is_feed() {
            put(0, "🍼", e.at, None, false, title.clone());
        }
        if e.is("dirty") && e.is("wet") {
            put(1, &both(e.at), e.at, None, false, title.clone());
        } else if e.is("dirty") {
            put(1, "💩", e.at, None, false, title.clone());
        } else if e.is("wet") {
            put(1, "💧", e.at, None, false, title.clone());
        }
        if e.is("vitamin_d") || e.is("vitamin_k") {
            put(2, "💊", e.at, None, false, title.clone());
        } else if e.str("bath").is_some() {
            put(2, "🛁", e.at, None, false, title.clone());
        } else if e.num("weight_g").is_some() {
            put(2, "⚖️", e.at, None, false, title.clone());
        } else if e.is("vomit") {
            put(2, "🤢", e.at, None, false, title.clone());
        }
    }
    let Some(s) = s else { return svg + "</svg>" };
    // What's expected: overdue ones just after now, with a ring.
    let soon = now + 8 * 60;
    let mut expect = |lane: usize, emoji: &str, at: Option<i64>, label: String, opacity: &str| {
        let Some(t) = at else { return };
        if t > to {
            return;
        }
        let overdue = t < now;
        put(
            lane,
            emoji,
            if overdue { soon } else { t },
            if overdue { None } else { Some(opacity) },
            overdue,
            format!(
                "{} {label}{}",
                hm(t),
                if overdue { " (overdue)" } else { " (expected)" }
            ),
        );
    };
    // After the next one, more at the usual gap (the same rule as the
    // estimates), from the next one or, if that is overdue, from now: fainter.
    let later = |next: Option<i64>, gap: Option<i64>, shift: i64| -> Vec<i64> {
        let (Some(next), Some(gap)) = (next, gap) else {
            return vec![];
        };
        let mut out = vec![];
        let mut t = next.max(now) + gap;
        while t - shift <= to {
            out.push(t - shift);
            t += gap;
        }
        out
    };
    // The feed: when to start (diaper first), if there is a preparation time.
    let feed_at = s.feed_due();
    let prep = s.prep_s.max(0);
    let feed_label = |t: i64| {
        if prep > 0 {
            format!("start (feed ~{})", hm(t + prep))
        } else {
            "feed".to_string()
        }
    };
    expect(
        0,
        "🍼",
        feed_at.map(|t| t - prep),
        feed_at.map(|t| feed_label(t - prep)).unwrap_or_default(),
        ".45",
    );
    let feed_gap = s.next_feed.map(|f| f.gap);
    // Not when yesterday's feeds replay ahead: they show what comes next.
    for t in later(feed_at, feed_gap, prep)
        .into_iter()
        .filter(|_| feed_ghosts == 0)
    {
        expect(0, "🍼", Some(t), feed_label(t), ".25");
    }
    if let Some(v) = s.vitamins.as_ref().filter(|v| !v.to_give().is_empty()) {
        expect(2, "💊", Some(v.remind_at), "vitamins".into(), ".45");
    }
    let bath = &s.bath;
    if !bath.never() {
        // Due today and past the reminder: still today, not overdue.
        expect(
            2,
            "🛁",
            Some(if bath.today(now) {
                bath.due_at.max(now + 60)
            } else {
                bath.due_at
            }),
            "bath".into(),
            ".45",
        );
    }
    svg + "</svg>"
}

/// How far a kind of event in the day before is moved for the timeline's
/// ghost: about a day, so that the one about a day before the last one
/// (`times`, of that kind) lands on it: the one nearest to exactly a day
/// before, within 4 hours; else exactly a day.
fn ghost_shift(times: &[i64]) -> i64 {
    const DAY: i64 = 86400;
    let Some(&last) = times.iter().max() else {
        return DAY;
    };
    times
        .iter()
        .map(|&t| last - t)
        .filter(|d| (d - DAY).abs() <= 4 * 3600)
        .min_by_key(|d| (d - DAY).abs())
        .unwrap_or(DAY)
}

/// One day of the timeline (`?date=…&z=…`), for the script to place.
pub async fn timeline_day(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> Result<Response, Response> {
    require(&app, &headers, "/")?;
    let t = now();
    let clock = &app.clock;
    let z = level(q.get("z").map(String::as_str));
    let start = date_arg(clock, &q)?;
    let res = app.db.run(|c| {
        let tr = track(c, clock, &app.baby(), t, z)?;
        let Some((a, b)) = tl_days(clock, &tr, t)
            .into_iter()
            .find(|(a, _)| *a == start)
        else {
            return Ok(None);
        };
        let today = a >= clock.day_start(t);
        let s = if today {
            Some(crate::status::status(c, clock, &app.baby(), t)?)
        } else {
            None
        };
        // By week, a week's first day summarises the whole week.
        let until = if z == TL_WEEK { a + 8 * 86400 } else { b };
        let entries = en::list(c, a - en::ESTIMATE_BACK, until.min(t + 1), false)?;
        Ok::<_, String>(Some(tl_day(clock, &tr, &entries, s.as_ref(), t, a, b)))
    });
    res.map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e).into_response())?
        .map(html::fragment)
        .ok_or_else(|| (StatusCode::NOT_FOUND, "no such day").into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timeline_ghost() {
        use serde_json::json;
        let clock = crate::time::Clock::new("Europe/Amsterdam").unwrap();
        let at = |s: &str| clock.parse(s, 0).unwrap();
        let now = at("2025-11-07 14:00");
        let e = |t: &str, f: serde_json::Value| crate::status::entry(at(t), f);
        let feed = json!({"bottle_formula_ml": 60});
        let entries = [
            e("2025-11-06 08:00", feed.clone()),
            e(
                "2025-11-06 11:00",
                json!({"bottle_formula_ml": 70, "wet": true}),
            ),
            e("2025-11-06 14:00", feed.clone()),
            e("2025-11-06 15:00", json!({"wet": true})),
            e("2025-11-06 16:00", json!({"dirty": true})),
            e("2025-11-06 17:00", feed.clone()),
            e("2025-11-06 20:00", json!({"wet": true, "dirty": true})),
            e("2025-11-07 07:00", feed.clone()),
            e("2025-11-07 10:30", feed.clone()),
            e("2025-11-07 12:00", json!({"wet": true})),
        ];
        let h = |t: &str| at(t);
        // The last feed, 10:30, lines up with yesterday's 11:00: 23.5 hours.
        assert_eq!(
            ghost_shift(&[
                h("2025-11-06 11:00"),
                h("2025-11-07 10:30"),
                h("2025-11-06 08:00")
            ]),
            23 * 3600 + 1800
        );
        assert_eq!(
            ghost_shift(&[h("2025-11-07 10:30")]),
            86400,
            "none a day before"
        );
        assert_eq!(ghost_shift(&[]), 86400);
        let tr = Track {
            from: at("2025-11-05 00:00"),
            to: now + TL_FUTURE,
            z: TL_Z,
        };
        let days = tl_days(&clock, &tr, now);
        let s = Status::default();
        let today = tl_day(&clock, &tr, &entries, Some(&s), now, days[2].0, days[2].1);
        let x = |t: &str| (at(t) - days[2].0) as f64 / 3600.0 * TL_ZOOM[TL_Z].pxh;
        let ghost = |t: &str, lane: i32, was: &str| {
            format!(
                r#"<text x="{:.1}" y="{lane}" text-anchor="middle" class="emo ghost"><title>{was} (the day before)"#,
                x(t)
            )
        };
        for (t, lane, was) in [
            // Feeds from the last feed (10:30 = yesterday's 11:00): 17:00 →
            // 16:30; 14:00 → 13:30 has passed.
            ("2025-11-07 16:30", 26, "Thu 17:00"),
            // Wet from the last wet (12:00 = yesterday's 11:00): 15:00 →
            // 16:00 and 20:00 → 21:00.
            ("2025-11-07 16:00", 50, "Thu 15:00"),
            // Dirty: none today, so a day later.
            ("2025-11-07 16:00", 50, "Thu 16:00"),
        ] {
            assert!(today.contains(&ghost(t, lane, was)), "{t} {was}: {today}");
        }
        // Wet and dirty at 20:00, moved apart: a drop at 21:00, a poo at 20:00.
        assert!(
            today.contains(&format!(
                "{}{}",
                ghost("2025-11-07 21:00", 50, "Thu 20:00"),
                " 💧 · 💩</title>💧"
            )) && today.contains(&format!(
                "{}{}",
                ghost("2025-11-07 20:00", 50, "Thu 20:00"),
                " 💧 · 💩</title>💩"
            )),
            "{today}"
        );
        assert_eq!(today.matches("ghost").count(), 5, "only ahead: {today}");
        // With yesterday's feeds replaying, only the next expected feed, not
        // more at the usual gap besides the ghosts.
        let s = Status {
            next_feed: Some(crate::status::FeedEstimate {
                at: at("2025-11-07 14:30"),
                gap: 3 * 3600,
                n: 2,
                usual: 3 * 3600,
            }),
            ..Default::default()
        };
        let today = tl_day(&clock, &tr, &entries, Some(&s), now, days[2].0, days[2].1);
        assert!(
            today.contains("14:30 feed (expected)") && !today.contains("17:30 feed (expected)"),
            "{today}"
        );
        // Past days: none.
        let past = tl_day(&clock, &tr, &entries, None, now, days[1].0, days[1].1);
        assert!(!past.contains("ghost"), "{past}");
    }

    #[test]
    fn timeline_strip() {
        use serde_json::json;
        let clock = crate::time::Clock::new("Europe/Amsterdam").unwrap();
        let at = |s: &str| clock.parse(s, 0).unwrap();
        let now = at("2025-11-07 14:00");
        let e = |t: &str, f: serde_json::Value| crate::status::entry(at(t), f);
        let entries = [
            e("2025-11-05 09:00", json!({"bottle_formula_ml": 50})),
            e("2025-11-07 07:00", json!({"bottle_formula_ml": 60})),
            e(
                "2025-11-07 10:30",
                json!({"bottle_formula_ml": 80, "wet": true, "dirty": true}),
            ),
            e(
                "2025-11-07 12:00",
                json!({"vitamin_d": true, "vitamin_k": true}),
            ),
        ];
        // The usual gap: 07:00 → 10:30.
        let s = Status {
            next_feed: Some(crate::status::FeedEstimate {
                at: at("2025-11-07 13:30"),
                gap: 3 * 3600 + 1800,
                n: 2,
                usual: 3 * 3600 + 1800,
            }),
            ..Default::default()
        };
        let tr = Track {
            from: at("2025-11-05 00:00"),
            to: now + TL_FUTURE,
            z: TL_Z,
        };
        let days = tl_days(&clock, &tr, now);
        assert_eq!(
            days,
            vec![
                (tr.from, at("2025-11-06 00:00")),
                (at("2025-11-06 00:00"), at("2025-11-07 00:00")),
                (at("2025-11-07 00:00"), tr.to)
            ],
            "today runs on"
        );
        let today = tl_day(&clock, &tr, &entries, Some(&s), now, days[2].0, days[2].1);
        assert!(
            today.starts_with(&format!(
                r#"<svg x="{:.1}" width="{:.1}""#,
                TL_PAD + 48.0 * 38.0,
                26.0 * 38.0
            )) && today.contains(r#"data-day="2025-11-07""#),
            "{today}"
        );
        assert_eq!(
            today.matches(">🍼</text>").count(),
            6,
            "two logged feeds, one overdue, three later (until 02:00): {today}"
        );
        assert!(
            today.contains(r#"opacity=".25"><title>17:30 feed"#),
            "the next after an overdue one: now + the usual gap, fainter: {today}"
        );
        assert!(
            today.contains("10:30 🍼 80 ml formula")
                && today.contains("💩")
                && today.contains("💊")
        );
        assert!(
            today.contains(r#"💩<tspan x="406.0" y="42.0" class="badge">💧</tspan>"#),
            "wet and dirty: a drop on the poo: {today}"
        );
        assert!(
            today.contains("13:30 feed (overdue)") && today.contains(r#"class="ring""#),
            "overdue feed ringed"
        );
        assert!(
            !today.contains("diaper (expected)"),
            "diapers aren't predicted"
        );
        assert!(
            today.contains(r#"class="hd">10<"#)
                && today.contains(r#"class="hn">04<"#)
                && today.contains(r#"class="night""#),
            "hours over the night band"
        );
        assert!(
            today.contains(r#"x="0.0" y="88" text-anchor="middle" class="hn">Fri 7<"#)
                && !today.contains(r#">00<"#),
            "midnight: the day instead of 00"
        );
        assert!(
            today.contains(r#"class="hn">Sat 8<"#) && today.contains(r#"class="now""#),
            "on into tomorrow, with now"
        );
        // A past day: what was logged, nothing expected.
        let past = tl_day(&clock, &tr, &entries, None, now, days[0].0, days[0].1);
        assert!(
            past.contains("09:00 🍼 50 ml formula")
                && !past.contains("expected")
                && !past.contains(r#"class="now""#),
            "{past}"
        );
        // With a preparation time the expected feed is the start.
        let mut s2 = s.clone();
        s2.next_feed = Some(crate::status::FeedEstimate {
            at: at("2025-11-07 15:30"),
            gap: 3 * 3600 + 1800,
            n: 2,
            usual: 3 * 3600 + 1800,
        });
        s2.prep_s = 15 * 60;
        let all = tl_render(&clock, &tr, &entries, &s2, now, now - TL_PAST, tr.to);
        assert!(
            all.contains("15:15 start (feed ~15:30) (expected)"),
            "{all}"
        );
        assert!(
            all.contains("18:45 start (feed ~19:00)")
                && all.contains("01:45 start (feed ~02:00)")
                && !all.contains("feed ~05:30"),
            "{all}"
        );
        assert_eq!(
            all.matches("<svg ").count(),
            3,
            "the last 48 hours: three days"
        );
        let page = timeline(&clock, &tr, &all, now, None);
        assert!(
            page.contains(&format!(r#"data-days="2025-11-05:{},2025-11-06:"#, tr.from))
                && page.contains(&format!(r#"width="{:.0}""#, tr.width())),
            "{page}"
        );
        // Zoomed out: smaller emojis, fewer labels; widest: a summary per day.
        let tr2 = Track { z: 1, ..tr };
        let out = tl_day(&clock, &tr2, &entries, Some(&s), now, days[2].0, days[2].1);
        assert!(
            out.contains(r#"class="emo s""#)
                && out.contains(r#"class="hd">12<"#)
                && !out.contains(r#"class="hd">10<"#),
            "{out}"
        );
        // By week: the first day of a week of life summarises it, per day.
        let trw = Track { z: TL_WEEK, ..tr };
        let wk = tl_day(&clock, &trw, &entries, None, now, days[0].0, days[0].1);
        assert!(
            wk.contains(">week 1<")
                && wk.contains(">🍼0.5<")
                && wk.contains(">💧0 💩0<")
                && wk.contains(">25 ml<"),
            "two full days (5, 6 Nov), one feed of 50 ml: {wk}"
        );
        let wk2 = tl_day(&clock, &trw, &entries, None, now, days[1].0, days[1].1);
        assert!(
            !wk2.contains("week") && !wk2.contains("class=\"sum\""),
            "not a week's first day: {wk2}"
        );
        let tr3 = Track {
            z: TL_SUMMARY,
            ..tr
        };
        let sum = tl_day(&clock, &tr3, &entries, Some(&s), now, days[2].0, days[2].1);
        assert!(
            sum.contains(">🍼2<")
                && sum.contains(">💧1 💩1<")
                && sum.contains(">140 ml<")
                && sum.contains(">Fri 7<")
                && !sum.contains("expected"),
            "{sum}"
        );
    }
}
