//! Real-world calendar season, astronomical phase, and Natural Earth coastline data.
//!
//! Mirrors `src/tui/ui/scenes/sky.ts` and `seasonAt` in `src/tui/ui/scenes/haiku.ts`
//! so Terra, Luna, and Haiku reflect the real Earth, Moon, and season right now.

use std::time::{SystemTime, UNIX_EPOCH};

use crate::catalog::SceneVariant;

/// Natural Earth 1:110m equirectangular land mask (180×90 cells, 2° resolution,
/// row 0 at 90°N, column 0 at 180°W, 1 bit per cell, LSB first), matching
/// `src/tui/ui/scenes/sky.ts` (public domain Natural Earth v4.1.0).
const LAND_W: usize = 180;
const LAND_H: usize = 90;
const LAND_B64: &str = concat!(
    "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAOAf",
    "AP8DAAAAAAAAAAAAAAAAAAAAAADo//z//wcAAAAAAAACAAAAAAAAAAAAhvvw//8PAPABAAAAwAMAAAAAAAAAwADkw////wEABAAA",
    "AABgAAAAAAAAAADAUT8A/v8PAAAAAAwA/j8AuAEAAAAAcBHtDcD/fwAAAAAwAPz/fwMAABCAAQD5w/wD8P8FAAAMAIL7//9//xOA",
    "AP/ff0668QD/HwAA+A8At///////v3/w/////x8++B8AAOD/1//7////////jP////+/+AE/gAcAn9f//////////w/w/////wEs",
    "4AEAAHz+////////////gL////8HeAAcAADg5///////////9ADgAf7/f4AnAAAAAH78////////H0QAAAiA//8f8AcAAIBB4///",
    "/////38ADwAQAOD//5//AQAAHAT/////////A3AAAAAA/v//+T8AAGDz//////////8DAQAAAMD/////AwAAsP//////////LwAA",
    "AAAA6P///2IAAAD+//////////8CAAAAAAD///8/CAAA4P//////////JwAAAAAA8P///wYAAAD+/un//////z8AAAAAAAD///8H",
    "AAAA/pgP/P//////MQAAAAAA8P//PwAAAMBD9v7//////wcBAAAAAAD///8AAAAAPkD7//////8hEAAAAAAA4P//DwAAAIDhAv//",
    "////f8YAAAAAAAD8//8AAAAA+AdE//////8jDwAAAAAAgP//AwAAAMD/APD/////PxgAAAAAAADw/x8AAAAA/n/v//////8HAAAA",
    "AAAAAPwDAgAAAOD////7////fwAAAAAAAACgHyAAAACA//9/f/7///8DAAAAAAAAAPQBAAAAAPj//+cv+P//PwAAAAAAAAAAHjAA",
    "AADA/////g/+//8EAAAAAAAAAOBhCAAAAP7//99/4D//AAAAAAAAAAAAPAMEAADA////+Qf84BcAAAAAAAAAAAA/AAAAAPz//58f",
    "gAf+QAAAAAAAAAAAAA8AAADg////ewA4gA8EAAAAAAAAAADAAAAAAPz//38BgAP4QQAAAAAAAAAAAAgPAADA////zwAwgAwQAAAA",
    "AAAAAAAA9Q8AAPj///8HAAVIAAAAAAAAAAAAAID/AQAA////fwBAAAAQAAAAAAAAAAAA+P8AAGDh//8DAAA0GAAAAAAAAAAAAID/",
    "HwAAAPj/HwAAgMIBAAAAAAAAAAAA/P8BAACA//8AAAAYXgAAAAAAAAAAAMD/fwAAAPz/BwAAAOOBAQAAAAAAAAAA/P8/AACA/z8A",
    "AABgbtQBAAAAAAAAAOD//w8AAPD/AwAAAAQIeAAAAAAAAAAA/P//AQAA/z8AAACAA4APAQAAAAAAAID//w8AAPD/AwAAAAARsEAA",
    "AAAAAAAA+P9/AAAA/j8AAAAAAAAAAAAAAAAAAAD//wcAAPD/QwAAAACAIwAAAAAAAAAA8P9/AAAA/z8EAAAAAD8GIAAAAAAAAAD8",
    "/wMAAPD/cQAAAAD4ZwAAAAAAAAAAgP8/AAAA/w8HAAAAgP8HAAAAAAAAAAD4/wMAAOD/MAAAAAD//wEBAAAAAAAAgP8PAAAA/g8D",
    "AAAA+P8fAAAAAAAAAAD4PwAAAOB/EAAAAID//wMAAAAAAAAAgP8DAAAA/AMAAAAA+P9/AAAAAAAAAAD8HwAAAMA/AAAAAID//wcA",
    "AAAAAAAAwP8BAAAA+AEAAAAA8P9/AAAAAAAAAAD8DwAAAIAPAAAAAAAP/gMAAAAAAAAAwB8AAAAAAAAAAAAAEIAfAAEAAAAAAAD+",
    "AwAAAAAAAAAAAAAA8AEgAAAAAAAA4AcAAAAAAAAAAAAAAAAAAAYAAAAAAABeAAAAAAAAAAAAAAAAwAAwAAAAAAAAwAMAAAAAAAAA",
    "AAAAAAAIgAEAAAAAAAAeAAAAAAAAAAAAAAAAAAAMAAAAAAAA4AEAAAAAAAAAAAAAAAAAAAAAAAAAAAAPAAAAAAAAAAABAAAAAAAA",
    "AAAAAAAAcAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAOAAAAAAAAAAAAAAAAAAAAAAAAAAAAwAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
    "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
    "AAAAAAAAAAAAAAAAAABAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAMAAAAAAAB4AEDwn/8HAAAAAAAAAAAwAAAAAACA/P/h/////w8A",
    "AAAAAAAAwAcAAAD4////z///////PwAAAAAAHALwAACA//////////////8HAADw/y///wMAAP7/////////////HwAA+P///38A",
    "AID///////////////8AAPL/////BwAO////////////////DwAA8P////8HEPD//////////////z8AAOD/////////////////",
    "////////H/AfwP//////////////////////////////////////////////////////////////////////////////////////",
);

