//! Trust on first use: remember each server's certificate fingerprint, refuse if it changes.

use esp_idf_svc::nvs::{EspDefaultNvsPartition, EspNvs, NvsDefault};
use esp_idf_svc::sys as esp_sys;
use esp_idf_svc::sys::EspError;
use esp_idf_svc::tls::{EspTls, InternalSocket};
use sha2::{Digest, Sha256};
use watchy_core::trust::{Fingerprint, PinStore, ServerId};

const NAMESPACE: &str = "TOFU certs";

/// The server's certificate (DER). Only available after the handshake.
pub(crate) fn peer_certificate(tls: &EspTls<InternalSocket>) -> Option<&[u8]> {
    // SAFETY: the certificate belongs to the TLS session, which is kept from being mutated or
    // dropped while the slice is alive
    unsafe {
        let ssl = esp_sys::esp_tls_get_ssl_context(tls.context_handle())
            as *const esp_sys::mbedtls_ssl_context;
        if ssl.is_null() {
            return None;
        }
        let cert = esp_sys::mbedtls_ssl_get_peer_cert(ssl).as_ref()?;
        let der = core::slice::from_raw_parts(cert.raw.p, cert.raw.len);
        Some(der)
    }
}

pub(crate) struct NvsCertPins(EspNvs<NvsDefault>);

impl NvsCertPins {
    pub(crate) fn open(partition: EspDefaultNvsPartition) -> Result<Self, EspError> {
        EspNvs::new(partition, NAMESPACE, true).map(Self)
    }
}

/// NVS keys are limited to 15 characters, so hash "host:port" down to 14
fn key_for(server_id: &ServerId) -> String {
    let str_id = format!("{}:{}", server_id.host(), server_id.port());
    Sha256::digest(&str_id.as_bytes())[..7]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

impl PinStore for NvsCertPins {
    type Error = EspError;

    fn load(&self, id: &ServerId) -> Result<Option<Fingerprint>, Self::Error> {
        let mut buf = [0u8; 32];
        match self.0.get_blob(&key_for(id), &mut buf)? {
            None => Ok(None),
            Some(blob) => {
                // blob is a slice view of what was read/written into buf
                // concretely, `try_into()` ensures the slice points to a full 32-byte array (i.e. that
                // buf was exactly filled by `get_blob()`)
                blob.try_into()
                    .map(Fingerprint)
                    .map(Some)
                    .map_err(|_| EspError::from_infallible::<{ esp_sys::ESP_ERR_INVALID_SIZE }>())
            }
        }
    }

    fn save(&mut self, id: &ServerId, fingerprint: &Fingerprint) -> Result<(), Self::Error> {
        self.0.set_blob(&key_for(id), &fingerprint.0)
    }
}
