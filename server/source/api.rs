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
use ring::digest::{SHA256, digest};
use rusqlite::Connection;
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};
use subtle::ConstantTimeEq;
use tokio::sync::Semaphore;

const LIMIT: usize = 16 * 1024 * 1024;
const BINARY: &str = "application/octet-stream";

struct App {
    verifier: [u8; 32],
    database: Mutex<Connection>,
    transfers: Semaphore,
}

pub fn router(verifier: [u8; 32], database: Connection) -> Router {
    Router::new()
        .route("/api/data", get(handle).put(handle))
        .with_state(Arc::new(App {
            verifier,
            database: Mutex::new(database),
            transfers: Semaphore::new(4),
        }))
        .layer(middleware::from_fn(no_cache))
}

async fn no_cache(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    response
        .headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
        .headers_mut()
        .insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    response
}

fn single(headers: &HeaderMap, key: HeaderName) -> Result<Option<&str>, Status> {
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
    let authorized = single(&parts.headers, AUTHORIZATION)?
        .and_then(|value| value.split_once(' '))
        .is_some_and(|(scheme, token)| {
            scheme.eq_ignore_ascii_case("Bearer")
                && token.len() == 64
                && bool::from(
                    digest(&SHA256, token.as_bytes())
                        .as_ref()
                        .ct_eq(&app.verifier),
                )
        });
    if !authorized {
        return Ok((Status::UNAUTHORIZED, [(WWW_AUTHENTICATE, "Bearer")]).into_response());
    }
    let _permit = app
        .transfers
        .try_acquire()
        .map_err(|_| Status::TOO_MANY_REQUESTS)?;
    let update = if parts.method == Method::PUT {
        Some(upload(&parts.headers, body).await?)
    } else {
        None
    };

    let state = app.clone();
    tokio::task::spawn_blocking(move || {
        let db = state
            .database
            .lock()
            .map_err(|_| Status::INTERNAL_SERVER_ERROR)?;
        if let Some((condition, bytes)) = update {
            let status = match condition {
                Condition::Create => Status::CREATED,
                Condition::Replace(_) => Status::NO_CONTENT,
            };
            let tag = storage::write(&db, condition, &bytes)
                .map_err(|_| Status::INTERNAL_SERVER_ERROR)?
                .ok_or(Status::PRECONDITION_FAILED)?;
            Ok((status, [(ETAG, format!("\"{tag}\""))]).into_response())
        } else {
            let (tag, bytes) = storage::read(&db)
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
    .map_err(|_| Status::INTERNAL_SERVER_ERROR)?
}