/// Upsampled GPU Earth mask dimensions (2× Natural Earth grid with smooth coastlines).
pub const EARTH_TEX_W: u32 = 360;
pub const EARTH_TEX_H: u32 = 180;

/// One synodic lunar month in days (new Moon to new Moon).
pub const SYNODIC_DAYS: f64 = 29.530_588_853;
/// Known new Moon: 2000-01-06 18:14 UTC in Unix seconds.
const NEW_MOON_S: f64 = 947_182_440.0;

/// Current wall-clock Unix timestamp in seconds.
pub fn now_unix_seconds() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(1_796_624_592.0, |d| d.as_secs_f64())
}

/// Convert Unix seconds to proleptic Gregorian `(year, month 1..=12, day 1..=31)` in UTC.
pub fn civil_date_utc(unix_s: f64) -> (i32, u32, u32) {
    let days = (unix_s / 86_400.0).floor() as i64;
    // Howard Hinnant's civil-from-days algorithm
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64; // [0, 146096]
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365; // [0, 399]
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]
    let d = doy - (153 * mp + 2) / 5 + 1; // [1, 31]
    let m = if mp < 10 { mp + 3 } else { mp - 9 }; // [1, 12]
    let year = y + i64::from(m <= 2);
    (year as i32, m as u32, d as u32)
}

/// Day-of-year (0..366) in UTC from Unix seconds.
fn day_of_year_utc(unix_s: f64) -> f64 {
    let (year, _, _) = civil_date_utc(unix_s);
    let jan1_days = days_from_civil(year, 1, 1);
    (unix_s / 86_400.0) - jan1_days as f64
}

fn days_from_civil(y: i32, m: u32, d: u32) -> i64 {
    let y = i64::from(y) - i64::from(m <= 2);
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let m = u64::from(m);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + u64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe as i64 - 719_468
}

/// Northern-hemisphere calendar season code matching `haiku.wgsl`:
/// `1` = spring (Mar–May), `2` = summer (Jun–Aug), `3` = autumn (Sep–Nov), `4` = winter (Dec–Feb).
pub fn season_at(unix_s: f64) -> u32 {
    let (_, month, _) = civil_date_utc(unix_s);
    match month {
        12 | 1 | 2 => 4,
        3..=5 => 1,
        6..=8 => 2,
        _ => 3,
    }
}

