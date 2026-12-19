#[derive(Debug, Clone)]
pub struct DiscoveryCapabilities {
    pub email_password_auth: bool,
    pub tv_login: bool,
    pub signup_enabled: bool,
    pub watch_party: bool,
    pub voice_chat: bool,
}

#[derive(Debug, Clone)]
pub struct DiscoveryInfo {
    pub version: u32,
    pub service: &'static str,
    pub api_version: &'static str,
    pub self_hosted: bool,
    pub backend_url: String,
    pub capabilities: DiscoveryCapabilities,
}
