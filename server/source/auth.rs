use crate::api::{App, single};
use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier, password_hash::SaltString};
use axum::{
    Json, Router,
    body::to_bytes,
    extract::{ConnectInfo, Path, Request, State},
    http::{
        HeaderMap, StatusCode as Status,
        header::{AUTHORIZATION, CONTENT_TYPE},
    },
    response::{IntoResponse, Response},
    routing::{delete, get, post},
};
use ring::{
    digest::{SHA256, digest},
    rand::{SecureRandom, SystemRandom},
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fs,
    io::{self, IsTerminal, Read},
    net::{IpAddr, SocketAddr},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use subtle::ConstantTimeEq;
use tokio::sync::Semaphore;

type Result<T> = std::result::Result<T, Status>;
const INTERNAL: Status = Status::INTERNAL_SERVER_ERROR;
const SESSION_LIFETIME: i64 = 7 * 86400;

fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    SystemRandom::new().fill(&mut bytes).map_err(|_| INTERNAL)?;
    Ok(bytes)
}

fn password_hash(password: &str) -> Result<String> {
    if password.chars().count() < 15 || password.len() > 512 {
        return Err(Status::BAD_REQUEST);
    }
    let salt = SaltString::encode_b64(&random::<16>()?).map_err(|_| INTERNAL)?;
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|hash| hash.to_string())
        .map_err(|_| INTERNAL)
}

// Offline provisioning only. The caller supplies the password on a pipe, never argv.
pub fn initialize(data: &std::path::Path, name: &str) -> crate::Result<()> {
    if name.is_empty()
        || name.len() > 64
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
    {
        return Err("invalid username".into());
    }
    if io::stdin().is_terminal() {
        return Err("supply password via stdin pipe".into());
    }
    let mut input = String::new();
    io::stdin().take(516).read_to_string(&mut input)?;
    let hash = password_hash(input.trim_end_matches(['\r', '\n']))
        .map_err(|_| "expected 15 characters or more, up to 512 bytes")?;
    fs::create_dir_all(data)?;
    let file = data.join("identity.sqlite3");
    crate::create(&file, &[])?;
    let mut db = Connection::open(file)?;
    let tx = db.transaction()?;
    tx.execute_batch(
        "
        CREATE TABLE owner (
            id INTEGER PRIMARY KEY CHECK(id = 1),
            name TEXT NOT NULL,
            password_hash TEXT NOT NULL
        ) STRICT;
        CREATE TABLE credentials (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            kind TEXT NOT NULL CHECK(kind IN ('session','mcp')),
            label TEXT NOT NULL,
            writable INTEGER NOT NULL CHECK(writable IN (0,1)),
            hash BLOB UNIQUE NOT NULL,
            created INTEGER NOT NULL DEFAULT (unixepoch()),
            expires INTEGER NOT NULL
        ) STRICT;",
    )?;
    tx.execute("INSERT INTO owner VALUES (1, ?1, ?2)", params![name, hash])?;
    tx.commit()?;
    Ok(())
}

#[derive(Clone)]
pub struct Credential([u8; 32]);

impl Credential {
    pub fn parse(headers: &HeaderMap) -> Result<Self> {
        let (scheme, token) = single(headers, AUTHORIZATION)?
            .and_then(|s| s.split_once(' '))
            .ok_or(Status::UNAUTHORIZED)?;
        let suffix = token
            .strip_prefix("dp_session_")
            .or_else(|| token.strip_prefix("dp_mcp_"));
        if !scheme.eq_ignore_ascii_case("Bearer")
            || !suffix.is_some_and(|v| v.len() == 64 && v.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            return Err(Status::UNAUTHORIZED);
        }
        let mut hash = [0; 32];
        hash.copy_from_slice(digest(&SHA256, token.as_bytes()).as_ref());
        Ok(Self(hash))
    }

    pub fn check(&self, db: &Connection, require_session: bool, write: bool) -> Result<i64> {
        let (kind, writable, expires): (String,bool,i64) = db.query_row(
            "SELECT kind,writable,expires FROM credentials WHERE hash=?1 AND expires>unixepoch()",
            [self.0], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?))
        ).optional().map_err(|_|INTERNAL)?.ok_or(Status::UNAUTHORIZED)?;
        if (require_session && kind != "session") || (write && !writable) {
            return Err(Status::FORBIDDEN);
        }
        Ok(expires)
    }
}

