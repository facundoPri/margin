//! Currency rates: disk cache + background refresh from frankfurter.dev.

use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime};

use anyhow::Context as _;
use margin_calc::Rates;

use crate::paths;

/// ECB reference rates (about 30 currencies), quoted against EUR.
pub const RATES_URL: &str = "https://api.frankfurter.dev/v1/latest?base=EUR";
/// The cache is refreshed when its file is older than this.
pub const MAX_CACHE_AGE: Duration = Duration::from_secs(12 * 60 * 60);
const FETCH_TIMEOUT: Duration = Duration::from_secs(5);
/// A cache mtime this far in the future means the clock jumped; refresh.
const CLOCK_SKEW: Duration = Duration::from_secs(60);

/// Cached rates if present, else the embedded fallback.
pub fn load_cached() -> Rates {
    load_cached_from(&paths::rates_file())
}

/// Rates from the cache file at `path`; the embedded fallback when the file is
/// missing or unreadable.
pub fn load_cached_from(path: &Path) -> Rates {
    fs::read_to_string(path)
        .ok()
        .and_then(|json| Rates::from_cache_json(&json))
        .unwrap_or_else(Rates::fallback)
}

/// True when the cache is missing or older than 12 hours.
pub fn needs_refresh() -> bool {
    needs_refresh_at(&paths::rates_file(), SystemTime::now())
}

/// True when the cache file at `path` is missing or its mtime is more than
/// [`MAX_CACHE_AGE`] before `now` (or implausibly far after it).
pub fn needs_refresh_at(path: &Path, now: SystemTime) -> bool {
    let Ok(modified) = fs::metadata(path).and_then(|m| m.modified()) else {
        return true;
    };
    match now.duration_since(modified) {
        Ok(age) => age >= MAX_CACHE_AGE,
        Err(ahead) => ahead.duration() > CLOCK_SKEW,
    }
}

/// Blocking fetch + cache write; call from a background executor.
pub fn fetch_and_cache() -> anyhow::Result<Rates> {
    fetch_and_cache_to(&paths::rates_file())
}

/// Fetches the latest rates and writes them to the cache file at `path`.
pub fn fetch_and_cache_to(path: &Path) -> anyhow::Result<Rates> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(FETCH_TIMEOUT))
        .build()
        .into();
    let body = agent
        .get(RATES_URL)
        .call()
        .context("fetching currency rates")?
        .body_mut()
        .read_to_string()
        .context("reading currency rates")?;
    cache_response(path, &body)
}

/// Parses a frankfurter.dev response and, only if it is valid, caches it at
/// `path`. An invalid response leaves the existing cache untouched.
pub fn cache_response(path: &Path, body: &str) -> anyhow::Result<Rates> {
    let rates = Rates::from_frankfurter_json(body)
        .with_context(|| format!("unexpected rates response: {:.200}", body))?;
    crate::settings::write_atomic(path, rates.to_json().as_bytes())
        .with_context(|| format!("writing {}", path.display()))?;
    Ok(rates)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set_age(path: &Path, now: SystemTime, age: Duration) {
        let file = fs::File::options().write(true).open(path).unwrap();
        file.set_modified(now - age).unwrap();
    }

    #[test]
    fn missing_cache_needs_refresh() {
        let dir = tempfile::tempdir().unwrap();
        assert!(needs_refresh_at(
            &dir.path().join("rates.json"),
            SystemTime::now()
        ));
    }

    #[test]
    fn fresh_cache_does_not_need_refresh() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rates.json");
        fs::write(&path, "{}").unwrap();
        assert!(!needs_refresh_at(&path, SystemTime::now()));
        let now = SystemTime::now();
        set_age(&path, now, MAX_CACHE_AGE - Duration::from_secs(60));
        assert!(!needs_refresh_at(&path, now));
    }

    #[test]
    fn stale_cache_needs_refresh() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rates.json");
        fs::write(&path, "{}").unwrap();
        let now = SystemTime::now();
        set_age(&path, now, MAX_CACHE_AGE + Duration::from_secs(1));
        assert!(needs_refresh_at(&path, now));
        set_age(&path, now, Duration::from_secs(3 * 24 * 60 * 60));
        assert!(needs_refresh_at(&path, now));
    }

    #[test]
    fn cache_from_the_future_needs_refresh() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rates.json");
        fs::write(&path, "{}").unwrap();
        let now = SystemTime::now();
        let file = fs::File::options().write(true).open(&path).unwrap();
        file.set_modified(now + Duration::from_secs(2 * 60 * 60))
            .unwrap();
        assert!(needs_refresh_at(&path, now));
    }

    #[test]
    fn invalid_response_keeps_existing_cache() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rates.json");
        fs::write(&path, "previous").unwrap();
        assert!(cache_response(&path, "<html>502 Bad Gateway</html>").is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "previous");
    }

    #[test]
    fn valid_response_is_cached_and_reloaded() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested/rates.json");
        let body = r#"{"amount":1.0,"base":"EUR","date":"2026-12-10","rates":{"USD":1.05,"GBP":0.83,"JPY":160.1}}"#;
        let rates = cache_response(&path, body).unwrap();
        assert_eq!(rates.date, "2026-12-10");
        assert_eq!(rates.rates.get("USD"), Some(&1.05));
        assert!(!needs_refresh_at(&path, SystemTime::now()));
        let cached = load_cached_from(&path);
        assert_eq!(cached.date, "2026-12-10");
        assert_eq!(cached.rates, rates.rates);
    }

    #[test]
    fn missing_or_corrupt_cache_falls_back_to_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rates.json");
        let fallback = Rates::fallback();
        assert!(!fallback.rates.is_empty());
        assert_eq!(load_cached_from(&path).rates, fallback.rates);
        fs::write(&path, "{ truncated").unwrap();
        assert_eq!(load_cached_from(&path).rates, fallback.rates);
    }
}
