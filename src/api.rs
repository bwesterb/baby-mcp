//! JSON for the pages' scripts. `/api/charts`: the charts' data for a
//! window, per day, week or month (`crate::periods`, as the `stats` tool).

use crate::app::App;
use crate::auth::session_user;
use crate::entries::{self as en, Baby, Entry};
use crate::periods::{self, Bucket};
use crate::time::{Clock, now};
use axum::Json;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;

/// The longest window (about five years).
const MAX_DAYS: i64 = 5 * 366;
/// The percentile lines (WHO or TNO) drawn on the weight chart.
const GROWTH_LINES: [f64; 5] = [3.0, 15.0, 50.0, 85.0, 97.0];

/// `GET /api/charts?from=YYYY-MM-DD|birth&to=YYYY-MM-DD[&bucket=day|week|month]`:
/// both days included, by default the last 14 days; the bucket by default
/// from the window's length (at most about 60 bars). A viewer (or a parent
/// with `as=viewer`) gets complete days only, up to yesterday.
pub async fn charts(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let Some(user) = session_user(&app, &headers) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"error": "not logged in"})),
        )
            .into_response();
    };
    let viewer = user.viewer || q.get("as").map(String::as_str) == Some("viewer");
    let clock = &app.clock;
    let real_now = now();
    let t = if viewer {
        clock.day_start(real_now) - 1
    } else {
        real_now
    };
    let bad = |e: String| (StatusCode::BAD_REQUEST, Json(json!({"error": e}))).into_response();
    let to = match q.get("to") {
        Some(d) => match clock.date_start(d) {
            Ok(s) => clock.next_day_start(s).min(t + 1),
            Err(e) => return bad(e),
        },
        None => t + 1,
    };
    let baby = app.baby();
    let from = match q.get("from").map(String::as_str) {
        // Since birth (the last 14 days when it isn't known).
        Some("birth") => match baby.birth {
            Some(b) => clock.day_start(b).min(to - 1),
            None => en::add_days(clock, to - 1, -13),
        },
        Some(d) => match clock.date_start(d) {
            Ok(s) => s,
            Err(e) => return bad(e),
        },
        None => en::add_days(clock, to - 1, -13),
    };
    // Nothing before the day she was born.
    let from = match baby.birth {
        Some(b) => from.max(clock.day_start(b)),
        None => from,
    };
    if from >= to {
        return bad("from must be before to".into());
    }
    let days = (to - from + 3600) / 86400;
    if days > MAX_DAYS {
        return bad(format!("at most {MAX_DAYS} days"));
    }
    let bucket = match q.get("bucket") {
        Some(b) => match Bucket::parse(b) {
            Ok(b) => b,
            Err(e) => return bad(e),
        },
        None => Bucket::for_days(days),
    };
    let birth = baby.birth.unwrap_or(from);
    let res = app.db.run(|c| {
        // Up to now, not just the window's end: the weighings after it
        // carry the weight line and the last days' growth to its edge.
        en::list(c, birth.min(from - en::NIGHT_LOOKBACK), t + 1, false)
            .map(|all| chart_data(clock, &baby, &all, t, from, to, bucket, viewer))
    });
    match res {
        Ok(v) => {
            let mut r = Json(v).into_response();
            r.headers_mut().insert(
                axum::http::header::CACHE_CONTROL,
                axum::http::HeaderValue::from_static("no-store"),
            );
            r
        }
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": e}))).into_response(),
    }
}

