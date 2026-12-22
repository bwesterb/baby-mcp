//! Web UI for people: status, charts and a capture form that works without
//! an agent. Server-rendered; a passkey session is required.

pub mod entry;
pub mod statics;
mod tiles;
pub mod timeline;

use crate::app::App;
use crate::auth::{User, own_form, session_user, to_login};
use crate::entries::{self as en, BY_AGENT, NewEntry};
use crate::html::{self, Page, esc};
use crate::status::Status;
use crate::time::{Clock, fmt_age, now};
use axum::extract::{Form, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use serde::Deserialize;
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::sync::Arc;
use timeline::{TL_PAST, TL_SUMMARY, TL_WEEK, Track, timeline, tl_render, track, zoom};

/// The logged-in user; a viewer only on the charts (elsewhere: to the charts).
fn require(app: &App, headers: &HeaderMap, here: &str) -> Result<User, Response> {
    let user = session_user(app, headers).ok_or_else(|| to_login(here))?;
    if user.viewer && here != "/charts" {
        return Err(Redirect::to("/charts").into_response());
    }
    Ok(user)
}

fn internal(e: String) -> Response {
    html::error_page(StatusCode::INTERNAL_SERVER_ERROR, &e)
}

/// The start of the day asked for (`?date=`), for the page's pieces.
fn date_arg(clock: &Clock, q: &HashMap<String, String>) -> Result<i64, Response> {
    q.get("date")
        .and_then(|d| clock.date_start(d).ok())
        .ok_or_else(|| (StatusCode::BAD_REQUEST, "bad date").into_response())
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

/// Totals for a day (or part of one), plus that day's weight if any.
fn totals_card(heading: &str, t: &en::Totals, weight: Option<(f64, Option<String>)>) -> String {
    let mut s = format!(r#"<div class="card">{heading}<div class="grid">"#);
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
        if t.vomit > 0 {
            format!(" · 🤢 ×{}", t.vomit)
        } else {
            String::new()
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
    clock: &Clock,
    empty: &str,
) -> String {
    let mut s = format!(r#"<div class="card">{heading}<table>"#);
    for e in entries.iter().rev() {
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
            "<tr><td class=\"time\"><a href=\"/entry/{}\">{}</a>{}{who}{edited}</td><td>{}{}{}</td></tr>",
            e.entry_id,
            esc(&clock.fmt_time(e.at)),
            attention_flag(e),
            esc(&e.text),
            summary_line(e),
            attention_why(e)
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

/// An entry's shorthand as the smaller second line, each part kept together
/// (😴 with its arrow).
fn summary_line(e: &en::Entry) -> String {
    let s = entry_summary(e);
    if s.is_empty() {
        return s;
    }
    let parts: Vec<String> = s
        .split(" · ")
        .map(|p| format!(r#"<span class="chg">{}</span>"#, esc(p)))
        .collect();
    format!(r#"<div class="sub">{}</div>"#, parts.join(" · "))
}

/// Who needs to look at an entry (`Entry::attention_by`): emoji and words.
fn attention_who(by: i64) -> (&'static str, &'static str) {
    match (by & en::BY_USER != 0, by & BY_AGENT != 0) {
        (true, true) => ("🙋🤖", "needs you and Claude"),
        (true, false) => ("🙋", "needs you"),
        (false, true) => ("🤖", "waiting for Claude"),
        _ => ("", ""),
    }
}

/// The emoji for who needs to look at an entry, after its time.
fn attention_flag(e: &en::Entry) -> String {
    if e.attention_by == 0 {
        return String::new();
    }
    let (emoji, label) = attention_who(e.attention_by);
    format!(r#" <span title="{label}">{emoji}</span>"#)
}

/// Why, as a line under its text.
fn attention_why(e: &en::Entry) -> String {
    e.attention_why
        .as_deref()
        .map(|w| format!(r#"<div class="sub warn">{}</div>"#, esc(w)))
        .unwrap_or_default()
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
            if let Some(c) = baby.pct_since_birth(w) {
                sub.push(format!("{c:+.1}% vs birth"));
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
) -> Result<Response, Response> {
    let user = require(&app, &headers, "/")?;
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
    let (s, tr, days, log) = res.map_err(internal)?;

    let baby = app.baby();
    let mut body = format!(
        r#"<header class="top"><img src="/icon-192.png" width="48" height="48" alt=""><div><h1>{}</h1><span class="mut">{}{}</span></div></header>"#,
        esc(&app.cfg.baby.name),
        baby.birth
            .map(|b| format!("{} old · ", fmt_age(clock, b, t)))
            .unwrap_or_default(),
        esc(&clock.fmt_day_time(t, t))
    );

    // Needs attention, first: today's and older.
    if !s.attention.is_empty() {
        body += r#"<div class="card"><h2 class="warn">Needs attention</h2><table>"#;
        for e in &s.attention {
            body += &format!(
                "<tr><td class=\"time\"><a href=\"/entry/{}\">{}</a>{}</td><td>{}{}</td></tr>",
                e.entry_id,
                esc(&clock.fmt_recent(e.at, t)),
                attention_flag(e),
                esc(&e.text),
                attention_why(e)
            );
        }
        body += "</table>";
        if s.attention.iter().any(|e| e.attention_by & BY_AGENT != 0) {
            body += AGENT_HINT;
        }
        body += "</div>";
    }

    body += &timeline(clock, &tr, &days, t, day.map(|d| d + 12 * 3600));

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
        tiles::whats_next(&head, tiles::all(clock, &s))
    );
    body += &format!(
        r#"<div id="daylog" data-day="{}">{log}</div>"#,
        clock.day(shown)
    );
    Ok(html::render(Page {
        title: "Status · baby-mcp",
        body,
        nav: Some(&user.display_name),
        live: Some((60, app.version.load(std::sync::atomic::Ordering::Relaxed))),
        ..Default::default()
    }))
}

/// A link to the day starting at `d`: today's is the status page itself;
/// `data-day` lets the script scroll the timeline there instead.
fn day_link(clock: &Clock, d: i64, today: i64, text: &str) -> String {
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
    clock: &Clock,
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
fn week_of(clock: &Clock, tr: &Track, day: i64) -> (i64, i64) {
    let idx = ((clock.day_start(day) - tr.from) as f64 / 86400.0).round() as i64;
    let w = idx.max(0) / 7;
    (w + 1, en::add_days(clock, tr.from, 7 * w))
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
    let end = en::add_days(clock, start, 7);
    let link = |d: i64, text: &str| day_link(clock, d, today, text);
    let prev_text = format!("← week {}", n - 1);
    let prev = if n > 1 {
        link(en::add_days(clock, start, -7), &prev_text)
    } else {
        format!(r#"<span class="next-none" aria-hidden="true">{prev_text}</span>"#)
    };
    let next_text = format!("week {} →", n + 1);
    let next = if end <= today {
        link(end, &next_text)
    } else {
        format!(r#"<span class="next-none" aria-hidden="true">{next_text}</span>"#)
    };
    let last_day = en::add_days(clock, start, 6);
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
) -> Result<Response, Response> {
    require(&app, &headers, "/")?;
    let t = now();
    let clock = &app.clock;
    let start = date_arg(clock, &q)?.min(clock.day_start(t));
    let z = timeline::level(q.get("z").map(String::as_str));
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
    let log = res.map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e).into_response())?;
    Ok(html::fragment(log))
}

/// A day: the status page with that day in view (yesterday by default).
pub async fn day(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> Result<Response, Response> {
    require(&app, &headers, "/day")?;
    let clock = &app.clock;
    let today = clock.day_start(now());
    let date = q
        .get("date")
        .cloned()
        .unwrap_or_else(|| clock.day(today - 3600));
    let start = clock
        .date_start(&date)
        .map_err(|e| html::error_page(StatusCode::BAD_REQUEST, &e))?;
    let to = if start < today {
        format!("/?day={date}")
    } else {
        "/".into()
    };
    Ok(Redirect::to(&to).into_response())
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
    Query(q): Query<HashMap<String, String>>,
) -> Result<Response, Response> {
    let mut user = require(&app, &headers, "/charts")?;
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
    Ok(html::render(Page {
        title: "Charts · baby-mcp",
        body,
        nav: Some(&user.display_name),
        live: Some((60, app.version.load(std::sync::atomic::Ordering::Relaxed))),
        viewer: user.viewer,
        footer_extra: view_as,
    }))
}

// ------------------------------------------------------------- capture

pub async fn add_page(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
) -> Result<Response, Response> {
    let user = require(&app, &headers, "/add")?;
    let body = r#"<div class="card"><h1>Add</h1>
<form method="post" action="/add">
<p><textarea id="text" name="text" rows="4" required placeholder="What happened? e.g. 60 ml pumped milk and a wet diaper. Mention a time if it wasn't just now."></textarea></p>
<div class="row"><button class="primary">Save</button></div>
</form>
<p class="mut">Saved as you write it. Claude fills in the details later, including the time if you mention one; otherwise it is logged as now.</p></div>"#.to_string();
    Ok(html::render(Page {
        title: "Add · baby-mcp",
        body,
        nav: Some(&user.display_name),
        ..Default::default()
    }))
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
) -> Result<Response, Response> {
    own_form(&app, &headers)?;
    let user = require(&app, &headers, "/add")?;
    let text = f.text.trim().to_string();
    if text.is_empty() {
        return Ok(Redirect::to("/add").into_response());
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
    app.db
        .run(|c| en::insert(c, user.id, &n, t))
        .map_err(|e| html::error_page(StatusCode::BAD_REQUEST, &e))?;
    Ok(Redirect::to("/").into_response())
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
}
