//! Config fail-fast: env wajib kosong = proses mati di boot. Semua
//! pembacaan lewat helper pomace (`pomace::config`).
//!
//! `IAM_*` opsional (keduanya kosong atau keduanya terisi; setengah =
//! error). Tanpa IAM, middleware auth tidak dipasang (dev). `NATS_URL`
//! opsional: tidak diset = outbox worker mati + warning.

use pomace::config::{ConfigError, optional_env, split_list};

#[derive(Debug, Clone)]
pub struct IamConfig {
    pub iam_url: String,
    pub iam_jwks_url: String,
    pub jwt_issuer: Option<String>,
    pub jwt_audience: Option<String>,
    /// Slug app di sanca. Default `lengkeng`, bisa ditimpa `IAM_APP_SLUG`.
    pub app_slug: String,
    /// Role yang boleh mutasi. Default `admin,superadmin`; `["*"]` = semua.
    pub mutating_roles: Vec<String>,
}

fn default_mutating_roles() -> Vec<String> {
    vec!["admin".into(), "superadmin".into()]
}

#[derive(Debug, Clone)]
pub struct Config {
    /// Wajib — `DATABASE_URL`.
    pub database_url: String,
    /// `LENGKENG_BIND`, default `127.0.0.1:4006`.
    pub bind: String,
    /// IAM opsional; `None` = middleware auth tidak dipasang (dev).
    pub iam: Option<IamConfig>,
    /// `NATS_URL` opsional; tidak diset = worker mati + warning boot.
    pub nats_url: Option<String>,
}

impl Config {
    pub fn from_env() -> Result<Self, ConfigError> {
        Self::from_reader(optional_env)
    }

    pub fn from_reader(reader: impl Fn(&str) -> Option<String>) -> Result<Self, ConfigError> {
        let database_url = reader("DATABASE_URL").ok_or_else(|| ConfigError {
            key: "DATABASE_URL".into(),
            reason: "wajib diisi (env kosong atau tidak diset)".into(),
        })?;

        let bind = reader("LENGKENG_BIND").unwrap_or_else(|| "127.0.0.1:4006".to_string());

        let iam = match (reader("IAM_URL"), reader("IAM_JWKS_URL")) {
            (Some(iam_url), Some(iam_jwks_url)) => {
                let mutating_roles = match reader("MUTATING_ROLES") {
                    Some(raw) => {
                        let roles = split_list(&raw);
                        if roles.is_empty() {
                            vec!["*".to_string()]
                        } else {
                            roles
                        }
                    }
                    None => default_mutating_roles(),
                };
                Some(IamConfig {
                    iam_url,
                    iam_jwks_url,
                    jwt_issuer: reader("IAM_JWT_ISSUER"),
                    jwt_audience: reader("IAM_JWT_AUDIENCE"),
                    app_slug: reader("IAM_APP_SLUG").unwrap_or_else(|| "lengkeng".to_string()),
                    mutating_roles,
                })
            }
            (Some(_), None) | (None, Some(_)) => {
                return Err(ConfigError {
                    key: "IAM_URL/IAM_JWKS_URL".into(),
                    reason: "satu di antara keduanya terisi, satu kosong — \
                             isi keduanya, atau keduanya kosong"
                        .into(),
                });
            }
            (None, None) => None,
        };

        Ok(Self {
            database_url,
            bind,
            iam,
            nats_url: reader("NATS_URL"),
        })
    }
}

/// Rakit `pomace::auth::AuthConfig` dari config lengkeng — murni.
pub fn auth_config(iam: &IamConfig) -> pomace::auth::AuthConfig {
    pomace::auth::AuthConfig {
        iam_url: iam.iam_url.clone(),
        iam_jwks_url: iam.iam_jwks_url.clone(),
        jwt_issuer: iam.jwt_issuer.clone(),
        jwt_audience: iam.jwt_audience.clone(),
        mutating_roles: iam.mutating_roles.clone(),
    }
}
