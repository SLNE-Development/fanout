use std::net::SocketAddr;
use std::path::PathBuf;

use base64::Engine;
use url::Url;

/// OAuth client of one platform app (from the Hub's ENV).
#[derive(Clone, Debug)]
pub struct OAuthApp {
    pub client_id: String,
    pub client_secret: String,
}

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
    pub token_key: [u8; 32],
    pub s3: S3Config,
    pub youtube: Option<OAuthApp>,
    pub tiktok: Option<OAuthApp>,
    pub instagram: Option<OAuthApp>,
    pub max_upload_bytes: u64,
    pub asset_quota_bytes: Option<u64>,
    pub media_retention_days: i64,
    pub bootstrap_admin: Option<(String, String)>,
    /// Further browser origins (besides the one of `public_base_url`) allowed to send cookie-authenticated writes,
    /// e.g. `http://localhost:5173` for the admin dev server. From `EXTRA_ALLOWED_ORIGINS` (comma-separated).
    pub extra_allowed_origins: Vec<String>,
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

fn app(id: &str, secret: &str) -> Option<OAuthApp> {
    Some(OAuthApp { client_id: var(id)?, client_secret: var(secret)? })
}

impl Config {
    pub fn from_env() -> Result<Self, String> {
        let key_b64 = required("TOKEN_ENC_KEY")?;
        let key = base64::engine::general_purpose::STANDARD
            .decode(&key_b64)
            .map_err(|_| "TOKEN_ENC_KEY must be base64".to_owned())?;
        let token_key: [u8; 32] = key.try_into().map_err(|_| "TOKEN_ENC_KEY must decode to 32 bytes".to_owned())?;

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
            token_key,
            s3: S3Config {
                endpoint: required("S3_ENDPOINT")?,
                bucket: var("S3_BUCKET").unwrap_or_else(|| "fanout".into()),
                access_key: required("S3_ACCESS_KEY")?,
                secret_key: required("S3_SECRET_KEY")?,
                region: var("S3_REGION").unwrap_or_else(|| "us-east-1".into()),
            },
            youtube: app("YOUTUBE_CLIENT_ID", "YOUTUBE_CLIENT_SECRET"),
            tiktok: app("TIKTOK_CLIENT_KEY", "TIKTOK_CLIENT_SECRET"),
            instagram: app("INSTAGRAM_APP_ID", "INSTAGRAM_APP_SECRET"),
            max_upload_bytes: number("MAX_UPLOAD_BYTES", 4 * 1024 * 1024 * 1024)?,
            asset_quota_bytes: var("ASSET_QUOTA_BYTES").map(|v| v.parse()).transpose().map_err(|_| "ASSET_QUOTA_BYTES must be a number".to_owned())?,
            media_retention_days: number("MEDIA_RETENTION_DAYS", 30)?,
            bootstrap_admin,
            extra_allowed_origins: var("EXTRA_ALLOWED_ORIGINS")
                .map(|v| v.split(',').map(|o| o.trim().trim_end_matches('/').to_lowercase()).filter(|o| !o.is_empty()).collect())
                .unwrap_or_default(),
        })
    }

    /// True when a browser `Origin` header value may send cookie-authenticated writes.
    pub fn is_allowed_origin(&self, origin: &str) -> bool {
        let origin = origin.trim().trim_end_matches('/').to_lowercase();
        origin == self.public_base_url.origin().ascii_serialization().to_lowercase()
            || self.extra_allowed_origins.iter().any(|o| *o == origin)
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

    /// A minimal config for tests: no platforms, in-memory storage is injected separately.
    pub fn for_tests(database_url: String) -> Self {
        Config {
            database_url,
            bind_addr: "127.0.0.1:0".parse().unwrap(),
            public_base_url: "http://localhost:8080".parse().unwrap(),
            admin_dir: None,
            token_key: [7; 32],
            s3: S3Config {
                endpoint: String::new(),
                bucket: "test".into(),
                access_key: String::new(),
                secret_key: String::new(),
                region: "us-east-1".into(),
            },
            youtube: None,
            tiktok: None,
            instagram: None,
            max_upload_bytes: 50 * 1024 * 1024,
            asset_quota_bytes: Some(10 * 1024 * 1024),
            media_retention_days: 30,
            bootstrap_admin: None,
            extra_allowed_origins: Vec::new(),
        }
    }
}
