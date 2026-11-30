use std::net::SocketAddr;
use std::path::PathBuf;

use base64::Engine;
use sha2::{Digest, Sha256};
use url::Url;

#[derive(Clone, Debug)]
pub struct S3Config {
    pub endpoint: String,
    pub bucket: String,
    pub access_key: String,
    pub secret_key: String,
    pub region: String,
}

#[derive(Clone, Debug)]
pub struct Config {
    pub database_url: String,
    pub bind_addr: SocketAddr,
    /// The address under which the Hub is reachable from the internet; OAuth redirects and signed media URLs use it.
    pub public_base_url: Url,
    /// Built admin UI (index.html + assets), served at `/`.
    pub admin_dir: Option<PathBuf>,
    /// Built mobile PWA (index.html + assets), served at `/m`.
    pub mobile_dir: Option<PathBuf>,
    pub token_key: [u8; 32],
    pub s3: S3Config,
    pub max_upload_bytes: u64,
    pub asset_quota_bytes: Option<u64>,
    pub media_retention_days: i64,
    pub bootstrap_admin: Option<(String, String)>,
    /// Further browser origins (besides the one of `public_base_url`) allowed to send cookie-authenticated writes,
    /// e.g. `http://localhost:5173` for the admin dev server. From `EXTRA_ALLOWED_ORIGINS` (comma-separated).
    pub extra_allowed_origins: Vec<String>,
    /// Operator shown on /terms and /privacy (LEGAL_OPERATOR, LEGAL_ADDRESS, LEGAL_CONTACT_EMAIL).
    pub legal: Legal,
    /// Platform API base URLs: the real ones, except in tests and in debug builds with `DEV_PLATFORM_API_BASE`
    /// (one local mock server for every platform API, see [`crate::platforms::Endpoints::mock`]).
    pub endpoints: crate::platforms::Endpoints,
}

/// Who runs this Hub – required content of the privacy policy. Empty fields are shown as "nicht angegeben".
#[derive(Clone, Debug, Default)]
pub struct Legal {
    pub operator: Option<String>,
    /// Postal address; `|` or a newline separates lines.
    pub address: Option<String>,
    pub contact_email: Option<String>,
}

fn var(name: &str) -> Option<String> {
    std::env::var(name).ok().map(|v| v.trim().to_owned()).filter(|v| !v.is_empty())
}

fn required(name: &str) -> Result<String, String> {
    var(name).ok_or_else(|| format!("{name} is not set"))
}

fn number<T: std::str::FromStr>(name: &str, default: T) -> Result<T, String> {
    match var(name) {
        Some(v) => v.parse().map_err(|_| format!("{name} must be a number")),
        None => Ok(default),
    }
}

/// The 32-byte encryption key from `TOKEN_ENC_KEY`: either base64 of exactly 32 bytes (e.g. `openssl rand -base64 32`)
/// or any other string of at least 32 characters (e.g. a generated password), hashed with SHA-256.
pub fn parse_token_key(value: &str) -> Result<[u8; 32], String> {
    if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(value)
        && let Ok(key) = <[u8; 32]>::try_from(bytes.as_slice())
    {
        return Ok(key);
    }
    if value.chars().count() >= 32 {
        return Ok(Sha256::digest(value.as_bytes()).into());
    }
    Err("TOKEN_ENC_KEY must be base64 of 32 bytes or a string of at least 32 characters".to_owned())
}

/// Debug builds only: `DEV_PLATFORM_API_BASE=http://127.0.0.1:9100` points every platform API at a local mock for
/// manual QA; webhooks may then also point at a local receiver (`http://127.0.0.1:<port>/…`). Release builds ignore
/// the variable, so production can never be redirected.
fn dev_endpoints() -> Result<crate::platforms::Endpoints, String> {
    match var("DEV_PLATFORM_API_BASE") {
        Some(base) if cfg!(debug_assertions) => {
            let base = base.trim_end_matches('/');
            Url::parse(base).map_err(|_| "DEV_PLATFORM_API_BASE is not a valid URL".to_owned())?;
            tracing::warn!(%base, "platform APIs point to a local mock (DEV_PLATFORM_API_BASE)");
            crate::notify::allow_loopback_webhooks_for_tests();
            Ok(crate::platforms::Endpoints::mock(base))
        }
        _ => Ok(Default::default()),
    }
}

