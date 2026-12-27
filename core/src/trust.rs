//! TLS certificate TOFU (Trust On First Use), generic over the storage mechanism for known certs
use sha2::{Digest, Sha256};

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub struct Fingerprint(pub [u8; 32]);

impl Fingerprint {
    pub fn from_cert_bytes(bytes: &[u8]) -> Self {
        Self(Sha256::digest(bytes).into())
    }
}

#[derive(Hash, Clone, PartialEq, Eq)]
pub struct ServerId {
    host: String,
    port: u16,
}
impl ServerId {
    pub fn new(host: &str, port: u16) -> Self {
        Self {
            host: host.to_ascii_lowercase(),
            port,
        }
    }
    pub fn host(&self) -> &str {
        &self.host
    }
    pub fn port(&self) -> u16 {
        self.port
    }
}
/// Where pinned certs live
pub trait PinStore {
    type Error;
    fn load(&self, id: &ServerId) -> Result<Option<Fingerprint>, Self::Error>;
    /// Pins a cert - either creates a new pin or replaces an existing one
    fn save(&mut self, id: &ServerId, fingerprint: &Fingerprint) -> Result<(), Self::Error>;
}

#[derive(Debug, PartialEq, Eq)]
pub enum Verdict {
    FirstVisit,
    Match,
}

#[derive(Debug, PartialEq, Eq)]
pub enum TrustError<E> {
    Storage(E),
    Mismatch {
        pinned: Fingerprint,
        seen: Fingerprint,
    },
}

pub fn verify<S: PinStore>(
    store: &mut S,
    server_id: &ServerId,
    certificate: &[u8],
) -> Result<Verdict, TrustError<S::Error>> {
    let seen = Fingerprint::from_cert_bytes(certificate);
    match store
        .load(&ServerId {
            host: server_id.host.to_ascii_lowercase(),
            ..*server_id
        })
        .map_err(TrustError::Storage)?
    {
        None => {
            store.save(server_id, &seen).map_err(TrustError::Storage)?;
            Ok(Verdict::FirstVisit)
        }
        Some(pinned) => {
            if pinned == seen {
                Ok(Verdict::Match)
            } else {
                Err(TrustError::Mismatch { pinned, seen })
            }
        }
    }
}

pub fn replace_pinned_certificates<S: PinStore>(
    store: &mut S,
    server_id: &ServerId,
    fingerprint: &Fingerprint,
) -> Result<(), S::Error> {
    store.save(server_id, &fingerprint)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    #[derive(Default)]
    struct MemoryPins(HashMap<ServerId, Fingerprint>);

    impl PinStore for MemoryPins {
        type Error = ();
        fn load(&self, server_id: &ServerId) -> Result<Option<Fingerprint>, ()> {
            Ok(self.0.get(server_id).copied())
        }

        fn save(&mut self, id: &ServerId, fingerprint: &Fingerprint) -> Result<(), Self::Error> {
            self.0.insert(id.to_owned(), *fingerprint);
            Ok(())
        }
    }
    #[test]
    fn case_ignored_in_server_host() {
        let mut s = MemoryPins::default();
        assert_eq!(
            verify(
                &mut s,
                &ServerId {
                    host: "a.org".into(),
                    port: 1965
                },
                b"certificate bytes"
            ),
            Ok(Verdict::FirstVisit)
        );
        assert_eq!(
            verify(
                &mut s,
                &ServerId {
                    host: "A.org".into(),
                    port: 1965
                },
                b"certificate bytes"
            ),
            Ok(Verdict::Match)
        );
    }
    #[test]
    fn different_ports_count_as_different_hosts() {
        let mut s = MemoryPins::default();
        verify(
            &mut s,
            &ServerId {
                host: "a.org".into(),
                port: 1965,
            },
            b"same cert bytes",
        )
        .expect("failed verifying initial cert in test");
        assert_eq!(
            verify(
                &mut s,
                &ServerId {
                    host: "a.org".into(),
                    port: 1966
                },
                b"same cert bytes"
            ),
            Ok(Verdict::FirstVisit)
        )
    }
    #[test]
    fn replacing_pinned_certificate_makes_following_verify_match() {
        // arrange
        let mut s = MemoryPins::default();
        let server_id = ServerId {
            host: "a.org".into(),
            port: 1965,
        };
        verify(&mut s, &server_id, b"certificate bytes")
            .expect("failed verifying initial cert in test");
        // act
        replace_pinned_certificates(
            &mut s,
            &server_id,
            &Fingerprint::from_cert_bytes(b"replaced cert bytes"),
        )
        .expect("failed replacing cert fingerprint in test");
        // assert
        assert_eq!(
            verify(&mut s, &server_id, b"replaced cert bytes"),
            Ok(Verdict::Match)
        );
    }
}
