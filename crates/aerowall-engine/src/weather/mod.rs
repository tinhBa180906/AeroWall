//! Real-time Open-Meteo HTTPS client and Condvar-driven background sync worker.

pub mod client;
pub mod worker;

pub use client::{
    OPEN_METEO_FORECAST_URL, OPEN_METEO_GEOCODING_URL, OPEN_METEO_TIMEOUT, OpenMeteoClient,
    WeatherError,
};
pub use worker::{WeatherSyncWorker, WeatherWakeHandle};
