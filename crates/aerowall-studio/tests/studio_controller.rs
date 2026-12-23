//! Comprehensive integration tests for `aerowall-studio`:
//! - `GeocodingDebouncer` (`400 ms`, `>= 2` chars) + offline local mock HTTP Vietnamese UTF-8 test
//! - `StudioController` Preset CRUD, last-preset guard, `.awpreset`/TOML/Base64 import/export & error rejection
//! - WCAG contrast ratio verification (`NFR-USE-01`)
//! - Live `StudioIpcClient` Named Pipe coalescing (`< 50 ms`) & clean worker shutdown (`< 300 ms`)

#![allow(clippy::expect_used, clippy::unwrap_used)]

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use aerowall_core::ipc::{EngineRuntimeState, EngineStatusSnapshot, IpcRequest, IpcResponse};
use aerowall_core::models::{WeatherMode, WeatherOverride, WhitelistMatchRule};
use aerowall_core::preset_codec::PRESET_BASE64_PREFIX;
use aerowall_core::weather::GeocodingCandidate;
use aerowall_studio::config::StudioConfig;
use aerowall_studio::controller::{
    DEBOUNCE_SAVE_DELAY, StudioController, compute_hex_contrast_ratio, is_low_contrast,
};
use aerowall_studio::geocoding::{GeocodingClient, GeocodingDebouncer, GeocodingWorker};
use aerowall_studio::ipc_client::StudioIpcClient;
use aerowall_win32::ipc::{NamedPipeServer, request_shutdown};
use tempfile::tempdir;
use uuid::Uuid;

#[test]
fn geocoding_debouncer_enforces_400ms_and_mock_http_parses_vietnamese_utf8() {
    let mut debouncer = GeocodingDebouncer::new();
    let t0 = Instant::now();

    // Too short (< 2 chars) must not dispatch even after 500ms.
    debouncer.on_input_changed("H", t0);
    assert_eq!(debouncer.poll_ready(t0 + Duration::from_millis(500)), None);

    // Valid Vietnamese query must wait at least 400ms.
    let t1 = t0 + Duration::from_millis(600);
    debouncer.on_input_changed("Hà Nội", t1);
    assert_eq!(debouncer.poll_ready(t1 + Duration::from_millis(399)), None);
    assert_eq!(
        debouncer.poll_ready(t1 + Duration::from_millis(400)),
        Some("Hà Nội".to_owned())
    );
    // Re-entering identical query does not re-dispatch redundantly.
    let t2 = t1 + Duration::from_millis(900);
    debouncer.on_input_changed("Hà Nội", t2);
    assert_eq!(debouncer.poll_ready(t2 + Duration::from_millis(450)), None);

    // Deterministic local mock HTTP server returning Vietnamese UTF-8 cities.
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock listener");
    let addr = listener.local_addr().expect("local_addr");
    let server_thread = thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut req_buf = [0_u8; 1024];
            let _ = stream.read(&mut req_buf);
            let body = r#"{"results":[{"name":"Hà Nội","country":"Vietnam","admin1":"Hà Nội","latitude":21.0285,"longitude":105.8542,"timezone":"Asia/Bangkok"},{"name":"Đà Nẵng","country":"Vietnam","admin1":"Đà Nẵng","latitude":16.0544,"longitude":108.2022,"timezone":"Asia/Bangkok"}]}"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(resp.as_bytes());
        }
    });

    let client =
        GeocodingClient::with_loopback_endpoint_for_test(format!("http://{addr}/v1/search"))
            .expect("mock client");
    let mut worker = GeocodingWorker::start(client).expect("start worker");
    worker.submit_query("Hà Nội".to_owned());

    let deadline = Instant::now() + Duration::from_secs(3);
    let results = loop {
        let st = worker.state();
        if !st.searching && st.last_query.is_some() {
            assert_eq!(st.error, None);
            break st.results;
        }
        assert!(Instant::now() < deadline, "geocoding worker timed out");
        thread::sleep(Duration::from_millis(15));
    };

    assert_eq!(results.len(), 2);
    assert_eq!(results[0].name, "Hà Nội");
    assert_eq!(results[1].name, "Đà Nẵng");

    worker.stop_and_join();
    let _ = server_thread.join();
}

