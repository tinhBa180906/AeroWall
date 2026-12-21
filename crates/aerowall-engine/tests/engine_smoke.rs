//! Live end-to-end smoke integration test for `aerowall-engine.exe`:
//! spawns the real engine with isolated temp DB/logs/pipe/mutex, exercises
//! Named Pipe IPC (`Ping`, `GetEngineStatus`, `SetPaused`, `ApplyLiveWeatherOverride`,
//! `Shutdown`), and verifies clean exit code `0` with zero leaked processes.

#![cfg(windows)]

use std::error::Error;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use aerowall_core::ipc::{EngineRuntimeState, IPC_PROTOCOL_VERSION, IpcRequest, IpcResponse};
use aerowall_core::models::WeatherOverride;
use aerowall_win32::ipc::NamedPipeClient;
use tempfile::tempdir;
use uuid::Uuid;

type TestResult = Result<(), Box<dyn Error>>;

#[test]
fn live_engine_attaches_serves_ipc_and_shuts_down_cleanly() -> TestResult {
    let dir = tempdir()?;
    let db_path = dir.path().join("smoke.db");
    let log_dir = dir.path().join("logs");
    let pipe_name = format!(r"\\.\pipe\aerowall_smoke_{}", Uuid::new_v4());
    let mutex_name = format!(r"Local\AeroWall_Smoke_Mutex_{}", Uuid::new_v4());

    let exe = env!("CARGO_BIN_EXE_aerowall-engine");
    let mut child = Command::new(exe)
        .arg("--db-path")
        .arg(&db_path)
        .arg("--log-dir")
        .arg(&log_dir)
        .arg("--pipe-name")
        .arg(&pipe_name)
        .arg("--mutex-name")
        .arg(&mutex_name)
        .arg("--time-override-hours")
        .arg("15.0")
        .arg("--smoke-exit-after-ms")
        .arg("15000")
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()?;

    // Poll Ping until engine finishes wgpu + desktop shell attach and binds IPC pipe.
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut connected = false;
    while Instant::now() < deadline {
        if let Ok(IpcResponse::Pong {
            protocol_version, ..
        }) = NamedPipeClient::send(&pipe_name, IpcRequest::Ping, Duration::from_millis(250))
        {
            assert_eq!(protocol_version, IPC_PROTOCOL_VERSION);
            connected = true;
            break;
        }
        thread::sleep(Duration::from_millis(100));
    }

    if !connected {
        let _ = child.kill();
        let output = child.wait_with_output()?;
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(
            format!("aerowall-engine did not respond to Ping within 10s:\n{stderr}").into(),
        );
    }

    let timeout = Duration::from_secs(2);

    // 1. Verify initial ActiveRender status
    let status = NamedPipeClient::send(&pipe_name, IpcRequest::GetEngineStatus, timeout)?;
    assert!(
        matches!(
            status,
            IpcResponse::Status(ref snap) if snap.state == EngineRuntimeState::ActiveRender
        ),
        "expected ActiveRender status, got {status:?}"
    );

    // 2. Pause -> verify Paused state (0 FPS)
    let pause_ack = NamedPipeClient::send(&pipe_name, IpcRequest::SetPaused(true), timeout)?;
    assert_eq!(pause_ack, IpcResponse::Ack);

    let paused_status = NamedPipeClient::send(&pipe_name, IpcRequest::GetEngineStatus, timeout)?;
    assert!(
        matches!(
            paused_status,
            IpcResponse::Status(ref snap) if snap.state == EngineRuntimeState::Paused && snap.target_fps == 0
        ),
        "expected Paused status with 0 FPS, got {paused_status:?}"
    );

    // 3. Apply live weather override -> Ack
    let weather_ack = NamedPipeClient::send(
        &pipe_name,
        IpcRequest::ApplyLiveWeatherOverride(WeatherOverride {
            cloud_density: 0.4,
            fog_level: 0.2,
            sky_tint: "#FF8855".to_owned(),
            ..WeatherOverride::default()
        }),
        timeout,
    )?;
    assert_eq!(weather_ack, IpcResponse::Ack);

    // 4. Clean Shutdown via IPC
    let shutdown_ack = NamedPipeClient::send(&pipe_name, IpcRequest::Shutdown, timeout)?;
    assert_eq!(shutdown_ack, IpcResponse::Ack);

    let output = child.wait_with_output()?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    println!("=== aerowall-engine smoke stderr ===\n{stderr}");
    assert!(
        output.status.success(),
        "expected exit code 0, got {:?}",
        output.status
    );

    Ok(())
}
