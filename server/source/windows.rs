use std::{
    ffi::OsString,
    fs::OpenOptions,
    io::Write,
    time::{Duration, SystemTime},
};
use windows_service::{
    define_windows_service,
    service::{
        ServiceControl, ServiceControlAccept, ServiceExitCode, ServiceState, ServiceStatus,
        ServiceType,
    },
    service_control_handler::{self, ServiceControlHandlerResult as Answer},
    service_dispatcher,
};

const NAME: &str = "DayPlatter";
define_windows_service!(entry, service_main);

pub fn start() -> super::Result<()> {
    service_dispatcher::start(NAME, entry)?;
    Ok(())
}

fn log(line: &str) {
    if let Ok(root) = super::directory()
        && let Ok(mut file) = OpenOptions::new()
            .append(true)
            .create(true)
            .open(root.join("data/service.log"))
    {
        let _ = writeln!(file, "{:?} {line}", SystemTime::now());
    }
}

fn service_main(_: Vec<OsString>) {
    if let Err(error) = serve() {
        log(&format!("Service error: {error}"));
    }
}

fn serve() -> super::Result<()> {
    let (tx, mut rx) = tokio::sync::mpsc::channel(1);
    let handle = service_control_handler::register(NAME, move |control| match control {
        ServiceControl::Interrogate => Answer::NoError,
        ServiceControl::Stop | ServiceControl::Shutdown => {
            let _ = tx.try_send(());
            Answer::NoError
        }
        _ => Answer::NotImplemented,
    })?;
    let report = |state, code| {
        handle.set_service_status(ServiceStatus {
            service_type: ServiceType::OWN_PROCESS,
            current_state: state,
            controls_accepted: if state == ServiceState::Running {
                ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN
            } else {
                ServiceControlAccept::empty()
            },
            exit_code: ServiceExitCode::Win32(code),
            checkpoint: 0,
            wait_hint: Duration::default(),
            process_id: None,
        })
    };
    let public = std::env::args().any(|arg| arg == "--public");
    let result = super::run(
        public,
        super::PORT,
        |port| {
            report(ServiceState::Running, 0)?;
            log(&format!("Running port={port} public_tls={public}"));
            Ok(())
        },
        async move {
            rx.recv().await;
        },
    );
    let code = match result {
        Ok(()) => {
            log("Stopped");
            0
        }
        Err(error) => {
            log(&format!("Startup or runtime failure: {error}"));
            1064
        }
    };
    report(ServiceState::Stopped, code)?;
    Ok(())
}
