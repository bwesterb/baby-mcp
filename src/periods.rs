//! Statistics per day, week or month: the one aggregation behind the
//! charts API (`/api/charts`) and the `stats` tool, so both give the same
//! numbers.
//!
//! A day is `DayStats` as it is. A week (Monday to Sunday) or a month gives
//! the average per day over its complete days (today is still running, so
//! it only counts when it is all there is), with how many days that was and
//! whether the period is partial (cut by the window, or not over yet).
//! Temperatures are the lowest and highest, the weight the period's last.

use crate::entries::DayStats;
use jiff::civil::Date;
use serde_json::{Map, Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bucket {
    Day,
    Week,
    Month,
}

impl Bucket {
    pub fn parse(s: &str) -> Result<Bucket, String> {
        match s {
            "day" => Ok(Bucket::Day),
            "week" => Ok(Bucket::Week),
            "month" => Ok(Bucket::Month),
            _ => Err(format!("bucket must be day, week or month, not {s:?}")),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Bucket::Day => "day",
            Bucket::Week => "week",
            Bucket::Month => "month",
        }
    }

    /// For a window of `days` days: at most about 60 bars.
    pub fn for_days(days: i64) -> Bucket {
        if days <= 62 {
            Bucket::Day
        } else if days <= 62 * 7 {
            Bucket::Week
        } else {
            Bucket::Month
        }
    }

    /// The first and last day of the period holding `d`.
    fn span(self, d: Date) -> (Date, Date) {
        match self {
            Bucket::Day => (d, d),
            Bucket::Week => {
                let first = d
                    .checked_sub(jiff::Span::new().days(d.weekday().to_monday_zero_offset()))
                    .unwrap_or(d);
                (
                    first,
                    first
                        .checked_add(jiff::Span::new().days(6))
                        .unwrap_or(first),
                )
            }
            Bucket::Month => (d.first_of_month(), d.last_of_month()),
        }
    }
}

/// The values of a day that are counts or amounts, averaged per day over a
/// week or month.
const AVERAGED: [&str; 14] = [
    "feeds",
    "breastmilk_ml",
    "formula_ml",
    "total_ml",
    "breast_min",
    "breast_left_min",
    "breast_right_min",
    "wet",
    "dirty",
    "diapers",
    "wet_only",
    "dirty_only",
    "wet_and_dirty",
    "vomit",
];

fn round1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

/// `days` (consecutive, oldest first) by `bucket`. `today` is the date of
/// the day still running (its totals aren't complete). `targets`, when not
/// empty, is the daily target band of each day, averaged like the rest into
/// `target_ml`.
pub fn aggregate(
    days: &[DayStats],
    targets: &[Option<(f64, f64)>],
    bucket: Bucket,
    today: &str,
) -> Vec<Value> {
    let target = |i: usize| targets.get(i).copied().flatten();
    if bucket == Bucket::Day {
        return days
            .iter()
            .enumerate()
            .map(|(i, d)| {
                let mut v = serde_json::to_value(d).unwrap_or_default();
                if let Some((lo, hi)) = target(i) {
                    v["target_ml"] = json!([lo.round(), hi.round()]);
                }
                if d.date == today {
                    v["partial"] = json!(true);
                }
                v
            })
            .collect();
    }
    // Consecutive days of one period together.
    let mut groups: Vec<(Date, Date, Vec<usize>)> = vec![];
    for (i, d) in days.iter().enumerate() {
        let Ok(date) = d.date.parse::<Date>() else {
            continue;
        };
        let (first, last) = bucket.span(date);
        match groups.last_mut() {
            Some(g) if g.0 == first => g.2.push(i),
            _ => groups.push((first, last, vec![i])),
        }
    }
    groups
        .into_iter()
        .map(|(first, last, idx)| {
            let complete: Vec<usize> = idx
                .iter()
                .copied()
                .filter(|&i| days[i].date.as_str() < today)
                .collect();
            let used = if complete.is_empty() {
                idx.clone()
            } else {
                complete
            };
            let n = used.len() as f64;
            let length = (last - first).get_days() as usize + 1;
            let values: Vec<Value> = used
                .iter()
                .map(|&i| serde_json::to_value(&days[i]).unwrap_or_default())
                .collect();
            let mut out = Map::new();
            out.insert("date".into(), json!(first.to_string()));
            out.insert("until".into(), json!(last.to_string()));
            out.insert("days".into(), json!(used.len()));
            if idx.len() < length || used.len() < idx.len() {
                out.insert("partial".into(), json!(true));
            }
            for k in AVERAGED {
                let sum: f64 = values.iter().filter_map(|v| v[k].as_f64()).sum();
                out.insert(k.into(), json!(round1(sum / n)));
            }
            let nights: Vec<f64> = values
                .iter()
                .filter_map(|v| v["longest_night_gap_min"].as_f64())
                .collect();
            if !nights.is_empty() {
                out.insert(
                    "longest_night_gap_min".into(),
                    json!((nights.iter().sum::<f64>() / nights.len() as f64).round()),
                );
            }
            let lowest = idx
                .iter()
                .filter_map(|&i| days[i].temp_min_c)
                .reduce(f64::min);
            let highest = idx
                .iter()
                .filter_map(|&i| days[i].temp_max_c)
                .reduce(f64::max);
            if let (Some(lo), Some(hi)) = (lowest, highest) {
                out.insert("temp_min_c".into(), json!(lo));
                out.insert("temp_max_c".into(), json!(hi));
            }
            if let Some(d) = idx
                .iter()
                .rev()
                .map(|&i| &days[i])
                .find(|d| d.weight_g.is_some())
            {
                out.insert("weight_g".into(), json!(d.weight_g));
                out.insert("weight_date".into(), json!(d.date));
                if let Some(v) = &d.weight_vs_birth {
                    out.insert("weight_vs_birth".into(), json!(v));
                }
                if let Some(p) = &d.weight_percentile {
                    out.insert("weight_percentile".into(), json!(p));
                }
            }
            let bands: Vec<(f64, f64)> = used.iter().filter_map(|&i| target(i)).collect();
            if !bands.is_empty() {
                let k = bands.len() as f64;
                out.insert(
                    "target_ml".into(),
                    json!([
                        (bands.iter().map(|b| b.0).sum::<f64>() / k).round(),
                        (bands.iter().map(|b| b.1).sum::<f64>() / k).round()
                    ]),
                );
            }
            Value::Object(out)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entries::Totals;

    fn day(date: &str, feeds: u32, ml: f64, night: Option<i64>) -> DayStats {
        DayStats {
            date: date.into(),
            totals: Totals {
                feeds,
                total_ml: ml,
                formula_ml: ml,
                ..Default::default()
            },
            temp_min_c: None,
            temp_max_c: None,
            weight_g: None,
            weight_vs_birth: None,
            weight_percentile: None,
            longest_night_gap_min: night,
        }
    }

    #[test]
    fn buckets_for_the_window() {
        assert_eq!(Bucket::for_days(14), Bucket::Day);
        assert_eq!(Bucket::for_days(62), Bucket::Day);
        assert_eq!(Bucket::for_days(63), Bucket::Week);
        assert_eq!(Bucket::for_days(434), Bucket::Week);
        assert_eq!(Bucket::for_days(435), Bucket::Month);
        assert!(Bucket::parse("year").is_err());
    }

    #[test]
    fn weeks_average_complete_days() {
        // Sun 30 Nov, then Mon 1 – Wed 3 Dec 2025; today is Wed 3 Dec.
        let mut days = vec![
            day("2025-11-30", 8, 700.0, Some(200)),
            day("2025-12-01", 8, 800.0, Some(180)),
            day("2025-12-02", 9, 900.0, None),
            day("2025-12-03", 2, 150.0, Some(240)),
        ];
        days[1].weight_g = Some(4000.0);
        days[2].temp_min_c = Some(36.6);
        days[2].temp_max_c = Some(37.1);
        let targets = vec![
            None,
            Some((700.0, 800.0)),
            Some((720.0, 820.0)),
            Some((900.0, 990.0)),
        ];
        let w = aggregate(&days, &targets, Bucket::Week, "2025-12-03");
        assert_eq!(w.len(), 2, "{w:?}");
        // The week of 24 Nov: only its Sunday in the window.
        assert_eq!(
            (
                w[0]["date"].as_str(),
                w[0]["until"].as_str(),
                w[0]["days"].as_i64()
            ),
            (Some("2025-11-24"), Some("2025-11-30"), Some(1))
        );
        assert_eq!(w[0]["partial"], true);
        assert_eq!(w[0]["feeds"], 8.0);
        // This week: Monday and Tuesday complete; today (Wednesday) left out.
        assert_eq!(w[1]["days"], 2);
        assert_eq!(w[1]["partial"], true);
        assert_eq!(
            (w[1]["feeds"].as_f64(), w[1]["total_ml"].as_f64()),
            (Some(8.5), Some(850.0))
        );
        assert_eq!(w[1]["longest_night_gap_min"], 180.0, "only nights logged");
        assert_eq!(
            (w[1]["temp_min_c"].as_f64(), w[1]["temp_max_c"].as_f64()),
            (Some(36.6), Some(37.1))
        );
        assert_eq!(
            (w[1]["weight_g"].as_f64(), w[1]["weight_date"].as_str()),
            (Some(4000.0), Some("2025-12-01"))
        );
        assert_eq!(w[1]["target_ml"], json!([710.0, 810.0]));
        // Only today: its totals so far.
        let t = aggregate(&days[3..], &[], Bucket::Month, "2025-12-03");
        assert_eq!(
            (
                t[0]["days"].as_i64(),
                t[0]["feeds"].as_f64(),
                t[0]["partial"].as_bool()
            ),
            (Some(1), Some(2.0), Some(true))
        );
        assert_eq!(t[0]["until"], "2025-12-31");
        // Days stay as they are, today marked.
        let d = aggregate(&days, &targets, Bucket::Day, "2025-12-03");
        assert_eq!(
            (d[1]["feeds"].as_i64(), d[1]["target_ml"].clone()),
            (Some(8), json!([700.0, 800.0]))
        );
        assert!(d[2]["partial"].is_null() && d[3]["partial"] == true);
    }
}
