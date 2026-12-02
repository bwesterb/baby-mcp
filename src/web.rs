//! Web UI for people: status, charts and a capture form that works without
//! an agent. Server-rendered; a passkey session is required.

use crate::app::App;
use crate::auth::{self, User, same_origin, session_user, to_login};
use crate::entries::{self as en, BY_AGENT, NewEntry};
use crate::html::{self, Page, esc};
use crate::status::{Bath, SleepFacing, Status, Vitamins};
use crate::time::fmt_dur;
use crate::time::now;
use axum::extract::{Form, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use serde::Deserialize;
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::sync::Arc;

/// The logged-in user; a viewer only on the charts (elsewhere: to the charts).
fn require(app: &App, headers: &HeaderMap, here: &str) -> Result<User, Response> {
    let user = session_user(app, headers).ok_or_else(|| to_login(here))?;
    if user.viewer && here != "/charts" {
        return Err(Redirect::to("/charts").into_response());
    }
    Ok(user)
}

fn stat(label: &str, value: &str, sub: &str) -> String {
    format!(
        r#"<div class="stat"><div class="l">{}</div><div class="v">{}</div><div class="mut">{}</div></div>"#,
        esc(label),
        esc(value),
        esc(sub)
    )
}

fn feed_summary(f: &Map<String, Value>) -> String {
    let mut parts = vec![];
    let n = |k: &str| f.get(k).and_then(Value::as_f64).filter(|x| *x > 0.0);
    let bottle: Vec<String> = [
        ("bottle_breastmilk_ml", "milk"),
        ("bottle_formula_ml", "formula"),
    ]
    .iter()
    .filter_map(|(k, what)| n(k).map(|x| format!("{x:.0} ml {what}")))
    .collect();
    if !bottle.is_empty() {
        parts.push(format!("🍼 {}", bottle.join(" + ")));
    }
    let (l, r) = (
        n("breast_left_min").unwrap_or(0.0),
        n("breast_right_min").unwrap_or(0.0),
    );
    if l + r > 0.0 {
        parts.push(match (l > 0.0, r > 0.0) {
            (true, true) => format!("🤱 L{l:.0}′ R{r:.0}′"),
            (true, false) => format!("🤱 L{l:.0}′"),
            _ => format!("🤱 R{r:.0}′"),
        });
    } else if f
        .get("latch")
        .and_then(Value::as_str)
        .is_some_and(|l| l != "none")
    {
        parts.push("🤱".into());
    }
    parts.join(" · ")
}

fn side_arrow(side: &str) -> &'static str {
    if side == "left" { "⬅️" } else { "➡️" }
}

fn stool_emoji(color: &str) -> &'static str {
    match color {
        "yellow" => "🟡",
        "green" => "🟢",
        "brown" => "🟤",
        "meconium" => "⚫",
        "transitional" => "🟠",
        _ => "⚪",
    }
}

/// Everything an entry records, as compact emoji shorthand.
pub(crate) fn entry_summary(e: &en::Entry) -> String {
    let mut what = vec![feed_summary(&e.fields)];
    if e.is("wet") {
        what.push("💧".into());
    }
    if e.is("dirty") {
        what.push(format!(
            "💩{}",
            e.str("stool_color").map(stool_emoji).unwrap_or("")
        ));
    }
    if e.is("vomit") {
        what.push("🤢".into());
    }
    if let Some(t) = e.num("temp_c") {
        what.push(format!("🌡️ {t:.1}"));
    }
    if let Some(w) = e.num("weight_g") {
        what.push(format!("⚖️ {w:.0} g"));
    }
    if let Some(side) = e.str("sleep_facing") {
        what.push(format!("😴{}", side_arrow(side)));
    }
    match (e.is("vitamin_d"), e.is("vitamin_k")) {
        (true, true) => what.push("💊 D+K".into()),
        (true, false) => what.push("💊 D".into()),
        (false, true) => what.push("💊 K".into()),
        _ => {}
    }
    match e.str("bath") {
        Some("with_soap") => what.push("🛁🧼".into()),
        Some("without_soap") => what.push("🛁".into()),
        Some("sponge") => what.push("🧽".into()),
        _ => {}
    }
    what.retain(|s| !s.is_empty());
    what.join(" · ")
}

/// One "what's next" tile: the expected time (or that it is overdue), and
/// small, when it last happened.
struct Next {
    title: &'static str,
    at: Option<i64>,
    html: String,
}

/// A tile with the time of the next one (`next`), when the last one was
/// (with a detail), and an extra line (already HTML) under the estimate;
/// orange when overdue or with `warn`.
fn next_tile_extra(
    clock: &crate::time::Clock,
    title: &'static str,
    last: Option<(i64, &str)>,
    next: Option<i64>,
    extra: &str,
    warn: bool,
    now: i64,
) -> Next {
    let hm = |t: i64| clock.fmt_time(t);
    let last_line = match last {
        Some((t, last_detail)) => {
            let detail = if last_detail.is_empty() {
                String::new()
            } else {
                format!(" · {last_detail}")
            };
            format!("last {} ago · {}{detail}", fmt_dur(now - t), hm(t))
        }
        None => "nothing logged yet".into(),
    };
    let (when, sub, overdue) = match next {
        None => ("—".to_string(), "not enough data yet".to_string(), false),
        Some(t) if t < now => (
            format!("~{}", hm(t)),
            format!("⏰ {} overdue", fmt_dur(now - t)),
            true,
        ),
        Some(t) => (
            format!("~{}", hm(t)),
            format!("in {}", fmt_dur(t - now)),
            false,
        ),
    };
    let html = format!(
        r#"<div class="next{}"><div class="t">{}</div><div class="v">{}</div><div class="{}">{}</div>{extra}<div class="last">{}</div></div>"#,
        if overdue || warn { " overdue" } else { "" },
        esc(title),
        esc(&when),
        if overdue { "warn" } else { "mut" },
        esc(&sub),
        esc(&last_line)
    );
    Next {
        title,
        at: next,
        html,
    }
}

