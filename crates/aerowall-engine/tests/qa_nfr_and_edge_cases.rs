//! Phase 5 QA & NFR verification suite (`TASK-5.2`):
//! - `EC-05` live dual-launch Single-Instance Mutex enforcement
//! - `NFR-PERF-03` / `NFR-REL-01` 50-cycle live IPC soak (latency, active rendering, stability)

#![cfg(windows)]
#![allow(clippy::expect_used, clippy::unwrap_used)]

use std::error::Error;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use aerowall_core::ipc::{IPC_PROTOCOL_VERSION, IpcRequest, IpcResponse};
use aerowall_core::models::{
    TempUnit, TextAlign, TimeFormat, WeatherOverride, WidgetAnchor, WidgetLayout, WidgetType,
};
use aerowall_win32::ipc::NamedPipeClient;
use tempfile::tempdir;
use uuid::Uuid;

type TestResult = Result<(), Box<dyn Error>>;

fn wait_for_engine_ping(pipe_name: &str, timeout: Duration) -> Option<Duration> {
    let start = Instant::now();
    let deadline = start + timeout;
    while Instant::now() < deadline {
        if let Ok(IpcResponse::Pong {
            protocol_version, ..
        }) = NamedPipeClient::send(pipe_name, IpcRequest::Ping, Duration::from_millis(250))
        {
            assert_eq!(protocol_version, IPC_PROTOCOL_VERSION);
            return Some(start.elapsed());
        }
        thread::sleep(Duration::from_millis(30));
    }
    None
}

#[test]
fn ec05_dual_launch_secondary_instance_exits_cleanly() -> TestResult {
    let dir = tempdir()?;
    let db_path = dir.path().join("ec05.db");
    let log_dir = dir.path().join("logs");
    let pipe_name = format!(r"\\.\pipe\aerowall_ec05_{}", Uuid::new_v4());
    let mutex_name = format!(r"Local\AeroWall_EC05_Mutex_{}", Uuid::new_v4());

    let exe = env!("CARGO_BIN_EXE_aerowall-engine");
    let mut primary = Command::new(exe)
        .arg("--no-tray")
        .arg("--db-path")
        .arg(&db_path)
        .arg("--log-dir")
        .arg(&log_dir)
        .arg("--pipe-name")
        .arg(&pipe_name)
        .arg("--mutex-name")
        .arg(&mutex_name)
        .arg("--smoke-exit-after-ms")
        .arg("15000")
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()?;

    let Some(cold_start) = wait_for_engine_ping(&pipe_name, Duration::from_secs(10)) else {
        let _ = primary.kill();
        let out = primary.wait_with_output()?;
        return Err(format!(
            "primary engine did not respond to Ping:\n{}",
            String::from_utf8_lossy(&out.stderr)
        )
        .into());
    };
    println!(
        "EC-05 primary cold-start to IPC Pong: {:.2}ms",
        cold_start.as_secs_f64() * 1_000.0
    );

    // Spawn secondary instance with identical mutex & pipe -> must notify & exit 0 in < 2s.
    let sec_start = Instant::now();
    let sec_output = Command::new(exe)
        .arg("--no-tray")
        .arg("--db-path")
        .arg(&db_path)
        .arg("--log-dir")
        .arg(&log_dir)
        .arg("--pipe-name")
        .arg(&pipe_name)
        .arg("--mutex-name")
        .arg(&mutex_name)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()?;
    let sec_elapsed = sec_start.elapsed();
    println!(
        "EC-05 secondary instance exit={:?} elapsed={:.2}ms",
        sec_output.status,
        sec_elapsed.as_secs_f64() * 1_000.0
    );
    assert!(
        sec_output.status.success(),
        "secondary instance should exit 0, got {:?}",
        sec_output.status
    );
    assert!(
        sec_elapsed < Duration::from_secs(2),
        "secondary instance should exit in <2s, took {sec_elapsed:?}"
    );

    // Primary must still be healthy and responsive.
    let status = NamedPipeClient::send(
        &pipe_name,
        IpcRequest::GetEngineStatus,
        Duration::from_secs(2),
    )?;
    assert!(matches!(status, IpcResponse::Status(_)));

    // Cleanly shut down primary.
    let ack = NamedPipeClient::send(&pipe_name, IpcRequest::Shutdown, Duration::from_secs(2))?;
    assert_eq!(ack, IpcResponse::Ack);

    let primary_out = primary.wait_with_output()?;
    assert!(
        primary_out.status.success(),
        "primary engine should exit 0, got {:?}",
        primary_out.status
    );
    Ok(())
}