/// Sub-solar latitude and longitude in degrees at Unix timestamp `unix_s`,
/// matching `subsolarPoint` in `src/tui/ui/scenes/sky.ts`.
pub fn subsolar_point(unix_s: f64) -> (f32, f32) {
    let day = day_of_year_utc(unix_s);
    let lat = -23.44 * (std::f64::consts::TAU * (day + 10.0) / 365.25).cos();
    let sec_in_day = unix_s.rem_euclid(86_400.0);
    let utc_hours = sec_in_day / 3600.0;
    let mut lon = (12.0 - utc_hours) * 15.0;
    if lon > 180.0 {
        lon -= 360.0;
    }
    (lat as f32, lon as f32)
}

/// Moon phase angle in radians `[0, 2π)`: 0 = new, π = full, waxing in between.
pub fn moon_phase(unix_s: f64) -> f32 {
    let synodic_s = SYNODIC_DAYS * 86_400.0;
    let frac = (unix_s - NEW_MOON_S).rem_euclid(synodic_s) / synodic_s;
    (frac * std::f64::consts::TAU) as f32
}

/// Pack live astronomical and calendar data into `SceneUniforms::sky`:
/// - `[0]`: subsolar latitude (radians)
/// - `[1]`: subsolar longitude (radians)
/// - `[2]`: Moon phase angle (radians in `[0, 2π)`)
/// - `[3]`: Haiku season code (`1`=spring, `2`=summer, `3`=autumn, `4`=winter),
///   respecting explicit `SceneVariant::Haiku*` overrides.
pub fn sky_uniforms(unix_s: f64, variant: SceneVariant) -> [f32; 4] {
    let (lat_deg, lon_deg) = subsolar_point(unix_s);
    let phase = moon_phase(unix_s);
    let season = match variant {
        SceneVariant::HaikuSpring => 1,
        SceneVariant::HaikuSummer => 2,
        SceneVariant::HaikuAutumn => 3,
        SceneVariant::HaikuWinter => 4,
        _ => season_at(unix_s),
    };
    [
        lat_deg.to_radians(),
        lon_deg.to_radians(),
        phase,
        season as f32,
    ]
}

fn decode_base64(input: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buf = 0u32;
    let mut bits = 0u32;
    for b in input.bytes() {
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' | b'\n' | b'\r' | b' ' => continue,
            _ => continue,
        };
        buf = (buf << 6) | u32::from(val);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xff) as u8);
        }
    }
    out
}

fn land_bit(bits: &[u8], x: isize, y: isize) -> f32 {
    let cx = x.rem_euclid(LAND_W as isize) as usize;
    let cy = y.clamp(0, (LAND_H - 1) as isize) as usize;
    let idx = cy * LAND_W + cx;
    let byte = bits.get(idx >> 3).copied().unwrap_or(0);
    if ((byte >> (idx & 7)) & 1) != 0 {
        1.0
    } else {
        0.0
    }
}

/// Bilinearly sample the Natural Earth 180×90 land mask at `(lat_deg, lon_deg)`.
pub fn land_at(lat_deg: f32, lon_deg: f32) -> f32 {
    let bits = decode_base64(LAND_B64);
    sample_land_bits(&bits, lat_deg, lon_deg)
}

fn sample_land_bits(bits: &[u8], lat_deg: f32, lon_deg: f32) -> f32 {
    let fx = ((lon_deg + 180.0) / 360.0) * LAND_W as f32 - 0.5;
    let fy = ((90.0 - lat_deg) / 180.0) * LAND_H as f32 - 0.5;
    let x = fx.floor() as isize;
    let y = fy.floor() as isize;
    let tx = fx - x as f32;
    let ty = fy - y as f32;
    let top = land_bit(bits, x, y) * (1.0 - tx) + land_bit(bits, x + 1, y) * tx;
    let bot = land_bit(bits, x, y + 1) * (1.0 - tx) + land_bit(bits, x + 1, y + 1) * tx;
    top * (1.0 - ty) + bot * ty
}

