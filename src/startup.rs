//! Wiring boot: config → telemetry/health (pomace `boot`) → pool →
//! IAM opsional → outbox worker opsional → serve (pola salak).

use axum::Router;

use crate::config::Config;
use crate::{api, state::AppState};

pub fn build_app(state: AppState) -> Router {
    let auth = state.auth.clone();
    pomace::boot(pomace::Boot::new("lengkeng")).merge(api::routes(auth).with_state(state))
}

pub async fn run() -> anyhow::Result<()> {
    let cfg = Config::from_env()?;
    let iam_missing = cfg.iam.is_none();

    let state = AppState::from_config(&cfg).await?;
    tracing::info!(bind = %cfg.bind, "pool siap, menandai ready");
    pomace::health::set_ready();

    let worker = match &cfg.nats_url {
        Some(url) => {
            let handle = crate::events::spawn(state.pool.clone(), url.clone());
            tracing::info!(nats_url = %url, "outbox worker menyala");
            Some(handle)
        }
        None => {
            tracing::warn!(
                "NATS_URL tidak diset — outbox worker tidak dijalankan (dev only), event tertahan di event_outbox"
            );
            None
        }
    };

    let app = build_app(state);

    if iam_missing {
        tracing::warn!(
            "IAM_URL/IAM_JWKS_URL tidak diset — middleware auth tidak dipasang; route mutasi TERBUKA tanpa token (dev only)"
        );
    }

    let result = pomace::serve(&cfg.bind, app).await;

    if let Some(worker) = worker {
        worker.stop();
        worker.join().await;
    }
    result
}