#[test]
#[allow(clippy::too_many_lines)]
fn nfr_ipc_soak_50_cycles_latency_and_stability() -> TestResult {
    let dir = tempdir()?;
    let db_path = dir.path().join("soak50.db");
    let log_dir = dir.path().join("logs");
    let pipe_name = format!(r"\\.\pipe\aerowall_soak50_{}", Uuid::new_v4());
    let mutex_name = format!(r"Local\AeroWall_Soak50_Mutex_{}", Uuid::new_v4());

    let exe = env!("CARGO_BIN_EXE_aerowall-engine");
    let mut child = Command::new(exe)
        .arg("--no-tray")
        .arg("--weather-preview")
        .arg("storm")
        .arg("--db-path")
        .arg(&db_path)
        .arg("--log-dir")
        .arg(&log_dir)
        .arg("--pipe-name")
        .arg(&pipe_name)
        .arg("--mutex-name")
        .arg(&mutex_name)
        .arg("--smoke-exit-after-ms")
        .arg("20000")
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()?;

    if wait_for_engine_ping(&pipe_name, Duration::from_secs(10)).is_none() {
        let _ = child.kill();
        let out = child.wait_with_output()?;
        return Err(format!(
            "engine did not start for soak test:\n{}",
            String::from_utf8_lossy(&out.stderr)
        )
        .into());
    }

    let timeout = Duration::from_secs(2);
    let mut latencies_us: Vec<u128> = Vec::with_capacity(50);

    for i in 0_u32..50 {
        let req = match i % 6 {
            0 => IpcRequest::EnterEditMode { monitor_id: None },
            1 => {
                #[allow(clippy::cast_precision_loss)]
                let frac = (i as f32) / 50.0;
                IpcRequest::ApplyLiveWeatherOverride(WeatherOverride {
                    cloud_density: frac,
                    rain_intensity: frac,
                    fog_level: frac * 0.5,
                    sky_tint: "#3B5998".to_owned(),
                    ..WeatherOverride::default()
                })
            }
            2 => {
                #[allow(clippy::cast_precision_loss)]
                let pos = 0.2 + (i as f32) * 0.01;
                IpcRequest::ApplyLiveWidgetLayout(WidgetLayout {
                    widget_id: "00000000-0000-4000-8000-000000000011".to_owned(),
                    preset_id: "00000000-0000-4000-8000-000000000001".to_owned(),
                    widget_type: WidgetType::Clock,
                    enabled: true,
                    pos_x_pct: pos.clamp(0.1, 0.9),
                    pos_y_pct: 0.3,
                    anchor: WidgetAnchor::Center,
                    font_family: "Segoe UI".to_owned(),
                    font_size: 72,
                    font_weight: 600,
                    text_align: TextAlign::Center,
                    color_hex: "#FFFFFF".to_owned(),
                    opacity: 0.95,
                    shadow_enabled: true,
                    shadow_color: "#000000".to_owned(),
                    time_format: TimeFormat::H24,
                    show_seconds: true,
                    date_format: "%A, %d %B".to_owned(),
                    temp_unit: TempUnit::C,
                })
            }
            3 => IpcRequest::GetEngineStatus,
            4 => IpcRequest::ExitEditMode {
                commit_reload: false,
            },
            _ => IpcRequest::SetPaused(i % 2 == 0),
        };

        let t0 = Instant::now();
        let resp = NamedPipeClient::send(&pipe_name, req, timeout)?;
        latencies_us.push(t0.elapsed().as_micros());
        assert!(
            !matches!(resp, IpcResponse::Error { .. }),
            "unexpected IPC error on cycle {i}: {resp:?}"
        );
    }

    latencies_us.sort_unstable();
    let sum: u128 = latencies_us.iter().sum();
    #[allow(clippy::cast_precision_loss)]
    let avg_ms = (sum as f64 / latencies_us.len() as f64) / 1_000.0;
    #[allow(clippy::cast_precision_loss)]
    let p95_ms = latencies_us[(latencies_us.len() * 95) / 100] as f64 / 1_000.0;

    println!("50-cycle live IPC soak: avg={avg_ms:.2}ms, p95={p95_ms:.2}ms");
    assert!(avg_ms < 50.0, "expected avg IPC < 50ms, got {avg_ms:.2}ms");

    let ack = NamedPipeClient::send(&pipe_name, IpcRequest::Shutdown, timeout)?;
    assert_eq!(ack, IpcResponse::Ack);

    let out = child.wait_with_output()?;
    let stderr = String::from_utf8_lossy(&out.stderr);
    println!("=== soak50 stderr ===\n{stderr}");
    assert!(
        out.status.success(),
        "expected exit code 0 after 50-cycle soak, got {:?}",
        out.status
    );

    Ok(())
}
