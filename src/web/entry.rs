//! One entry: its fields, and what changed in each version.

use super::*;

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
fn changes(clock: &Clock, old: &en::Entry, new: &en::Entry) -> Vec<Line> {
    let mut out = vec![];
    if old.at != new.at {
        let f = |t: i64| clock.fmt_day_time(t, now());
        out.push(Line::Change("time", f(old.at), f(new.at)));
    }
    if old.duration_s != new.duration_s {
        let d = |x: Option<i64>| x.map(crate::time::fmt_dur).unwrap_or("none".into());
        out.push(Line::Change(
            "duration",
            d(old.duration_s),
            d(new.duration_s),
        ));
    }
    let keys = crate::registry::in_order(old.fields.keys().chain(new.fields.keys()));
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
                let (emoji, label) = attention_who(by);
                out.push(Line::Attention(format!(
                    "{emoji} {label}{}",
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
) -> Result<Response, Response> {
    let user = require(&app, &headers, &format!("/entry/{id}"))?;
    let clock = &app.clock;
    let (versions, names) = match app.db.run(|c| Ok((en::history(c, id), en::user_names(c)?))) {
        Ok((Ok(v), n)) => (v, n),
        Ok((Err(_), _)) => {
            return Err(html::error_page(StatusCode::NOT_FOUND, "No such entry."));
        }
        Err(e) => return Err(internal(e)),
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
        r#"<div class="card"><h1>{} {}</h1><p class="mut"><a href="/?day={day}">📅 {}</a> · entry {id}{}</p><p>{}</p>"#,
        if cur.deleted { "🗑️" } else { "📝" },
        esc(&clock.fmt_day_time(cur.at, now())),
        esc(&clock.fmt_day(cur.at, now())),
        if cur.deleted { " · deleted" } else { "" },
        esc(&cur.text),
    );
    if cur.attention_by != 0 {
        let (emoji, label) = attention_who(cur.attention_by);
        body += &format!(
            r#"<p class="warn">{emoji} {label}{}</p>"#,
            cur.attention_why
                .as_ref()
                .map(|w| format!(": {}", esc(w)))
                .unwrap_or_default()
        );
    }
    if !cur.fields.is_empty() {
        body += r#"<div class="chips">"#;
        for k in crate::registry::in_order(cur.fields.keys()) {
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
            esc(&clock.fmt_day_time(v.changed_at, now())),
            if items.is_empty() {
                r#"<div class="mut">no visible change</div>"#.to_string()
            } else {
                items
            },
            sub_line(&format!("by {}", who(v.changed_by)))
        );
    }
    body += "</table></div>";
    Ok(html::render(Page {
        title: &format!("Entry {id} · baby-mcp"),
        body,
        nav: Some(&user.display_name),
        ..Default::default()
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
