use crate::auth::{self, Credential};
use crate::storage::{self, Condition};
use axum::{
    Router,
    body::{Body, to_bytes},
    extract::{Request, State},
    http::{HeaderMap, HeaderName, Method, StatusCode as Status, header::*},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::get,
};

use rusqlite::Connection;
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use tokio::sync::Semaphore;

const LIMIT: usize = 16 * 1024 * 1024;
const BINARY: &str = "application/octet-stream";

pub struct App {
    pub attempts: auth::Attempts,
    database: Mutex<Connection>,
    transfers: Semaphore,
}

impl App {
    pub async fn query<T: Send + 'static>(
        self: &Arc<Self>,
        f: impl FnOnce(&mut Connection) -> Result<T, Status> + Send + 'static,
    ) -> Result<T, Status> {
        let app = self.clone();
        tokio::task::spawn_blocking(move || {
            let mut db = app
                .database
                .lock()
                .map_err(|_| Status::INTERNAL_SERVER_ERROR)?;
            f(&mut db)
        })
        .await
        .map_err(|_| Status::INTERNAL_SERVER_ERROR)?
    }
}

pub fn router(database: Connection, pages: Router) -> Router {
    auth::routes()
        .route("/api/data", get(handle).put(handle))
        .with_state(Arc::new(App {
            attempts: auth::Attempts::new(),
            database: Mutex::new(database),
            transfers: Semaphore::new(4),
        }))
        .merge(pages)
        .layer(middleware::from_fn(response_headers))
}

async fn response_headers(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    response
        .headers_mut()
        .entry(CACHE_CONTROL)
        .or_insert(HeaderValue::from_static("no-store"));
    response
        .headers_mut()
        .insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    if response.status() == Status::UNAUTHORIZED {
        response
            .headers_mut()
            .insert(WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
    }
    response
}

pub fn single(headers: &HeaderMap, key: HeaderName) -> Result<Option<&str>, Status> {
    let mut values = headers.get_all(key).iter();
    let first = values.next();
    if values.next().is_some() {
        return Err(Status::BAD_REQUEST);
    }
    first
        .map(|v| v.to_str().map_err(|_| Status::BAD_REQUEST))
        .transpose()
}

fn condition(headers: &HeaderMap) -> Result<Condition, Status> {
    match (single(headers, IF_NONE_MATCH)?, single(headers, IF_MATCH)?) {
        (Some("*"), None) => Ok(Condition::Create),
        (None, Some(tag))
            if tag.len() == 34
                && tag.starts_with('"')
                && tag.ends_with('"')
                && tag[1..33].bytes().all(|b| b.is_ascii_hexdigit()) =>
        {
            Ok(Condition::Replace(tag[1..33].to_owned()))
        }
        (None, None) => Err(Status::PRECONDITION_REQUIRED),
        _ => Err(Status::BAD_REQUEST),
    }
}

async fn upload(headers: &HeaderMap, body: Body) -> Result<(Condition, axum::body::Bytes), Status> {
    let condition = condition(headers)?;
    if !single(headers, CONTENT_TYPE)?.is_some_and(|t| t.eq_ignore_ascii_case(BINARY))
        || headers.contains_key(CONTENT_ENCODING)
    {
        return Err(Status::UNSUPPORTED_MEDIA_TYPE);
    }
    if single(headers, CONTENT_LENGTH)?
        .and_then(|s| s.parse::<u64>().ok())
        .is_some_and(|n| n > LIMIT as u64)
    {
        return Err(Status::PAYLOAD_TOO_LARGE);
    }
    let payload = tokio::time::timeout(Duration::from_secs(60), to_bytes(body, LIMIT))
        .await
        .map_err(|_| Status::REQUEST_TIMEOUT)?
        .map_err(|err| {
            if std::error::Error::source(&err)
                .is_some_and(|e| e.is::<http_body_util::LengthLimitError>())
            {
                Status::PAYLOAD_TOO_LARGE
            } else {
                Status::BAD_REQUEST
            }
        })?;
    if payload.is_empty() {
        return Err(Status::BAD_REQUEST);
    }
    Ok((condition, payload))
}

async fn handle(State(app): State<Arc<App>>, request: Request) -> Result<Response, Status> {
    let (parts, body) = request.into_parts();
    let credential = Credential::parse(&parts.headers)?;
    let _permit = app
        .transfers
        .try_acquire()
        .map_err(|_| Status::TOO_MANY_REQUESTS)?;
    let update = if parts.method == Method::PUT {
        let auth = credential.clone();
        app.query(move |db| auth.check(db, false, true)).await?;
        Some(upload(&parts.headers, body).await?)
    } else {
        None
    };

    app.query(move |db| {
        credential.check(db, false, update.is_some())?;
        if let Some((condition, bytes)) = update {
            let status = match condition {
                Condition::Create => Status::CREATED,
                Condition::Replace(_) => Status::NO_CONTENT,
            };
            let tag = storage::write(db, condition, &bytes)
                .map_err(|_| Status::INTERNAL_SERVER_ERROR)?
                .ok_or(Status::PRECONDITION_FAILED)?;
            Ok((status, [(ETAG, format!("\"{tag}\""))]).into_response())
        } else {
            let (tag, bytes) = storage::read(db)
                .map_err(|_| Status::INTERNAL_SERVER_ERROR)?
                .ok_or(Status::NOT_FOUND)?;
            Ok((
                [(ETAG, format!("\"{tag}\""))],
                [(CONTENT_TYPE, BINARY)],
                bytes,
            )
                .into_response())
        }
    })
    .await
}
