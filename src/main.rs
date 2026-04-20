use std::path::{Path, PathBuf};

use axum::{
    Router,
    extract::Request,
    http::{StatusCode, header},
    response::{Html, IntoResponse, Redirect, Response},
};
use clap::Parser;
use percent_encoding::{AsciiSet, CONTROLS, percent_decode_str, utf8_percent_encode};
use tokio::fs;
use tower::ServiceExt;
use tower_http::services::ServeDir;

/// Characters to percent-encode when building href attributes.
/// Mirrors the URL "path" component: everything that isn't an unreserved
/// character or a sub-delim gets encoded.
const PATH_ENCODE_SET: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'<')
    .add(b'>')
    .add(b'?')
    .add(b'`')
    .add(b'{')
    .add(b'}')
    .add(b'%');

const ROOT: &str = ".";

#[derive(Parser)]
#[command(about = "Simple file server with range request support")]
struct Args {
    /// The port to stream the files on
    #[arg(short, long, default_value_t = 8008)]
    port: u16,
}

#[tokio::main]
async fn main() {
    let args = Args::parse();
    let addr = format!("0.0.0.0:{}", args.port);

    let app = Router::new().fallback(handler);
    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .unwrap_or_else(|e| panic!("failed to bind to {addr}: {e}"));
    println!("Streaming on {addr}");
    axum::serve(listener, app)
        .await
        .expect("server error");
}

async fn handler(req: Request) -> Response {
    let uri_path = req.uri().path().to_string();
    let decoded = match percent_decode_str(&uri_path).decode_utf8() {
        Ok(s) => s.into_owned(),
        Err(_) => return (StatusCode::BAD_REQUEST, "invalid UTF-8 in path").into_response(),
    };

    let Some(resolved) = safe_resolve(&decoded).await else {
        return serve_file(req).await;
    };

    match fs::metadata(&resolved).await {
        Ok(meta) if meta.is_dir() => {
            if !uri_path.ends_with('/') {
                let mut target = uri_path.clone();
                target.push('/');
                if let Some(q) = req.uri().query() {
                    target.push('?');
                    target.push_str(q);
                }
                return Redirect::permanent(&target).into_response();
            }
            render_listing(&resolved, &decoded).await
        }
        _ => serve_file(req).await,
    }
}

async fn safe_resolve(decoded_path: &str) -> Option<PathBuf> {
    let rel = decoded_path.trim_start_matches('/');
    let base = fs::canonicalize(ROOT).await.ok()?;
    let candidate = base.join(rel);
    let canonical = fs::canonicalize(&candidate).await.ok()?;
    canonical.starts_with(&base).then_some(canonical)
}

async fn serve_file(req: Request) -> Response {
    match ServeDir::new(ROOT).oneshot(req).await {
        Ok(resp) => resp.into_response(),
        Err(never) => match never {},
    }
}

async fn render_listing(dir: &Path, url_path: &str) -> Response {
    let mut entries = match fs::read_dir(dir).await {
        Ok(e) => e,
        Err(err) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("cannot read directory: {err}"),
            )
                .into_response();
        }
    };

    let mut items: Vec<(String, bool)> = Vec::new();
    while let Ok(Some(entry)) = entries.next_entry().await {
        let name = entry.file_name().to_string_lossy().into_owned();
        let is_dir = entry
            .file_type()
            .await
            .map(|t| t.is_dir())
            .unwrap_or(false);
        items.push((name, is_dir));
    }
    items.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase())));

    let title = html_escape(url_path);
    let mut html = String::with_capacity(1024 + items.len() * 128);
    html.push_str("<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">");
    html.push_str("<meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">");
    html.push_str(&format!("<title>Index of {title}</title>"));
    html.push_str(
        "<style>\
         body{font-family:system-ui,sans-serif;max-width:900px;margin:2em auto;padding:0 1em;color:#222}\
         h1{font-size:1.25rem;border-bottom:1px solid #ddd;padding-bottom:.5em;word-break:break-all}\
         ul{list-style:none;padding:0}\
         li{padding:.15em 0}\
         a{text-decoration:none;color:#06c}\
         a:hover{text-decoration:underline}\
         .dir{font-weight:600}\
         @media(prefers-color-scheme:dark){body{background:#111;color:#eee}h1{border-color:#333}a{color:#6cf}}\
         </style></head><body>",
    );
    html.push_str(&format!("<h1>Index of {title}</h1><ul>"));

    if url_path.trim_end_matches('/') != "" {
        html.push_str("<li><a href=\"../\" class=\"dir\">../</a></li>");
    }

    for (name, is_dir) in items {
        let display = if is_dir {
            format!("{name}/")
        } else {
            name.clone()
        };
        let href = utf8_percent_encode(&display, PATH_ENCODE_SET).to_string();
        let class = if is_dir { " class=\"dir\"" } else { "" };
        html.push_str(&format!(
            "<li><a href=\"{href}\"{class}>{label}</a></li>",
            href = href,
            class = class,
            label = html_escape(&display),
        ));
    }
    html.push_str("</ul></body></html>");

    (
        [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
        Html(html),
    )
        .into_response()
}

fn html_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}
