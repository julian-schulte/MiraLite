use anyhow::{Context, Result};
use serde::Deserialize;

#[derive(Debug, Clone)]
pub struct WeatherState {
    pub city: String,
    pub temperature_c: Option<f32>,
    pub humidity_pct: Option<u8>,
    pub wind_kmh: Option<f32>,
    pub condition: String,
    pub last_error: Option<String>,
}

impl Default for WeatherState {
    fn default() -> Self {
        Self {
            city: "Berlin".to_string(),
            temperature_c: None,
            humidity_pct: None,
            wind_kmh: None,
            condition: "Lädt...".to_string(),
            last_error: None,
        }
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
        ("Standort".to_string(), lat, lon)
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
        humidity_pct: current.relative_humidity_2m.map(|v| v.round().clamp(0.0, 100.0) as u8),
        wind_kmh: current.wind_speed_10m,
        condition: wmo_to_german(current.weather_code).to_string(),
        last_error: None,
    })
}

async fn resolve_city(client: &reqwest::Client, city: &str) -> Result<(String, f64, f64)> {
    let resp: GeoResponse = client
        .get("https://geocoding-api.open-meteo.com/v1/search")
        .query(&[("name", city), ("count", "1"), ("language", "de")])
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

fn wmo_to_german(code: i32) -> &'static str {
    match code {
        0 => "Klar",
        1 => "Heiter",
        2 => "Leicht bewölkt",
        3 => "Bedeckt",
        45 | 48 => "Nebel",
        51 | 53 | 55 => "Nieselregen",
        56 | 57 => "Gefr. Niesel",
        61 | 63 | 65 => "Regen",
        66 | 67 => "Eisregen",
        71 | 73 | 75 | 77 => "Schnee",
        80 | 81 | 82 => "Schauer",
        85 | 86 => "Schneeschauer",
        95 => "Gewitter",
        96 | 99 => "Starkes Gewitter",
        _ => "Unbekannt",
    }
}