/// "🍼 about 80 ml" (the suggested amount for the next feed) for the feed tile.
fn amount_line(clock: &crate::time::Clock, g: &crate::feeding::Guidance) -> String {
    let hm = |t: i64| clock.fmt_time(t);
    let mut s = format!(r#"<div class="side">🍼 about {:.0} ml</div>"#, g.amount_ml);
    if let Some(b) = &g.breast_side {
        s += &format!(
            r#"<div class="side">🤱 start {} <span class="mut">({})</span></div>"#,
            esc(b.start),
            esc(&b.reason)
        );
    }
    for w in &g.warnings {
        s += &format!(r#"<div class="side warn">⚠️ {}</div>"#, esc(&w.text));
    }
    if let Some((latest, why)) = &g.latest {
        match g.latest_start() {
            Some(start) => {
                s += &format!(
                    r#"<div class="side">⏳ start by {} <span class="mut">(feed by {} · {})</span></div>"#,
                    esc(&hm(start)),
                    esc(&hm(*latest)),
                    esc(why)
                )
            }
            None => {
                s += &format!(
                    r#"<div class="side">⏳ at the latest {} <span class="mut">({})</span></div>"#,
                    esc(&hm(*latest)),
                    esc(why)
                )
            }
        }
    }
    s
}

/// "😴 face ➡️ right" (the next side to put her down on) for the feed tile.
fn sleep_line(v: &SleepFacing) -> String {
    let next = &v.next;
    // Right after a feed without a side logged: the side for now first.
    if v.put_down_now {
        let now = &v.current;
        return format!(
            r#"<div class="side">😴 now {} {} <span class="mut">· next {} {}</span></div>"#,
            side_arrow(now),
            esc(now),
            side_arrow(next),
            esc(next)
        );
    }
    let assumed = match v.feeds_since {
        0 => String::new(),
        n => format!(
            r#" <span class="mut">(assumed: alternated after {n} feed{} since the last logged side)</span>"#,
            if n == 1 { "" } else { "s" }
        ),
    };
    format!(
        r#"<div class="side">😴 face {} {}{assumed}</div>"#,
        side_arrow(next),
        esc(next)
    )
}

/// The timeline above "what's next": one long strip from the day of birth
/// to the hours ahead, wider than the screen. It opens with "now" at
/// TL_NOW_AT of the width (or on the day shown); the script loads the days
/// that scroll into view from `/timeline` and swaps the log below for the
/// day in view.
const TL_PAST: i64 = 48 * 3600;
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
const TL_SUMMARY: usize = 2;
const TL_WEEK: usize = 3;
/// The cookie keeping the zoom level (so the page opens at it).
const TL_Z_COOKIE: &str = "tlz2";

/// The whole strip: from midnight of the first day to the hours ahead.
struct Track {
    from: i64,
    to: i64,
    z: usize,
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

fn zoom(headers: &HeaderMap) -> usize {
    auth::cookie(headers, TL_Z_COOKIE)
        .and_then(|z| z.parse().ok())
        .filter(|z| *z < TL_ZOOM.len())
        .unwrap_or(TL_Z)
}

/// From the day of birth (or the first entry, or two days back), to the hours ahead.
fn track(
    c: &rusqlite::Connection,
    clock: &crate::time::Clock,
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
fn tl_days(clock: &crate::time::Clock, tr: &Track, now: i64) -> Vec<(i64, i64)> {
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
fn tl_render(
    clock: &crate::time::Clock,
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

fn timeline(
    clock: &crate::time::Clock,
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
    clock: &crate::time::Clock,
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
            // Both at once: the poo with a small drop, as when logged.
            (Some(w), Some(d)) if w == d => ghost(
                1,
                d,
                &format!(
                    r#"💩<tspan x="{:.1}" y="{:.1}" class="badge">💧</tspan>"#,
                    x(d) + 7.0 * k,
                    lanes[1] - 8.0 * k
                ),
            ),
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
            // Both: the poo with a small drop at its top right.
            let both = format!(
                r#"💩<tspan x="{:.1}" y="{:.1}" class="badge">💧</tspan>"#,
                x(e.at) + 7.0 * k,
                lanes[1] - 8.0 * k
            );
            put(1, &both, e.at, None, false, title.clone());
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

/// Server-sent events for open pages: "hello" with the log's version on
/// connecting (a page that missed changes while away sees a different
/// one), then "changed" on every change; comments keep it open.
pub async fn events(State(app): State<Arc<App>>, headers: HeaderMap) -> Response {
    use axum::response::sse::{Event, KeepAlive, Sse};
    use futures_util::stream::{self, StreamExt};
    use tokio::sync::broadcast::error::RecvError;
    if session_user(&app, &headers).is_none() {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let now = app.version.load(std::sync::atomic::Ordering::Relaxed);
    let hello = stream::once(async move {
        Ok::<_, std::convert::Infallible>(Event::default().event("hello").data(now.to_string()))
    });
    let changes = stream::unfold(
        (app.changes.subscribe(), app.clone()),
        |(mut rx, app)| async move {
            let v = match rx.recv().await {
                Ok(v) => v,
                Err(RecvError::Lagged(_)) => app.version.load(std::sync::atomic::Ordering::Relaxed),
                Err(RecvError::Closed) => return None,
            };
            Some((
                Ok(Event::default().event("changed").data(v.to_string())),
                (rx, app),
            ))
        },
    );
    let mut r = Sse::new(hello.chain(changes))
        .keep_alive(KeepAlive::default())
        .into_response();
    r.headers_mut().insert(
        axum::http::header::CACHE_CONTROL,
        axum::http::HeaderValue::from_static("no-store"),
    );
    r
}

/// One day of the timeline (`?date=…&z=…`), for the script to place.
pub async fn timeline_day(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if let Err(r) = require(&app, &headers, "/") {
        return r;
    }
    let t = now();
    let clock = &app.clock;
    let z = q
        .get("z")
        .and_then(|z| z.parse().ok())
        .filter(|z| *z < TL_ZOOM.len())
        .unwrap_or(TL_Z);
    let Some(start) = q.get("date").and_then(|d| clock.date_start(d).ok()) else {
        return (StatusCode::BAD_REQUEST, "bad date").into_response();
    };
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
    match res {
        Ok(Some(svg)) => (
            [
                (axum::http::header::CONTENT_TYPE, "text/html; charset=utf-8"),
                (axum::http::header::CACHE_CONTROL, "no-store"),
            ],
            svg,
        )
            .into_response(),
        Ok(None) => (StatusCode::NOT_FOUND, "no such day").into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e).into_response(),
    }
}

/// One diaper tile: when the last diapers were, and the wet diaper warning.
/// Not predicted: diapers are checked at feeds, wet at nearly every one and
/// dirty at most, with nothing in the log telling which (backtested).
fn diaper_tile(s: &Status) -> Next {
    let kinds = [("💧", &s.last_wet), ("💩", &s.last_dirty)];
    let ago = |e: &en::Entry| fmt_dur(s.now - e.at);
    let latest = kinds
        .iter()
        .filter_map(|k| k.1.as_ref())
        .map(|e| e.at)
        .max();
    let when = latest
        .map(|t| format!("{} ago", fmt_dur(s.now - t)))
        .unwrap_or_else(|| "—".to_string());
    // What the last diaper was; a kind from an earlier one with its time.
    let parts: Vec<String> = kinds
        .iter()
        .filter_map(|(emoji, last)| {
            let e = last.as_ref()?;
            let color = if *emoji == "💩" {
                e.str("stool_color").map(stool_emoji).unwrap_or("")
            } else {
                ""
            };
            Some(if Some(e.at) == latest {
                format!("{emoji}{color}")
            } else {
                format!("{emoji}{color} {} ago", ago(e))
            })
        })
        .collect();
    let sub = if parts.is_empty() {
        "nothing logged yet".to_string()
    } else {
        parts.join(" · ")
    };
    let warning = s
        .wet_warning
        .as_ref()
        .map(|w| format!(r#"<div class="side warn">⚠️ {}</div>"#, esc(&w.text)))
        .unwrap_or_default();
    let html = format!(
        r#"<div class="next{}"><div class="t">🧷 Diaper</div><div class="v">{}</div><div class="mut">{}</div>{warning}<div class="last">checked at feeds</div></div>"#,
        if warning.is_empty() { "" } else { " overdue" },
        esc(&when),
        esc(&sub)
    );
    Next {
        title: "🧷 Diaper",
        at: None,
        html,
    }
}

/// The vitamins tile: what is still to give today (orange from 18:00), or
/// "tomorrow" when all were given; "starts …" before day 8. None when no
/// vitamin applies any more.
fn vitamins_tile(clock: &crate::time::Clock, v: &Vitamins, now: i64) -> Option<Next> {
    // Not needed today (vitamin K with enough formula) counts as not active.
    let active: Vec<&str> = v
        .all()
        .iter()
        .filter(|x| x.active && !x.not_needed)
        .map(|x| x.label)
        .collect();
    let skipped: Vec<String> = v
        .all()
        .iter()
        .filter(|x| x.not_needed)
        .map(|x| {
            format!(
                "{} not needed today ({:.0} ml formula yesterday)",
                x.label, v.formula_yesterday
            )
        })
        .collect();
    let until: Vec<String> = v
        .all()
        .iter()
        .map(|x| {
            format!(
                "{} until {}",
                x.label,
                clock.zoned(x.until - 1).strftime("%-d %b %Y")
            )
        })
        .collect();
    let to_give = v.to_give();
    let tomorrow = clock.at_hour(clock.next_day_start(v.remind_at), en::VITAMIN_REMIND_HOUR);
    let (when, sub, at, overdue) = if active.is_empty() && !skipped.is_empty() {
        (
            "tomorrow".to_string(),
            "nothing to give today".to_string(),
            tomorrow,
            false,
        )
    } else if active.is_empty() {
        if v.from <= now {
            return None; // past 4 years
        }
        (
            clock.zoned(v.from).strftime("%a %-d %b").to_string(),
            "starts (day 8)".to_string(),
            v.from,
            false,
        )
    } else if !to_give.is_empty() {
        let late = now >= v.remind_at;
        let what = to_give
            .iter()
            .map(|l| format!("vitamin {l}"))
            .collect::<Vec<_>>()
            .join(" + ");
        (
            "today".to_string(),
            format!("{}{what} still to give", if late { "⏰ " } else { "" }),
            v.remind_at,
            late,
        )
    } else {
        (
            "tomorrow".to_string(),
            format!("✓ {} given today", active.join(" + ")),
            tomorrow,
            false,
        )
    };
    let html = format!(
        r#"<div class="next{}"><div class="t">💊 Vitamins</div><div class="v">{}</div><div class="{}">{}</div><div class="last">{}</div></div>"#,
        if overdue { " overdue" } else { "" },
        esc(&when),
        if overdue { "warn" } else { "mut" },
        esc(&sub),
        esc(&skipped
            .iter()
            .chain(until.iter())
            .cloned()
            .collect::<Vec<_>>()
            .join(" · "))
    );
    Some(Next {
        title: "💊 Vitamins",
        at: Some(at),
        html,
    })
}

/// The bath tile: when the next bath is due (as a day, not a clock time) and
/// whether to use soap (the other kind than last time).
fn bath_tile(clock: &crate::time::Clock, b: &Bath, now: i64) -> Next {
    let day = |t: i64| {
        if clock.day(t) <= clock.day(now) {
            "today".to_string()
        } else if clock.day(t) == clock.day(clock.next_day_start(now)) {
            "tomorrow".to_string()
        } else {
            clock.zoned(t).strftime("%a %-d %b").to_string()
        }
    };
    let kind = |k: &str| match k {
        "with_soap" => "🧼 with soap",
        "without_soap" => "🛁 without soap",
        _ => "🧽 sponge",
    };
    // Due on a day: "today" all that day; overdue only once it's over.
    let (when, sub, overdue) = if b.never() {
        ("—".to_string(), "nothing logged yet".to_string(), false)
    } else if let Some(o) = b.overdue(now) {
        (
            "now".to_string(),
            format!("⏰ {} overdue", fmt_dur(o)),
            true,
        )
    } else if b.today(now) {
        ("today".to_string(), String::new(), false)
    } else {
        (
            day(b.due_at),
            format!("in {}", fmt_dur(b.due_at - now)),
            false,
        )
    };
    let next = match b.next_kind() {
        Some(k) => format!(r#"<div class="side">{}</div>"#, kind(k)),
        None => String::new(),
    };
    let sub = if sub.is_empty() {
        String::new()
    } else {
        format!(
            r#"<div class="{}">{}</div>"#,
            if overdue { "warn" } else { "mut" },
            esc(&sub)
        )
    };
    let last = match &b.last {
        Some(e) => format!(
            "last {} ago · {}",
            fmt_dur(now - e.at),
            kind(e.str("bath").unwrap_or(""))
        ),
        None => "two a week, alternating with and without soap".into(),
    };
    let html = format!(
        r#"<div class="next{}"><div class="t">🛁 Bath</div><div class="v">{}</div>{sub}{next}<div class="last">{}</div></div>"#,
        if overdue { " overdue" } else { "" },
        esc(&when),
        esc(&last)
    );
    Next {
        title: "🛁 Bath",
        at: (!b.never()).then_some(b.due_at),
        html,
    }
}

/// What's next, soonest (or most overdue) first; kinds without an estimate
/// last; under `head`.
fn whats_next(head: &str, mut tiles: Vec<Next>) -> String {
    tiles.sort_by(|a, b| match (&a.at, &b.at) {
        (Some(x), Some(y)) => x.cmp(y),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        _ => a.title.cmp(b.title),
    });
    let inner: String = tiles.iter().map(|t| t.html.as_str()).collect();
    format!(r#"<div class="card">{head}<div class="nexts">{inner}</div></div>"#)
}

/// Totals for a day (or part of one), plus that day's weight if any.
fn totals_card(heading: &str, t: &en::Totals, weight: Option<(f64, Option<String>)>) -> String {
    let mut s = format!(r#"<div class="card">{heading}<div class="grid">"#);
    let vomit = if t.vomit > 0 {
        format!("🤢 ×{}", t.vomit)
    } else {
        String::new()
    };
    s += &stat(
        "Feeds",
        &t.feeds.to_string(),
        &format!("🤱 {}′ at the breast", t.breast_min),
    );
    s += &stat(
        "🍼 Bottle",
        &format!("{:.0} ml", t.total_ml),
        &format!("{:.0} milk + {:.0} formula", t.breastmilk_ml, t.formula_ml),
    );
    let split = format!(
        "💧 {} wet · 💩 {} dirty{}",
        t.wet,
        t.dirty,
        if vomit.is_empty() {
            String::new()
        } else {
            format!(" · {vomit}")
        }
    );
    s += &stat("Diapers", &t.diapers.to_string(), &split);
    if let Some((w, vs)) = weight {
        s += &stat(
            "⚖️ Weight",
            &format!("{w:.0} g"),
            vs.as_deref().unwrap_or(""),
        );
    }
    s + "</div></div>"
}

const AGENT_HINT: &str = r#"<p class="mut">🤖 waiting for Claude: ask Claude to “process the entries that need attention”. 🙋 needs you.</p>"#;

/// A day's entries, newest first; one needing attention with the reason.
fn log_card(
    heading: &str,
    entries: &[en::Entry],
    loggers: &HashMap<i64, String>,
    clock: &crate::time::Clock,
    empty: &str,
) -> String {
    let mut s = format!(r#"<div class="card">{heading}<table>"#);
    for e in entries.iter().rev() {
        let flag = if e.attention_by != 0 {
            let (u, a) = (
                e.attention_by & en::BY_USER != 0,
                e.attention_by & BY_AGENT != 0,
            );
            format!(
                r#" <span title="{}">{}</span>"#,
                esc(&attention_label(u, a)),
                attention_emoji(u, a)
            )
        } else {
            String::new()
        };
        let who = loggers
            .get(&e.entry_id)
            .map(|n| format!(r#"<div class="sub">{}</div>"#, esc(n)))
            .unwrap_or_default();
        let edited = if e.version > 1 {
            format!(r#"<div class="sub">✎ v{}</div>"#, e.version)
        } else {
            String::new()
        };
        s += &format!(
            "<tr><td class=\"time\"><a href=\"/entry/{}\">{}</a>{flag}{who}{edited}</td><td>{}{}{}</td></tr>",
            e.entry_id,
            esc(&clock.fmt_time(e.at)),
            esc(&e.text),
            sub_line(&entry_summary(e)),
            e.attention_why
                .as_deref()
                .filter(|_| e.attention_by != 0)
                .map(|w| format!(r#"<div class="sub warn">{}</div>"#, esc(w)))
                .unwrap_or_default()
        );
    }
    if entries.is_empty() {
        s += &format!(r#"<tr><td class="mut">{}</td></tr>"#, esc(empty));
    }
    s += "</table>";
    if entries.iter().any(|e| e.attention_by & BY_AGENT != 0) {
        s += AGENT_HINT;
    }
    s + "</div>"
}

/// The smaller second line under an entry's text (nothing when empty).
fn sub_line(s: &str) -> String {
    if s.is_empty() {
        String::new()
    } else {
        format!(r#"<div class="sub">{}</div>"#, esc(s))
    }
}

fn attention_emoji(user: bool, agent: bool) -> &'static str {
    match (user, agent) {
        (true, true) => "🙋🤖",
        (true, false) => "🙋",
        (false, true) => "🤖",
        _ => "",
    }
}

fn attention_label(user: bool, agent: bool) -> String {
    match (user, agent) {
        (true, true) => "needs you and Claude".into(),
        (true, false) => "needs you".into(),
        (false, true) => "waiting for Claude".into(),
        _ => String::new(),
    }
}

/// The last weighing of `entries`, with how it compares (see `weight_line`).
fn weight_of(entries: &[en::Entry], baby: &en::Baby) -> Option<(f64, Option<String>)> {
    weight_line(
        entries.iter().rfind(|e| e.num("weight_g").is_some())?,
        baby,
        false,
    )
}

/// A weighing: grams, and its percentile and change since birth (as of the
/// weighing); with `regained`, that she is back at birth weight.
fn weight_line(e: &en::Entry, baby: &en::Baby, regained: bool) -> Option<(f64, Option<String>)> {
    let w = e.num("weight_g")?;
    let mut sub = vec![];
    if let Some((p, _)) = baby.weight_percentile(w, e.at) {
        sub.push(crate::growth::label(p));
    }
    match baby.change_percentile(w, e.at) {
        Some((c, _, label)) => sub.push(format!(
            "{c:+.1}% vs birth ({label} for {})",
            baby.delivery.map(|d| d.describe()).unwrap_or("")
        )),
        None => {
            if let Some(b) = baby.birth_weight_g.filter(|b| *b > 0.0) {
                sub.push(format!("{:+.1}% vs birth", 100.0 * (w - b) / b));
            }
        }
    }
    if regained {
        sub.push("✅ birth weight regained".into());
    }
    Some((w, (!sub.is_empty()).then(|| sub.join(" · "))))
}

pub async fn status(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let user = match require(&app, &headers, "/") {
        Ok(u) => u,
        Err(r) => return r,
    };
    let t = now();
    let clock = &app.clock;
    let today_start = clock.day_start(t);
    // A past day in view (`?day=`): its log below the timeline, the timeline on it.
    let day = q
        .get("day")
        .and_then(|d| clock.date_start(d).ok())
        .filter(|d| *d < today_start);
    let z = zoom(&headers);
    let res = app.db.run(|c| {
        let s = crate::status::status(c, clock, &app.baby(), t)?;
        let tr = track(c, clock, &app.baby(), t, z)?;
        // The days around the opening view (the script loads the rest).
        let span = match z {
            TL_SUMMARY => 7 * 86400,
            TL_WEEK => 49 * 86400,
            _ => 0,
        };
        let (a, b) = match day {
            Some(d) => (d - 86400 - span, d + 2 * 86400 + span),
            None => (t - TL_PAST - span, tr.to),
        };
        let entries = en::list(c, a - en::ESTIMATE_BACK, t + 1, false)?;
        let days = tl_render(clock, &tr, &entries, &s, t, a, b);
        // At the week zoom: the week (of the day in view) instead.
        let log = if z == TL_WEEK {
            weeklog(&app, c, &tr, day.unwrap_or(today_start), t)?
        } else {
            daylog(&app, c, day.unwrap_or(today_start), t, Some(&s))?
        };
        Ok::<_, String>((s, tr, days, log))
    });
    let (s, tr, days, log) = match res {
        Ok(x) => x,
        Err(e) => return html::error_page(StatusCode::INTERNAL_SERVER_ERROR, &e),
    };

    let baby = app.baby();
    let mut body = format!(
        r#"<div class="card top"><h1>{}</h1><span class="mut">{}{}</span></div>"#,
        esc(&app.cfg.baby.name),
        baby.birth
            .map(|b| format!("{} old · ", fmt_dur(t - b)))
            .unwrap_or_default(),
        esc(&clock.fmt(t))
    );

    // Needs attention, first: today's and older.
    if !s.attention.is_empty() {
        body += r#"<div class="card"><h2 class="warn">Needs attention</h2><table>"#;
        for e in &s.attention {
            let (u, a) = (
                e.attention_by & en::BY_USER != 0,
                e.attention_by & BY_AGENT != 0,
            );
            body += &format!(
                "<tr><td class=\"time\"><a href=\"/entry/{}\">{}</a> <span title=\"{}\">{}</span></td><td>{}{}</td></tr>",
                e.entry_id,
                esc(&clock.zoned(e.at).strftime("%m-%d %H:%M").to_string()),
                esc(&attention_label(u, a)),
                attention_emoji(u, a),
                esc(&e.text),
                e.attention_why
                    .as_deref()
                    .map(|w| format!(r#"<div class="sub warn">{}</div>"#, esc(w)))
                    .unwrap_or_default()
            );
        }
        body += "</table>";
        if s.attention.iter().any(|e| e.attention_by & BY_AGENT != 0) {
            body += AGENT_HINT;
        }
        body += "</div>";
    }

    body += &timeline(clock, &tr, &days, t, day.map(|d| d + 12 * 3600));

    let feed_what = s
        .last_feed
        .as_ref()
        .map(|e| feed_summary(&e.fields))
        .unwrap_or_default();
    // With a preparation time, the tile shows when to start (diaper first).
    let (feed_next, prep_line) = match s.feed_due() {
        Some(at) if s.prep_s > 0 => (
            s.feed_start(),
            format!(
                r#"<div class="side">🧷 diaper first; feed ~{}</div>"#,
                esc(&clock.fmt_time(at))
            ),
        ),
        at => (at, String::new()),
    };
    // Earlier than she'd ask, for the day's total: say why, and her rhythm.
    let plan_line = match (
        s.feed_by(),
        s.guidance.as_ref().map(|g| &g.plan),
        s.next_feed,
    ) {
        (Some(_), Some(p), Some(f)) => format!(
            r#"<div class="side">🎯 {} feed{} of ~{:.0} ml still to go before {} <span class="mut">(~{:.0} ml today; she'd ask ~{})</span></div>"#,
            p.feeds_needed,
            if p.feeds_needed == 1 { "" } else { "s" },
            p.amount,
            esc(&clock.fmt_time(p.night_start)),
            p.target - p.night_expected,
            esc(&clock.fmt_time(f.at))
        ),
        _ => String::new(),
    };
    let extra = format!(
        "{prep_line}{plan_line}{}{}",
        s.guidance
            .as_ref()
            .map(|g| amount_line(clock, g))
            .unwrap_or_default(),
        s.sleep.as_ref().map(sleep_line).unwrap_or_default()
    );
    // An NVK warning makes the tile orange, even when not overdue.
    let warn = s.guidance.as_ref().is_some_and(|g| !g.warnings.is_empty());
    let feed = next_tile_extra(
        clock,
        "🍼 Feed",
        s.last_feed.as_ref().map(|e| (e.at, feed_what.as_str())),
        feed_next,
        &extra,
        warn,
        t,
    );
    let mut tiles = vec![feed, diaper_tile(&s), bath_tile(clock, &s.bath, t)];
    tiles.extend(s.vitamins.as_ref().and_then(|v| vitamins_tile(clock, v, t)));
    // What's next is about now: hidden while a past day is in view. Its
    // heading is today's in the days' layout (prev · day · next), so the
    // links stay in place when stepping through days onto today.
    let yesterday = clock.day_start(today_start - 3600);
    let prev = format!("← {}", clock.zoned(yesterday).strftime("%a %-d"));
    let head = format!(
        r#"<div class="head">{}<h2>Today</h2><span class="next-none" aria-hidden="true">{prev}</span></div>"#,
        day_link(clock, yesterday, today_start, &prev)
    );
    // At the week zoom the week is shown instead (keyed by its first day).
    let week = tr.z == TL_WEEK;
    let shown = if week {
        week_of(clock, &tr, day.unwrap_or(today_start)).1
    } else {
        day.unwrap_or(today_start)
    };
    body += &format!(
        r#"<div class="now-only"{}>{}</div>"#,
        if day.is_some() || week { " hidden" } else { "" },
        whats_next(&head, tiles)
    );
    body += &format!(
        r#"<div id="daylog" data-day="{}">{log}</div>"#,
        clock.day(shown)
    );
    html::render(Page {
        title: "Status · baby-mcp",
        body,
        nav: Some(&user.display_name),
        live: Some((60, app.version.load(std::sync::atomic::Ordering::Relaxed))),
        viewer: false,
        footer_extra: String::new(),
    })
}

/// The start of the day `n` days after the day of `t`.
pub(crate) fn add_days(clock: &crate::time::Clock, t: i64, n: i64) -> i64 {
    en::day_plus(clock, t, jiff::Span::new().days(n))
}

/// A link to the day starting at `d`: today's is the status page itself;
/// `data-day` lets the script scroll the timeline there instead.
fn day_link(clock: &crate::time::Clock, d: i64, today: i64, text: &str) -> String {
    let date = clock.day(d);
    let href = if d >= today {
        "/".to_string()
    } else {
        format!("/?day={date}")
    };
    format!(r#"<a href="{href}" data-day="{date}">{text}</a>"#)
}

/// Each day of `from..end` up to today (start, totals, complete), and the
/// sums over the complete days, for averages. `entries` from at least
/// FEED_LOOKBACK before `from`.
fn day_totals(
    clock: &crate::time::Clock,
    entries: &[en::Entry],
    from: i64,
    end: i64,
    now: i64,
) -> (Vec<(i64, en::Totals, bool)>, en::Totals, u32) {
    let today = clock.day_start(now);
    let (mut days, mut sum, mut complete) = (vec![], en::Totals::default(), 0);
    let mut d = from;
    while d < end && d <= today {
        let e = clock.next_day_start(d);
        let t = en::totals_from(entries.iter().filter(|x| x.at < e.min(now + 1)), d);
        let whole = e <= today;
        if whole {
            complete += 1;
            sum.feeds += t.feeds;
            sum.total_ml += t.total_ml;
            sum.wet += t.wet;
            sum.dirty += t.dirty;
            sum.breast_min += t.breast_min;
        }
        days.push((d, t, whole));
        d = e;
    }
    (days, sum, complete)
}

/// The week (of life: from the track's first day, in sevens) a day is in:
/// its number (from 1) and its first day.
fn week_of(clock: &crate::time::Clock, tr: &Track, day: i64) -> (i64, i64) {
    let idx = ((clock.day_start(day) - tr.from) as f64 / 86400.0).round() as i64;
    let w = idx.max(0) / 7;
    (w + 1, add_days(clock, tr.from, 7 * w))
}

/// The week below the timeline at the week zoom: the averages per day over
/// its complete days, the weight change, and a row per day (a day's link
/// zooms in on it: `data-zoom`).
fn weeklog(
    app: &App,
    c: &rusqlite::Connection,
    tr: &Track,
    day: i64,
    now: i64,
) -> Result<String, String> {
    let clock = &app.clock;
    let today = clock.day_start(now);
    let (n, start) = week_of(clock, tr, day);
    let end = add_days(clock, start, 7);
    let link = |d: i64, text: &str| day_link(clock, d, today, text);
    let prev_text = format!("← week {}", n - 1);
    let prev = if n > 1 {
        link(add_days(clock, start, -7), &prev_text)
    } else {
        format!(r#"<span class="next-none" aria-hidden="true">{prev_text}</span>"#)
    };
    let next_text = format!("week {} →", n + 1);
    let next = if end <= today {
        link(end, &next_text)
    } else {
        format!(r#"<span class="next-none" aria-hidden="true">{next_text}</span>"#)
    };
    let last_day = add_days(clock, start, 6);
    let span = format!(
        "{} – {}",
        clock.zoned(start).strftime("%a %-d %b"),
        clock.zoned(last_day).strftime("%a %-d %b")
    );
    let life = app
        .baby()
        .birth
        .map(|b| {
            let d0 = crate::feeding::day_of_life(clock, b, start);
            format!(" · day {}–{} of life", d0, d0 + 6)
        })
        .unwrap_or_default();
    let title = if start <= today && today < end {
        format!("Week {n} (this week)")
    } else {
        format!("Week {n}")
    };
    let head = format!(
        r#"<div class="head">{prev}<h2>{title}</h2>{next}</div><p class="mut">{span}{life}</p>"#
    );

    // Per day: totals; the averages over the complete days.
    let entries = en::list(c, start - en::FEED_LOOKBACK, end.min(now + 1), false)?;
    let (days, sum, k) = day_totals(clock, &entries, start, end, now);
    let (feeds, ml, wet, dirty, breast) =
        (sum.feeds, sum.total_ml, sum.wet, sum.dirty, sum.breast_min);
    let mut rows = String::new();
    for (d, t, complete) in &days {
        let (d, complete) = (*d, *complete);
        let label = clock.zoned(d).strftime("%a %-d").to_string();
        rows += &format!(
            r#"<tr><td class="time"><a href="{}" data-day="{}" data-zoom="{TL_SUMMARY}">{label}</a>{}</td><td>🍼 {}</td><td>{:.0} ml</td><td>💧 {}</td><td>💩 {}</td></tr>"#,
            if d >= today {
                "/".to_string()
            } else {
                format!("/?day={}", clock.day(d))
            },
            clock.day(d),
            if complete {
                ""
            } else {
                r#" <span class="mut">so far</span>"#
            },
            t.feeds,
            t.total_ml,
            t.wet,
            t.dirty
        );
    }
    let avg = |v: f64| {
        if k == 0 {
            "—".to_string()
        } else {
            format!("{:.1}", v / k as f64)
                .trim_end_matches(".0")
                .to_string()
        }
    };
    let per = if k == 0 {
        "no complete day yet".to_string()
    } else {
        format!(
            "per day, over {k} complete day{}",
            if k == 1 { "" } else { "s" }
        )
    };
    let mut out = format!(r#"<div class="card">{head}<div class="grid">"#);
    out += &stat(
        "Feeds",
        &avg(feeds as f64),
        &if k == 0 {
            String::new()
        } else {
            format!("🤱 {:.0}′ at the breast a day", breast as f64 / k as f64)
        },
    );
    out += &stat(
        "🍼 Bottle",
        &if k == 0 {
            "—".into()
        } else {
            format!("{:.0} ml", ml / k as f64)
        },
        &per,
    );
    out += &stat(
        "Diapers",
        &format!("💧 {} · 💩 {}", avg(wet as f64), avg(dirty as f64)),
        "wet · dirty a day",
    );
    // Weight: the last weighing in the week, against the last one before it.
    if let Some(w) = entries
        .iter()
        .rev()
        .filter(|e| e.at >= start)
        .find_map(|e| e.num("weight_g"))
    {
        let before = en::last_where(c, &format!("weight_g IS NOT NULL AND at < {start}"))?
            .and_then(|e| e.num("weight_g"));
        let sub = before
            .map(|b| format!("{:+.0} g since the week before", w - b))
            .unwrap_or_default();
        out += &stat("⚖️ Weight", &format!("{w:.0} g"), &sub);
    }
    out += "</div></div>";
    out += &format!(r#"<div class="card"><h2>Days</h2><table class="week">{rows}</table></div>"#);
    Ok(out)
}

/// The day below the timeline: today's totals (with `s`, the status) and log
/// so far (entries needing attention are in their own card at the start, not
/// repeated), or a past day's, with links to the days around it.
fn daylog(
    app: &App,
    c: &rusqlite::Connection,
    start: i64,
    now: i64,
    s: Option<&Status>,
) -> Result<String, String> {
    let clock = &app.clock;
    let today = clock.day_start(now);
    let end = clock.next_day_start(start);
    // One read: the day, and just before it (whether its first feeds are top-ups).
    let all = en::list(c, start - en::FEED_LOOKBACK, end.min(now + 1), false)?;
    let totals = en::totals_from(&all, start);
    let entries: Vec<en::Entry> = all.into_iter().filter(|e| e.at >= start).collect();
    let loggers = en::loggers(c, &entries)?;
    let link = |d: i64, text: &str| day_link(clock, d, today, text);
    if start >= today {
        // The last weighing, whichever day it was.
        // "Birth weight regained" only on the day it happened, not every day after.
        let weight = s.and_then(|s| {
            weight_line(
                s.last_weight.as_ref()?,
                &app.baby(),
                s.regained.flatten().is_some_and(|t| t >= today),
            )
        });
        let mut out = totals_card("<h2>Today so far</h2>", &totals, weight);
        let rest: Vec<en::Entry> = entries
            .iter()
            .filter(|e| e.attention_by == 0)
            .cloned()
            .collect();
        out += &log_card(
            "<h2>Today's log</h2>",
            &rest,
            &loggers,
            clock,
            if entries.is_empty() {
                "Nothing logged yet today."
            } else {
                "Only entries that need attention so far."
            },
        );
        return Ok(out);
    }
    let prev = clock.day_start(start - 3600);
    let short = |d: i64| clock.zoned(d).strftime("%a %-d").to_string();
    let next = if end >= today {
        link(today, "Today →")
    } else {
        link(end, &format!("{} →", short(end)))
    };
    let title = clock.zoned(start).strftime("%a %-d %B").to_string();
    let age = app
        .baby()
        .birth
        .map(|b| {
            format!(
                r#"<p class="mut">day {} of life</p>"#,
                crate::feeding::day_of_life(clock, b, start)
            )
        })
        .unwrap_or_default();
    let head = format!(
        r#"<div class="head">{}<h2>{}</h2>{next}</div>{age}"#,
        link(prev, &format!("← {}", short(prev))),
        esc(&title)
    );
    let mut out = totals_card(&head, &totals, weight_of(&entries, &app.baby()));
    out += &log_card(
        "<h2>Log</h2>",
        &entries,
        &loggers,
        clock,
        "Nothing logged this day.",
    );
    Ok(out)
}

/// The day log of one day (`?date=…`), for the script to swap in; with
/// `z` the week zoom, the week it is in.
pub async fn log_part(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if let Err(r) = require(&app, &headers, "/") {
        return r;
    }
    let t = now();
    let clock = &app.clock;
    let Some(start) = q
        .get("date")
        .and_then(|d| clock.date_start(d).ok())
        .map(|d| d.min(clock.day_start(t)))
    else {
        return (StatusCode::BAD_REQUEST, "bad date").into_response();
    };
    let z = q
        .get("z")
        .and_then(|z| z.parse().ok())
        .filter(|z| *z < TL_ZOOM.len())
        .unwrap_or(TL_Z);
    let res = app.db.run(|c| {
        if z == TL_WEEK {
            let tr = track(c, clock, &app.baby(), t, z)?;
            return weeklog(&app, c, &tr, start, t);
        }
        let s = if start >= clock.day_start(t) {
            Some(crate::status::status(c, clock, &app.baby(), t)?)
        } else {
            None
        };
        daylog(&app, c, start, t, s.as_ref())
    });
    match res {
        Ok(h) => (
            [
                (axum::http::header::CONTENT_TYPE, "text/html; charset=utf-8"),
                (axum::http::header::CACHE_CONTROL, "no-store"),
            ],
            h,
        )
            .into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e).into_response(),
    }
}

/// A day: the status page with that day in view (yesterday by default).
pub async fn day(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if let Err(r) = require(&app, &headers, "/day") {
        return r;
    }
    let clock = &app.clock;
    let today = clock.day_start(now());
    let date = q
        .get("date")
        .cloned()
        .unwrap_or_else(|| clock.day(today - 3600));
    match clock.date_start(&date) {
        Ok(s) if s < today => Redirect::to(&format!("/?day={date}")).into_response(),
        Ok(_) => Redirect::to("/").into_response(),
        Err(e) => html::error_page(StatusCode::BAD_REQUEST, &e),
    }
}

// ------------------------------------------------------------- charts

/// Today's value so far plus the last 24 hours' total scaled to the part of
/// the day still to come (`rest`, 0–1).
pub(crate) fn expected_by_midnight(so_far: f64, last_24h: f64, rest: f64) -> f64 {
    so_far + last_24h * rest.clamp(0.0, 1.0)
}

pub async fn charts(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Query(q): Query<std::collections::HashMap<String, String>>,
) -> Response {
    let mut user = match require(&app, &headers, "/charts") {
        Ok(u) => u,
        Err(r) => return r,
    };
    // A parent can look at the page as a viewer sees it (?as=viewer).
    let preview = !user.viewer && q.get("as").map(String::as_str) == Some("viewer");
    user.viewer |= preview;
    // The charts are drawn by app.js from /api/charts (which gives a viewer
    // complete days only).
    let body = format!(
        r#"<div id="charts" data-as="{}"><div class="card"><p class="mut">Loading…</p></div></div>"#,
        if user.viewer { "viewer" } else { "user" }
    );
    // Parents: look at the page as a viewer (say a grandparent) sees it.
    let mut view_as = String::new();
    if !user.viewer || preview {
        view_as = format!(
            r#"<div class="viewas"><label for="viewas">View as</label><select id="viewas"><option value="user"{}>user</option><option value="viewer"{}>viewer</option></select></div>"#,
            if preview { "" } else { " selected" },
            if preview { " selected" } else { "" }
        );
    }
    html::render(Page {
        title: "Charts · baby-mcp",
        body,
        nav: Some(&user.display_name),
        live: Some((60, app.version.load(std::sync::atomic::Ordering::Relaxed))),
        viewer: user.viewer,
        footer_extra: view_as,
    })
}

// ------------------------------------------------------------- capture

pub async fn add_page(State(app): State<Arc<App>>, headers: HeaderMap) -> Response {
    let user = match require(&app, &headers, "/add") {
        Ok(u) => u,
        Err(r) => return r,
    };
    let body = r#"<div class="card"><h1>Add</h1>
<form method="post" action="/add">
<p><textarea id="text" name="text" rows="4" required placeholder="What happened? e.g. 60 ml pumped milk and a wet diaper. Mention a time if it wasn't just now."></textarea></p>
<div class="row"><button class="primary">Save</button></div>
</form>
<p class="mut">Saved as you write it. Claude fills in the details later, including the time if you mention one; otherwise it is logged as now.</p></div>"#.to_string();
    html::render(Page {
        title: "Add · baby-mcp",
        body,
        nav: Some(&user.display_name),
        live: None,
        viewer: false,
        footer_extra: String::new(),
    })
}

#[derive(Deserialize)]
pub struct AddForm {
    #[serde(default)]
    text: String,
}

pub async fn add(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Form(f): Form<AddForm>,
) -> Response {
    if !same_origin(&app, &headers) {
        return html::error_page(StatusCode::FORBIDDEN, "Cross-site request refused.");
    }
    let user = match require(&app, &headers, "/add") {
        Ok(u) => u,
        Err(r) => return r,
    };
    let text = f.text.trim().to_string();
    if text.is_empty() {
        return Redirect::to("/add").into_response();
    }
    let t = now();
    // Always free text: an agent extracts the fields (and the time, if mentioned).
    let n = NewEntry {
        at: t - t % 60,
        duration_s: None,
        text,
        fields: Map::new(),
        attention_by: BY_AGENT,
        attention_why: Some("fields not extracted yet".to_string()),
    };
    match app.db.run(|c| en::insert(c, user.id, &n, t)) {
        Ok(_) => Redirect::to("/").into_response(),
        Err(e) => html::error_page(StatusCode::BAD_REQUEST, &e),
    }
}

// ------------------------------------------------------------- home-screen app

/// The web app manifest (public: browsers fetch it without the session cookie).
pub async fn manifest(State(app): State<Arc<App>>) -> Response {
    let body = serde_json::json!({
        "name": app.cfg.baby.name,
        "short_name": app.cfg.baby.name,
        "start_url": "/",
        "scope": "/",
        "display": "standalone",
        "background_color": "#f6f5f2",
        "theme_color": "#2f6f5e",
        "icons": [
            {"src": "/icon-192.png", "sizes": "192x192", "type": "image/png", "purpose": "any"},
            {"src": "/icon-512.png", "sizes": "512x512", "type": "image/png", "purpose": "any"},
            {"src": "/icon-maskable-512.png", "sizes": "512x512", "type": "image/png", "purpose": "maskable"},
        ],
    });
    (
        [
            (
                axum::http::header::CONTENT_TYPE,
                "application/manifest+json",
            ),
            (axum::http::header::CACHE_CONTROL, "max-age=3600"),
        ],
        body.to_string(),
    )
        .into_response()
}

fn png(bytes: &'static [u8]) -> Response {
    (
        [
            (axum::http::header::CONTENT_TYPE, "image/png"),
            (axum::http::header::CACHE_CONTROL, "max-age=86400"),
        ],
        bytes,
    )
        .into_response()
}

/// The tab icon: the app icon as SVG (crisp at any size) and a 32 px PNG.
pub async fn icon_svg() -> Response {
    (
        [
            (axum::http::header::CONTENT_TYPE, "image/svg+xml"),
            (axum::http::header::CACHE_CONTROL, "max-age=86400"),
        ],
        include_bytes!("../static/icon.svg").as_slice(),
    )
        .into_response()
}

pub async fn icon_32() -> Response {
    png(include_bytes!("../static/icon-32.png"))
}

pub async fn icon_180() -> Response {
    png(include_bytes!("../static/icon-180.png"))
}

pub async fn icon_192() -> Response {
    png(include_bytes!("../static/icon-192.png"))
}

pub async fn elephant() -> Response {
    png(include_bytes!("../static/elephant-64.png"))
}

/// For Android's circular crop: the elephant within the inner 80%.
pub async fn icon_maskable() -> Response {
    png(include_bytes!("../static/icon-maskable-512.png"))
}

pub async fn icon_512() -> Response {
    png(include_bytes!("../static/icon-512.png"))
}

// ------------------------------------------------------------- one entry and its history

/// A field value for people: units, yes/no, words for choices.
fn field_value(name: &str, v: &Value) -> String {
    let unit = crate::registry::get(name).map(|f| f.unit).unwrap_or("");
    match v {
        Value::Bool(b) => (if *b { "yes" } else { "no" }).into(),
        Value::Null => "none".into(),
        Value::Number(n) => {
            let x = n.as_f64().unwrap_or(0.0);
            let num = if x.fract() == 0.0 {
                format!("{x:.0}")
            } else {
                format!("{x}")
            };
            if unit.is_empty() {
                num
            } else {
                format!("{num} {unit}")
            }
        }
        Value::String(s) => s.replace('_', " "),
        other => other.to_string(),
    }
}

/// One field as a short chip with its emoji: "🍼 55 ml formula", "💧 wet".
/// An explicit no (false, or null: deliberately nothing) is flagged, for a
/// muted chip: "💩 no dirty diaper".
fn field_chip(name: &str, v: &Value) -> (String, bool) {
    let (emoji, label) = match name {
        "sleep_facing" => ("😴", "facing"),
        "bottle_breastmilk_ml" => ("🍼", "breast milk"),
        "bottle_formula_ml" => ("🍼", "formula"),
        "breast_left_min" => ("🤱", "left"),
        "breast_right_min" => ("🤱", "right"),
        "latch" => ("🤱", "latch"),
        "wet" => ("💧", "wet diaper"),
        "dirty" => ("💩", "dirty diaper"),
        "stool_color" => (
            v.as_str()
                .map(stool_emoji)
                .filter(|e| !e.is_empty())
                .unwrap_or("💩"),
            "stool",
        ),
        "vomit" => ("🤢", "spit-up"),
        "temp_c" => ("🌡️", ""),
        "weight_g" => ("⚖️", ""),
        "bath" => (
            if v.as_str() == Some("sponge") {
                "🧽"
            } else {
                "🛁"
            },
            "bath",
        ),
        "vitamin_k" => ("💊", "vitamin K"),
        "vitamin_d" => ("💊", "vitamin D"),
        _ => ("", name),
    };
    let label = if label.is_empty() { name } else { label };
    let text = match (name, v) {
        (_, Value::Bool(false)) | (_, Value::Null) => {
            return (format!("{emoji} no {label}").trim().to_string(), true);
        }
        (_, Value::Bool(true)) => format!("{emoji} {label}"),
        ("temp_c" | "weight_g", _) => format!("{emoji} {}", field_value(name, v)),
        ("breast_left_min" | "breast_right_min", _) => {
            format!("{emoji} {label} {}", field_value(name, v))
        }
        ("sleep_facing", Value::String(s)) => format!("{emoji} facing {s} {}", side_arrow(s)),
        ("bath", Value::String(s)) if s == "sponge" => format!("{emoji} sponge wash"),
        ("bath", Value::String(_)) => format!("{emoji} bath {}", field_value(name, v)),
        ("latch", _) => format!("{emoji} latch {}", field_value(name, v)),
        ("stool_color", _) => format!("{emoji} {} stool", field_value(name, v)),
        (_, Value::Number(_)) => format!("{emoji} {} {label}", field_value(name, v)),
        _ => format!("{emoji} {label}: {}", field_value(name, v)),
    };
    (text.trim().to_string(), false)
}

/// What changed from one version to the next, as short lines.
fn changes(clock: &crate::time::Clock, old: &en::Entry, new: &en::Entry) -> Vec<Line> {
    let mut out = vec![];
    if old.at != new.at {
        out.push(Line::Change("time", clock.fmt(old.at), clock.fmt(new.at)));
    }
    if old.duration_s != new.duration_s {
        let d = |x: Option<i64>| x.map(crate::time::fmt_dur).unwrap_or("none".into());
        out.push(Line::Change(
            "duration",
            d(old.duration_s),
            d(new.duration_s),
        ));
    }
    let order = |k: &str| {
        crate::registry::FIELDS
            .iter()
            .position(|f| f.name == k)
            .unwrap_or(usize::MAX)
    };
    let mut keys: Vec<&String> = old.fields.keys().chain(new.fields.keys()).collect();
    keys.sort_by_key(|k| (order(k), k.to_string()));
    keys.dedup();
    let chip = |k: &str, v: &Value, class: &str| {
        format!(
            r#"<span class="chip {class}" title="{}">{}</span>"#,
            esc(&format!("{k}: {}", field_value(k, v))),
            esc(&field_chip(k, v).0)
        )
    };
    let mut chips = vec![];
    for k in keys {
        match (old.fields.get(k), new.fields.get(k)) {
            (None, Some(v)) => chips.push(chip(k, v, "add")),
            (Some(v), None) => chips.push(chip(k, v, "del")),
            (Some(a), Some(b)) if a != b => chips.push(format!(
                r#"<span class="chg">{} → {}</span>"#,
                chip(k, a, "del"),
                chip(k, b, "add")
            )),
            _ => {}
        }
    }
    if !chips.is_empty() {
        out.push(Line::Chips(chips.concat()));
    }
    if (old.attention_by, &old.attention_why) != (new.attention_by, &new.attention_why) {
        match (new.attention_by, &new.attention_why) {
            (0, _) => out.push(Line::AttentionCleared(old.attention_why.clone())),
            (by, why) => {
                let (u, a) = (by & en::BY_USER != 0, by & BY_AGENT != 0);
                out.push(Line::Attention(format!(
                    "{} {}{}",
                    attention_emoji(u, a),
                    attention_label(u, a),
                    why.as_ref().map(|w| format!(": {w}")).unwrap_or_default()
                )));
            }
        }
    }
    if old.deleted != new.deleted {
        out.push(if new.deleted {
            Line::Deleted
        } else {
            Line::Restored
        });
    }
    out
}

/// Words and the whitespace between them, as separate tokens.
fn tokens(s: &str) -> Vec<&str> {
    let mut out = vec![];
    let mut start = 0;
    let mut space = None;
    for (i, c) in s.char_indices() {
        let sp = c.is_whitespace();
        if space.is_some_and(|w| w != sp) {
            out.push(&s[start..i]);
            start = i;
        }
        space = Some(sp);
    }
    if start < s.len() {
        out.push(&s[start..]);
    }
    out
}

/// The new text with the words removed from the old one struck through and
/// the added ones marked, by the longest common subsequence of words. A
/// long text (unlikely here) falls back to old and new as a whole.
fn word_diff(old: &str, new: &str) -> String {
    let (a, b) = (tokens(old), tokens(new));
    if a.len() * b.len() > 250_000 {
        return format!("<del>{}</del> <ins>{}</ins>", esc(old), esc(new));
    }
    // lcs[i][j]: of a[i..] and b[j..].
    let mut lcs = vec![vec![0u32; b.len() + 1]; a.len() + 1];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            lcs[i][j] = if a[i] == b[j] {
                lcs[i + 1][j + 1] + 1
            } else {
                lcs[i + 1][j].max(lcs[i][j + 1])
            };
        }
    }
    // Ops: 0 same, 1 removed, 2 added; runs merged, with whitespace between
    // two changes of the same kind folded into them.
    let mut ops: Vec<(u8, String)> = vec![];
    let mut push = |op: u8, t: &str| match ops.last_mut() {
        Some((o, s)) if *o == op => s.push_str(t),
        _ => ops.push((op, t.to_string())),
    };
    let (mut i, mut j) = (0, 0);
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && a[i] == b[j] {
            push(0, a[i]);
            i += 1;
            j += 1;
        } else if i < a.len() && (j == b.len() || lcs[i + 1][j] >= lcs[i][j + 1]) {
            push(1, a[i]);
            i += 1;
        } else {
            push(2, b[j]);
            j += 1;
        }
    }
    let mut out = String::new();
    for (op, t) in &ops {
        match op {
            1 => out += &format!("<del>{}</del>", esc(t)),
            2 => out += &format!("<ins>{}</ins>", esc(t)),
            _ => out += &esc(t),
        }
    }
    out
}

/// A line of an entry's history.
enum Line {
    Created,
    Restored,
    Deleted,
    /// What (time, duration), old → new.
    Change(&'static str, String, String),
    /// The field chips (HTML).
    Chips(String),
    /// Needing attention: who, and why.
    Attention(String),
    /// No longer, with the reason it had.
    AttentionCleared(Option<String>),
}

impl Line {
    /// Coloured: added green, removed red, a change as the old value struck
    /// through and the new one green.
    fn html(&self) -> String {
        match self {
            Line::Created => r#"<div><span class="add">created</span></div>"#.into(),
            Line::Restored => r#"<div><span class="add">restored</span></div>"#.into(),
            Line::Deleted => r#"<div><span class="del">deleted</span></div>"#.into(),
            Line::Change(what, old, new) => format!(
                r#"<div>{what}: <s class="del">{}</s> → <span class="add">{}</span></div>"#,
                esc(old),
                esc(new)
            ),
            Line::Chips(h) => format!(r#"<div class="chips">{h}</div>"#),
            Line::Attention(t) => format!(r#"<div class="att">{}</div>"#, esc(t)),
            Line::AttentionCleared(was) => format!(
                r#"<div class="note">{}</div>"#,
                esc(&format!(
                    "attention cleared{}",
                    was.as_ref()
                        .map(|w| format!(" (was: {w})"))
                        .unwrap_or_default()
                ))
            ),
        }
    }
}

pub async fn entry_page(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    axum::extract::Path(id): axum::extract::Path<i64>,
) -> Response {
    let user = match require(&app, &headers, &format!("/entry/{id}")) {
        Ok(u) => u,
        Err(r) => return r,
    };
    let clock = &app.clock;
    let (versions, names) = match app.db.run(|c| Ok((en::history(c, id), en::user_names(c)?))) {
        Ok((Ok(v), n)) => (v, n),
        Ok((Err(_), _)) => return html::error_page(StatusCode::NOT_FOUND, "No such entry."),
        Err(e) => return html::error_page(StatusCode::INTERNAL_SERVER_ERROR, &e),
    };
    let cur = versions.last().unwrap();
    let day = clock.day(cur.at);
    let who = |u: i64| {
        names
            .get(&u)
            .cloned()
            .unwrap_or_else(|| format!("user {u}"))
    };
    let mut body = format!(
        r#"<div class="card"><h1>{} {}</h1><p class="mut"><a href="/?day={day}">📅 {day}</a> · entry {id}{}</p><p>{}</p>"#,
        if cur.deleted { "🗑️" } else { "📝" },
        esc(&clock.fmt(cur.at)),
        if cur.deleted { " · deleted" } else { "" },
        esc(&cur.text),
    );
    if cur.attention_by != 0 {
        let (u, a) = (
            cur.attention_by & en::BY_USER != 0,
            cur.attention_by & BY_AGENT != 0,
        );
        body += &format!(
            r#"<p class="warn">{} {}{}</p>"#,
            attention_emoji(u, a),
            esc(&attention_label(u, a)),
            cur.attention_why
                .as_ref()
                .map(|w| format!(": {}", esc(w)))
                .unwrap_or_default()
        );
    }
    if !cur.fields.is_empty() {
        let order = |k: &str| {
            crate::registry::FIELDS
                .iter()
                .position(|f| f.name == k)
                .unwrap_or(usize::MAX)
        };
        let mut keys: Vec<&String> = cur.fields.keys().collect();
        keys.sort_by_key(|k| order(k));
        body += r#"<div class="chips">"#;
        for k in keys {
            let (text, no) = field_chip(k, &cur.fields[k]);
            body += &format!(
                r#"<span class="chip{}" title="{}">{}</span>"#,
                if no { " no" } else { "" },
                esc(&format!("{k}: {}", field_value(k, &cur.fields[k]))),
                esc(&text)
            );
        }
        body += "</div>";
    }
    body += "</div>";
    body += &format!(
        r#"<div class="card"><h2>History · {} version{}</h2><table>"#,
        versions.len(),
        if versions.len() == 1 { "" } else { "s" }
    );
    for (i, v) in versions.iter().enumerate().rev() {
        let lines = match i {
            0 => {
                // Created: as the change from an empty entry.
                let empty = en::Entry {
                    fields: Default::default(),
                    attention_by: 0,
                    attention_why: None,
                    deleted: false,
                    ..v.clone()
                };
                let mut l = vec![Line::Created];
                l.extend(changes(clock, &empty, v));
                l
            }
            _ => changes(clock, &versions[i - 1], v),
        };
        let mut items: String = lines.iter().map(Line::html).collect();
        if i > 0 && versions[i - 1].text != v.text {
            items += &format!(
                r#"<div class="tdiff">{}</div>"#,
                word_diff(&versions[i - 1].text, &v.text)
            );
        }
        body += &format!(
            r#"<tr><td class="time">v{}<div class="sub">{}</div></td><td class="hist">{}{}</td></tr>"#,
            v.version,
            esc(&clock.fmt(v.changed_at)),
            if items.is_empty() {
                r#"<div class="mut">no visible change</div>"#.to_string()
            } else {
                items
            },
            sub_line(&format!("by {}", who(v.changed_by)))
        );
    }
    body += "</table></div>";
    html::render(Page {
        title: &format!("Entry {id} · baby-mcp"),
        body,
        viewer: false,
        footer_extra: String::new(),
        nav: Some(&user.display_name),
        live: None,
    })
}

pub async fn not_found() -> Response {
    html::error_page(StatusCode::NOT_FOUND, "Not found.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shorthand() {
        let e = crate::status::entry(
            0,
            serde_json::json!({"bottle_breastmilk_ml": 30, "bottle_formula_ml": 30, "breast_left_min": 5,
            "latch": "with_aid", "wet": true, "dirty": true, "stool_color": "yellow", "temp_c": 36.8}),
        );
        assert_eq!(
            entry_summary(&e),
            "🍼 30 ml milk + 30 ml formula · 🤱 L5′ · 💧 · 💩🟡 · 🌡️ 36.8"
        );
        let bath = |v: &str| en::Entry {
            fields: serde_json::from_str(&format!(r#"{{"bath": "{v}"}}"#)).unwrap(),
            ..e.clone()
        };
        assert_eq!(entry_summary(&bath("with_soap")), "🛁🧼");
        assert_eq!(entry_summary(&bath("without_soap")), "🛁");
        assert_eq!(entry_summary(&bath("sponge")), "🧽");
    }

    #[test]
    fn projection() {
        assert_eq!(expected_by_midnight(3.0, 8.0, 0.5), 7.0);
        assert_eq!(
            expected_by_midnight(3.0, 8.0, 1.5),
            11.0,
            "clamped to a whole day"
        );
    }

    #[test]
    fn bath() {
        use crate::status::entry;
        use serde_json::json;
        let clock = crate::time::Clock::new("Europe/Amsterdam").unwrap();
        let at = |s: &str| clock.parse(s, 0).unwrap();
        let now = at("2025-11-07 10:00");
        let due = |day: &str, last: Option<(&str, &str)>| {
            let d = clock.date_start(day).unwrap();
            Bath {
                last: last.map(|(t, k)| entry(at(t), json!({"bath": k}))),
                last_any: None,
                due_day: d,
                due_at: d + 18 * 3600,
                day_end: d + 86400,
            }
        };
        // Last bath with soap on 6 Nov 13:45 → due Mon 10 Nov, next without soap.
        let t = bath_tile(
            &clock,
            &due("2025-11-10", Some(("2025-11-06 13:45", "with_soap"))),
            now,
        );
        assert_eq!(t.at, Some(at("2025-11-10 18:00")));
        assert!(
            t.html.contains(">Mon 10 Nov<")
                && t.html.contains("in 3d8h")
                && t.html
                    .contains(r#"<div class="side">🛁 without soap</div>"#)
                && !t.html.contains("next:"),
            "{}",
            t.html
        );
        assert!(
            t.html.contains("last 20h15m ago · 🧼 with soap") && !t.html.contains("overdue"),
            "{}",
            t.html
        );
        let t = bath_tile(
            &clock,
            &due("2025-11-05", Some(("2025-11-03 10:00", "without_soap"))),
            now,
        );
        assert!(
            t.html.contains(r#"class="next overdue""#)
                && t.html.contains(">now<")
                && t.html.contains(">🧼 with soap<")
                && t.html.contains("⏰ 1d10h overdue"),
            "{}",
            t.html
        );
        // Due today, before or after the evening reminder: "today", not overdue.
        let t = bath_tile(
            &clock,
            &due("2025-11-07", Some(("2025-11-04 10:00", "with_soap"))),
            now,
        );
        assert!(
            t.html.contains(">today<")
                && !t.html.contains("in 8h")
                && !t.html.contains("overdue")
                && t.html.contains(">🛁 without soap<"),
            "{}",
            t.html
        );
        // Nothing logged: no estimate, sorted last.
        let t = bath_tile(&clock, &due("2025-11-07", None), now);
        assert!(
            t.at.is_none()
                && t.html.contains("nothing logged yet")
                && !t.html.contains(r#"class="side""#)
        );
    }

    #[test]
    fn vitamins() {
        use crate::status::vitamins;
        let clock = crate::time::Clock::new("Europe/Amsterdam").unwrap();
        let at = |s: &str| clock.parse(s, 0).unwrap();
        // Active (and given today or not) for K and D.
        let v = |k: (bool, bool), d: (bool, bool)| {
            vitamins(&clock, "2025-11-07", at("2025-11-07 18:00"), k, d)
        };
        let t = vitamins_tile(
            &clock,
            &v((true, false), (true, false)),
            at("2025-11-07 10:00"),
        )
        .unwrap();
        assert!(
            t.html.contains(">today<")
                && t.html.contains("vitamin K + vitamin D still to give")
                && !t.html.contains("overdue"),
            "{}",
            t.html
        );
        assert!(
            t.html.contains("K until 22 Jan 2026 · D until 30 Oct 2029"),
            "{}",
            t.html
        );
        let t = vitamins_tile(
            &clock,
            &v((true, false), (true, true)),
            at("2025-11-07 18:30"),
        )
        .unwrap();
        assert!(
            t.html.contains(r#"class="next overdue""#)
                && t.html.contains("⏰ vitamin K still to give"),
            "{}",
            t.html
        );
        let t = vitamins_tile(
            &clock,
            &v((true, true), (true, true)),
            at("2025-11-07 19:00"),
        )
        .unwrap();
        assert!(
            t.html.contains(">tomorrow<")
                && t.html.contains("✓ K + D given today")
                && t.at == Some(at("2025-11-08 18:00"))
        );
        let t = vitamins_tile(
            &clock,
            &v((false, false), (false, false)),
            at("2025-11-03 10:00"),
        )
        .unwrap();
        assert!(t.html.contains(">Fri 7 Nov<") && t.html.contains("starts"));
        assert!(
            vitamins_tile(
                &clock,
                &v((false, false), (false, false)),
                at("2031-01-01 10:00")
            )
            .is_none()
        );
        // Vitamin K not needed (enough formula yesterday): only D, and why.
        let mut vk = v((true, false), (true, false));
        (vk.k.not_needed, vk.formula_yesterday) = (true, 520.0);
        let t = vitamins_tile(&clock, &vk, at("2025-11-07 10:00")).unwrap();
        assert!(
            t.html.contains("vitamin D still to give")
                && t.html
                    .contains("K not needed today (520 ml formula yesterday)"),
            "{}",
            t.html
        );
        vk.d.given_today = true;
        let t = vitamins_tile(&clock, &vk, at("2025-11-07 19:00")).unwrap();
        assert!(
            t.html.contains("✓ D given today") && !t.html.contains("K + D"),
            "{}",
            t.html
        );
    }

    #[test]
    fn one_diaper_tile() {
        use crate::status::{WetWarning, entry};
        use serde_json::json;
        let clock = crate::time::Clock::new("Europe/Amsterdam").unwrap();
        let at = |s: &str| clock.parse(s, 0).unwrap();
        let now = at("2025-11-07 13:54");
        let s = Status {
            now,
            last_wet: Some(entry(at("2025-11-07 09:00"), json!({"wet": true}))),
            last_dirty: Some(entry(
                at("2025-11-07 03:08"),
                json!({"dirty": true, "stool_color": "yellow"}),
            )),
            ..Default::default()
        };
        let t = diaper_tile(&s);
        assert!(t.at.is_none(), "not predicted");
        assert!(
            t.html.contains(">4h54m ago<")
                && t.html.contains(">💧 · 💩🟡 10h46m ago<")
                && t.html.contains(r#"class="next""#),
            "{}",
            t.html
        );
        // Both in the last diaper: just what it was.
        let one = entry(
            at("2025-11-07 12:54"),
            json!({"wet": true, "dirty": true, "stool_color": "yellow"}),
        );
        let both = Status {
            now,
            last_wet: Some(one.clone()),
            last_dirty: Some(one),
            ..Default::default()
        };
        assert!(
            diaper_tile(&both).html.contains(">1h00m ago<")
                && diaper_tile(&both).html.contains(">💧 · 💩🟡<"),
            "{}",
            diaper_tile(&both).html
        );
        // The warning makes the tile orange.
        let mut s2 = s.clone();
        s2.wet_warning = Some(WetWarning {
            wet: 4,
            minimum: 6,
            text: "Only 4 wet diapers in the last 24 h (usually at least 6 from day 6)".into(),
        });
        let t = diaper_tile(&s2);
        assert!(
            t.html.contains("⚠️ Only 4 wet") && t.html.contains(r#"class="next overdue""#),
            "{}",
            t.html
        );
        assert!(
            diaper_tile(&Status::default())
                .html
                .contains("nothing logged yet")
        );
    }

    #[test]
    fn field_chips() {
        use serde_json::json;
        assert_eq!(
            field_chip("bottle_formula_ml", &json!(55)),
            ("🍼 55 ml formula".into(), false)
        );
        assert_eq!(
            field_chip("dirty", &json!(false)),
            ("💩 no dirty diaper".into(), true)
        );
        assert_eq!(
            field_chip("bottle_formula_ml", &Value::Null),
            ("🍼 no formula".into(), true)
        );
        assert_eq!(
            field_chip("wet", &json!(true)),
            ("💧 wet diaper".into(), false)
        );
        assert_eq!(
            field_chip("breast_left_min", &json!(12)),
            ("🤱 left 12 min".into(), false)
        );
        assert_eq!(
            field_chip("weight_g", &json!(3900)),
            ("⚖️ 3900 g".into(), false)
        );
        assert_eq!(
            field_chip("bath", &json!("with_soap")),
            ("🛁 bath with soap".into(), false)
        );
        for f in crate::registry::FIELDS {
            assert!(!field_chip(f.name, &json!(1)).0.is_empty(), "{}", f.name);
        }
    }

    #[test]
    fn word_diffs() {
        assert_eq!(
            word_diff(
                "drank 60 ml formula",
                "drank 80 ml formula and a wet diaper"
            ),
            "drank <del>60</del><ins>80</ins> ml formula<ins> and a wet diaper</ins>"
        );
        assert_eq!(word_diff("same", "same"), "same");
        assert_eq!(word_diff("", "new <text>"), "<ins>new &lt;text&gt;</ins>");
        assert_eq!(word_diff("a b c", "a c"), "a <del>b </del>c");
    }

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

    #[test]
    fn whats_next_order() {
        let clock = crate::time::Clock::new("Europe/Amsterdam").unwrap();
        let at = |s: &str| clock.parse(s, 0).unwrap();
        let now = at("2025-11-07 15:00");
        let html = whats_next(
            "",
            vec![
                next_tile_extra(
                    &clock,
                    "🍼 Feed",
                    Some((at("2025-11-07 13:00"), "")),
                    Some(at("2025-11-07 16:00")),
                    "",
                    false,
                    now,
                ),
                next_tile_extra(&clock, "💩 Dirty diaper", None, None, "", false, now),
                next_tile_extra(
                    &clock,
                    "💧 Wet diaper",
                    Some((at("2025-11-07 11:00"), "")),
                    Some(at("2025-11-07 14:30")),
                    "",
                    false,
                    now,
                ),
            ],
        );
        let (w, f, d) = (
            html.find("Wet").unwrap(),
            html.find("Feed").unwrap(),
            html.find("Dirty").unwrap(),
        );
        assert!(w < f && f < d, "overdue first, no estimate last");
        assert!(
            html.contains("⏰ 30m overdue")
                && html.contains("next overdue")
                && html.contains("nothing logged yet")
        );
    }
}