fn issue(
    db: &Connection,
    kind: &str,
    label: &str,
    writable: bool,
    lifetime: i64,
) -> Result<(i64, String, i64)> {
    use std::fmt::Write;
    let mut token = format!("dp_{kind}_");
    for b in random::<32>()? {
        write!(&mut token, "{b:02x}").map_err(|_| INTERNAL)?;
    }
    let hash = digest(&SHA256, token.as_bytes());
    db.execute("DELETE FROM credentials WHERE expires<=unixepoch()", [])
        .map_err(|_| INTERNAL)?;
    let count: i64 = db
        .query_row(
            "SELECT count(*) FROM credentials WHERE kind=?1",
            [kind],
            |r| r.get(0),
        )
        .map_err(|_| INTERNAL)?;
    if count >= 32 {
        if kind != "session" {
            return Err(Status::CONFLICT);
        }
        db.execute("DELETE FROM credentials WHERE id=(SELECT min(id) FROM credentials WHERE kind='session')",[])
            .map_err(|_| INTERNAL)?;
    }
    db.query_row(
        "INSERT INTO credentials (kind,label,writable,hash,expires)
        VALUES (?1,?2,?3,?4,unixepoch()+?5) RETURNING id,expires",
        params![kind, label, writable, hash.as_ref(), lifetime],
        |row| Ok((row.get(0)?, token, row.get(1)?)),
    )
    .map_err(|_| INTERNAL)
}

pub struct Attempts {
    by_ip: Mutex<HashMap<IpAddr, (Instant, u8)>>,
    slots: Arc<Semaphore>,
}

impl Attempts {
    pub fn new() -> Self {
        Self {
            by_ip: Mutex::new(HashMap::new()),
            slots: Arc::new(Semaphore::new(2)),
        }
    }

    fn admit(&self, ip: IpAddr) -> Result<tokio::sync::OwnedSemaphorePermit> {
        let busy = Status::TOO_MANY_REQUESTS;
        let mut visits = self.by_ip.lock().map_err(|_| INTERNAL)?;
        visits.retain(|_, (start, _)| start.elapsed() < Duration::from_secs(60));
        if visits.len() >= 4096 && !visits.contains_key(&ip) {
            return Err(busy);
        }
        let (_, count) = visits.entry(ip).or_insert((Instant::now(), 0));
        if *count >= 10 {
            return Err(busy);
        }
        *count += 1;
        self.slots.clone().try_acquire_owned().map_err(|_| busy)
    }
}