/// The charts' data for `[from, to)` (day starts; `to` at most `t + 1`) as
/// of `t`, from `all`: the entries since birth (and the night before
/// `from`) up to `t`, oldest first.
#[allow(clippy::too_many_arguments)]
pub fn chart_data(
    clock: &Clock,
    baby: &Baby,
    all: &[Entry],
    t: i64,
    from: i64,
    to: i64,
    bucket: Bucket,
    viewer: bool,
) -> Value {
    // The day still running: for a viewer `t` is the end of yesterday.
    let today = clock.day(if viewer { t + 1 } else { t });
    let birth = baby.birth;
    let since_birth = &all[all.partition_point(|e| birth.is_some_and(|b| e.at < b))..];
    let window = &all[..all.partition_point(|e| e.at < to)];
    let days = en::stats_of(clock, baby, window, from, to);
    // The daily target of each day, from the weight and day of life then.
    let targets: Vec<Option<(f64, f64)>> = match (birth, baby.birth_weight_g) {
        (Some(b), Some(bw)) => {
            let weighings = crate::feeding::weighings(b, bw, since_birth);
            days.iter()
                .map(|d| {
                    crate::feeding::target_band(
                        clock,
                        b,
                        bw,
                        &weighings,
                        clock.date_start(&d.date).ok()?,
                        baby.aim_feeds_per_day,
                    )
                })
                .collect()
        }
        _ => vec![],
    };
    let mut out = json!({
        "now": t,
        // The days are in this zone, whatever the phone's.
        "tz": clock.tz.iana_name(),
        "today": today,
        "viewer": viewer,
        "from": clock.day(from),
        "to": clock.day(to - 1),
        "bucket": bucket.name(),
        "periods": periods::aggregate(&days, &targets, bucket, &today),
        "weights": weights_json(baby, since_birth),
        "temps": all.iter().filter(|e| e.at >= from && e.at < to).filter_map(|e| Some(json!([e.at, e.num("temp_c")?]))).collect::<Vec<_>>(),
    });
    // Today's expected totals by midnight (days only, not for a viewer):
    // so far today + the last 24 hours' scaled to the rest of the day.
    if bucket == Bucket::Day
        && !viewer
        && to > t
        && let Some(d) = days.last().filter(|d| d.date == today)
    {
        let last24 = en::totals_from(
            all.iter().filter(|e| e.at >= t - 86400 - en::FEED_LOOKBACK),
            t - 86400,
        );
        let rest = (clock.next_day_start(t) - t) as f64 / 86400.0;
        let p = |m: fn(&en::Totals) -> f64| {
            crate::web::expected_by_midnight(m(&d.totals), m(&last24), rest).round()
        };
        out["projection"] = json!({
            "total_ml": p(|t| t.total_ml),
            "breast_min": p(|t| t.breast_min as f64),
            "diapers": p(|t| t.diapers as f64),
            "feeds": p(|t| t.feeds as f64),
        });
    }
    if let (Some(b), Some(bw)) = (birth, baby.birth_weight_g) {
        out["birth"] = json!(b);
        out["birth_weight_g"] = json!(bw);
        // Intake and growth per kg, per complete day in the window; the
        // baseline fitted over the last FIT_DAYS days at least, so a short
        // window doesn't change it.
        let n = days.len().max(FIT_DAYS);
        let all_days = crate::feeding::per_kg_days(clock, b, bw, since_birth, to.min(t), n);
        let fit = match crate::feeding::fit(&all_days[all_days.len().saturating_sub(FIT_DAYS)..]) {
            Ok(f) => {
                json!({"baseline": f.baseline.round(), "cost": (f.cost * 10.0).round() / 10.0, "days": f.days})
            }
            Err(e) => json!({"error": e}),
        };
        out["per_kg"] = json!({
            "fit": fit,
            "fit_from_day": crate::feeding::FIT_FROM_DAY,
            "days": all_days
                .into_iter()
                .filter(|d| clock.date_start(&d.date).is_ok_and(|s| s >= from))
                .map(|d| json!({"date": d.date, "day_of_life": d.day_of_life, "intake": d.intake.map(|v| v.round()), "growth": d.growth.map(|v| (v * 10.0).round() / 10.0), "breast": d.breast}))
                .collect::<Vec<_>>(),
        });
    }
    if let Some(b) = birth {
        let age = (to.min(t + 1) - b) as f64 / 86400.0;
        out["age_days"] = json!((age * 100.0).round() / 100.0);
        // The WHO's and TNO's lines from birth to just past the window (two weeks at
        // least), per day; per week over half a year.
        let end = (crate::growth::age_days(b, to.min(t + 1)) + 2).max(14);
        let step = if end > 183 { 7 } else { 1 };
        for (key, table) in [("who", &baby.growth), ("tno", &baby.growth_tno)] {
            let (Some(sex), Some(table)) = (baby.sex, table) else {
                continue;
            };
            let ages: Vec<i64> = (0..=end).step_by(step).collect();
            out[key] = json!({
                "percentiles": GROWTH_LINES,
                "ages": ages,
                "grams": GROWTH_LINES.iter().map(|p| ages.iter().map(|d| table.grams_at_percentile(sex, *d, *p).map(|g| g.round())).collect::<Vec<_>>()).collect::<Vec<_>>(),
            });
        }
        // The change since birth against the reference: when the window
        // starts in its first month.
        if let (Some(d), Some(table)) = (baby.delivery, &baby.change) {
            let span = table.max_day(d);
            if (from - b) as f64 / 86400.0 <= span {
                let ages: Vec<f64> = (0..=(span * 4.0) as i64).map(|i| i as f64 / 4.0).collect();
                let rows: Vec<Vec<f64>> = ages.iter().filter_map(|x| table.at(d, *x)).collect();
                out["change"] = json!({
                    "delivery": d.describe(),
                    "span": span,
                    "percentiles": table.percentiles,
                    "ages": ages,
                    "percent": (0..table.percentiles.len()).map(|k| rows.iter().map(|r| (r[k] * 10.0).round() / 10.0).collect::<Vec<_>>()).collect::<Vec<_>>(),
                });
            }
        }
    }
    out
}

