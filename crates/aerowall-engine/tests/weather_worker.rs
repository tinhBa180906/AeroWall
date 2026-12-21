//! Deterministic offline integration tests for `OpenMeteoClient` and `WeatherSyncWorker`
//! using an in-process local `TcpListener` mock HTTP server on `127.0.0.1:0`.

use std::error::Error;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use aerowall_core::db::Storage;
use aerowall_core::models::{LocationCache, WeatherMode, WeatherOverride};
use aerowall_engine::state::EngineState;
use aerowall_engine::weather::{OpenMeteoClient, WeatherError, WeatherSyncWorker};
use chrono::Utc;
use tempfile::tempdir;

type TestResult = Result<(), Box<dyn Error>>;
type CapturedRequests = Arc<Mutex<Vec<String>>>;

/// Spawns a single-shot or multi-request local HTTP mock server on `127.0.0.1:0`.
fn spawn_mock_http_server(
    status_line: &'static str,
    body: &'static str,
    max_requests: usize,
) -> Result<(String, CapturedRequests), Box<dyn Error>> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let addr = listener.local_addr()?;
    let captured = Arc::new(Mutex::new(Vec::new()));
    let captured_bg = Arc::clone(&captured);

    thread::spawn(move || {
        for _ in 0..max_requests {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
            let mut buf = [0_u8; 4096];
            let n = stream.read(&mut buf).unwrap_or(0);
            let req_text = String::from_utf8_lossy(&buf[..n]).to_string();
            if let Ok(mut guard) = captured_bg.lock() {
                guard.push(req_text);
            }
            let response = format!(
                "HTTP/1.1 {status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.flush();
        }
    });

    Ok((format!("http://{addr}"), captured))
}

#[test]
fn geocoding_handles_vietnamese_utf8_and_forecast_parses_malformed_safely() -> TestResult {
    let geo_json = r#"{
        "results": [
            {
                "name": "Hanoi",
                "country": "Vietnam",
                "admin1": "Hanoi",
                "latitude": 21.0285,
                "longitude": 105.8542,
                "timezone": "Asia/Bangkok"
            }
        ]
    }"#;
    let (geo_base, captured) = spawn_mock_http_server("200 OK", geo_json, 1)?;
    let (bad_base, _) = spawn_mock_http_server("200 OK", "{invalid json", 1)?;

    let client = OpenMeteoClient::with_local_test_endpoints(
        format!("{bad_base}/v1/forecast"),
        format!("{geo_base}/v1/search"),
        Duration::from_secs(2),
    )?;

    // Reject < 2 char query locally without hitting network
    assert!(matches!(
        client.search_locations("a", 5),
        Err(WeatherError::Validation(_))
    ));

    // UTF-8 Vietnamese query succeeds
    let results = client.search_locations("Hà Nội", 5)?;
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].name, "Hanoi");
    assert_eq!(results[0].country.as_deref(), Some("Vietnam"));
    let reqs = captured.lock().map_err(|_| "lock poisoned")?;
    assert_eq!(reqs.len(), 1);
    assert!(
        reqs[0].contains("name=H%C3%A0+N%E1%BB%99i")
            || reqs[0].contains("name=H%C3%A0%20N%E1%BB%99i")
    );

    // Malformed forecast JSON returns WeatherError::Parse without panicking (UC-01 E2)
    let parse_err = client.fetch_current_weather(21.0285, 105.8542);
    assert!(matches!(parse_err, Err(WeatherError::Parse(_))));

    Ok(())
}

