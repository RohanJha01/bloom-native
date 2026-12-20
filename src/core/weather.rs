//! Native WinHTTP weather client using Open-Meteo (forecast + geocoding)
//! and `ipapi.co` IP geolocation fallback with zero extra crate dependencies.

use std::ffi::c_void;

use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable,
    WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
    WinHttpSetTimeouts, INTERNET_DEFAULT_HTTPS_PORT, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
    WINHTTP_FLAG_SECURE, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
};

pub const DEFAULT_LAT: f64 = 28.6139;
pub const DEFAULT_LON: f64 = 77.2090;
pub const DEFAULT_CITY: &str = "New Delhi";
const MAX_BODY_BYTES: usize = 256 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WeatherKind {
    ClearDay,
    ClearNight,
    PartlyCloudy,
    Cloudy,
    Fog,
    Drizzle,
    Rain,
    Snow,
    Storm,
}

impl WeatherKind {
    pub fn as_str(self) -> &'static str {
        match self {
            WeatherKind::ClearDay => "clear-day",
            WeatherKind::ClearNight => "clear-night",
            WeatherKind::PartlyCloudy => "partly-cloudy",
            WeatherKind::Cloudy => "cloudy",
            WeatherKind::Fog => "fog",
            WeatherKind::Drizzle => "drizzle",
            WeatherKind::Rain => "rain",
            WeatherKind::Snow => "snow",
            WeatherKind::Storm => "storm",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "clear-day" | "clear" | "mostly clear" => Some(WeatherKind::ClearDay),
            "clear-night" => Some(WeatherKind::ClearNight),
            "partly-cloudy" | "partly cloudy" => Some(WeatherKind::PartlyCloudy),
            "cloudy" | "overcast" => Some(WeatherKind::Cloudy),
            "fog" | "foggy" => Some(WeatherKind::Fog),
            "drizzle" | "freezing drizzle" => Some(WeatherKind::Drizzle),
            "rain" | "rainy" | "rain showers" | "freezing rain" => Some(WeatherKind::Rain),
            "snow" | "snowy" | "snow showers" => Some(WeatherKind::Snow),
            "storm" | "stormy" | "thunderstorm" => Some(WeatherKind::Storm),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct WeatherData {
    pub temp_c: f64,
    pub kind: WeatherKind,
    pub city: String,
    pub lat: f64,
    pub lon: f64,
}

impl WeatherData {
    pub fn format_temp(&self, fahrenheit: bool) -> String {
        format_temperature_c(self.temp_c, fahrenheit)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CityResult {
    pub name: String,
    pub region: String,
    pub country: String,
    pub lat: f64,
    pub lon: f64,
}

impl CityResult {
    pub fn display_subtitle(&self) -> String {
        if !self.region.is_empty() && !self.country.is_empty() {
            format!("{}, {}", self.region, self.country)
        } else if !self.country.is_empty() {
            self.country.clone()
        } else {
            self.region.clone()
        }
    }
}

pub fn format_temperature_c(temp_c: f64, fahrenheit: bool) -> String {
    let val = if fahrenheit {
        temp_c * 9.0 / 5.0 + 32.0
    } else {
        temp_c
    };
    let rounded = val.round() as i32;
    if fahrenheit {
        format!("{rounded}°F")
    } else {
        format!("{rounded}°C")
    }
}

pub fn wmo_to_kind(code: i64, is_day: bool) -> WeatherKind {
    match code {
        0 | 1 => {
            if is_day {
                WeatherKind::ClearDay
            } else {
                WeatherKind::ClearNight
            }
        }
        2 => WeatherKind::PartlyCloudy,
        3 => WeatherKind::Cloudy,
        45 | 48 => WeatherKind::Fog,
        51 | 53 | 55 | 56 | 57 => WeatherKind::Drizzle,
        61 | 63 | 65 | 66 | 67 | 80..=82 => WeatherKind::Rain,
        71 | 73 | 75 | 77 | 85 | 86 => WeatherKind::Snow,
        95 | 96 | 99 => WeatherKind::Storm,
        _ => WeatherKind::PartlyCloudy,
    }
}

pub fn url_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            b' ' => out.push_str("%20"),
            other => {
                use std::fmt::Write;
                let _ = write!(&mut out, "%{other:02X}");
            }
        }
    }
    out
}

struct WinHttpHandle(*mut c_void);

impl WinHttpHandle {
    fn from_raw(ptr: *mut c_void, label: &str) -> Result<Self, String> {
        if ptr.is_null() {
            Err(format!("{label} returned null"))
        } else {
            Ok(Self(ptr))
        }
    }
}

impl Drop for WinHttpHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }
}

