//! The home-screen app: its manifest and icons.

use crate::app::App;
use axum::Router;
use axum::extract::State;
use axum::http::header;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use std::sync::Arc;

/// The web app manifest (public: browsers fetch it without the session cookie).
async fn manifest(State(app): State<Arc<App>>) -> Response {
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
            (header::CONTENT_TYPE, "application/manifest+json"),
            (header::CACHE_CONTROL, "max-age=3600"),
        ],
        body.to_string(),
    )
        .into_response()
}

/// The icons (public): path, type and content. The tab icon is the app icon
/// as SVG (crisp at any size) and a 32 px PNG; the maskable one, for
/// Android's circular crop, has the elephant within the inner 80%.
const ICONS: [(&str, &str, &[u8]); 8] = {
    const PNG: &str = "image/png";
    const ICON_32: &[u8] = include_bytes!("../../static/icon-32.png");
    [
        ("/favicon.ico", PNG, ICON_32),
        ("/icon-32.png", PNG, ICON_32),
        (
            "/icon-180.png",
            PNG,
            include_bytes!("../../static/icon-180.png"),
        ),
        (
            "/icon-192.png",
            PNG,
            include_bytes!("../../static/icon-192.png"),
        ),
        (
            "/icon-512.png",
            PNG,
            include_bytes!("../../static/icon-512.png"),
        ),
        (
            "/icon-maskable-512.png",
            PNG,
            include_bytes!("../../static/icon-maskable-512.png"),
        ),
        (
            "/elephant.png",
            PNG,
            include_bytes!("../../static/elephant-64.png"),
        ),
        (
            "/icon.svg",
            "image/svg+xml",
            include_bytes!("../../static/icon.svg"),
        ),
    ]
};

/// Routes for the manifest and the icons.
pub fn routes() -> Router<Arc<App>> {
    let r = Router::new().route("/manifest.webmanifest", get(manifest));
    ICONS.iter().fold(r, |r, &(path, content_type, bytes)| {
        let headers = [
            (header::CONTENT_TYPE, content_type),
            (header::CACHE_CONTROL, "max-age=86400"),
        ];
        r.route(path, get(move || async move { (headers, bytes) }))
    })
}