#[test]
fn controller_preset_crud_awpreset_toml_base64_and_error_rejection() {
    let dir = tempdir().expect("tempdir");
    let db_path = dir.path().join("studio_ctrl.db");
    let mut ctrl = StudioController::open(&db_path).expect("open controller");

    // 1. Seeded default preset exists; deleting the last preset must fail.
    assert_eq!(ctrl.presets.len(), 1);
    let initial_id = ctrl.presets[0].preset_id.clone();
    assert!(ctrl.delete_preset(&initial_id).is_err());

    // 2. Create, Duplicate, Rename, Set Default, Delete.
    let created = ctrl.create_preset("Tokyo Rain").expect("create_preset");
    assert_eq!(ctrl.presets.len(), 2);
    assert_eq!(ctrl.active_bundle.preset.preset_id, created.preset_id);

    let duplicated = ctrl
        .duplicate_preset(&created.preset_id, "Tokyo Rain Copy")
        .expect("duplicate_preset");
    assert_eq!(ctrl.presets.len(), 3);

    ctrl.rename_preset(&duplicated.preset_id, "Kyoto Mist")
        .expect("rename_preset");
    assert_eq!(ctrl.active_bundle.preset.name, "Kyoto Mist");

    ctrl.set_default_preset(&created.preset_id)
        .expect("set_default_preset");
    assert!(
        ctrl.presets
            .iter()
            .any(|p| p.preset_id == created.preset_id && p.is_default)
    );

    // 3. Debounced override save flushes after 300ms.
    ctrl.active_bundle.weather_override.rain_intensity = 0.65;
    let t0 = Instant::now();
    ctrl.mark_override_dirty(t0);
    assert!(
        !ctrl
            .flush_due_saves(t0 + Duration::from_millis(100))
            .expect("flush")
    );
    assert!(
        ctrl.flush_due_saves(t0 + DEBOUNCE_SAVE_DELAY)
            .expect("flush due")
    );

    // 4. Export & Import `.awpreset` (JSON) and `.toml` atomically.
    let json_path = dir.path().join("kyoto.awpreset");
    let toml_path = dir.path().join("kyoto.toml");
    let active_id = ctrl.active_bundle.preset.preset_id.clone();
    ctrl.export_preset_to_file(&active_id, &json_path)
        .expect("export json");
    ctrl.export_preset_to_file(&active_id, &toml_path)
        .expect("export toml");

    let imported_json = ctrl
        .import_preset_from_file(&json_path)
        .expect("import json");
    assert_ne!(imported_json.preset_id, active_id);
    assert_eq!(imported_json.name, "Kyoto Mist");

    let imported_toml = ctrl
        .import_preset_from_file(&toml_path)
        .expect("import toml");
    assert_ne!(imported_toml.preset_id, imported_json.preset_id);

    // 5. Base64 share string (`AWP1:...`) round-trip & malformed/future-version rejection.
    let share_code = ctrl
        .export_preset_base64(&imported_toml.preset_id)
        .expect("export base64");
    assert!(share_code.starts_with(PRESET_BASE64_PREFIX));
    let imported_b64 = ctrl
        .import_preset_base64(&share_code)
        .expect("import base64");
    assert_eq!(imported_b64.name, "Kyoto Mist");

    assert!(ctrl.import_preset_base64("BAD_PREFIX:abc").is_err());
    assert!(ctrl.import_preset_base64("AWP1:!!!not-base64!!!").is_err());

    let future_json_path = dir.path().join("future.awpreset");
    std::fs::write(
        &future_json_path,
        r#"{"schema_version":99,"preset":{"preset_id":"x","name":"Future","art_style":"MINIMAL_ATMOSPHERE","weather_mode":"REALTIME","bg_image_path":null,"bg_fit_mode":"FILL","is_default":false,"created_at":"2026-01-01T00:00:00Z","updated_at":"2026-01-01T00:00:00Z"}}"#,
    )
    .expect("write future preset");
    assert!(ctrl.import_preset_from_file(&future_json_path).is_err());

    // 6. Whitelist CRUD + Geocoding candidate selection.
    let wl_id = ctrl
        .add_whitelist_entry("spotify.exe", WhitelistMatchRule::Exact)
        .expect("add whitelist");
    assert_eq!(ctrl.whitelist.len(), 1);
    ctrl.remove_whitelist_entry(wl_id)
        .expect("remove whitelist");
    assert_eq!(ctrl.whitelist.len(), 0);

    let loc = ctrl
        .select_geocoding_candidate(&GeocodingCandidate {
            name: "Hà Nội".to_owned(),
            country: Some("Vietnam".to_owned()),
            admin1: Some("Hà Nội".to_owned()),
            latitude: 21.0285,
            longitude: 105.8542,
            timezone: Some("Asia/Bangkok".to_owned()),
        })
        .expect("select location");
    assert!(loc.city_name.contains("Hà Nội"));
    assert_eq!(ctrl.settings.active_location_id, Some(loc.location_id));

    // Delete works when > 1 preset exists.
    ctrl.delete_preset(&imported_b64.preset_id)
        .expect("delete preset");
}

