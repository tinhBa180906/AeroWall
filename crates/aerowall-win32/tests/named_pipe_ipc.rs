//! Real Windows Named Pipe IPC loopback and Current-User SDDL DACL integration tests.

#![cfg(windows)]

use std::error::Error;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::thread;
use std::time::{Duration, Instant};

use aerowall_core::ipc::{
    EngineRuntimeState, EngineStatusSnapshot, IPC_PROTOCOL_VERSION, IpcErrorCode, IpcRequest,
    IpcResponse,
};
use aerowall_core::models::{WeatherMode, WeatherOverride};
use aerowall_win32::error::Win32Error;
use aerowall_win32::ipc::{
    CurrentUserSecurityDescriptor, NamedPipeClient, NamedPipeServer, current_user_sid_string,
    request_shutdown, validate_pipe_name,
};
use uuid::Uuid;

type TestResult = Result<(), Box<dyn Error>>;

fn unique_test_pipe() -> String {
    format!(r"\\.\pipe\aerowall_test_{}", Uuid::new_v4())
}

#[test]
fn current_user_sid_and_protected_sddl_dacl_succeed() -> TestResult {
    let sid = current_user_sid_string()?;
    assert!(
        sid.starts_with("S-1-5-"),
        "expected standard Windows user SID starting with S-1-5-, got: {sid}"
    );

    let sd = CurrentUserSecurityDescriptor::for_current_user()?;
    let expected_sddl = format!("D:P(A;;GA;;;{sid})");
    assert_eq!(sd.sddl(), expected_sddl);

    let sa = sd.as_security_attributes();
    assert!(!sa.lpSecurityDescriptor.is_null());
    Ok(())
}

#[test]
fn rejects_invalid_pipe_names_and_nonexistent_server() {
    assert!(matches!(
        validate_pipe_name("aerowall_bad_pipe"),
        Err(Win32Error::InvalidPipeName(_))
    ));
    assert!(matches!(
        validate_pipe_name("\\\\.\\pipe\\bad\0name"),
        Err(Win32Error::InvalidPipeName(_))
    ));

    let missing_pipe = unique_test_pipe();
    let start = Instant::now();
    let res = NamedPipeClient::send(&missing_pipe, IpcRequest::Ping, Duration::from_millis(200));
    assert!(res.is_err());
    assert!(start.elapsed() < Duration::from_secs(1));
}

#[test]
#[allow(clippy::too_many_lines)]
fn named_pipe_loopback_round_trip_latency_and_clean_shutdown() -> TestResult {
    let pipe_name = unique_test_pipe();
    let server = Arc::new(NamedPipeServer::bind(&pipe_name)?);
    assert!(server.security_sddl().starts_with("D:P(A;;GA;;;S-1-5-"));

    let shutdown_flag = Arc::new(AtomicBool::new(false));
    let server_for_thread = Arc::clone(&server);
    let flag_for_thread = Arc::clone(&shutdown_flag);

    let handle = thread::spawn(move || {
        server_for_thread.serve_until_stopped(&flag_for_thread, |req| match req {
            IpcRequest::Ping => IpcResponse::Pong {
                protocol_version: IPC_PROTOCOL_VERSION,
                engine_version: aerowall_core::version().to_owned(),
            },
            IpcRequest::GetEngineStatus => IpcResponse::Status(EngineStatusSnapshot {
                state: EngineRuntimeState::ActiveRender,
                active_preset_id: Some("00000000-0000-4000-8000-000000000001".to_owned()),
                target_fps: 60,
                weather_mode: WeatherMode::Realtime,
                paused_by_user: false,
                paused_by_fullscreen: false,
                on_battery: false,
            }),
            _ => IpcResponse::Ack,
        })
    });

    let timeout = Duration::from_secs(2);

    // 1. Ping -> Pong
    let pong = NamedPipeClient::send(&pipe_name, IpcRequest::Ping, timeout)?;
    assert_eq!(
        pong,
        IpcResponse::Pong {
            protocol_version: IPC_PROTOCOL_VERSION,
            engine_version: aerowall_core::version().to_owned(),
        }
    );

    // 2. GetEngineStatus -> full EngineStatusSnapshot
    let status = NamedPipeClient::send(&pipe_name, IpcRequest::GetEngineStatus, timeout)?;
    assert!(matches!(
        status,
        IpcResponse::Status(EngineStatusSnapshot {
            state: EngineRuntimeState::ActiveRender,
            target_fps: 60,
            ..
        })
    ));

    // 3. ApplyLiveWeatherOverride: valid -> Ack, invalid -> structured Validation Error
    let valid_weather = NamedPipeClient::send(
        &pipe_name,
        IpcRequest::ApplyLiveWeatherOverride(WeatherOverride::default()),
        timeout,
    )?;
    assert_eq!(valid_weather, IpcResponse::Ack);

    let invalid_weather = NamedPipeClient::send(
        &pipe_name,
        IpcRequest::ApplyLiveWeatherOverride(WeatherOverride {
            wind_angle: 90,
            ..WeatherOverride::default()
        }),
        timeout,
    )?;
    assert!(matches!(
        invalid_weather,
        IpcResponse::Error {
            code: IpcErrorCode::Validation,
            ..
        }
    ));

    // 4. EnterEditMode & ExitEditMode
    let enter = NamedPipeClient::send(
        &pipe_name,
        IpcRequest::EnterEditMode {
            monitor_id: Some("DISPLAY_1".to_owned()),
        },
        timeout,
    )?;
    assert_eq!(enter, IpcResponse::Ack);

    let exit = NamedPipeClient::send(
        &pipe_name,
        IpcRequest::ExitEditMode {
            commit_reload: true,
        },
        timeout,
    )?;
    assert_eq!(exit, IpcResponse::Ack);

    // 5. Measure 10 consecutive round-trips and assert average latency < 50 ms (NFR-PERF-03)
    let bench_start = Instant::now();
    for i in 0_u32..10 {
        let req = if i % 2 == 0 {
            IpcRequest::Ping
        } else {
            IpcRequest::ApplyLiveWeatherOverride(WeatherOverride::default())
        };
        let resp = NamedPipeClient::send(&pipe_name, req, timeout)?;
        assert!(!matches!(resp, IpcResponse::Error { .. }));
    }
    let avg_latency = bench_start.elapsed() / 10;
    println!("Measured average Named Pipe loopback latency (10 round-trips): {avg_latency:?}");
    assert!(
        avg_latency < Duration::from_millis(50),
        "average Named Pipe loopback latency {avg_latency:?} exceeded 50ms budget"
    );

    // 6. Clean non-hanging server shutdown (< 1s)
    let stop_start = Instant::now();
    request_shutdown(&shutdown_flag);
    server.signal_stop();
    let join_res = handle
        .join()
        .map_err(|_| "NamedPipeServer thread panicked")?;
    join_res?;
    assert!(
        stop_start.elapsed() < Duration::from_secs(1),
        "server shutdown took too long: {:?}",
        stop_start.elapsed()
    );

    Ok(())
}
