//! Shared HTTP agent (pure Rust TLS, works the same on desktop and Android).

use anyhow::{Context, Result};
use std::io::Read;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

pub fn agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        let mut builder = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(15))
            .timeout_read(Duration::from_secs(60))
            .user_agent(concat!("ParaSync/", env!("CARGO_PKG_VERSION")))
            .try_proxy_from_env(true);
        if let Some(tls) = tls_config() {
            builder = builder.tls_config(tls);
        }
        builder.build()
    })
}

/// Bundled web PKI roots plus the certificates of `SSL_CERT_FILE`, if set
/// (needed behind TLS-inspecting proxies).
fn tls_config() -> Option<Arc<rustls::ClientConfig>> {
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    if let Ok(path) = std::env::var("SSL_CERT_FILE") {
        if let Ok(pem) = std::fs::read(path) {
            for cert in rustls_pemfile::certs(&mut pem.as_slice()).flatten() {
                let _ = roots.add(cert);
            }
        }
    }
    // `ring` builds everywhere (including Android) without extra toolchains.
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .ok()?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Some(Arc::new(config))
}

pub fn get_json(url: &str, headers: &[(String, String)]) -> Result<serde_json::Value> {
    let mut request = agent().get(url);
    for (k, v) in headers {
        request = request.set(k, v);
    }
    let response = request.call().with_context(|| format!("requesting {url}"))?;
    let mut body = String::new();
    response.into_reader().take(32 << 20).read_to_string(&mut body)?;
    serde_json::from_str(&body).context("the server did not return valid JSON")
}

/// Streams `url` into `writer`, reporting `(downloaded, total)` bytes.
/// `progress` returns `false` to cancel.
pub fn download(
    url: &str,
    writer: &mut impl std::io::Write,
    mut progress: impl FnMut(u64, Option<u64>) -> bool,
) -> Result<()> {
    let response = agent().get(url).call().with_context(|| format!("requesting {url}"))?;
    let total = response.header("Content-Length").and_then(|v| v.parse().ok());
    let mut reader = response.into_reader();
    let mut buf = vec![0u8; 256 * 1024];
    let mut done = 0u64;
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        writer.write_all(&buf[..n])?;
        done += n as u64;
        if !progress(done, total) {
            anyhow::bail!("cancelled");
        }
    }
    writer.flush()?;
    Ok(())
}