#[test]
fn wcag_contrast_ratio_detects_high_and_low_contrast_pairs() {
    let high = compute_hex_contrast_ratio("#FFFFFF", "#101828").expect("valid hex");
    assert!(high > 15.0, "expected >15:1 contrast, got {high}");
    assert!(!is_low_contrast("#FFFFFF", "#101828"));

    let low = compute_hex_contrast_ratio("#888888", "#909090").expect("valid hex");
    assert!(low < 1.5, "expected <1.5:1 contrast, got {low}");
    assert!(is_low_contrast("#888888", "#909090"));
}

#[test]
fn ipc_client_coalesces_slider_burst_under_50ms_and_shuts_down_cleanly() {
    let pipe_name = format!(r"\\.\pipe\aerowall_studio_ipc_test_{}", Uuid::new_v4());
    let server = Arc::new(NamedPipeServer::bind(&pipe_name).expect("bind pipe server"));
    let shutdown = Arc::new(AtomicBool::new(false));
    let received_count = Arc::new(AtomicUsize::new(0));
    let last_cloud = Arc::new(Mutex::new(0.0_f32));

    let srv_bg = Arc::clone(&server);
    let shut_bg = Arc::clone(&shutdown);
    let cnt_bg = Arc::clone(&received_count);
    let cloud_bg = Arc::clone(&last_cloud);

    let srv_thread = thread::spawn(move || {
        let _ = srv_bg.serve_until_stopped(&shut_bg, move |req| match req {
            IpcRequest::GetEngineStatus => IpcResponse::Status(EngineStatusSnapshot {
                state: EngineRuntimeState::ActiveRender,
                active_preset_id: Some("preset-1".to_owned()),
                target_fps: 60,
                weather_mode: WeatherMode::Override,
                paused_by_user: false,
                paused_by_fullscreen: false,
                on_battery: false,
            }),
            IpcRequest::ApplyLiveWeatherOverride(ov) => {
                cnt_bg.fetch_add(1, Ordering::AcqRel);
                if let Ok(mut g) = cloud_bg.lock() {
                    *g = ov.cloud_density;
                }
                IpcResponse::Ack
            }
            _ => IpcResponse::Ack,
        });
    });

    let mut client = StudioIpcClient::start(&pipe_name).expect("start StudioIpcClient");

    // Wait briefly for initial status poll to connect.
    let connect_deadline = Instant::now() + Duration::from_secs(2);
    while !client.status().connected {
        assert!(
            Instant::now() < connect_deadline,
            "IPC client did not connect"
        );
        thread::sleep(Duration::from_millis(10));
    }

    // Burst 20 rapid slider updates and measure arrival of the final value (1.0).
    let burst_start = Instant::now();
    for step in 1..=20 {
        #[allow(clippy::cast_precision_loss)]
        let density = (step as f32) / 20.0;
        client.send_live_weather(WeatherOverride {
            cloud_density: density,
            ..WeatherOverride::default()
        });
    }

    let arrival_deadline = Instant::now() + Duration::from_secs(2);
    let elapsed = loop {
        if let Ok(val) = last_cloud.lock()
            && (*val - 1.0).abs() < 1e-4
        {
            break burst_start.elapsed();
        }
        assert!(
            Instant::now() < arrival_deadline,
            "final coalesced weather value did not arrive"
        );
        thread::sleep(Duration::from_millis(2));
    };

    let delivered = received_count.load(Ordering::Acquire);
    println!(
        "Coalescing IPC burst: 20 drags delivered in {delivered} pipe calls, final latency={:.2}ms",
        elapsed.as_secs_f64() * 1_000.0
    );
    assert!(
        elapsed < Duration::from_millis(50),
        "expected <50ms coalesced delivery, took {elapsed:?}"
    );

    let stop_start = Instant::now();
    client.stop_and_join();
    let stop_elapsed = stop_start.elapsed();
    assert!(
        stop_elapsed < Duration::from_millis(300),
        "expected <300ms IPC worker shutdown, took {stop_elapsed:?}"
    );

    request_shutdown(&shutdown);
    server.signal_stop();
    let _ = srv_thread.join();
}

