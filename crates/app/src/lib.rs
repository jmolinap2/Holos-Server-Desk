//! Holos Server Desk: pantalla de estado de los respaldos de la laptop servidor (escritorio y Android).
mod update;
mod viewmodel;

use holos_server_core::{config::ServerConfig, control, keygen, ssh::Ssh, status::read_status};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use viewmodel::{build_view, diagnose, View};

slint::include_modules!();

const CONFIG_FILE: &str = "config.toml";
const KEY_FILE: &str = "device_key";
const CRASH_FILE: &str = "crash.txt";

/// Un fallo (panic) deja su motivo en `crash.txt`; la app lo muestra al abrirse de nuevo.
fn install_crash_log(dir: &Path) {
    let path = dir.join(CRASH_FILE);
    std::panic::set_hook(Box::new(move |info| {
        let _ = std::fs::write(&path, format!("{info}"));
    }));
}

async fn fetch_inner(config_path: &Path) -> anyhow::Result<(View, String)> {
    let cfg = ServerConfig::load(config_path)?;
    let ssh = Ssh::connect(&cfg).await?;
    let route = ssh.route.clone();
    let result = read_status(&ssh, &cfg).await;
    let _ = ssh.close().await;
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs() as i64;
    Ok((build_view(&result?, now), route))
}

/// Consulta el servidor y siempre devuelve algo que mostrar: los datos, o el paso que falla y qué hacer.
async fn fetch(config_path: &Path, key_path: &Path) -> (View, String, bool) {
    let configured = ServerConfig::load(config_path).is_ok();
    let has_key = key_path.exists();
    match fetch_inner(config_path).await {
        Ok((mut view, route)) => {
            view.steps = diagnose(true, true, &Ok(route.clone())).steps;
            (view, route, true)
        }
        Err(e) => {
            let d = diagnose(configured, has_key, &Err(format!("{e:#}")));
            let view = View {
                ok: false,
                title: d.headline,
                detail: d.help,
                free: "—".into(),
                schedule: "—".into(),
                rows: vec![],
                log: String::new(),
                steps: d.steps,
                badge: "Requiere atención".into(),
                action: d.action,
                schedule_note: String::new(),
                paused: false,
                time: String::new(),
                script: String::new(),
            };
            (view, String::new(), false)
        }
    }
}

