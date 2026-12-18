//! Holos Server Desk: pantalla de estado de los respaldos de la laptop servidor (escritorio y Android).
mod viewmodel;

use holos_server_core::{config::ServerConfig, keygen, ssh::Ssh, status::read_status};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use viewmodel::{build_view, View};

slint::include_modules!();

const CONFIG_FILE: &str = "config.toml";
const KEY_FILE: &str = "device_key";

async fn fetch(config_path: &Path) -> anyhow::Result<View> {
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
        .map(|r| SnapshotRow { title: r.title.into(), detail: r.detail.into(), ok: r.ok, images: r.images })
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

/// Crea la clave del dispositivo si no existe y devuelve su línea pública.
fn ensure_device_key(dir: &Path) -> anyhow::Result<String> {
    let path = dir.join(KEY_FILE);
    if let Ok(text) = std::fs::read_to_string(&path) {
        return keygen::public_line(&text);
    }
    std::fs::create_dir_all(dir)?;
    let key = keygen::generate("holos-server-desk")?;
    std::fs::write(&path, &key.private_openssh)?;
    Ok(key.public_openssh)
}

fn save_settings(dir: &Path, host: &str, port: &str, user: &str, fingerprint: &str) -> anyhow::Result<()> {
    let (host, user, fingerprint) = (host.trim(), user.trim(), fingerprint.trim());
    anyhow::ensure!(!host.is_empty() && !user.is_empty(), "Indica servidor y usuario.");
    anyhow::ensure!(fingerprint.starts_with("SHA256:"), "La huella del servidor es obligatoria (SHA256:...).");
    let port: u16 = port.trim().parse().map_err(|_| anyhow::anyhow!("Puerto no válido."))?;
    ensure_device_key(dir)?;
    ServerConfig {
        host: host.into(),
        port,
        user: user.into(),
        key_path: dir.join(KEY_FILE),
        host_fingerprint: Some(fingerprint.into()),
        backups_dir: "/mnt/d/HOLOS-RESPALDOS".into(),
    }
    .save(&dir.join(CONFIG_FILE))
}

/// `config_dir`: carpeta privada de la app (configuración y clave del dispositivo).
pub fn run(config_dir: PathBuf) -> Result<(), slint::PlatformError> {
    let ui = MainWindow::new()?;
    let config_path = config_dir.join(CONFIG_FILE);

    match ServerConfig::load(&config_path) {
        Ok(cfg) => {
            ui.set_cfg_host(cfg.host.into());
            ui.set_cfg_port(cfg.port.to_string().into());
            ui.set_cfg_user(cfg.user.into());
            ui.set_cfg_fingerprint(cfg.host_fingerprint.unwrap_or_default().into());
        }
        Err(_) => {
            ui.set_cfg_port("2222".into());
            ui.set_cfg_user("usuario".into());
            ui.set_show_settings(true);
        }
    }
    if let Ok(text) = std::fs::read_to_string(config_dir.join(KEY_FILE)) {
        if let Ok(line) = keygen::public_line(&text) {
            ui.set_public_key(line.into());
        }
    }

    // Un solo hilo de trabajo: la app casi siempre espera a la red y así gasta menos memoria.
    let runtime = Arc::new(
        tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().expect("iniciar el runtime"),
    );
    let refresh = {
        let weak = ui.as_weak();
        let runtime = runtime.clone();
        let path = config_path.clone();
        move || {
            let weak = weak.clone();
            let path = path.clone();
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

    {
        let weak = ui.as_weak();
        let dir = config_dir.clone();
        ui.on_generate_key(move || {
            if let Some(ui) = weak.upgrade() {
                match ensure_device_key(&dir) {
                    Ok(line) => {
                        ui.set_public_key(line.into());
                        ui.set_settings_message("".into());
                    }
                    Err(e) => ui.set_settings_message(format!("{e:#}").into()),
                }
            }
        });
    }
    {
        let weak = ui.as_weak();
        let dir = config_dir.clone();
        let refresh = refresh.clone();
        ui.on_save_settings(move || {
            let Some(ui) = weak.upgrade() else { return };
            let saved = save_settings(
                &dir,
                &ui.get_cfg_host(),
                &ui.get_cfg_port(),
                &ui.get_cfg_user(),
                &ui.get_cfg_fingerprint(),
            );
            match saved {
                Ok(()) => {
                    ui.set_settings_message("".into());
                    ui.set_show_settings(false);
                    refresh();
                }
                Err(e) => ui.set_settings_message(format!("{e:#}").into()),
            }
        });
    }

    if config_path.exists() {
        refresh();
    }
    ui.run()
}

#[cfg(target_os = "android")]
#[no_mangle]
fn android_main(app: slint::android::AndroidApp) {
    let dir = app.internal_data_path().unwrap_or_else(|| PathBuf::from("."));
    slint::android::init(app).expect("iniciar el backend de Android");
    run(dir).expect("ejecutar la app");
}