#[test]
fn cli_config_parses_edit_layout_and_smoke_flags() {
    let args: Vec<String> = [
        "--db-path",
        r"C:\Temp\test.db",
        "--pipe-name",
        r"\\.\pipe\custom_pipe",
        "--mutex-name",
        r"Local\CustomMutex",
        "--edit-layout",
        "--smoke-exit-after-ms",
        "1800",
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();

    let cfg = StudioConfig::parse_args(&args).expect("parse_args");
    assert_eq!(cfg.pipe_name, r"\\.\pipe\custom_pipe");
    assert_eq!(cfg.mutex_name, r"Local\CustomMutex");
    assert!(cfg.edit_layout);
    assert_eq!(cfg.smoke_exit_after_ms, Some(1800));

    // Verify HOTFIX-1.0.1 locked dark theme visuals (dark slate panel + light text).
    let visuals = aerowall_studio::ui::theme::build_dark_visuals();
    assert!(visuals.dark_mode);
    assert_eq!(visuals.panel_fill, aerowall_studio::ui::theme::PANEL_BG);
    assert_eq!(
        visuals.override_text_color,
        Some(aerowall_studio::ui::theme::TEXT_PRIMARY)
    );
    assert!(
        visuals.panel_fill.r() < 40 && visuals.panel_fill.g() < 40 && visuals.panel_fill.b() < 50
    );
    assert!(visuals.widgets.noninteractive.fg_stroke.color.r() > 200);
}

#[test]
fn widget_position_presets_produce_validated_safe_area_coordinates() {
    use aerowall_studio::controller::{WidgetPositionPreset, apply_widget_position_preset};

    let dir = tempdir().expect("tempdir");
    let db_path = dir.path().join("presets_pos.db");
    let mut ctrl = StudioController::open(&db_path).expect("open controller");
    assert_ne!(ctrl.active_bundle.widgets.len(), 0);

    let mut widget = ctrl.active_bundle.widgets[0].clone();
    for preset in WidgetPositionPreset::ALL {
        apply_widget_position_preset(&mut widget, preset);
        assert!(
            widget.validate().is_ok(),
            "preset {preset:?} must produce valid widget coordinates"
        );
        assert!((0.05..=0.95).contains(&widget.pos_x_pct));
        assert!((0.08..=0.90).contains(&widget.pos_y_pct));
    }

    // Verify 1-click hide/show persists cleanly through StudioController.
    for w in &mut ctrl.active_bundle.widgets {
        w.enabled = false;
    }
    let ids: Vec<String> = ctrl
        .active_bundle
        .widgets
        .iter()
        .map(|w| w.widget_id.clone())
        .collect();
    let now = Instant::now();
    for id in ids {
        ctrl.mark_widget_dirty(&id, now);
    }
    ctrl.flush_all_pending_saves().expect("flush widget hides");

    let reopened = StudioController::open(&db_path).expect("reopen controller");
    assert!(reopened.active_bundle.widgets.iter().all(|w| !w.enabled));
}