async fn body<T: serde::de::DeserializeOwned>(request: Request) -> Result<T> {
    if !single(request.headers(), CONTENT_TYPE)?.is_some_and(|s| {
        s.split(';')
            .next()
            .unwrap_or("")
            .trim()
            .eq_ignore_ascii_case("application/json")
    }) {
        return Err(Status::UNSUPPORTED_MEDIA_TYPE);
    }
    let bytes = tokio::time::timeout(Duration::from_secs(10), to_bytes(request.into_body(), 4096))
        .await
        .map_err(|_| Status::REQUEST_TIMEOUT)?
        .map_err(|_| Status::PAYLOAD_TOO_LARGE)?;
    serde_json::from_slice(&bytes).map_err(|_| Status::BAD_REQUEST)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Login {
    username: String,
    password: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PasswordChange {
    current_password: String,
    new_password: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewKey {
    name: String,
    #[serde(default)]
    writable: bool,
    expires_in_days: Option<i64>,
}

fn owner(db: &Connection) -> Result<(String, String)> {
    db.query_row("SELECT name,password_hash FROM owner WHERE id=1", [], |r| {
        Ok((r.get(0)?, r.get(1)?))
    })
    .map_err(|_| INTERNAL)
}

async fn verify(
    app: &Arc<App>,
    ip: IpAddr,
    username: Option<String>,
    password: String,
    change: Option<String>,
) -> Result<(String, String, Option<String>)> {
    let slot = app.attempts.admit(ip)?;
    let (name, hash) = app.query(|db| owner(db)).await?;
    // Argon2 work never holds the SQLite mutex or occupies an async runtime worker.
    tokio::task::spawn_blocking(move || {
        let _slot = slot;
        let parsed = PasswordHash::new(&hash).map_err(|_| INTERNAL)?;
        let valid = Argon2::default()
            .verify_password(password.as_bytes(), &parsed)
            .is_ok();
        if !valid || username.is_some_and(|u| u != name) {
            return Err(Status::UNAUTHORIZED);
        }
        let replacement = change.as_deref().map(password_hash).transpose()?;
        Ok((name, hash, replacement))
    })
    .await
    .map_err(|_| INTERNAL)?
}

async fn login(
    State(app): State<Arc<App>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    req: Request,
) -> Result<Json<Value>> {
    let input: Login = body(req).await?;
    let (name, verified, _) =
        verify(&app, peer.ip(), Some(input.username), input.password, None).await?;
    app.query(move |db| {
        if !bool::from(owner(db)?.1.as_bytes().ct_eq(verified.as_bytes())) {
            return Err(Status::UNAUTHORIZED);
        }
        let (_, token, expires) = issue(db, "session", "", true, SESSION_LIFETIME)?;
        Ok(Json(
            json!({"username":name,"session_token":token,"expires_at":expires}),
        ))
    })
    .await
}

async fn me(State(app): State<Arc<App>>, headers: HeaderMap) -> Result<Json<Value>> {
    let cred = Credential::parse(&headers)?;
    app.query(move |db| {
        let expires = cred.check(db, true, false)?;
        Ok(Json(json!({"username":owner(db)?.0,"expires_at":expires})))
    })
    .await
}

async fn logout(State(app): State<Arc<App>>, headers: HeaderMap) -> Result<Status> {
    let cred = Credential::parse(&headers)?;
    app.query(move |db| {
        cred.check(db, true, false)?;
        db.execute("DELETE FROM credentials WHERE hash=?1", [cred.0])
            .map_err(|_| INTERNAL)?;
        Ok(Status::NO_CONTENT)
    })
    .await
}

async fn change_password(
    State(app): State<Arc<App>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    req: Request,
) -> Result<Status> {
    let cred = Credential::parse(req.headers())?;
    let auth = cred.clone();
    app.query(move |db| auth.check(db, true, false)).await?;
    let input: PasswordChange = body(req).await?;
    if input.new_password == input.current_password {
        return Err(Status::BAD_REQUEST);
    }
    let (_, verified, replacement) = verify(
        &app,
        peer.ip(),
        None,
        input.current_password,
        Some(input.new_password),
    )
    .await?;
    app.query(move |db| {
        let tx = db.transaction().map_err(|_| INTERNAL)?;
        cred.check(&tx, true, false)?;
        let changed = tx
            .execute(
                "UPDATE owner SET password_hash=?1 WHERE id=1 AND password_hash=?2",
                params![replacement, verified],
            )
            .map_err(|_| INTERNAL)?;
        if changed != 1 {
            return Err(Status::UNAUTHORIZED);
        }
        tx.execute("DELETE FROM credentials", [])
            .map_err(|_| INTERNAL)?;
        tx.commit().map_err(|_| INTERNAL)?;
        Ok(Status::NO_CONTENT)
    })
    .await
}

async fn create_key(State(app): State<Arc<App>>, req: Request) -> Result<Response> {
    let cred = Credential::parse(req.headers())?;
    let input: NewKey = body(req).await?;
    let days = input.expires_in_days.unwrap_or(90);
    let name = input.name.trim().to_owned();
    if name.is_empty()
        || name.len() > 128
        || name.chars().any(char::is_control)
        || !(1..=365).contains(&days)
    {
        return Err(Status::BAD_REQUEST);
    }
    app.query(move|db| {
        cred.check(db,true,false)?;
        let (id,key,expires)=issue(db,"mcp",&name,input.writable,days*86400)?;
        Ok((Status::CREATED,Json(json!({"id":id,"name":name,"key":key,"writable":input.writable,"expires_at":expires}))).into_response())
    }).await
}

async fn keys(State(app): State<Arc<App>>, headers: HeaderMap) -> Result<Json<Value>> {
    let cred = Credential::parse(&headers)?;
    app.query(move|db| {
        cred.check(db,true,false)?;
        let mut statement=db.prepare("SELECT id,label,writable,created,expires FROM credentials WHERE kind='mcp' AND expires>unixepoch() ORDER BY id").map_err(|_|INTERNAL)?;
        let items=statement.query_map([],|row| Ok(json!({
            "id":row.get::<_,i64>(0)?, "name":row.get::<_,String>(1)?,
            "writable":row.get::<_,bool>(2)?, "created_at":row.get::<_,i64>(3)?,"expires_at":row.get::<_,i64>(4)?
        }))).map_err(|_|INTERNAL)?.collect::<rusqlite::Result<Vec<_>>>().map_err(|_|INTERNAL)?;
        Ok(Json(json!({"keys":items})))
    }).await
}

async fn revoke(
    State(app): State<Arc<App>>,
    Path(id): Path<i64>,
    headers: HeaderMap,
) -> Result<Status> {
    let cred = Credential::parse(&headers)?;
    app.query(move |db| {
        cred.check(db, true, false)?;
        let count = db
            .execute("DELETE FROM credentials WHERE kind='mcp' AND id=?1", [id])
            .map_err(|_| INTERNAL)?;
        if count == 0 {
            return Err(Status::NOT_FOUND);
        }
        Ok(Status::NO_CONTENT)
    })
    .await
}

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/api/auth/login", post(login))
        .route("/api/auth/logout", post(logout))
        .route("/api/auth/me", get(me))
        .route("/api/auth/password", post(change_password))
        .route("/api/auth/keys", get(keys).post(create_key))
        .route("/api/auth/keys/{id}", delete(revoke))
}
