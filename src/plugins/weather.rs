use crate::i18n::{self, Language};
use anyhow::{Context, Result};
use serde::Deserialize;

#[derive(Debug, Clone)]
pub struct WeatherState {
    pub city: String,
    pub temperature_c: Option<f32>,
    pub humidity_pct: Option<u8>,
    pub wind_kmh: Option<f32>,
    pub weather_code: Option<i32>,
    pub last_error: Option<String>,
}

impl Default for WeatherState {
    fn default() -> Self {
        Self {
            city: "Berlin".to_string(),
            temperature_c: None,
            humidity_pct: None,
            wind_kmh: None,
            weather_code: None,
            last_error: None,
        }
    }
}

impl WeatherState {
    pub fn condition_label(&self, lang: Language) -> String {
        let key = match self.weather_code {
            None => "weather_cond.loading",
            Some(code) => wmo_condition_key(code),
        };
        i18n::t(lang, key)
    }
}

#[derive(Deserialize)]
struct GeoResponse {
    results: Option<Vec<GeoItem>>,
}

#[derive(Deserialize)]
struct GeoItem {
    name: String,
    latitude: f64,
    longitude: f64,
}

#[derive(Deserialize)]
struct ForecastResponse {
    current: Option<CurrentWeather>,
}

#[derive(Deserialize)]
struct CurrentWeather {
    temperature_2m: f32,
    relative_humidity_2m: Option<f32>,
    wind_speed_10m: Option<f32>,
    weather_code: i32,
}

pub async fn fetch_weather(city: &str, lat: f64, lon: f64) -> Result<WeatherState> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .context("Failed to build HTTP client")?;

    let (resolved_name, lat, lon) = if !city.trim().is_empty() {
        match resolve_city(&client, city.trim()).await {
            Ok((name, la, lo)) => (name, la, lo),
            Err(_) => (city.trim().to_string(), lat, lon),
        }
    } else {
        ("Location".to_string(), lat, lon)
    };

    let url = format!(
        "https://api.open-meteo.com/v1/forecast?latitude={lat:.4}&longitude={lon:.4}&current=temperature_2m,relative_humidity_2m,wind_speed_10m,weather_code&timezone=auto"
    );

    let resp: ForecastResponse = client
        .get(&url)
        .send()
        .await
        .context("Open-Meteo request failed")?
        .error_for_status()
        .context("Open-Meteo returned HTTP error")?
        .json()
        .await
        .context("Failed to parse Open-Meteo response")?;

    let current = resp.current.context("Missing `current` in weather response")?;

    Ok(WeatherState {
        city: resolved_name,
        temperature_c: Some(current.temperature_2m),
        humidity_pct: current
            .relative_humidity_2m
            .map(|v| v.round().clamp(0.0, 100.0) as u8),
        wind_kmh: current.wind_speed_10m,
        weather_code: Some(current.weather_code),
        last_error: None,
    })
}

async fn resolve_city(client: &reqwest::Client, city: &str) -> Result<(String, f64, f64)> {
    let resp: GeoResponse = client
        .get("https://geocoding-api.open-meteo.com/v1/search")
        .query(&[("name", city), ("count", "1")])
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;

    let first = resp
        .results
        .and_then(|mut r| if r.is_empty() { None } else { Some(r.remove(0)) })
        .context("City not found")?;

    Ok((first.name, first.latitude, first.longitude))
}

fn wmo_condition_key(code: i32) -> &'static str {
    match code {
        0 => "weather_cond.clear",
        1 => "weather_cond.mostly_clear",
        2 => "weather_cond.partly_cloudy",
        3 => "weather_cond.overcast",
        45 | 48 => "weather_cond.fog",
        51 | 53 | 55 => "weather_cond.drizzle",
        56 | 57 => "weather_cond.freezing_drizzle",
        61 | 63 | 65 => "weather_cond.rain",
        66 | 67 => "weather_cond.freezing_rain",
        71 | 73 | 75 | 77 => "weather_cond.snow",
        80 | 81 | 82 => "weather_cond.showers",
        85 | 86 => "weather_cond.snow_showers",
        95 => "weather_cond.thunderstorm",
        96 | 99 => "weather_cond.heavy_thunderstorm",
        _ => "weather_cond.unknown",
    }
}
