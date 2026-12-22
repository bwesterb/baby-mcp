//! The "what's next" tiles on the status page.

use super::*;
use crate::status::{Bath, SleepFacing, Vitamins};
use crate::time::fmt_dur;

/// The feed tile's title: it comes first, and larger.
const FEED: &str = "🍼 Feed";

/// A vitamin's last day is shown this long before.
const UNTIL_SHOWN: i64 = 14 * 86400;

/// One "what's next" tile: the expected time (or that it is overdue), and
/// small, when it last happened.
pub(super) struct Next {
    title: &'static str,
    at: Option<i64>,
    html: String,
}

/// What a tile shows, top to bottom.
#[derive(Default)]
struct Tile<'a> {
    title: &'static str,
    /// When it's next, for the order of the tiles.
    at: Option<i64>,
    when: &'a str,
    /// Under `when` (left out when empty); red with `late`.
    sub: &'a str,
    late: bool,
    /// More lines, already HTML.
    extra: &'a str,
    last: &'a str,
    /// The whole tile red.
    warn: bool,
}

impl Tile<'_> {
    fn next(self) -> Next {
        let sub = if self.sub.is_empty() {
            String::new()
        } else {
            format!(
                r#"<div class="{}">{}</div>"#,
                if self.late { "warn" } else { "mut" },
                esc(self.sub)
            )
        };
        let last = if self.last.is_empty() {
            String::new()
        } else {
            format!(r#"<div class="last">{}</div>"#, esc(self.last))
        };
        let html = format!(
            r#"<div class="next{}{}"><div class="t">{}</div><div class="v">{}</div>{sub}{}{last}</div>"#,
            if self.title == FEED { " feed" } else { "" },
            if self.warn { " overdue" } else { "" },
            esc(self.title),
            esc(self.when),
            self.extra,
        );
        Next {
            title: self.title,
            at: self.at,
            html,
        }
    }
}

/// All tiles, for the status `s`.
pub(super) fn all(clock: &Clock, s: &Status) -> Vec<Next> {
    let mut tiles = vec![
        feed_tile(clock, s),
        diaper_tile(s),
        bath_tile(clock, &s.bath, s.now),
    ];
    tiles.extend(
        s.vitamins
            .as_ref()
            .and_then(|v| vitamins_tile(clock, v, s.now)),
    );
    tiles
}

/// A tile with the time of the next one (`next`), when the last one was
/// (with a detail), and an extra line (already HTML) under the estimate;
/// red when overdue or with `warn`.
fn next_tile_extra(
    clock: &Clock,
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
    Tile {
        title,
        at: next,
        when: &when,
        sub: &sub,
        late: overdue,
        extra,
        last: &last_line,
        warn: overdue || warn,
    }
    .next()
}

/// "🍼 about 80 ml" (the suggested amount for the next feed) for the feed tile.
fn amount_line(clock: &Clock, g: &crate::feeding::Guidance) -> String {
    let hm = |t: i64| clock.fmt_time(t);
    let mut s = format!(
        r#"<div class="side amt">🍼 about {:.0} ml</div>"#,
        g.amount_ml
    );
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

/// The feed tile: when to start the next feed, how much, and which sides.
fn feed_tile(clock: &Clock, s: &Status) -> Next {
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
    // An NVK warning makes the tile red, even when not overdue.
    let warn = s.guidance.as_ref().is_some_and(|g| !g.warnings.is_empty());
    next_tile_extra(
        clock,
        FEED,
        s.last_feed.as_ref().map(|e| (e.at, feed_what.as_str())),
        feed_next,
        &extra,
        warn,
        s.now,
    )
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
    Tile {
        title: "🧷 Diaper",
        at: None,
        when: &when,
        sub: &sub,
        extra: &warning,
        last: "checked at feeds",
        warn: !warning.is_empty(),
        ..Default::default()
    }
    .next()
}

/// The vitamins tile: what is still to give today (red from 18:00), or
/// "tomorrow" when all were given; "starts …" before day 8. None when no
/// vitamin applies any more.
fn vitamins_tile(clock: &Clock, v: &Vitamins, now: i64) -> Option<Next> {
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
        .filter(|x| (now..now + UNTIL_SHOWN).contains(&x.until))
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
    let last: Vec<String> = skipped.into_iter().chain(until).collect();
    Some(
        Tile {
            title: "💊 Vitamins",
            at: Some(at),
            when: &when,
            sub: &sub,
            late: overdue,
            last: &last.join(" · "),
            warn: overdue,
            ..Default::default()
        }
        .next(),
    )
}

/// The bath tile: when the next bath is due (as a day, not a clock time) and
/// whether to use soap (the other kind than last time).
fn bath_tile(clock: &Clock, b: &Bath, now: i64) -> Next {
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
    let last = match &b.last {
        Some(e) => format!(
            "last {} ago · {}",
            fmt_dur(now - e.at),
            kind(e.str("bath").unwrap_or(""))
        ),
        None => "two a week, alternating with and without soap".into(),
    };
    Tile {
        title: "🛁 Bath",
        at: (!b.never()).then_some(b.due_at),
        when: &when,
        sub: &sub,
        late: overdue,
        extra: &next,
        last: &last,
        warn: overdue,
    }
    .next()
}

/// What's next: the feed first, then soonest (or most overdue) first; kinds
/// without an estimate last; under `head`.
pub(super) fn whats_next(head: &str, mut tiles: Vec<Next>) -> String {
    tiles.sort_by(|a, b| match (&a.at, &b.at) {
        _ if (a.title == FEED) != (b.title == FEED) => (b.title == FEED).cmp(&(a.title == FEED)),
        (Some(x), Some(y)) => x.cmp(y),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        _ => a.title.cmp(b.title),
    });
    let inner: String = tiles.iter().map(|t| t.html.as_str()).collect();
    format!(r#"<div class="whats-next">{head}<div class="nexts">{inner}</div></div>"#)
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert!(!t.html.contains("until"), "{}", t.html);
        // The last day of a vitamin: only in its last two weeks.
        let t = vitamins_tile(
            &clock,
            &v((true, false), (true, false)),
            at("2026-01-10 10:00"),
        )
        .unwrap();
        assert!(
            t.html.contains("K until 22 Jan 2026") && !t.html.contains("D until"),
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
        // The warning makes the tile red.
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
    fn whats_next_order() {
        let clock = crate::time::Clock::new("Europe/Amsterdam").unwrap();
        let at = |s: &str| clock.parse(s, 0).unwrap();
        let now = at("2025-11-07 15:00");
        let html = whats_next(
            "",
            vec![
                next_tile_extra(
                    &clock,
                    FEED,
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
        assert!(
            f < w && w < d,
            "the feed first, then overdue, no estimate last"
        );
        assert!(
            html.contains("⏰ 30m overdue")
                && html.contains("next overdue")
                && html.contains("nothing logged yet")
        );
    }
}