/// Build the 360×180 `Rgba8Unorm` Natural Earth GPU texture:
/// - `R`: smooth bilinear land mask (`0` ocean .. `255` land)
/// - `G`: coastal proximity on land (`0..255`, highest near shorelines for city clusters)
/// - `B`: interior continental depth (`0..255`)
/// - `A`: `255`
pub fn generate_earth_mask_rgba() -> Vec<u8> {
    let bits = decode_base64(LAND_B64);
    let w = EARTH_TEX_W as usize;
    let h = EARTH_TEX_H as usize;

    // Precompute smooth land values on the 360×180 grid
    let mut land = vec![0.0f32; w * h];
    for y in 0..h {
        let lat = 90.0 - ((y as f32 + 0.5) / h as f32) * 180.0;
        for x in 0..w {
            let lon = ((x as f32 + 0.5) / w as f32) * 360.0 - 180.0;
            land[y * w + x] = sample_land_bits(&bits, lat, lon);
        }
    }

    // Compute a neighborhood blur to separate coastal zones from deep continental interiors
    let mut out = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let l = land[y * w + x];
            let mut sum_near = 0.0f32;
            let mut count = 0.0f32;
            for dy in -3isize..=3 {
                let ny = (y as isize + dy).clamp(0, (h - 1) as isize) as usize;
                for dx in -3isize..=3 {
                    let nx = (x as isize + dx).rem_euclid(w as isize) as usize;
                    sum_near += land[ny * w + nx];
                    count += 1.0;
                }
            }
            let avg = sum_near / count;
            // Coastal land: land cell whose 3-pixel neighborhood contains ocean
            let coastal = (l * (1.0 - avg) * 2.6).clamp(0.0, 1.0);
            let interior = (l * avg).clamp(0.0, 1.0);

            let o = (y * w + x) * 4;
            out[o] = (l.clamp(0.0, 1.0) * 255.0).round() as u8;
            out[o + 1] = (coastal * 255.0).round() as u8;
            out[o + 2] = (interior * 255.0).round() as u8;
            out[o + 3] = 255;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn season_matches_northern_hemisphere_calendar() {
        // 2026-12-07 -> Winter (4)
        assert_eq!(season_at(1_796_624_592.0), 4);
        // 2026-01-15 -> Winter (4)
        assert_eq!(season_at(days_from_civil(2026, 1, 15) as f64 * 86_400.0), 4);
        // 2026-04-15 -> Spring (1)
        assert_eq!(season_at(days_from_civil(2026, 4, 15) as f64 * 86_400.0), 1);
        // 2026-07-15 -> Summer (2)
        assert_eq!(season_at(days_from_civil(2026, 7, 15) as f64 * 86_400.0), 2);
        // 2026-10-15 -> Autumn (3)
        assert_eq!(
            season_at(days_from_civil(2026, 10, 15) as f64 * 86_400.0),
            3
        );
    }

    #[test]
    fn astronomy_matches_known_epochs() {
        // Known new moon -> phase near 0
        let p_new = moon_phase(NEW_MOON_S);
        assert!(!(0.01..=std::f32::consts::TAU - 0.01).contains(&p_new));
        // Half synodic month later -> full moon near PI
        let p_full = moon_phase(NEW_MOON_S + SYNODIC_DAYS * 0.5 * 86_400.0);
        assert!((p_full - std::f32::consts::PI).abs() < 0.01);

        // June solstice -> sun near +23.4°N
        let (lat_jun, _) =
            subsolar_point(days_from_civil(2026, 6, 21) as f64 * 86_400.0 + 43_200.0);
        assert!(lat_jun > 22.5 && lat_jun < 23.6, "lat_jun={lat_jun}");
        // December solstice -> sun near -23.4°S
        let (lat_dec, _) =
            subsolar_point(days_from_civil(2026, 12, 21) as f64 * 86_400.0 + 43_200.0);
        assert!(lat_dec < -22.5 && lat_dec > -23.6, "lat_dec={lat_dec}");
    }

    #[test]
    fn natural_earth_land_mask_distinguishes_continents_and_oceans() {
        // Sahara, Central Europe, North America, Australia = land
        assert!(land_at(25.0, 15.0) > 0.8, "Sahara should be land");
        assert!(land_at(48.0, 10.0) > 0.8, "Central Europe should be land");
        assert!(land_at(40.0, -100.0) > 0.8, "North America should be land");
        assert!(land_at(-25.0, 135.0) > 0.8, "Australia should be land");
        // Mid-Pacific and Mid-Atlantic = ocean
        assert!(land_at(0.0, -140.0) < 0.1, "Mid-Pacific should be ocean");
        assert!(land_at(25.0, -45.0) < 0.1, "Mid-Atlantic should be ocean");
    }
}
