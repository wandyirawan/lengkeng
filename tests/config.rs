//! Config fail-fast dengan reader tiruan (pola salak).

use lengkeng::config::Config;

fn env_of<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
    let owned: Vec<(String, Option<String>)> = pairs
        .iter()
        .map(|(k, v)| {
            (
                k.to_string(),
                if v.is_empty() {
                    None
                } else {
                    Some(v.to_string())
                },
            )
        })
        .collect();
    move |key| {
        owned
            .iter()
            .find(|(k, _)| k == key)
            .and_then(|(_, v)| v.clone())
    }
}

#[test]
fn database_url_wajib() {
    let err = Config::from_reader(env_of(&[])).expect_err("harus gagal tanpa DATABASE_URL");
    assert_eq!(err.key, "DATABASE_URL");
}

#[test]
fn config_minimal_memakai_default_bind() {
    let cfg = Config::from_reader(env_of(&[("DATABASE_URL", "postgres://x/y")])).unwrap();
    assert_eq!(cfg.bind, "127.0.0.1:4006");
    assert!(cfg.iam.is_none());
    assert!(cfg.nats_url.is_none());
}

#[test]
fn iam_setengah_terisi_itu_error() {
    let err = Config::from_reader(env_of(&[
        ("DATABASE_URL", "postgres://x/y"),
        ("IAM_URL", "http://iam:8080"),
    ]))
    .expect_err("harus gagal");
    assert_eq!(err.key, "IAM_URL/IAM_JWKS_URL");
}

#[test]
fn iam_lengkap_dibaca_dengan_audience_lengkeng() {
    let cfg = Config::from_reader(env_of(&[
        ("DATABASE_URL", "postgres://x/y"),
        ("IAM_URL", "http://iam:8080"),
        ("IAM_JWKS_URL", "http://iam:8080/.well-known/jwks.json"),
        ("IAM_JWT_AUDIENCE", "lengkeng"),
    ]))
    .unwrap();
    let iam = cfg.iam.expect("Some");
    assert_eq!(iam.app_slug, "lengkeng");
    assert_eq!(iam.jwt_audience.as_deref(), Some("lengkeng"));
    assert_eq!(iam.mutating_roles, vec!["admin", "superadmin"]);
}
