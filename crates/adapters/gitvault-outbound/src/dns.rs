//! DNS through the system resolver.

use std::net::IpAddr;

use gitvault_webhooks::delivery::Resolver;

/// `getaddrinfo` on the blocking pool. Errors carry the I/O error kind
/// only.
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemResolver;

impl Resolver for SystemResolver {
    async fn resolve<'a>(&'a self, host: &'a str, port: u16) -> Result<Vec<IpAddr>, String> {
        let addrs = tokio::net::lookup_host((host, port)).await.map_err(|e| format!("dns: {}", e.kind()))?;
        let mut out: Vec<IpAddr> = Vec::new();
        for a in addrs {
            if !out.contains(&a.ip()) {
                out.push(a.ip());
            }
        }
        Ok(out)
    }
}
