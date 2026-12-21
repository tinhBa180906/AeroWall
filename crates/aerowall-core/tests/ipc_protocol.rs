//! Integration tests for `aerowall-core::ipc` message envelopes, framing bounds,
//! and payload validation.

use std::error::Error;
use std::io::Cursor;

use aerowall_core::error::CoreError;
use aerowall_core::ipc::{
    DEFAULT_PIPE_NAME, EngineRuntimeState, EngineStatusSnapshot, IPC_PROTOCOL_VERSION,
    IpcErrorCode, IpcRequest, IpcRequestEnvelope, IpcResponse, IpcResponseEnvelope,
    MAX_IPC_FRAME_BYTES, decode_frame_from_reader, encode_frame, validate_request_envelope,
};
use aerowall_core::models::{
    TempUnit, TextAlign, TimeFormat, WeatherMode, WeatherOverride, WidgetAnchor, WidgetLayout,
    WidgetType,
};

type TestResult = Result<(), Box<dyn Error>>;

fn sample_widget() -> WidgetLayout {
    WidgetLayout {
        widget_id: "widget-ipc-1".to_owned(),
        preset_id: "preset-ipc-1".to_owned(),
        widget_type: WidgetType::Clock,
        enabled: true,
        pos_x_pct: 0.5,
        pos_y_pct: 0.2,
        anchor: WidgetAnchor::Center,
        font_family: "Segoe UI".to_owned(),
        font_size: 72,
        font_weight: 400,
        text_align: TextAlign::Center,
        color_hex: "#FFFFFF".to_owned(),
        opacity: 0.95,
        shadow_enabled: true,
        shadow_color: "#000000".to_owned(),
        time_format: TimeFormat::H24,
        show_seconds: false,
        date_format: "%A, %B %d".to_owned(),
        temp_unit: TempUnit::C,
    }
}

#[test]
fn round_trips_every_ipc_request_and_response_variant() -> TestResult {
    assert_eq!(IPC_PROTOCOL_VERSION, 1);
    assert_eq!(DEFAULT_PIPE_NAME, r"\\.\pipe\aerowall_ipc_v1");

    let requests = vec![
        IpcRequest::Ping,
        IpcRequest::GetEngineStatus,
        IpcRequest::ReloadConfig,
        IpcRequest::ApplyLiveWeatherOverride(WeatherOverride::default()),
        IpcRequest::ApplyLiveWidgetLayout(sample_widget()),
        IpcRequest::SetActivePreset {
            preset_id: "00000000-0000-4000-8000-000000000001".to_owned(),
            monitor_id: Some("DISPLAY_1".to_owned()),
        },
        IpcRequest::EnterEditMode {
            monitor_id: Some("DISPLAY_1".to_owned()),
        },
        IpcRequest::ExitEditMode {
            commit_reload: true,
        },
        IpcRequest::SetPaused(true),
        IpcRequest::OpenStudio,
        IpcRequest::Shutdown,
    ];

    for (idx, req) in requests.into_iter().enumerate() {
        let env = IpcRequestEnvelope::new(idx as u64 + 1, req);
        validate_request_envelope(&env)?;
        let bytes = encode_frame(&env)?;
        let mut cursor = Cursor::new(bytes);
        let decoded: IpcRequestEnvelope = decode_frame_from_reader(&mut cursor)?;
        assert_eq!(decoded, env);
    }

    let responses = vec![
        IpcResponse::Pong {
            protocol_version: IPC_PROTOCOL_VERSION,
            engine_version: "0.1.0".to_owned(),
        },
        IpcResponse::Status(EngineStatusSnapshot {
            state: EngineRuntimeState::ActiveRender,
            active_preset_id: Some("00000000-0000-4000-8000-000000000001".to_owned()),
            target_fps: 60,
            weather_mode: WeatherMode::Realtime,
            paused_by_user: false,
            paused_by_fullscreen: false,
            on_battery: false,
        }),
        IpcResponse::Ack,
        IpcResponse::Error {
            code: IpcErrorCode::Validation,
            message: "bad field".to_owned(),
        },
    ];

    for (idx, resp) in responses.into_iter().enumerate() {
        let env = IpcResponseEnvelope::new(idx as u64 + 100, resp);
        let bytes = encode_frame(&env)?;
        let mut cursor = Cursor::new(bytes);
        let decoded: IpcResponseEnvelope = decode_frame_from_reader(&mut cursor)?;
        assert_eq!(decoded, env);
    }

    Ok(())
}

#[test]
fn rejects_zero_length_oversized_and_truncated_frames() {
    // Zero-length frame
    let mut zero_cursor = Cursor::new(0_u32.to_le_bytes());
    let zero_res: Result<IpcRequestEnvelope, _> = decode_frame_from_reader(&mut zero_cursor);
    assert!(matches!(zero_res, Err(CoreError::IpcFrame(_))));

    // Oversized frame header (MAX_IPC_FRAME_BYTES + 1) with NO payload bytes following:
    // verifies rejection happens BEFORE buffer allocation or reading.
    #[allow(clippy::cast_possible_truncation)]
    let oversized_len = (MAX_IPC_FRAME_BYTES + 1) as u32;
    let mut oversized_cursor = Cursor::new(oversized_len.to_le_bytes());
    let oversized_res: Result<IpcRequestEnvelope, _> =
        decode_frame_from_reader(&mut oversized_cursor);
    assert!(matches!(oversized_res, Err(CoreError::IpcFrame(_))));

    // Truncated payload (declares 50 bytes, only 4 bytes present)
    let mut truncated = Vec::new();
    truncated.extend_from_slice(&50_u32.to_le_bytes());
    truncated.extend_from_slice(b"{}ab");
    let mut trunc_cursor = Cursor::new(truncated);
    let trunc_res: Result<IpcRequestEnvelope, _> = decode_frame_from_reader(&mut trunc_cursor);
    assert!(matches!(trunc_res, Err(CoreError::IpcFrame(_))));
}

#[test]
fn rejects_protocol_mismatch_and_invalid_embedded_payloads() {
    // Mismatched protocol_version
    let bad_ver = IpcRequestEnvelope {
        protocol_version: 99,
        request_id: 1,
        payload: IpcRequest::Ping,
    };
    assert!(matches!(
        validate_request_envelope(&bad_ver),
        Err(CoreError::IpcProtocolVersion {
            expected: 1,
            actual: 99
        })
    ));

    // Invalid WeatherOverride (wind_angle = 90)
    let bad_weather = IpcRequestEnvelope::new(
        2,
        IpcRequest::ApplyLiveWeatherOverride(WeatherOverride {
            wind_angle: 90,
            ..WeatherOverride::default()
        }),
    );
    assert!(matches!(
        validate_request_envelope(&bad_weather),
        Err(CoreError::Validation(_))
    ));

    // Invalid WidgetLayout (opacity = 0.0)
    let mut bad_w = sample_widget();
    bad_w.opacity = 0.0;
    let bad_widget = IpcRequestEnvelope::new(3, IpcRequest::ApplyLiveWidgetLayout(bad_w));
    assert!(matches!(
        validate_request_envelope(&bad_widget),
        Err(CoreError::Validation(_))
    ));
}
