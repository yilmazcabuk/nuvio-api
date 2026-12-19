use nuvio_domain::discovery::{DiscoveryCapabilities, DiscoveryInfo};

#[derive(Clone)]
pub struct DiscoveryService {
    public_url: String,
    signup_enabled: bool,
}

impl DiscoveryService {
    pub fn new(public_url: String, signup_enabled: bool) -> Self {
        Self {
            public_url,
            signup_enabled,
        }
    }

    pub fn document(&self) -> DiscoveryInfo {
        DiscoveryInfo {
            version: 2,
            service: "nuvio",
            api_version: "v1",
            self_hosted: true,
            backend_url: self.public_url.clone(),
            capabilities: DiscoveryCapabilities {
                email_password_auth: true,
                tv_login: true,
                signup_enabled: self.signup_enabled,
                watch_party: true,
                voice_chat: true,
            },
        }
    }
}
