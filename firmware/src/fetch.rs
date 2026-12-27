//! Fetch one gemini:// page and dump it to serial.

use crate::{pinned_certificates, utils};
use esp_idf_svc::nvs::EspDefaultNvsPartition;
use esp_idf_svc::sys as esp_sys;
use esp_idf_svc::sys::EspError;
use esp_idf_svc::tls::{Config, EspTls, InternalSocket};
use std::time::{Duration, Instant};
use watchy_core::trust::PinStore;
use watchy_core::{
    gemini,
    trust::{verify, ServerId, TrustError},
};

/// Override at build time with WATCHY_GEMINI_URL
const URL: &str = match option_env!("WATCHY_GEMINI_URL") {
    None => "gemini://geminiprotocol.net/",
    Some(url) => url,
};

/// Overall limit for reading the response
const READ_DEADLINE: Duration = Duration::from_secs(20);
/// Hard cap on bytes read
const MAX_RESPONSE: usize = 64 * 1024;
/// mbedTLS "connection closed without close_notify"
const SSL_CONN_EOF: i32 = -0x7280;

#[derive(Debug)]
pub enum ResponseReadError {
    Timeout,
    Read(EspError),
}
/// Returns 0 once the server has closed the connection.
fn read_some(
    tls: &mut EspTls<InternalSocket>,
    buf: &mut [u8],
    started: Instant,
) -> Result<usize, ResponseReadError> {
    loop {
        if started.elapsed() > READ_DEADLINE {
            return Err(ResponseReadError::Timeout);
        }
        match tls.read(buf) {
            Ok(n) => return Ok(n),
            Err(e)
                if e.code() == esp_sys::ESP_TLS_ERR_SSL_WANT_READ as i32
                    || e.code() == esp_sys::ESP_TLS_ERR_SSL_WANT_WRITE as i32 =>
            {
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(e) if e.code() == SSL_CONN_EOF => {
                log::warn!("closed without close_notify, body may be truncated");
                return Ok(0);
            }
            Err(e) => return Err(ResponseReadError::Read(e)),
        }
    }
}

#[derive(Debug)]
pub(crate) enum FetchError {
    Url(gemini::UrlError),
    TlsInit(EspError),
    TlsConnect(EspError),
    TlsCertUnavailable,
    Trust(TrustError<EspError>),
    TlsWrite(EspError),
    ResponseRead(ResponseReadError),
    Header(gemini::HeaderParseError),
    ConnectionClosedBeforeHeaderEnded,
}
/// Nothing in here may panic (see `net::with_wifi`).
pub fn fetch_and_log_response(
    url: &str,
    pin_store: &mut impl PinStore<Error = EspError>,
) -> Result<(), FetchError> {
    let request = gemini::Request::prepare(url).map_err(FetchError::Url)?;
    log::info!("fetching {url}");
    utils::log_heap("before TLS");

    let mut tls = EspTls::new().map_err(FetchError::TlsInit)?;
    let config = Config {
        timeout_ms: 10_000,
        ..Config::new()
    };
    let t0 = Instant::now();
    // The host name is also sent as SNI, which Gemini requires
    tls.connect(request.host, request.port, &config)
        .map_err(FetchError::TlsConnect)?;
    log::info!("handshake done in {:?}", t0.elapsed());
    utils::log_heap("after handshake");

    // do this _before_ writing the request line into the connection; we don't want to send any
    // more details on the request itself until we've verified who we're talking to
    let cert = pinned_certificates::peer_certificate(&tls).ok_or(FetchError::TlsCertUnavailable)?;
    let verdict = verify(pin_store, &ServerId::new(request.host, request.port), cert)
        .map_err(FetchError::Trust)?;
    log::info!("verdict for cert: {verdict:?}");

    tls.write_all(request.line.as_bytes())
        .map_err(FetchError::TlsWrite)?;

    let started = Instant::now();
    let mut chunk = [0u8; 512];
    let mut header_bytes = Vec::new();
    let mut total = 0;

    use gemini::HeaderParseAttemptResult::*;
    // Header first; whatever follows it in `head` is the start of the body
    let body_start = loop {
        if let Valid(h) = gemini::Header::try_parse(&header_bytes).map_err(FetchError::Header)? {
            log::info!("status {} meta {:?}", h.status, h.meta);
            if !(20..30).contains(&h.status) {
                return Ok(()); // only 2x responses have a body
            }
            break h.len;
        }
        let n = read_some(&mut tls, &mut chunk, started).map_err(FetchError::ResponseRead)?;
        if n == 0 {
            return Err(FetchError::ConnectionClosedBeforeHeaderEnded);
        }
        total += n;
        header_bytes.extend_from_slice(&chunk[..n]);
    };

    let mut line = Vec::new();
    let mut extract_and_log_lines = |bytes: &[u8]| {
        for &b in bytes {
            if b == b'\n' {
                log::info!(
                    "| {}",
                    String::from_utf8_lossy(&line).trim_end_matches('\r')
                );
                line.clear();
            } else {
                line.push(b);
                if line.len() >= 256 {
                    log::info!(
                        "| {}",
                        String::from_utf8_lossy(&line).trim_end_matches('\r')
                    );
                    line.clear();
                }
            }
        }
    };
    extract_and_log_lines(&header_bytes[body_start..]);
    loop {
        if total >= MAX_RESPONSE {
            log::warn!("stopping at the {MAX_RESPONSE} byte cap");
            break;
        }
        let n = read_some(&mut tls, &mut chunk, started).map_err(FetchError::ResponseRead)?;
        if n == 0 {
            break;
        }
        total += n;
        extract_and_log_lines(&chunk[..n]);
    }
    extract_and_log_lines(b"\n");
    log::info!("received {total} bytes");
    Ok(())
}
