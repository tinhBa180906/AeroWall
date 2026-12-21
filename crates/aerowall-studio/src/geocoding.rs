//! Open-Meteo Geocoding HTTPS client (`rustls`, TLS 1.2+) and `400 ms` debounced search worker
//! (`FR-WEATHER-01`, `GAP-07`, `NFR-SEC-01`).

use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use aerowall_core::weather::{GEOCODING_DEBOUNCE_MS, GeocodingCandidate, validate_geocoding_query};
use reqwest::blocking::Client;
use reqwest::tls::Version;
use serde::Deserialize;

/// Production HTTPS endpoint for Open-Meteo Geocoding API (`NFR-SEC-01`).
pub const OPEN_METEO_GEOCODING_URL: &str = "https://geocoding-api.open-meteo.com/v1/search";

const HTTP_TIMEOUT: Duration = Duration::from_secs(10);

/// Pure, deterministic `400 ms` debouncer for Open-Meteo Geocoding queries (`GAP-07`).
#[derive(Debug, Default)]
pub struct GeocodingDebouncer {
    pending_raw: Option<String>,
    last_edit_at: Option<Instant>,
    last_dispatched: Option<String>,
}

impl GeocodingDebouncer {
    /// Creates an empty debouncer.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            pending_raw: None,
            last_edit_at: None,
            last_dispatched: None,
        }
    }

    /// Records a new user keystroke in the city search box.
    pub fn on_input_changed(&mut self, raw: &str, now: Instant) {
        self.pending_raw = Some(raw.to_owned());
        self.last_edit_at = Some(now);
    }

    /// Returns `Some(validated_query)` once `>= 400 ms` (`GEOCODING_DEBOUNCE_MS`) have elapsed
    /// since the last keystroke and the query passes `validate_geocoding_query` (`>= 2` chars).
    pub fn poll_ready(&mut self, now: Instant) -> Option<String> {
        let edited_at = self.last_edit_at?;
        if now.saturating_duration_since(edited_at) < Duration::from_millis(GEOCODING_DEBOUNCE_MS) {
            return None;
        }

        let raw = self.pending_raw.take()?;
        self.last_edit_at = None;

        let Ok(validated) = validate_geocoding_query(&raw) else {
            return None;
        };

        if self.last_dispatched.as_deref() == Some(validated.as_str()) {
            return None;
        }

        self.last_dispatched = Some(validated.clone());
        Some(validated)
    }

    /// Resets debounce state (e.g., after selecting a city or clearing search).
    pub fn clear(&mut self) {
        self.pending_raw = None;
        self.last_edit_at = None;
        self.last_dispatched = None;
    }
}

/// Secure `reqwest::blocking` + `rustls` Open-Meteo Geocoding client.
#[derive(Debug, Clone)]
pub struct GeocodingClient {
    http: Client,
    endpoint: String,
}

impl GeocodingClient {
    /// Builds the production HTTPS-only client (`TLS >= 1.2`, `10 s` timeout).
    ///
    /// # Errors
    /// Returns an error if the `rustls` HTTP client cannot be initialized.
    pub fn new() -> anyhow::Result<Self> {
        let http = Client::builder()
            .https_only(true)
            .min_tls_version(Version::TLS_1_2)
            .timeout(HTTP_TIMEOUT)
            .user_agent(concat!("AeroWall-Studio/", env!("CARGO_PKG_VERSION")))
            .build()?;

        Ok(Self {
            http,
            endpoint: OPEN_METEO_GEOCODING_URL.to_owned(),
        })
    }

    /// Builds a client pointing to a custom local mock endpoint (`http://127.0.0.1:<port>`)
    /// strictly for deterministic offline integration tests.
    ///
    /// # Errors
    /// Returns an error if the HTTP client cannot be initialized or if the URL is not loopback.
    pub fn with_loopback_endpoint_for_test(endpoint: impl Into<String>) -> anyhow::Result<Self> {
        let endpoint = endpoint.into();
        if !endpoint.starts_with("http://127.0.0.1:") && !endpoint.starts_with("http://localhost:")
        {
            anyhow::bail!("test geocoding endpoint must be a localhost loopback URL");
        }
        let http = Client::builder()
            .timeout(Duration::from_secs(5))
            .user_agent("AeroWall-Studio-Test/0.1")
            .build()?;
        Ok(Self { http, endpoint })
    }

    /// Queries Open-Meteo Geocoding API for `query` (UTF-8 Vietnamese names supported).
    ///
    /// # Errors
    /// Returns a human-readable error message on validation, network, HTTP, or JSON failure.
    pub fn search(&self, query: &str, count: usize) -> Result<Vec<GeocodingCandidate>, String> {
        let clean = validate_geocoding_query(query).map_err(|e| e.to_string())?;
        let count_str = count.clamp(1, 20).to_string();

        let resp = self
            .http
            .get(&self.endpoint)
            .query(&[
                ("name", clean.as_str()),
                ("count", count_str.as_str()),
                ("language", "en"),
                ("format", "json"),
            ])
            .send()
            .map_err(|e| format!("network error: {e}"))?;

        if !resp.status().is_success() {
            return Err(format!("geocoding API returned HTTP {}", resp.status()));
        }

        let payload: OpenMeteoGeocodingResponse = resp
            .json()
            .map_err(|e| format!("failed parsing geocoding JSON: {e}"))?;

        let candidates = payload
            .results
            .unwrap_or_default()
            .into_iter()
            .filter(|r| {
                r.latitude.is_finite()
                    && (-90.0..=90.0).contains(&r.latitude)
                    && r.longitude.is_finite()
                    && (-180.0..=180.0).contains(&r.longitude)
                    && !r.name.trim().is_empty()
            })
            .map(|r| GeocodingCandidate {
                name: r.name,
                country: r.country,
                admin1: r.admin1,
                latitude: r.latitude,
                longitude: r.longitude,
                timezone: r.timezone,
            })
            .collect();

        Ok(candidates)
    }
}