impl Config {
    pub fn from_env() -> Result<Self, String> {
        let token_key = parse_token_key(&required("TOKEN_ENC_KEY")?)?;

        let public_base_url: Url = var("PUBLIC_BASE_URL")
            .unwrap_or_else(|| "http://localhost:8080".into())
            .parse()
            .map_err(|_| "PUBLIC_BASE_URL is not a valid URL".to_owned())?;

        let bootstrap_admin = match (var("BOOTSTRAP_ADMIN_EMAIL"), var("BOOTSTRAP_ADMIN_PASSWORD")) {
            (Some(email), Some(password)) => Some((email, password)),
            _ => None,
        };

        Ok(Config {
            database_url: required("DATABASE_URL")?,
            bind_addr: var("BIND_ADDR")
                .unwrap_or_else(|| "0.0.0.0:8080".into())
                .parse()
                .map_err(|_| "BIND_ADDR must look like 0.0.0.0:8080".to_owned())?,
            public_base_url,
            admin_dir: var("ADMIN_DIR").map(PathBuf::from),
            mobile_dir: var("MOBILE_DIR").map(PathBuf::from),
            token_key,
            s3: S3Config {
                endpoint: required("S3_ENDPOINT")?,
                bucket: var("S3_BUCKET").unwrap_or_else(|| "fanout".into()),
                access_key: required("S3_ACCESS_KEY")?,
                secret_key: required("S3_SECRET_KEY")?,
                region: var("S3_REGION").unwrap_or_else(|| "us-east-1".into()),
            },
            max_upload_bytes: number("MAX_UPLOAD_BYTES", 4 * 1024 * 1024 * 1024)?,
            asset_quota_bytes: var("ASSET_QUOTA_BYTES").map(|v| v.parse()).transpose().map_err(|_| "ASSET_QUOTA_BYTES must be a number".to_owned())?,
            media_retention_days: number("MEDIA_RETENTION_DAYS", 30)?,
            bootstrap_admin,
            extra_allowed_origins: var("EXTRA_ALLOWED_ORIGINS")
                .map(|v| v.split(',').map(|o| o.trim().trim_end_matches('/').to_lowercase()).filter(|o| !o.is_empty()).collect())
                .unwrap_or_default(),
            legal: Legal {
                operator: var("LEGAL_OPERATOR"),
                address: var("LEGAL_ADDRESS"),
                contact_email: var("LEGAL_CONTACT_EMAIL"),
            },
            endpoints: dev_endpoints()?,
        })
    }

    /// True when a browser `Origin` header value may send cookie-authenticated writes.
    pub fn is_allowed_origin(&self, origin: &str) -> bool {
        let origin = origin.trim().trim_end_matches('/').to_lowercase();
        origin == self.public_base_url.origin().ascii_serialization().to_lowercase()
            || self.extra_allowed_origins.contains(&origin)
    }

    pub fn secure_cookies(&self) -> bool {
        self.public_base_url.scheme() == "https"
    }

    /// `https://hub.example.com/oauth/youtube/callback`
    pub fn redirect_uri(&self, platform: &str) -> String {
        let mut url = self.public_base_url.clone();
        url.set_path(&format!("/oauth/{platform}/callback"));
        url.to_string()
    }

    /// A minimal config for tests: no platform apps (they live in the database), in-memory storage is injected separately.
    pub fn for_tests(database_url: String) -> Self {
        Config {
            database_url,
            bind_addr: "127.0.0.1:0".parse().unwrap(),
            public_base_url: "http://localhost:8080".parse().unwrap(),
            admin_dir: None,
            mobile_dir: None,
            token_key: [7; 32],
            s3: S3Config {
                endpoint: String::new(),
                bucket: "test".into(),
                access_key: String::new(),
                secret_key: String::new(),
                region: "us-east-1".into(),
            },
            max_upload_bytes: 50 * 1024 * 1024,
            asset_quota_bytes: Some(10 * 1024 * 1024),
            media_retention_days: 30,
            bootstrap_admin: None,
            extra_allowed_origins: Vec::new(),
            legal: Legal::default(),
            endpoints: Default::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::parse_token_key;
    use base64::Engine;
    use sha2::{Digest, Sha256};

    #[test]
    fn token_key_from_base64() {
        let raw = [42u8; 32];
        let encoded = base64::engine::general_purpose::STANDARD.encode(raw);
        assert_eq!(parse_token_key(&encoded).unwrap(), raw);
    }

    #[test]
    fn token_key_derived_from_long_string() {
        let password = "Xk9vQ2mLp7RtZ4wB8nC1dF6gH3jK5sTq";
        assert_eq!(password.len(), 32);
        let expected: [u8; 32] = Sha256::digest(password.as_bytes()).into();
        assert_eq!(parse_token_key(password).unwrap(), expected);
        // Base64 that does not decode to 32 bytes but is long enough is hashed as well.
        let b64_24 = base64::engine::general_purpose::STANDARD.encode([1u8; 24]);
        assert_eq!(b64_24.len(), 32);
        let expected: [u8; 32] = Sha256::digest(b64_24.as_bytes()).into();
        assert_eq!(parse_token_key(&b64_24).unwrap(), expected);
    }

    #[test]
    fn token_key_too_short() {
        assert!(parse_token_key("short-password").is_err());
        assert!(parse_token_key(&"a".repeat(31)).is_err());
        assert!(parse_token_key("").is_err());
    }
}
