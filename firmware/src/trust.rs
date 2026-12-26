//! Trust on first use: remember each server's certificate fingerprint, refuse if it changes.

use esp_idf_svc::nvs::{EspDefaultNvsPartition, EspNvs};
use esp_idf_svc::sys as esp_sys;
use esp_idf_svc::sys::EspError;
use esp_idf_svc::tls::{EspTls, InternalSocket};
use sha2::{Digest, Sha256};

const NAMESPACE: &str = "tofu";

pub type Fingerprint = [u8; 32];

#[derive(Debug)]
pub enum TrustError {
    NoPeerCertificate,
    Storage(EspError),
    /// The server's certificate is not the one we saw first
    Mismatch,
}

/// SHA-256 of the server's certificate (DER). Only valid after the handshake.
fn peer_fingerprint(tls: &EspTls<InternalSocket>) -> Option<Fingerprint> {
    // SAFETY: the certificate belongs to the TLS session, which `tls` keeps alive while we hash it
    unsafe {
        let ssl = esp_sys::esp_tls_get_ssl_context(tls.context_handle())
            as *const esp_sys::mbedtls_ssl_context;
        if ssl.is_null() {
            return None;
        }
        let cert = esp_sys::mbedtls_ssl_get_peer_cert(ssl).as_ref()?;
        let der = core::slice::from_raw_parts(cert.raw.p, cert.raw.len);
        Some(Sha256::digest(der).into())
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// NVS keys are limited to 15 characters, so hash "host:port" down to 14
fn key_for(host: &str, port: u16) -> String {
    let id = format!("{}:{port}", host.to_ascii_lowercase());
    hex(&Sha256::digest(id.as_bytes())[..7])
}

/// Call after the handshake and BEFORE sending anything.
/// Fails closed: if the stored pin can't be read or written, the server isn't trusted.
pub fn verify(
    tls: &EspTls<InternalSocket>,
    nvs: EspDefaultNvsPartition,
    host: &str,
    port: u16,
) -> Result<(), TrustError> {
    let seen = peer_fingerprint(tls).ok_or(TrustError::NoPeerCertificate)?;
    let store = EspNvs::new(nvs, NAMESPACE, true).map_err(TrustError::Storage)?;
    let key = key_for(host, port);
    let mut buf = [0u8; 32];
    match store
        .get_blob(&key, &mut buf)
        .map_err(TrustError::Storage)?
    {
        None => {
            store.set_blob(&key, &seen).map_err(TrustError::Storage)?;
            log::info!("first visit to {host}:{port}, pinned {}", hex(&seen));
            Ok(())
        }
        Some(pinned) if pinned == seen.as_slice() => {
            log::info!("certificate matches the pin for {host}:{port}");
            Ok(())
        }
        Some(pinned) => {
            log::error!("certificate CHANGED for {host}:{port}");
            log::error!("pinned: {}", hex(pinned));
            log::error!("seen:   {}", hex(&seen));
            Err(TrustError::Mismatch)
        }
    }
}