#[derive(Debug, Deserialize)]
struct OpenMeteoGeocodingResponse {
    results: Option<Vec<RawGeocodingItem>>,
}

#[derive(Debug, Deserialize)]
struct RawGeocodingItem {
    name: String,
    country: Option<String>,
    admin1: Option<String>,
    latitude: f64,
    longitude: f64,
    timezone: Option<String>,
}

/// Observable state published by [`GeocodingWorker`] to the `egui` UI.
#[derive(Debug, Clone, Default)]
pub struct GeocodingWorkerState {
    /// `true` while an HTTPS search is in flight.
    pub searching: bool,
    /// Latest matching city candidates.
    pub results: Vec<GeocodingCandidate>,
    /// Last error message if the search failed.
    pub error: Option<String>,
    /// Last completed query string.
    pub last_query: Option<String>,
}

#[derive(Debug, Default)]
struct GeocodingQueue {
    next_query: Option<String>,
    shutdown: bool,
}

/// Non-blocking background thread executing coalesced Open-Meteo Geocoding searches.
#[derive(Debug)]
pub struct GeocodingWorker {
    queue: Arc<(Mutex<GeocodingQueue>, Condvar)>,
    state: Arc<Mutex<GeocodingWorkerState>>,
    worker: Option<JoinHandle<()>>,
}

impl GeocodingWorker {
    /// Spawns the background geocoding worker using `client`.
    ///
    /// # Errors
    /// Returns an error if the OS thread cannot be spawned.
    pub fn start(client: GeocodingClient) -> anyhow::Result<Self> {
        let queue = Arc::new((Mutex::new(GeocodingQueue::default()), Condvar::new()));
        let state = Arc::new(Mutex::new(GeocodingWorkerState::default()));

        let bg_queue = Arc::clone(&queue);
        let bg_state = Arc::clone(&state);

        let worker = thread::Builder::new()
            .name("aerowall-studio-geocoding".to_owned())
            .spawn(move || {
                geocoding_worker_loop(&client, &bg_queue, &bg_state);
            })?;

        Ok(Self {
            queue,
            state,
            worker: Some(worker),
        })
    }

    /// Submits a validated query to the background thread (overwrites any unsent older query).
    pub fn submit_query(&self, query: String) {
        if let Ok(mut st) = self.state.lock() {
            st.searching = true;
            st.error = None;
        }
        let (lock, cvar) = &*self.queue;
        if let Ok(mut q) = lock.lock() {
            q.next_query = Some(query);
            cvar.notify_one();
        }
    }

    /// Clears displayed results and errors.
    pub fn clear_results(&self) {
        if let Ok(mut st) = self.state.lock() {
            st.searching = false;
            st.results.clear();
            st.error = None;
            st.last_query = None;
        }
    }

    /// Returns a cloned snapshot of [`GeocodingWorkerState`].
    #[must_use]
    pub fn state(&self) -> GeocodingWorkerState {
        self.state
            .lock()
            .map_or_else(|_| GeocodingWorkerState::default(), |g| g.clone())
    }

    /// Signals the worker to exit and joins it cleanly.
    pub fn stop_and_join(&mut self) {
        let (lock, cvar) = &*self.queue;
        if let Ok(mut q) = lock.lock() {
            q.shutdown = true;
            cvar.notify_all();
        }
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for GeocodingWorker {
    fn drop(&mut self) {
        self.stop_and_join();
    }
}

fn geocoding_worker_loop(
    client: &GeocodingClient,
    queue: &Arc<(Mutex<GeocodingQueue>, Condvar)>,
    state: &Arc<Mutex<GeocodingWorkerState>>,
) {
    loop {
        let query = {
            let (lock, cvar) = &**queue;
            let Ok(mut guard) = lock.lock() else {
                break;
            };
            while !guard.shutdown && guard.next_query.is_none() {
                guard = match cvar.wait(guard) {
                    Ok(g) => g,
                    Err(_) => return,
                };
            }
            if guard.shutdown {
                break;
            }
            guard.next_query.take()
        };

        let Some(query) = query else {
            continue;
        };

        let result = client.search(&query, 8);
        if let Ok(mut st) = state.lock() {
            st.searching = false;
            st.last_query = Some(query);
            match result {
                Ok(candidates) => {
                    st.results = candidates;
                    st.error = None;
                }
                Err(err) => {
                    st.results.clear();
                    st.error = Some(err);
                }
            }
        }
    }
}
