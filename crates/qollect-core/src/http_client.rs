use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::OnceLock;
use std::time::Duration;
use url::{Host, Url};

static SHARED_CLIENT: OnceLock<reqwest::Client> = OnceLock::new();

/// Process-wide pooled HTTP client (reuses TLS sessions and respects desktop OS proxy settings).
pub fn shared_client() -> &'static reqwest::Client {
    SHARED_CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(concat!("Qollect/", env!("CARGO_PKG_VERSION")))
            .build()
            .unwrap_or_else(|err| {
                eprintln!(
                    "[qollect-core] failed to build configured HTTP client, falling back to default: {err}"
                );
                reqwest::Client::new()
            })
    })
}

/// Returns true when an IPv4 address is unspecified (`0.0.0.0/8`), link-local/metadata
/// (`169.254.0.0/16`), multicast, or broadcast.
pub fn is_blocked_ipv4(ip: Ipv4Addr) -> bool {
    ip.is_link_local()
        || ip.is_unspecified()
        || ip.is_multicast()
        || ip.is_broadcast()
        || ip.octets()[0] == 0
}

/// Returns true when an IPv6 address is unspecified (`::`), multicast, link-local (`fe80::/10`),
/// AWS IPv6 IMDS (`fd00:ec2::/32`), or an IPv4-mapped/compatible wrapper around a blocked IPv4.
pub fn is_blocked_ipv6(ip: Ipv6Addr) -> bool {
    if ip.is_unspecified() || ip.is_multicast() {
        return true;
    }
    if ip.is_loopback() {
        return false;
    }
    let segs = ip.segments();
    if (segs[0] & 0xffc0) == 0xfe80 || (segs[0] == 0xfd00 && segs[1] == 0x0ec2) {
        return true;
    }
    if let Some(v4) = ip.to_ipv4_mapped().or_else(|| ip.to_ipv4()) {
        return is_blocked_ipv4(v4);
    }
    false
}

pub fn is_blocked_ssrf_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_blocked_ipv4(v4),
        IpAddr::V6(v6) => is_blocked_ipv6(v6),
    }
}

pub fn is_loopback_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_loopback(),
        IpAddr::V6(v6) => {
            v6.is_loopback()
                || v6
                    .to_ipv4_mapped()
                    .or_else(|| v6.to_ipv4())
                    .is_some_and(|v4| v4.is_loopback())
        }
    }
}

pub fn is_blocked_metadata_domain(domain: &str) -> bool {
    let host = domain.trim_end_matches('.').to_ascii_lowercase();
    matches!(
        host.as_str(),
        "metadata.google.internal"
            | "metadata.goog"
            | "metadata.azure.internal"
            | "metadata"
            | "instance-data"
    )
}

/// Single authoritative endpoint URL validator shared by AI and Collector modules.
/// Rejects control chars, query/fragment, embedded credentials, cloud metadata/link-local hosts,
/// and plaintext `http://` on non-loopback addresses.
pub fn validate_endpoint_url(raw: &str, allow_loopback_http: bool) -> Result<String, String> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return Err("URL cannot be empty".to_string());
    }
    if trimmed.chars().any(|c| c.is_control()) {
        return Err("URL contains control characters".to_string());
    }
    let parsed = Url::parse(trimmed).map_err(|e| format!("Invalid URL: {e}"))?;
    if parsed.fragment().is_some() || parsed.query().is_some() {
        return Err("URL must not contain query parameters or '#' fragments".to_string());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("URL must not contain embedded credentials".to_string());
    }

    let is_loopback = match parsed.host() {
        Some(Host::Ipv4(v4)) => {
            if is_blocked_ipv4(v4) {
                return Err(
                    "Blocked unspecified, link-local, multicast, or cloud metadata endpoint"
                        .to_string(),
                );
            }
            v4.is_loopback()
        }
        Some(Host::Ipv6(v6)) => {
            if is_blocked_ipv6(v6) {
                return Err(
                    "Blocked unspecified, link-local, multicast, or cloud metadata endpoint"
                        .to_string(),
                );
            }
            is_loopback_ip(IpAddr::V6(v6))
        }
        Some(Host::Domain(domain)) => {
            if is_blocked_metadata_domain(domain) {
                return Err("Blocked cloud metadata endpoint".to_string());
            }
            let host = domain.trim_end_matches('.').to_ascii_lowercase();
            host == "localhost" || host.ends_with(".localhost")
        }
        None => return Err("URL must include a host".to_string()),
    };

    match parsed.scheme() {
        "https" => {}
        "http" if allow_loopback_http && is_loopback => {}
        "http" => {
            return Err(
                "Remote endpoints must use https:// (http:// is allowed for loopback only)"
                    .to_string(),
            );
        }
        other => return Err(format!("Unsupported URL scheme: {other}")),
    }

    Ok(parsed.as_str().trim_end_matches('/').to_string())
}

/// Read an HTTP response body into a UTF-8 string with a strict byte ceiling.
pub async fn read_response_text_bounded(
    mut response: reqwest::Response,
    max_bytes: usize,
) -> Result<String, reqwest::Error> {
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        let remaining = max_bytes.saturating_sub(bytes.len());
        if remaining == 0 {
            break;
        }
        let take = chunk.len().min(remaining);
        bytes.extend_from_slice(&chunk[..take]);
        if bytes.len() >= max_bytes {
            break;
        }
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_endpoint_urls_and_blocks_metadata_and_remote_http() {
        assert!(validate_endpoint_url("https://api.deepseek.com/v1/", true).is_ok());
        assert!(validate_endpoint_url("http://127.0.0.1:11434/v1", true).is_ok());
        assert!(validate_endpoint_url("http://[::1]:11434/v1", true).is_ok());
        assert!(validate_endpoint_url("http://example.com/v1", true).is_err());
        assert!(validate_endpoint_url("https://169.254.169.254/latest", true).is_err());
        assert!(validate_endpoint_url("https://[fd00:ec2::254]/v1", true).is_err());
        assert!(validate_endpoint_url("https://metadata.google.internal/v1", true).is_err());
        assert!(validate_endpoint_url("https://user:pass@example.com/v1", true).is_err());
        assert!(validate_endpoint_url("https://example.com/v1?a=1", true).is_err());
        assert!(validate_endpoint_url("https://example.com/v1#frag", true).is_err());
    }
}
