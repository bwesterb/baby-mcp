//! A tiny page shell: shared CSS (light/dark) and script as versioned static
//! files, a strict CSP (only our own files; nothing inline), and HTML escaping.

use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};

/// The app's name on the home screen: the baby's name, set once at startup.
pub static APP_NAME: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// Tags that make the pages installable as a home-screen app.
fn app_head() -> String {
    let name = esc(APP_NAME.get().map(String::as_str).unwrap_or("baby-mcp"));
    format!(
        r##"<link rel="manifest" href="/manifest.webmanifest"><link rel="icon" href="/icon.svg" type="image/svg+xml"><link rel="icon" href="/icon-32.png" sizes="32x32"><link rel="apple-touch-icon" href="/icon-180.png"><meta name="theme-color" content="#fbf5ea" media="(prefers-color-scheme: light)"><meta name="theme-color" content="#17161d" media="(prefers-color-scheme: dark)"><meta name="mobile-web-app-capable" content="yes"><meta name="apple-mobile-web-app-capable" content="yes"><meta name="apple-mobile-web-app-title" content="{name}">"##
    )
}

pub fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&#39;"),
            c => o.push(c),
        }
    }
    o
}

pub const CSS: &str = include_str!("../static/app.css");

pub const JS: &str = include_str!("../static/app.js");

/// The running version: `git describe` at build time.
pub const VERSION: &str = env!("BABY_MCP_VERSION");
const REPO: &str = "https://github.com/bwesterb/baby-mcp";

/// The footer: the version, linked to its commit on GitHub (or the repository),
/// and `extra` on the same line at the right.
fn footer(extra: &str) -> String {
    let commit = VERSION
        .trim_end_matches("-dirty")
        .rsplit("-g")
        .next()
        .unwrap_or(VERSION);
    let href = if commit.starts_with('v') {
        REPO.to_string()
    } else {
        format!("{REPO}/commit/{commit}")
    };
    format!(
        r#"<footer><a href="{}" title="baby-mcp on GitHub">{}</a>{extra}</footer>"#,
        esc(&href),
        esc(VERSION)
    )
}

#[derive(Default)]
pub struct Page<'a> {
    pub title: &'a str,
    pub body: String,
    /// A viewer: only the charts in the menu.
    pub viewer: bool,
    /// Extra HTML on the footer's line (at the right), e.g. the view-as menu.
    pub footer_extra: String,
    pub nav: Option<&'a str>, // logged-in display name
    /// Kept up to date: reloaded on changes to the log (`/events`) and, if
    /// not 0, every so many seconds (for times that move with the clock);
    /// with the log's version it was made from.
    pub live: Option<(u32, u64)>,
}

pub fn render(p: Page) -> Response {
    let nav = match p.nav {
        Some(me) if p.viewer => format!(
            r#"<nav><a href="/charts" class="home" aria-label="Charts"><img src="/elephant.png" width="22" height="22" alt=""><span class="lbl">Charts</span></a><span class="me">{}</span><form method="post" action="/logout"><button>Log out</button></form></nav>"#,
            esc(me)
        ),
        Some(me) => {
            // The page's title says which tab it is on.
            let here = p.title.split(" · ").next().unwrap_or_default();
            let tab = |href: &str, page: &str, icon: &str, label: &str| {
                let current = if here == page {
                    r#" aria-current="page""#
                } else {
                    ""
                };
                format!(r#"<a href="{href}"{current}>{icon}<span>{label}</span></a>"#)
            };
            format!(
                r#"<nav class="tabs">{}{}{}{}</nav><div class="who"><span>{}</span><form method="post" action="/logout"><button>Log out</button></form></div>"#,
                tab(
                    "/",
                    "Status",
                    r#"<img src="/elephant.png" width="24" height="24" alt="">"#,
                    "Status"
                ),
                tab("/charts", "Charts", "<i>📈</i>", "Charts"),
                tab("/add", "Add", "<i>✏️</i>", "Add"),
                tab("/notifications", "Notifications", "<i>🔔</i>", "Alerts"),
                esc(me)
            )
        }
        None => r#"<div class="brand logo"><img src="/icon-192.png" width="72" height="72" alt=""></div>"#.to_string(),
    };
    let live = p
        .live
        .map(|(s, v)| format!(r#" data-live="{s}" data-version="{v}""#))
        .unwrap_or_default();
    let html = format!(
        r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1,viewport-fit=cover">{head}<title>{title}</title><link rel="stylesheet" href="/app.css?v={v}"><script src="/app.js?v={v}" defer></script></head><body{live}><main>{nav}{body}{footer}</main></body></html>"#,
        title = esc(p.title),
        footer = footer(&p.footer_extra),
        head = app_head(),
        v = version(),
        body = p.body
    );
    let mut h = HeaderMap::new();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    h.insert("x-frame-options", HeaderValue::from_static("DENY"));
    // Not no-referrer: then browsers send `Origin: null` on form posts, which the
    // same-origin check (rightly) refuses. same-origin still sends nothing to other sites.
    h.insert("referrer-policy", HeaderValue::from_static("same-origin"));
    // form-action also holds for where a post redirects to: OAuth clients, on
    // https or on the user's own device (`redirect_allowed` in auth.rs).
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(
            "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:; manifest-src 'self'; worker-src 'self'; connect-src 'self'; form-action 'self' https: http://localhost:* http://127.0.0.1:*; frame-ancestors 'none'; base-uri 'none'",
        ),
    );
    (StatusCode::OK, h, html).into_response()
}

pub fn error_page(status: StatusCode, msg: &str) -> Response {
    let mut r = render(Page {
        title: "baby-mcp",
        body: format!(
            r#"<div class="card"><h1>Cannot continue</h1><p>{}</p></div>"#,
            esc(msg)
        ),
        ..Default::default()
    });
    *r.status_mut() = status;
    r
}

/// A piece of a page, for the script to put in place.
pub fn fragment(html: String) -> Response {
    (
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        html,
    )
        .into_response()
}

/// Content version of the CSS and JS, for cache-busting URLs.
fn version() -> &'static str {
    static V: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    V.get_or_init(|| {
        use sha2::{Digest, Sha256};
        let d = Sha256::new().chain_update(CSS).chain_update(JS).finalize();
        d.iter().take(5).map(|b| format!("{b:02x}")).collect()
    })
}

fn asset(content_type: &'static str, body: &'static str) -> Response {
    // Versioned URLs: a change gives a new URL, so cache for a year.
    (
        [
            (header::CONTENT_TYPE, content_type),
            (header::CACHE_CONTROL, "public, max-age=31536000, immutable"),
        ],
        body,
    )
        .into_response()
}

pub async fn css() -> Response {
    asset("text/css; charset=utf-8", CSS)
}

pub async fn js() -> Response {
    asset("text/javascript; charset=utf-8", JS)
}
