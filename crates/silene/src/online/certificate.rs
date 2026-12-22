//! The certificate shown to visitors. It can be replaced while Silene serves.

use std::sync::{Arc, PoisonError, RwLock};

use anyhow::{Context, Result, ensure};
use rustls::ServerConfig;
use rustls::client::verify_server_name;
use rustls::crypto::{CryptoProvider, aws_lc_rs};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName};
use rustls::server::{ClientHello, ParsedCertificate, ResolvesServerCert};
use rustls::sign::CertifiedKey;

use super::now;
use crate::say;

/// A certificate with its key, made for the name it will be shown for.
#[derive(Debug)]
pub struct Certificate {
    key: Arc<CertifiedKey>,
    /// In seconds since 1970.
    starts: i64,
    pub ends: i64,
}

#[derive(Debug, Default)]
pub struct Shown(RwLock<Option<Certificate>>);

fn provider() -> Arc<CryptoProvider> {
    Arc::new(aws_lc_rs::default_provider())
}

impl Certificate {
    /// Checks what a browser would, but the authority and the dates.
    pub fn read(domain: &str, chain: &[u8], key: &[u8]) -> Result<Self> {
        let chain = CertificateDer::pem_slice_iter(chain).collect::<Result<Vec<_>, _>>()?;
        let first = chain.first().context(say!(
            "aucun certificat dans ce fichier",
            "no certificate in this file"
        ))?;
        let name = ServerName::try_from(domain.to_owned())?;
        verify_server_name(&ParsedCertificate::try_from(first)?, &name).with_context(|| {
            say!(
                "il n'est pas fait pour {domain}",
                "it is not made for {domain}"
            )
        })?;
        let (_, about) = x509_parser::parse_x509_certificate(first)?;
        let life = about.validity();
        let (starts, ends) = (life.not_before.timestamp(), life.not_after.timestamp());
        let key = PrivateKeyDer::from_pem_slice(key)
            .context(say!("aucune clé dans ce fichier", "no key in this file"))?;
        let key = CertifiedKey::from_der(chain, key, &provider())
            .context(say!("la clé n'est pas la sienne", "the key is not its own"))?;
        Ok(Self {
            key: Arc::new(key),
            starts,
            ends,
        })
    }

    pub fn still_valid(self) -> Result<Self> {
        ensure!(self.ends > now(), say!("il est terminé", "it has ended"));
        Ok(self)
    }
}

impl Shown {
    pub fn set(&self, certificate: Certificate) {
        *self.0.write().unwrap_or_else(PoisonError::into_inner) = Some(certificate);
    }

    /// When to ask for the next one, in seconds since 1970.
    pub fn renewal(&self) -> i64 {
        let current = self.0.read().unwrap_or_else(PoisonError::into_inner);
        current.as_ref().map_or(i64::MAX, |current| {
            current.starts + (current.ends - current.starts) / 3 * 2
        })
    }

    pub fn config(self: &Arc<Self>) -> Result<Arc<ServerConfig>> {
        let mut config = ServerConfig::builder_with_provider(provider())
            .with_safe_default_protocol_versions()?
            .with_no_client_auth()
            .with_cert_resolver(self.clone());
        config.alpn_protocols = vec![b"http/1.1".to_vec()];
        Ok(Arc::new(config))
    }
}

impl ResolvesServerCert for Shown {
    fn resolve(&self, _: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        let current = self.0.read().unwrap_or_else(PoisonError::into_inner);
        current.as_ref().map(|current| current.key.clone())
    }
}