fn apply(ui: &MainWindow, view: View, route: String, has_data: bool) {
    let verified = view.rows.iter().filter(|r| r.ok).count();
    let total = view.rows.len();
    ui.set_count_text(if total > 0 { format!("{verified} / {total}") } else { "—".into() }.into());
    ui.set_route_text(route.into());
    ui.set_has_data(has_data);
    let steps: Vec<StepRow> =
        view.steps.iter().map(|s| StepRow { label: s.label.clone().into(), state: s.state, note: s.note.clone().into() }).collect();
    ui.set_steps(ModelRc::new(VecModel::from(steps)));
    let rows: Vec<SnapshotRow> = view
        .rows
        .into_iter()
        .map(|r| SnapshotRow { title: r.title.into(), detail: r.detail.into(), ok: r.ok, images: r.images })
        .collect();
    ui.set_state_ok(view.ok);
    ui.set_state_badge(SharedString::from(view.badge));
    ui.set_action_kind(view.action);
    ui.set_paused(view.paused);
    ui.set_script_path(view.script.clone().into());
    if !view.time.is_empty() {
        ui.set_time_text(view.time.clone().into());
    }
    ui.set_schedule_note(SharedString::from(view.schedule_note));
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

fn save_settings(dir: &Path, host: &str, tailscale: &str, port: &str, user: &str, fingerprint: &str) -> anyhow::Result<()> {
    let (host, tailscale, user, fingerprint) = (host.trim(), tailscale.trim(), user.trim(), fingerprint.trim());
    anyhow::ensure!(!host.is_empty() || !tailscale.is_empty(), "Indica la dirección de Tailscale o la del Wi-Fi de casa.");
    anyhow::ensure!(!user.is_empty(), "Indica el usuario.");
    anyhow::ensure!(fingerprint.starts_with("SHA256:"), "La huella del servidor es obligatoria (SHA256:...).");
    let port: u16 = port.trim().parse().map_err(|_| anyhow::anyhow!("Puerto no válido."))?;
    ensure_device_key(dir)?;
    ServerConfig {
        host: host.into(),
        tailscale_host: (!tailscale.is_empty()).then(|| tailscale.to_string()),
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
    install_crash_log(&config_dir);
    let ui = MainWindow::new()?;
    let config_path = config_dir.join(CONFIG_FILE);
    if let Ok(text) = std::fs::read_to_string(config_dir.join(CRASH_FILE)) {
        let _ = std::fs::remove_file(config_dir.join(CRASH_FILE));
        ui.set_state_title("La app se cerró la última vez".into());
        ui.set_state_detail(text.chars().take(600).collect::<String>().into());
    }

    match ServerConfig::load(&config_path) {
        Ok(cfg) => {
            ui.set_cfg_host(cfg.host.into());
            ui.set_cfg_tailscale(cfg.tailscale_host.unwrap_or_default().into());
            ui.set_cfg_port(cfg.port.to_string().into());
            ui.set_cfg_user(cfg.user.into());
            ui.set_cfg_fingerprint(cfg.host_fingerprint.unwrap_or_default().into());
        }
        Err(_) => {
            ui.set_cfg_port("2222".into());
            ui.set_cfg_user("".into());
            ui.set_tab(2);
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
        let key = config_dir.join(KEY_FILE);
        move || {
            let weak = weak.clone();
            let path = path.clone();
            let key = key.clone();
            if let Some(ui) = weak.upgrade() {
                ui.set_busy(true);
            }
            runtime.spawn(async move {
                let (view, route, ok) = fetch(&path, &key).await;
                let _ = weak.upgrade_in_event_loop(move |ui| apply(&ui, view, route, ok));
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
                &ui.get_cfg_tailscale(),
                &ui.get_cfg_port(),
                &ui.get_cfg_user(),
                &ui.get_cfg_fingerprint(),
            );
            match saved {
                Ok(()) => {
                    ui.set_settings_message("".into());
                    if let Ok(text) = std::fs::read_to_string(dir.join(KEY_FILE)) {
                        if let Ok(line) = keygen::public_line(&text) {
                            ui.set_public_key(line.into());
                        }
                    }
                    ui.set_tab(0);
                    refresh();
                }
                Err(e) => ui.set_settings_message(format!("{e:#}").into()),
            }
        });
    }

    ui.set_app_version(env!("CARGO_PKG_VERSION").into());
    setup_updates(&ui);

    // Android dibuja bajo la barra de estado y la de navegación: se deja ese margen.
    #[cfg(target_os = "android")]
    {
        ui.set_inset_top(36.0);
        ui.set_inset_bottom(56.0);
    }

    {
        let weak = ui.as_weak();
        ui.on_copy_key(move || {
            let Some(ui) = weak.upgrade() else { return };
            let text = ui.get_public_key().to_string();
            ui.set_key_message(match copy_to_clipboard(&text) {
                Ok(()) => "Clave copiada. Pégala donde la necesites.".into(),
                Err(e) => format!("No se pudo copiar: {e:#}").into(),
            });
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_share_key(move || {
            let Some(ui) = weak.upgrade() else { return };
            let text = ui.get_public_key().to_string();
            if let Err(e) = share(&text) {
                ui.set_key_message(format!("No se pudo compartir: {e:#}").into());
            }
        });
    }

    // Acciones sobre los respaldos: cada una abre su sesión, ejecuta, y vuelve a leer el estado.
    {
        let weak = ui.as_weak();
        let runtime = runtime.clone();
        let path = config_path.clone();
        let refresh = refresh.clone();
        let act = move |kind: u8| {
            let Some(ui) = weak.upgrade() else { return };
            let script = ui.get_script_path().to_string();
            let paused = ui.get_paused();
            let time = ui.get_time_text().to_string();
            ui.set_control_busy(true);
            ui.set_control_message("".into());
            let (weak, path, refresh) = (weak.clone(), path.clone(), refresh.clone());
            runtime.spawn(async move {
                let result: anyhow::Result<&str> = async {
                    let cfg = ServerConfig::load(&path)?;
                    let ssh = Ssh::connect(&cfg).await?;
                    let r = match kind {
                        0 => control::run_now(&ssh, &script).await.map(|_| "Respaldo iniciado. Tarda unos 2 minutos; toca actualizar para ver el resultado."),
                        1 => control::set_paused(&ssh, !paused).await.map(|_| if paused { "Respaldos reanudados." } else { "Respaldos pausados." }),
                        _ => {
                            let (h, m) = control::parse_time(&time)?;
                            control::set_time(&ssh, h, m).await.map(|_| "Hora guardada.")
                        }
                    };
                    let _ = ssh.close().await;
                    r
                }
                .await;
                let message = match result {
                    Ok(text) => text.to_string(),
                    Err(e) => format!("No se pudo: {e:#}"),
                };
                let _ = weak.upgrade_in_event_loop(move |ui| {
                    ui.set_control_busy(false);
                    ui.set_control_message(message.into());
                });
                let _ = weak.upgrade_in_event_loop(move |_| refresh());
            });
        };
        let a = act.clone();
        ui.on_run_now(move || a(0));
        let a = act.clone();
        ui.on_toggle_pause(move || a(1));
        ui.on_save_time(move || act(2));
    }

    refresh();
    ui.run()
}

/// Busca actualizaciones al abrir; en Android, el botón descarga, verifica el SHA-256 e instala.
fn setup_updates(ui: &MainWindow) {
    use std::sync::Mutex;
    let pending: Arc<Mutex<Option<update::Manifest>>> = Arc::new(Mutex::new(None));

    {
        let weak = ui.as_weak();
        let pending = pending.clone();
        std::thread::spawn(move || {
            if let Ok(Some(m)) = update::check(update::UPDATE_URL, update::current_version_code()) {
                let text = format!("Hay una versión nueva: {}", m.version_name);
                *pending.lock().unwrap() = Some(m);
                let _ = weak.upgrade_in_event_loop(move |ui| {
                    ui.set_update_text(text.into());
                    ui.set_update_visible(true);
                });
            }
        });
    }

    let weak = ui.as_weak();
    ui.on_install_update(move || {
        let Some(manifest) = pending.lock().unwrap().clone() else { return };
        let weak = weak.clone();
        if let Some(ui) = weak.upgrade() {
            ui.set_update_busy(true);
        }
        std::thread::spawn(move || {
            let say = |text: String, busy: bool| {
                let _ = weak.upgrade_in_event_loop(move |ui| {
                    ui.set_update_text(text.into());
                    ui.set_update_busy(busy);
                });
            };
            match download_and_install(&manifest, &say) {
                Ok(()) => say("Confirma la instalación en la ventana del sistema.".into(), false),
                Err(e) => say(format!("No se pudo actualizar: {e:#}"), false),
            }
        });
    });
}

#[cfg(target_os = "android")]
fn copy_to_clipboard(text: &str) -> anyhow::Result<()> {
    update::android::copy_text(text)
}
#[cfg(not(target_os = "android"))]
fn copy_to_clipboard(_: &str) -> anyhow::Result<()> {
    anyhow::bail!("solo disponible en Android")
}
#[cfg(target_os = "android")]
fn share(text: &str) -> anyhow::Result<()> {
    update::android::share_text(text)
}
#[cfg(not(target_os = "android"))]
fn share(_: &str) -> anyhow::Result<()> {
    anyhow::bail!("solo disponible en Android")
}

#[cfg(target_os = "android")]
fn download_and_install(manifest: &update::Manifest, say: &dyn Fn(String, bool)) -> anyhow::Result<()> {
    use update::android as a;
    let url = manifest.apk_full_url(update::UPDATE_URL)?;
    say("Descargando…".into(), true);
    let id = a::start_download(&url)?;
    let mut waited = 0;
    loop {
        match a::download_status(id)? {
            8 => break,
            16 | 0 => anyhow::bail!("La descarga falló."),
            _ => {}
        }
        waited += 1;
        anyhow::ensure!(waited < 600, "La descarga tardó demasiado.");
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
    say("Verificando…".into(), true);
    let sha = update::sha256_file(&a::apk_path()?)?;
    anyhow::ensure!(sha.eq_ignore_ascii_case(&manifest.sha256), "El SHA-256 no coincide: se descarta el APK.");
    a::install(id)
}

#[cfg(not(target_os = "android"))]
fn download_and_install(_: &update::Manifest, _: &dyn Fn(String, bool)) -> anyhow::Result<()> {
    anyhow::bail!("La actualización automática solo funciona en Android.")
}

#[cfg(target_os = "android")]
#[no_mangle]
fn android_main(app: slint::android::AndroidApp) {
    let dir = app.internal_data_path().unwrap_or_else(|| PathBuf::from("."));
    slint::android::init(app).expect("iniciar el backend de Android");
    run(dir).expect("ejecutar la app");
}

/// Skia (precompilado con libc++ de LLVM 19+) llama a `std::__ndk1::__hash_memory`, que no existe en el
/// libc++ del NDK 27 ni en el del sistema Android; sin él la librería no carga (dlopen failed).
/// Se aporta aquí con un hash FNV-1a: solo debe ser determinista dentro del proceso (lo usa para tablas hash).
#[cfg(target_os = "android")]
#[no_mangle]
pub extern "C" fn _ZNSt6__ndk113__hash_memoryEPKvm(ptr: *const u8, len: usize) -> usize {
    let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in bytes {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash as usize
}
