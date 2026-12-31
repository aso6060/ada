use std::sync::{Arc, OnceLock};
use std::time::Duration;

fn builder() -> ureq::AgentBuilder {
    let b = ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(8));
    // Sertifika denetimi Windows'un kendi TLS'iyle yapılır; ayrı kök listesi taşınmaz.
    match native_tls::TlsConnector::new() {
        Ok(c) => b.tls_connector(Arc::new(c)),
        Err(_) => b,
    }
}

/// Bütün istekler aynı bağlantı havuzunu kullanır; ikinci istek yeniden el sıkışmaz.
pub fn agent() -> &'static ureq::Agent {
    static A: OnceLock<ureq::Agent> = OnceLock::new();
    A.get_or_init(|| builder().build())
}

pub fn agent_with(timeout: Duration, ua: &str) -> ureq::Agent {
    builder().timeout(timeout).user_agent(ua).build()
}

pub fn get(url: &str) -> ureq::Request {
    agent().get(url)
}

pub fn post(url: &str) -> ureq::Request {
    agent().post(url)
}

#[cfg(test)]
mod tests {
    #[test]
    fn windows_tls_ile_baglanir() {
        // İnternet yoksa sınama atlanır; TLS kurulamıyorsa düşer.
        match super::get("https://www.google.com/generate_204").call() {
            Ok(r) => assert!(r.status() < 400),
            Err(ureq::Error::Transport(t)) => assert!(t.kind() != ureq::ErrorKind::UnknownScheme && !t.to_string().contains("no TLS"), "{t}"),
            Err(e) => panic!("{e}"),
        }
    }
}
