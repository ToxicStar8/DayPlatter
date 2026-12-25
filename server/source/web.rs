use axum::{Router, body::Bytes, http::header, routing::get};
use std::{fs, io, path::Path};

// Only load the public build output. The account database, backups and TLS key
// live outside this directory and cannot be addressed by any URL.
pub fn routes(root: &Path) -> io::Result<Router> {
    if !root.exists() {
        return Ok(Router::new());
    }
    let mut app = route(
        Router::new(),
        "/",
        root.join("index.html").as_path(),
        "text/html; charset=utf-8",
    )?;
    for file in fs::read_dir(root.join("assets"))? {
        let file = file?;
        if !file.file_type()?.is_file() {
            continue;
        }
        let name = file.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        {
            continue;
        }
        let mime = match name.rsplit('.').next() {
            Some("css") => "text/css; charset=utf-8",
            Some("js") => "text/javascript; charset=utf-8",
            Some("webp") => "image/webp",
            Some("svg") => "image/svg+xml",
            _ => continue,
        };
        app = route(app, &format!("/assets/{name}"), &file.path(), mime)?;
    }
    Ok(app)
}

fn route(app: Router, url: &str, path: &Path, mime: &'static str) -> io::Result<Router> {
    let content = Bytes::from(fs::read(path)?);
    let cache = if url == "/" {
        "no-store"
    } else {
        "public,max-age=86400,immutable"
    };
    Ok(app.route(url, get(move || async move {
        ([
            (header::CONTENT_TYPE, mime),
            (header::CACHE_CONTROL, cache),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::REFERRER_POLICY, "no-referrer"),
            (header::CONTENT_SECURITY_POLICY, "default-src 'self'; img-src 'self' data:; object-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'self'"),
        ], content)
    })))
}