#[test]
fn worker_syncs_live_forecast_updates_sqlite_and_honors_mode_switch() -> TestResult {
    let forecast_json = r#"{
        "current": {
            "temperature_2m": 25.4,
            "weather_code": 63,
            "cloud_cover": 90.0,
            "rain": 3.5,
            "snowfall": 0.0,
            "wind_speed_10m": 18.0,
            "wind_direction_deg": 90.0,
            "wind_direction_10m": 90.0,
            "is_day": 1
        },
        "daily": {
            "sunrise": ["2026-12-22T06:25"],
            "sunset": ["2026-12-22T17:18"]
        }
    }"#;
    let (base_url, _) = spawn_mock_http_server("200 OK", forecast_json, 2)?;

    let dir = tempdir()?;
    let db_path = dir.path().join("weather.db");
    {
        let storage = Storage::open(&db_path)?;
        let loc_id = storage.upsert_location_cache(&LocationCache {
            location_id: 0,
            city_name: "Hanoi".to_owned(),
            latitude: 21.0285,
            longitude: 105.8542,
            wmo_code: 0,
            temp_c: 20.0,
            wind_kph: 5.0,
            sunrise: "06:00".to_owned(),
            sunset: "18:00".to_owned(),
            fetched_at: Utc::now().to_rfc3339(),
        })?;
        let mut settings = storage.get_settings()?;
        settings.active_location_id = Some(loc_id);
        storage.update_settings(&settings)?;
    }

    let state = Arc::new(Mutex::new(EngineState::load_from_db(
        db_path.clone(),
        None,
    )?));
    let updated_flag = Arc::new(AtomicBool::new(false));
    let updated_bg = Arc::clone(&updated_flag);

    let client = OpenMeteoClient::with_local_test_endpoints(
        format!("{base_url}/v1/forecast"),
        format!("{base_url}/v1/search"),
        Duration::from_secs(2),
    )?;

    let mut worker = WeatherSyncWorker::start(client, Arc::clone(&state), move || {
        updated_bg.store(true, Ordering::Release);
    })?;

    // Wait up to 3s for worker to fetch live WMO 63 (Moderate Rain)
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if let Ok(guard) = state.lock()
            && guard.live_weather_reading.is_some()
        {
            break;
        }
        thread::sleep(Duration::from_millis(25));
    }

    assert!(updated_flag.load(Ordering::Acquire));

    {
        let mut guard = state.lock().map_err(|_| "lock poisoned")?;
        // In WeatherMode::Realtime, resolved params must reflect live WMO 63 (rain)
        assert_eq!(
            guard.active_bundle.preset.weather_mode,
            WeatherMode::Realtime
        );
        let live_params = guard.effective_weather_params();
        assert!(live_params.rain_intensity >= 0.65);
        assert_eq!(live_params.condition_label, "Moderate Rain");

        let (sr, ss) = guard.active_sunrise_sunset_minutes();
        assert_eq!(sr, Some(385.0)); // 06:25
        assert_eq!(ss, Some(1038.0)); // 17:18

        // Switch to WeatherMode::Override -> must immediately return manual sliders
        guard.apply_live_weather(WeatherOverride {
            rain_intensity: 0.0,
            snow_intensity: 0.85,
            sky_tint: "#AABBCC".to_owned(),
            ..WeatherOverride::default()
        });
        let ov_params = guard.effective_weather_params();
        assert!((ov_params.snow_intensity - 0.85).abs() < f32::EPSILON);
        assert_eq!(ov_params.sky_tint, "#AABBCC");
    }

    // Verify SQLite location_cache was persisted with updated WMO 63
    let storage = Storage::open(&db_path)?;
    let persisted = storage
        .get_active_location()?
        .ok_or("expected active location in SQLite")?;
    assert_eq!(persisted.wmo_code, 63);
    assert!((persisted.temp_c - 25.4).abs() < 0.1);

    // Clean shutdown must finish in < 500 ms
    let stop_start = Instant::now();
    worker.stop_and_join();
    assert!(
        stop_start.elapsed() < Duration::from_millis(500),
        "weather worker shutdown took {:?}",
        stop_start.elapsed()
    );

    Ok(())
}

#[test]
fn worker_falls_back_to_fresh_sqlite_cache_on_http_500_and_advances_backoff() -> TestResult {
    let (err_base, _) = spawn_mock_http_server("500 Internal Server Error", "upstream error", 2)?;

    let dir = tempdir()?;
    let db_path = dir.path().join("offline_fallback.db");
    {
        let storage = Storage::open(&db_path)?;
        let loc_id = storage.upsert_location_cache(&LocationCache {
            location_id: 0,
            city_name: "Da Nang".to_owned(),
            latitude: 16.0544,
            longitude: 108.2022,
            wmo_code: 45, // Fog cached < 6h ago
            temp_c: 23.0,
            wind_kph: 10.0,
            sunrise: "06:10".to_owned(),
            sunset: "17:30".to_owned(),
            fetched_at: Utc::now().to_rfc3339(),
        })?;
        let mut settings = storage.get_settings()?;
        settings.active_location_id = Some(loc_id);
        storage.update_settings(&settings)?;
    }

    let state = Arc::new(Mutex::new(EngineState::load_from_db(db_path, None)?));
    let client = OpenMeteoClient::with_local_test_endpoints(
        format!("{err_base}/v1/forecast"),
        format!("{err_base}/v1/search"),
        Duration::from_secs(2),
    )?;

    let mut worker = WeatherSyncWorker::start(client, Arc::clone(&state), || {})?;
    let wake = worker.wake_handle();

    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline && wake.consecutive_failures() == 0 {
        thread::sleep(Duration::from_millis(25));
    }

    assert!(
        wake.consecutive_failures() >= 1,
        "expected backoff failure counter to advance on HTTP 500"
    );

    // Fresh offline SQLite cache (WMO 45 Fog) must remain active
    {
        let guard = state.lock().map_err(|_| "lock poisoned")?;
        let params = guard.effective_weather_params();
        assert!(params.fog_level >= 0.75);
        assert_eq!(params.condition_label, "Fog");
    }

    let stop_start = Instant::now();
    worker.stop_and_join();
    assert!(stop_start.elapsed() < Duration::from_millis(500));
    Ok(())
}
