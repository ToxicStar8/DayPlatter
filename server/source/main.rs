mod api;
mod storage;
#[cfg(windows)]
mod windows;

use ring::digest::{SHA256, digest};
use std::{
    env, fs,
    io::Write,
    net::{Ipv4Addr, TcpListener},
    path::{Path, PathBuf},
    time::Duration,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const PORT: u16 = 17846;

fn directory() -> Result<PathBuf> {
    Ok(env::current_exe()?
        .parent()
        .ok_or("missing executable directory")?
        .to_owned())
}

fn create(path: &Path, content: &[u8]) -> Result<()> {
    let mut options = fs::OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.write(true).create_new(true).open(path)?;
    file.write_all(content)?;
    file.sync_all()?;
    Ok(())
}

fn initialize_tls(ip: Ipv4Addr) -> Result<()> {
    let root = directory()?;
    let pair = rcgen::generate_simple_self_signed(vec![ip.to_string()])?;
    let cert = root.join("server.pem");
    if cert.exists() {
        return Err("server.pem already exists".into());
    }
    create(
        &root.join("server.key"),
        pair.signing_key.serialize_pem().as_bytes(),
    )?;
    create(&cert, pair.cert.pem().as_bytes())?;
    print!("Certificate SHA256 ");
    for byte in digest(&SHA256, pair.cert.der()).as_ref() {
        print!("{byte:02x}");
    }
    println!();
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--init-tls") if args.len() == 2 => initialize_tls(args[1].parse()?),
        #[cfg(windows)]
        Some("--service") if args.len() == 1 || (args.len() == 2 && args[1] == "--public") => {
            windows::start()
        }
        Some("--console") if args.len() <= 3 => {
            let public = args.get(1).is_some_and(|s| s == "--public");
            if !public && args.len() == 3 {
                return Err("unexpected argument".into());
            }
            let port = args
                .get(if public { 2 } else { 1 })
                .map(|s| s.parse())
                .transpose()?
                .unwrap_or(PORT);
            run(
                public,
                port,
                |port| {
                    println!("Listening on port {port}");
                    Ok(())
                },
                async {
                    let _ = tokio::signal::ctrl_c().await;
                },
            )
        }
        _ => Err(
            "usage: --init-tls IPv4 | --console [--public] [port] | --service [--public] (Windows)"
                .into(),
        ),
    }
}

fn verifier(root: &Path) -> Result<[u8; 32]> {
    let raw = fs::read_to_string(root.join("access.sha256"))?;
    let hex = raw.trim();
    if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("invalid access.sha256".into());
    }
    let mut bytes = [0; 32];
    for (byte, offset) in bytes.iter_mut().zip((0..64).step_by(2)) {
        *byte = u8::from_str_radix(&hex[offset..offset + 2], 16)?;
    }
    Ok(bytes)
}

fn run(
    public: bool,
    port: u16,
    ready: impl FnOnce(u16) -> Result<()>,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> Result<()> {
    let root = directory()?;
    let verifier = verifier(&root)?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    runtime.block_on(async {
        let ip = if public {
            Ipv4Addr::UNSPECIFIED
        } else {
            Ipv4Addr::LOCALHOST
        };
        let listener = TcpListener::bind((ip, port))?;
        listener.set_nonblocking(true)?;
        let data = root.join("data");
        fs::create_dir_all(&data)?;
        let database = storage::open(&data.join("snapshot.sqlite3"))?;
        let app = api::router(verifier, database);
        let actual_port = listener.local_addr()?.port();
        let handle = axum_server::Handle::new();
        let stop = handle.clone();
        tokio::spawn(async move {
            shutdown.await;
            stop.graceful_shutdown(Some(Duration::from_secs(5)));
        });
        if public {
            // Cargo enables exactly one rustls provider (ring).
            use rustls as _;
            let tls = axum_server::tls_rustls::RustlsConfig::from_pem_file(
                root.join("server.pem"),
                root.join("server.key"),
            )
            .await?;
            let server = axum_server::from_tcp_rustls(listener, tls)?.handle(handle);
            ready(actual_port)?;
            server.serve(app.into_make_service()).await?;
        } else {
            let server = axum_server::from_tcp(listener)?.handle(handle);
            ready(actual_port)?;
            server.serve(app.into_make_service()).await?;
        }
        Ok(())
    })
}