fn https_get_json(host: &str, path: &str) -> Result<serde_json::Value, String> {
    unsafe {
        let session = WinHttpHandle::from_raw(
            WinHttpOpen(
                w!("BloomNative/1.0"),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                PCWSTR::null(),
                PCWSTR::null(),
                0,
            ),
            "WinHttpOpen",
        )?;
        let _ = WinHttpSetTimeouts(session.0, 4000, 4000, 4000, 6000);

        let host_w = HSTRING::from(host);
        let connect = WinHttpHandle::from_raw(
            WinHttpConnect(session.0, &host_w, INTERNET_DEFAULT_HTTPS_PORT, 0),
            "WinHttpConnect",
        )?;

        let path_w = HSTRING::from(path);
        let request = WinHttpHandle::from_raw(
            WinHttpOpenRequest(
                connect.0,
                w!("GET"),
                &path_w,
                PCWSTR::null(),
                PCWSTR::null(),
                std::ptr::null(),
                WINHTTP_FLAG_SECURE,
            ),
            "WinHttpOpenRequest",
        )?;

        WinHttpSendRequest(request.0, None, None, 0, 0, 0)
            .map_err(|e| format!("WinHttpSendRequest failed: {e}"))?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut())
            .map_err(|e| format!("WinHttpReceiveResponse failed: {e}"))?;

        let mut status_code = 0u32;
        let mut status_size = std::mem::size_of::<u32>() as u32;
        let mut header_idx = 0u32;
        let _ = WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&mut status_code as *mut u32).cast()),
            &mut status_size,
            &mut header_idx,
        );
        if !(200..300).contains(&status_code) {
            return Err(format!("HTTP {status_code} from {host}"));
        }

        let mut body = Vec::new();
        loop {
            let mut avail = 0u32;
            WinHttpQueryDataAvailable(request.0, &mut avail)
                .map_err(|e| format!("WinHttpQueryDataAvailable failed: {e}"))?;
            if avail == 0 {
                break;
            }
            let remaining = MAX_BODY_BYTES.saturating_sub(body.len());
            if remaining == 0 {
                break;
            }
            let to_read = (avail as usize).min(remaining).min(16 * 1024);
            let mut buf = vec![0u8; to_read];
            let mut read = 0u32;
            WinHttpReadData(
                request.0,
                buf.as_mut_ptr().cast(),
                to_read as u32,
                &mut read,
            )
            .map_err(|e| format!("WinHttpReadData failed: {e}"))?;
            if read == 0 {
                break;
            }
            body.extend_from_slice(&buf[..read as usize]);
        }

        serde_json::from_slice(&body).map_err(|e| format!("JSON parse error: {e}"))
    }
}

fn resolve_ip_location() -> Option<(f64, f64, String)> {
    let val = https_get_json("ipapi.co", "/json/").ok()?;
    let lat = val.get("latitude").and_then(|v| v.as_f64())?;
    let lon = val.get("longitude").and_then(|v| v.as_f64())?;
    let city = val
        .get("city")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(DEFAULT_CITY)
        .to_string();
    Some((lat, lon, city))
}

pub fn fetch_weather(
    lat: Option<f64>,
    lon: Option<f64>,
    city: Option<&str>,
) -> Result<WeatherData, String> {
    let (resolved_lat, resolved_lon, resolved_city) = match (lat, lon) {
        (Some(la), Some(lo)) => (
            la,
            lo,
            city.filter(|s| !s.trim().is_empty())
                .unwrap_or(DEFAULT_CITY)
                .to_string(),
        ),
        _ => resolve_ip_location().unwrap_or((DEFAULT_LAT, DEFAULT_LON, DEFAULT_CITY.to_string())),
    };

    let path = format!(
        "/v1/forecast?latitude={resolved_lat:.4}&longitude={resolved_lon:.4}&current=temperature_2m,weather_code,is_day&timezone=auto"
    );
    let data = https_get_json("api.open-meteo.com", &path)?;
    let current = data
        .get("current")
        .ok_or_else(|| "Missing 'current' field in Open-Meteo response".to_string())?;
    let temp_c = current
        .get("temperature_2m")
        .and_then(|v| v.as_f64())
        .ok_or_else(|| "Missing 'temperature_2m' field".to_string())?;
    let code = current
        .get("weather_code")
        .and_then(|v| v.as_i64())
        .unwrap_or(2);
    let is_day = current
        .get("is_day")
        .and_then(|v| v.as_i64())
        .map(|d| d != 0)
        .unwrap_or(true);

    Ok(WeatherData {
        temp_c,
        kind: wmo_to_kind(code, is_day),
        city: resolved_city,
        lat: resolved_lat,
        lon: resolved_lon,
    })
}