/// Days the per-kg baseline is fitted over.
const FIT_DAYS: usize = 28;

/// The weighings since birth: when, grams, the WHO and TNO percentiles, and the
/// change since birth with its percentile (first month).
fn weights_json(baby: &Baby, since_birth: &[Entry]) -> Vec<Value> {
    since_birth
        .iter()
        .filter_map(|e| {
            let g = e.num("weight_g")?;
            let mut w = json!({"at": e.at, "g": g});
            for (key, table) in [("who", &baby.growth), ("tno", &baby.growth_tno)] {
                let p = table.as_ref().and_then(|t| baby.percentile_in(t, g, e.at));
                if let Some((p, _)) = p {
                    w[key] = json!(crate::growth::label(p));
                }
            }
            if let Some(pct) = baby.pct_since_birth(g) {
                w["change"] = json!((pct * 10.0).round() / 10.0);
            }
            if let Some((_, _, label)) = baby.change_percentile(g, e.at) {
                w["change_p"] = json!(label);
            }
            Some(w)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn chart_data_by_window() {
        let clock = Clock::new("Europe/Amsterdam").unwrap();
        let at = |s: &str| clock.parse(s, 0).unwrap();
        let e = |t: &str, f: Value| crate::status::entry(at(t), f);
        let mut all = vec![];
        // 60 days from birth on 1 Oct: 8 feeds of 90 ml a day, a weighing a week.
        let birth = at("2025-10-01 12:00");
        for d in 0..60 {
            for k in 0..8 {
                all.push(e(
                    &clock.fmt(birth + d * 86400 + k * 3 * 3600 + 3600),
                    json!({"bottle_formula_ml": 90}),
                ));
            }
            if d % 7 == 3 {
                all.push(e(
                    &clock.fmt(birth + d * 86400 + 1800),
                    json!({"weight_g": 3500 + d * 30}),
                ));
            }
        }
        all.sort_by_key(|e| e.at);
        let t = at("2025-11-29 20:00");
        all.retain(|e| e.at <= t);
        let baby = Baby {
            name: "B".into(),
            birth: Some(birth),
            birth_weight_g: Some(3500.0),
            sex: Some(crate::growth::Sex::Female),
            growth: crate::growth::Table::for_tests(),
            growth_tno: crate::growth::Table::tno_for_tests(),
            delivery: Some(crate::growth::Delivery::Cesarean),
            change: crate::growth::WeightChange::for_tests(),
            aim_feeds_per_day: None,
        };
        // The last 14 days, per day, with today's projection.
        let (to, from) = (t + 1, at("2025-11-16 00:00"));
        let v = chart_data(&clock, &baby, &all, t, from, to, Bucket::Day, false);
        assert_eq!(
            (v["from"].as_str(), v["to"].as_str(), v["bucket"].as_str()),
            (Some("2025-11-16"), Some("2025-11-29"), Some("day"))
        );
        assert_eq!(v["tz"], "Europe/Amsterdam");
        let p = v["periods"].as_array().unwrap();
        assert_eq!(p.len(), 14);
        assert_eq!(
            (p[0]["feeds"].as_i64(), p[0]["total_ml"].as_f64()),
            (Some(8), Some(720.0))
        );
        assert!(p[0]["target_ml"].is_array() && p[13]["partial"] == true);
        assert!(
            v["projection"]["total_ml"].as_f64().unwrap() >= p[13]["total_ml"].as_f64().unwrap()
        );
        assert_eq!(
            v["weights"].as_array().unwrap().len(),
            9,
            "all weighings since birth"
        );
        assert!(
            v["per_kg"]["days"].as_array().unwrap().len() >= 13,
            "{}",
            v["per_kg"]
        );
        assert!(v["per_kg"]["fit"].is_object());
        // The WHO and weight-change tables aren't in the repository.
        let w = &v["weights"][8];
        assert!(w["g"].is_number() && w["change"].is_number(), "{w}");
        assert_eq!(w["who"].is_string(), baby.growth.is_some(), "{w}");
        assert_eq!(w["tno"].is_string(), baby.growth_tno.is_some(), "{w}");
        if baby.growth_tno.is_some() {
            assert!(
                v["weights"][0]["tno"].is_null(),
                "day 3: before TNO's table"
            );
            let g = &v["tno"]["grams"][2];
            assert!(g[6].is_null() && g[7] == 3663.0, "girls from day 7: {g}");
        }
        assert!(v["change"].is_null(), "day 59: past the first month");
        if baby.growth.is_some() {
            assert!(v["who"]["grams"][2].as_array().unwrap().len() >= 60);
        }
        // An early window: the weighings after it still come along, and
        // its last days' growth (between weighings around its end).
        let (f2, t2) = (at("2025-10-10 00:00"), at("2025-10-17 00:00"));
        let v = chart_data(&clock, &baby, &all, t, f2, t2, Bucket::Day, false);
        assert_eq!(v["weights"].as_array().unwrap().len(), 9);
        assert_eq!(v["periods"].as_array().unwrap().len(), 7);
        let pk = v["per_kg"]["days"].as_array().unwrap();
        assert!(
            pk.last()
                .is_some_and(|d| d["date"] == "2025-10-16" && d["growth"].is_number()),
            "{pk:?}"
        );
        // A viewer: no projection.
        let v = chart_data(
            &clock,
            &baby,
            &all,
            clock.day_start(t) - 1,
            from,
            clock.day_start(t),
            Bucket::Day,
            true,
        );
        let p = v["periods"].as_array().unwrap();
        assert!(
            v["projection"].is_null() && p.len() == 13 && p[12]["partial"].is_null(),
            "{v}"
        );
        // Since birth, per week: averages per day, no projection.
        let from = clock.day_start(birth);
        let v = chart_data(&clock, &baby, &all, t, from, t + 1, Bucket::Week, false);
        let w = v["periods"].as_array().unwrap();
        assert_eq!(w[0]["date"], "2025-09-29", "the week of Monday 29 Sep");
        assert!(
            w.iter()
                .skip(1)
                .all(|p| p["feeds"] == 8.0 && p["total_ml"] == 720.0),
            "{w:?}"
        );
        assert!(v["projection"].is_null());
    }
}
