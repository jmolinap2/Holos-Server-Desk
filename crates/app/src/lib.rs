//! Holos Server Desk: pantalla de estado de los respaldos de la laptop servidor (escritorio y Android).
mod viewmodel;

use holos_server_core::{config::ServerConfig, ssh::Ssh, status::read_status};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use viewmodel::{build_view, View};

slint::include_modules!();

async fn fetch(config_path: &PathBuf) -> anyhow::Result<View> {
    let cfg = ServerConfig::load(config_path)?;
    let ssh = Ssh::connect(&cfg).await?;
    let result = read_status(&ssh, &cfg).await;
    let _ = ssh.close().await;
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs() as i64;
    Ok(build_view(&result?, now))
}

fn error_view(error: &anyhow::Error) -> View {
    View {
        ok: false,
        title: "No se pudo consultar el servidor".into(),
        detail: format!("{error:#}"),
        free: "—".into(),
        schedule: "—".into(),
        rows: vec![],
        log: String::new(),
    }
}

fn apply(ui: &MainWindow, view: View) {
    let rows: Vec<SnapshotRow> = view
        .rows
        .into_iter()
        .map(|r| SnapshotRow {
            title: r.title.into(),
            detail: r.detail.into(),
            ok: r.ok,
            images: r.images,
        })
        .collect();
    ui.set_state_ok(view.ok);
    ui.set_state_title(SharedString::from(view.title));
    ui.set_state_detail(SharedString::from(view.detail));
    ui.set_free_text(SharedString::from(view.free));
    ui.set_schedule_text(SharedString::from(view.schedule));
    ui.set_log_text(SharedString::from(view.log));
    ui.set_snapshots(ModelRc::new(VecModel::from(rows)));
    ui.set_busy(false);
}

pub fn run(config_path: PathBuf) -> Result<(), slint::PlatformError> {
    let ui = MainWindow::new()?;
    // Un solo hilo de trabajo: la app casi siempre espera a la red y así gasta menos memoria.
    let runtime = Arc::new(
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .expect("iniciar el runtime"),
    );
    let refresh = {
        let weak = ui.as_weak();
        let runtime = runtime.clone();
        move || {
            let weak = weak.clone();
            let path = config_path.clone();
            if let Some(ui) = weak.upgrade() {
                ui.set_busy(true);
            }
            runtime.spawn(async move {
                let view = match fetch(&path).await {
                    Ok(v) => v,
                    Err(e) => error_view(&e),
                };
                let _ = weak.upgrade_in_event_loop(move |ui| apply(&ui, view));
            });
        }
    };
    ui.on_refresh(refresh.clone());
    refresh();
    ui.run()
}