pub fn search_cities(query: &str) -> Result<Vec<CityResult>, String> {
    let trimmed = query.trim();
    if trimmed.len() < 2 {
        return Ok(Vec::new());
    }
    let encoded = url_encode(trimmed);
    let path = format!("/v1/search?name={encoded}&count=5&language=en&format=json");
    let data = https_get_json("geocoding-api.open-meteo.com", &path)?;
    let Some(items) = data.get("results").and_then(|v| v.as_array()) else {
        return Ok(Vec::new());
    };
    let mut results = Vec::with_capacity(items.len());
    for item in items {
        let Some(name) = item.get("name").and_then(|v| v.as_str()) else {
            continue;
        };
        let Some(lat) = item.get("latitude").and_then(|v| v.as_f64()) else {
            continue;
        };
        let Some(lon) = item.get("longitude").and_then(|v| v.as_f64()) else {
            continue;
        };
        let region = item
            .get("admin1")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let country = item
            .get("country")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        results.push(CityResult {
            name: name.to_string(),
            region,
            country,
            lat,
            lon,
        });
    }
    Ok(results)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_wmo_codes_properly() {
        assert_eq!(wmo_to_kind(0, true), WeatherKind::ClearDay);
        assert_eq!(wmo_to_kind(0, false), WeatherKind::ClearNight);
        assert_eq!(wmo_to_kind(1, true), WeatherKind::ClearDay);
        assert_eq!(wmo_to_kind(2, true), WeatherKind::PartlyCloudy);
        assert_eq!(wmo_to_kind(3, false), WeatherKind::Cloudy);
        assert_eq!(wmo_to_kind(45, true), WeatherKind::Fog);
        assert_eq!(wmo_to_kind(53, true), WeatherKind::Drizzle);
        assert_eq!(wmo_to_kind(61, true), WeatherKind::Rain);
        assert_eq!(wmo_to_kind(80, true), WeatherKind::Rain);
        assert_eq!(wmo_to_kind(73, false), WeatherKind::Snow);
        assert_eq!(wmo_to_kind(95, true), WeatherKind::Storm);
        assert_eq!(wmo_to_kind(999, true), WeatherKind::PartlyCloudy);
    }

    #[test]
    fn formats_temperatures_in_c_and_f() {
        assert_eq!(format_temperature_c(19.2, false), "19°C");
        assert_eq!(format_temperature_c(0.0, true), "32°F");
        assert_eq!(format_temperature_c(25.0, true), "77°F");
        assert_eq!(format_temperature_c(-4.6, false), "-5°C");
    }

    #[test]
    fn encodes_city_queries() {
        assert_eq!(url_encode("New Delhi"), "New%20Delhi");
        assert_eq!(url_encode("São Paulo"), "S%C3%A3o%20Paulo");
        assert_eq!(url_encode("Tokyo-1"), "Tokyo-1");
    }

    #[test]
    fn round_trips_weather_kind_strings() {
        for kind in [
            WeatherKind::ClearDay,
            WeatherKind::ClearNight,
            WeatherKind::PartlyCloudy,
            WeatherKind::Cloudy,
            WeatherKind::Fog,
            WeatherKind::Drizzle,
            WeatherKind::Rain,
            WeatherKind::Snow,
            WeatherKind::Storm,
        ] {
            assert_eq!(WeatherKind::parse(kind.as_str()), Some(kind));
        }
        assert_eq!(
            WeatherKind::parse("Partly Cloudy"),
            Some(WeatherKind::PartlyCloudy)
        );
        assert_eq!(WeatherKind::parse("unknown"), None);
    }
}
