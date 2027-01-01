//! Holos Server Desk: ver y gestionar los respaldos de la laptop servidor (escritorio y Android).
mod mejoras;
mod update;
mod viewmodel;

use holos_server_core::{
    config::ServerConfig,
    control::{execute, restore_test_command, Action},
    keygen,
    medicion::{apply, read_measurement, Change, Measurement, Mode, NOT_INSTALLED},
    ssh::Ssh,
    status::{read_status, BackupStatus, Images, Settings},
};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::path::{Path, PathBuf};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};
use viewmodel::{ago, build_view, clean_fingerprint, describe, diagnose, finished, is_connection_error, Diagnosis};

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

/// Cada cuánto se vuelve a consultar mientras el servidor está trabajando.
const POLL: Duration = Duration::from_secs(4);

/// En escritorio la ventana suele quedar abierta: se vuelve a consultar sola. En el teléfono no, por la batería.
const IDLE_REFRESH: Duration = Duration::from_secs(300);
/// La app puede quedar abierta días en segundo plano: se vuelve a mirar si hay versión nueva.
const UPDATE_EVERY: Duration = Duration::from_secs(6 * 3600);
const ON_ANDROID: bool = cfg!(target_os = "android");

thread_local! {
    /// Última lectura del servidor (hilo de la interfaz): sirve para avisar de lo que terminó desde entonces.
    static LAST: RefCell<Option<(BackupStatus, Instant)>> = const { RefCell::new(None) };
}

/// Abre una sesión, ejecuta la orden (si hay) y lee el estado resultante: (estado, ruta de conexión).
async fn session(config_path: &Path, action: Option<&Action>) -> anyhow::Result<(BackupStatus, String)> {
    let ssh = Ssh::connect(&ServerConfig::load(config_path)?).await?;
    let result = async {
        if let Some(action) = action {
            execute(&ssh, action).await?;
            // Lo que se lanza en segundo plano tarda un instante en empezar.
            if matches!(action, Action::Backup { .. } | Action::Verify(_)) {
                tokio::time::sleep(Duration::from_millis(800)).await;
            }
        }
        read_status(&ssh).await
    }
    .await;
    let route = ssh.route.clone();
    let _ = ssh.close().await;
    Ok((result?, route))
}

/// La medición va en su propia sesión: solo se pide al mirar la pestaña Mejoras. Con `change`, antes lo aplica.
/// `None`: se quitó y ya no hay qué leer.
async fn measurement_session(config_path: &Path, change: Option<Change>) -> anyhow::Result<Option<Measurement>> {
    let ssh = Ssh::connect(&ServerConfig::load(config_path)?).await?;
    let result = async {
        if let Some(change) = change {
            apply(&ssh, change).await?;
            if change == Change::Uninstall {
                return Ok(None);
            }
        }
        read_measurement(&ssh).await.map(Some)
    }
    .await;
    let _ = ssh.close().await;
    result
}

fn show_measurement(ui: &MainWindow, measurement: &Measurement) {
    let report = mejoras::build(measurement);
    let cards: Vec<ServiceCard> = report
        .cards
        .iter()
        .map(|c| {
            let metrics: Vec<Metric> = c
                .metrics
                .iter()
                .map(|m| Metric {
                    label: m.label.clone().into(),
                    before: m.before.clone().into(),
                    after: m.after.clone().into(),
                    delta: m.delta.clone().into(),
                    trend: m.trend as i32,
                })
                .collect();
            ServiceCard {
                name: c.name.clone().into(),
                versions: c.versions.clone().into(),
                note: c.note.clone().into(),
                metrics: ModelRc::new(VecModel::from(metrics)),
            }
        })
        .collect();
    ui.set_m_report(mejoras::as_text(&report).into());
    ui.set_m_headline(report.headline.into());
    ui.set_m_detail(report.detail.into());
    ui.set_m_warning(report.warning.into());
    ui.set_m_cards(ModelRc::new(VecModel::from(cards)));
    ui.set_m_message("".into());
    ui.set_m_mode(match measurement.mode {
        Some(Mode::Lite) => 0,
        Some(Mode::Normal) => 1,
        None => -1,
    });
    ui.set_m_state(1);
}

fn clear_measurement(ui: &MainWindow, state: i32) {
    ui.set_m_confirm_remove(false);
    ui.set_m_mode(-1);
    ui.set_m_cards(ModelRc::default());
    ui.set_m_report("".into());
    ui.set_m_message("".into());
    ui.set_m_state(state);
}

/// Sin instalar se explica cómo; cualquier otro fallo se avisa y se conserva lo que ya se había leído.
fn show_measurement_error(ui: &MainWindow, error: &str) {
    if error.contains(NOT_INSTALLED) {
        return clear_measurement(ui, 2);
    }
    ui.set_m_message(error.into());
}

fn to_form(s: &Settings) -> ScheduleForm {
    ScheduleForm {
        automatic: !s.paused,
        weekly: s.weekly,
        day: s.day.into(),
        hour: s.hour.into(),
        minute: s.minute.into(),
        images: match s.images {
            Images::Weekly => 0,
            Images::Always => 1,
            Images::Never => 2,
        },
        keep_days: s.keep_days.into(),
        keep_weeks: s.keep_weeks.into(),
    }
}

fn from_form(f: &ScheduleForm) -> Settings {
    let byte = |n: i32| n.clamp(0, 255) as u8;
    Settings {
        weekly: f.weekly,
        day: byte(f.day),
        hour: byte(f.hour),
        minute: byte(f.minute),
        paused: !f.automatic,
        images: match f.images {
            1 => Images::Always,
            2 => Images::Never,
            _ => Images::Weekly,
        },
        keep_days: byte(f.keep_days),
        keep_weeks: byte(f.keep_weeks),
    }
}

fn set_steps(ui: &MainWindow, d: &Diagnosis) {
    let steps: Vec<StepRow> =
        d.steps.iter().map(|s| StepRow { label: s.label.clone().into(), state: s.state, note: s.note.clone().into() }).collect();
    ui.set_steps(ModelRc::new(VecModel::from(steps)));
}

fn show_status(ui: &MainWindow, status: &BackupStatus, route: String) {
    let view = build_view(status);
    let rows: Vec<SnapshotRow> = view
        .rows
        .into_iter()
        .map(|r| SnapshotRow {
            title: r.title.into(),
            age: r.age.into(),
            size: r.size.into(),
            parts: r.parts.into(),
            badge: r.badge.into(),
            tone: r.tone as i32,
            check: r.check.into(),
            protected: r.protected,
            complete: r.complete,
            restore: (r.tone == viewmodel::Tone::Ok).then(|| restore_test_command(&r.name).ok()).flatten().unwrap_or_default().into(),
            name: r.name.into(),
        })
        .collect();
    set_steps(ui, &diagnose(true, true, &Ok(route.clone())));
    ui.set_route_text(route.into());
    ui.set_offline_text("".into());
    ui.set_action_kind(0);
    ui.set_tone(view.tone as i32);
    ui.set_state_badge(view.badge.into());
    ui.set_state_title(view.title.into());
    ui.set_state_detail(view.detail.into());
    ui.set_running(view.running);
    ui.set_progress(view.progress);
    ui.set_progress_text(view.progress_text.into());
    ui.set_next_text(view.next.into());
    ui.set_next_in(view.next_in.into());
    ui.set_storage_text(view.storage.into());
    ui.set_storage_note(view.storage_note.into());
    ui.set_storage_used(view.storage_used);
    ui.set_paused(status.settings.paused);
    ui.set_log_text(view.log.into());
    ui.set_history_text(view.history.into());
    let [plain, full] = view.estimate;
    ui.set_estimate_plain(plain.into());
    ui.set_estimate_full(full.into());
    ui.set_fits_plain(view.fits[0]);
    ui.set_fits_full(view.fits[1]);
    ui.set_updated_text("hace un momento".into());
    ui.set_snapshots(ModelRc::new(VecModel::from(rows)));
    // Lo que se esté editando en Horario no se pisa al actualizar.
    let editing = ui.get_has_data() && ui.get_dirty();
    let form = to_form(&status.settings);
    ui.set_saved(form.clone());
    if !editing {
        ui.set_form(form);
    }
    ui.set_has_data(true);
}

/// Sin conexión: si ya había datos se conservan y se avisa; si no, se explica qué paso falla y qué hacer.
fn show_failure(ui: &MainWindow, d: &Diagnosis) {
    set_steps(ui, d);
    ui.set_route_text("".into());
    if ui.get_has_data() {
        ui.set_offline_text(format!("{}. Se muestran los últimos datos, leídos", d.headline).into());
        return;
    }
    ui.set_tone(1);
    ui.set_state_badge("Requiere atención".into());
    ui.set_state_title(d.headline.clone().into());
    ui.set_state_detail(d.help.clone().into());
    ui.set_action_kind(d.action);
}

fn toast(ui: &MainWindow, text: &str, error: bool) {
    ui.set_toast_error(error);
    ui.set_toast(text.into());
}

/// La clave en uso: la que indique config.toml si existe (en escritorio puede ser otra), o la del dispositivo.
fn key_path(dir: &Path) -> PathBuf {
    ServerConfig::load(&dir.join(CONFIG_FILE)).ok().map(|c| c.key_path).filter(|p| p.is_file()).unwrap_or_else(|| dir.join(KEY_FILE))
}

/// Crea la clave del dispositivo si no existe y devuelve su línea pública.
fn ensure_device_key(dir: &Path) -> anyhow::Result<String> {
    let path = key_path(dir);
    if let Ok(text) = std::fs::read_to_string(&path) {
        return keygen::public_line(&text);
    }
    std::fs::create_dir_all(dir)?;
    let key = keygen::generate("holos-server-desk")?;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    std::io::Write::write_all(&mut options.open(&path)?, key.private_openssh.as_bytes())?;
    Ok(key.public_openssh)
}

/// Valida lo escrito en Ajustes. El error lleva el número de campo que se marca en la pantalla (`settings-field`).
fn parse_settings(host: &str, tailscale: &str, port: &str, user: &str, fingerprint: &str) -> Result<ServerConfig, (i32, &'static str)> {
    let (host, tailscale, user) = (host.trim(), tailscale.trim(), user.trim());
    let address = |a: &str| a.chars().all(|c| c.is_ascii_alphanumeric() || ".-:".contains(c));
    if host.is_empty() && tailscale.is_empty() {
        return Err((1, "Escribe esta dirección o la del Wi-Fi de casa."));
    }
    if !address(tailscale) {
        return Err((1, "Solo la dirección, sin espacios ni «http://»."));
    }
    if !address(host) {
        return Err((2, "Solo la dirección, sin espacios ni «http://»."));
    }
    if user.is_empty() {
        return Err((4, "Escribe el usuario."));
    }
    let port = port.trim().parse().ok().filter(|p| *p > 0).ok_or((3, "No válido."))?;
    let fingerprint = clean_fingerprint(fingerprint).ok_or((5, "Debe ser SHA256: seguido de 43 caracteres."))?;
    Ok(ServerConfig {
        host: host.into(),
        tailscale_host: (!tailscale.is_empty()).then(|| tailscale.to_string()),
        port,
        user: user.into(),
        key_path: PathBuf::new(),
        host_fingerprint: Some(fingerprint),
    })
}

fn save_settings(dir: &Path, mut config: ServerConfig) -> anyhow::Result<()> {
    config.key_path = key_path(dir);
    if !config.key_path.is_file() {
        ensure_device_key(dir)?;
    }
    config.save(&dir.join(CONFIG_FILE))
}

fn show_connection(ui: &MainWindow, cfg: ServerConfig) {
    ui.set_cfg_host(cfg.host.into());
    ui.set_cfg_tailscale(cfg.tailscale_host.unwrap_or_default().into());
    ui.set_cfg_port(cfg.port.to_string().into());
    ui.set_cfg_user(cfg.user.into());
    ui.set_cfg_fingerprint(cfg.host_fingerprint.unwrap_or_default().into());
    ui.invoke_connection_saved();
}

fn settings_error(ui: &MainWindow, field: i32, message: &str) {
    ui.set_settings_message(message.into());
    ui.set_settings_field(field);
}

/// `config_dir`: carpeta privada de la app (configuración y clave del dispositivo).
pub fn run(config_dir: PathBuf) -> Result<(), slint::PlatformError> {
    install_crash_log(&config_dir);
    let ui = MainWindow::new()?;
    let config_path = config_dir.join(CONFIG_FILE);
    if let Ok(text) = std::fs::read_to_string(config_dir.join(CRASH_FILE)) {
        let _ = std::fs::remove_file(config_dir.join(CRASH_FILE));
        toast(&ui, &format!("La app se cerró la última vez: {}", text.chars().take(300).collect::<String>()), true);
    }

    match ServerConfig::load(&config_path) {
        Ok(cfg) => show_connection(&ui, cfg),
        Err(_) => {
            ui.set_cfg_port("2222".into());
            ui.set_cfg_user("".into());
            ui.set_tab(4);
        }
    }
    if let Ok(text) = std::fs::read_to_string(key_path(&config_dir)) {
        if let Ok(line) = keygen::public_line(&text) {
            ui.set_public_key(line.into());
        }
    }

    // Un solo hilo de trabajo: la app casi siempre espera a la red y así gasta menos memoria.
    let runtime = Arc::new(
        tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().expect("iniciar el runtime"),
    );
    // Todo pasa por aquí: una consulta, o una orden seguida de una consulta.
    let request = {
        let weak = ui.as_weak();
        let runtime = runtime.clone();
        let path = config_path.clone();
        let dir = config_dir.clone();
        move |action: Option<Action>, done: &'static str| {
            let Some(ui) = weak.upgrade() else { return };
            if ui.get_control_busy() || (ui.get_busy() && action.is_none()) {
                return;
            }
            ui.set_busy(true);
            ui.set_control_busy(action.is_some());
            let (weak, path, dir) = (weak.clone(), path.clone(), dir.clone());
            runtime.spawn(async move {
                let result = session(&path, action.as_ref()).await.map_err(|e| {
                    let message = format!("{e:#}");
                    let d = diagnose(ServerConfig::load(&path).is_ok(), key_path(&dir).exists(), &Err(message.clone()));
                    (message, d)
                });
                let _ = weak.upgrade_in_event_loop(move |ui| {
                    // Una consulta que terminó mientras hay una orden en marcha: manda el resultado de la orden.
                    if action.is_none() && ui.get_control_busy() {
                        return;
                    }
                    ui.set_busy(false);
                    ui.set_control_busy(false);
                    match result {
                        Ok((status, route)) => {
                            // Tras cambiar el horario, el formulario vuelve a ser lo que tiene el servidor.
                            if matches!(action, Some(Action::Configure(_) | Action::SetPaused(_))) {
                                ui.set_form(ui.get_saved());
                            }
                            show_status(&ui, &status, route);
                            let before = LAST.replace(Some((status.clone(), Instant::now())));
                            match before.and_then(|(b, _)| finished(&b, &status)) {
                                Some((text, error)) => toast(&ui, &text, error),
                                None if action.is_some() => toast(&ui, done, false),
                                None => {}
                            }
                        }
                        Err((message, d)) if action.is_some() && is_connection_error(&message) => {
                            toast(&ui, &format!("No se hizo: {}.", d.headline), true);
                            show_failure(&ui, &d);
                        }
                        // Una orden rechazada no significa que se haya perdido la conexión.
                        Err((message, _)) if action.is_some() => toast(&ui, &message, true),
                        Err((_, d)) => show_failure(&ui, &d),
                    }
                });
            });
        }
    };
    let refresh = {
        let request = request.clone();
        move || request(None, "")
    };
    // Mientras el servidor trabaja, el progreso se actualiza solo.
    let poll = slint::Timer::default();
    {
        let weak = ui.as_weak();
        let refresh = refresh.clone();
        poll.start(slint::TimerMode::Repeated, POLL, move || {
            if weak.upgrade().is_some_and(|ui| ui.get_running()) {
                refresh();
            }
        });
    }
    ui.on_refresh(refresh.clone());
    let measure = {
        let weak = ui.as_weak();
        let runtime = runtime.clone();
        let path = config_path.clone();
        let dir = config_dir.clone();
        move |change: Option<Change>| {
            let Some(ui) = weak.upgrade() else { return };
            if ui.get_m_loading() {
                return;
            }
            ui.set_m_loading(true);
            let (weak, path, dir) = (weak.clone(), path.clone(), dir.clone());
            runtime.spawn(async move {
                let result = measurement_session(&path, change).await.map_err(|e| {
                    let message = format!("{e:#}");
                    let d = diagnose(ServerConfig::load(&path).is_ok(), key_path(&dir).exists(), &Err(message.clone()));
                    // Si falta configurar, autorizar o alcanzar el servidor, el mismo aviso que en Inicio.
                    if d.action == 0 { message } else { format!("{}. {}", d.headline, d.help) }
                });
                let _ = weak.upgrade_in_event_loop(move |ui| {
                    ui.set_m_loading(false);
                    match result {
                        Ok(measurement) => {
                            match measurement {
                                Some(measurement) => show_measurement(&ui, &measurement),
                                None => clear_measurement(&ui, 2),
                            }
                            if let Some(change) = change {
                                let done = match change {
                                    Change::Mode(mode) => format!("Modo {} activado.", mode.word()),
                                    Change::Install => "Medición instalada.".into(),
                                    Change::Uninstall => "Medición quitada. Lo ya guardado se conserva.".into(),
                                };
                                toast(&ui, &done, false);
                            }
                        }
                        Err(error) => show_measurement_error(&ui, &error),
                    }
                });
            });
        }
    };
    {
        let measure = measure.clone();
        ui.on_load_measurement(move || measure(None));
    }
    {
        let measure = measure.clone();
        ui.on_install_measurement(move || measure(Some(Change::Install)));
    }
    {
        let measure = measure.clone();
        ui.on_uninstall_measurement(move || measure(Some(Change::Uninstall)));
    }
    ui.on_set_measurement_mode(move |i| measure(Some(Change::Mode(if i == 1 { Mode::Normal } else { Mode::Lite }))));
    // Antigüedad de los datos a la vista y, en escritorio, consulta periódica.
    let clock = slint::Timer::default();
    {
        let weak = ui.as_weak();
        let refresh = refresh.clone();
        let path = config_path.clone();
        let tried = Rc::new(Cell::new(Instant::now()));
        // Hora del reloj y no `Instant`, que no avanza con el teléfono dormido.
        let checked = Cell::new(SystemTime::now());
        clock.start(slint::TimerMode::Repeated, Duration::from_secs(20), move || {
            let Some(ui) = weak.upgrade() else { return };
            let age = LAST.with_borrow(|l| l.as_ref().map(|(_, at)| at.elapsed()));
            if let Some(age) = age {
                ui.set_updated_text(ago(age.as_secs() as i64).into());
            }
            let due = tried.get().elapsed() >= IDLE_REFRESH && age.is_none_or(|a| a >= IDLE_REFRESH);
            if ON_ANDROID && checked.get().elapsed().is_ok_and(|e| e >= UPDATE_EVERY) {
                checked.set(SystemTime::now());
                ui.invoke_check_updates();
            }
            if !ON_ANDROID && due && path.is_file() {
                tried.set(Instant::now());
                refresh();
            }
        });
    }

    {
        let weak = ui.as_weak();
        let dir = config_dir.clone();
        ui.on_generate_key(move || {
            if let Some(ui) = weak.upgrade() {
                match ensure_device_key(&dir) {
                    Ok(line) => {
                        ui.set_public_key(line.into());
                    }
                    Err(e) => toast(&ui, &format!("{e:#}"), true),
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
            let config = match parse_settings(
                &ui.get_cfg_host(),
                &ui.get_cfg_tailscale(),
                &ui.get_cfg_port(),
                &ui.get_cfg_user(),
                &ui.get_cfg_fingerprint(),
            ) {
                Ok(config) => config,
                Err((field, message)) => return settings_error(&ui, field, message),
            };
            let saved = save_settings(&dir, config.clone());
            match saved {
                Ok(()) => {
                    ui.set_settings_field(0);
                    show_connection(&ui, config);
                    clear_measurement(&ui, 0); // puede ser otro servidor
                    if let Ok(text) = std::fs::read_to_string(key_path(&dir)) {
                        if let Ok(line) = keygen::public_line(&text) {
                            ui.set_public_key(line.into());
                        }
                    }
                    ui.set_tab(0);
                    refresh();
                }
                Err(e) => settings_error(&ui, 6, &format!("{e:#}")),
            }
        });
    }

    ui.set_app_version(env!("CARGO_PKG_VERSION").into());
    ui.set_can_share(ON_ANDROID);
    ui.set_can_update(ON_ANDROID);
    // El canal solo publica el APK: en escritorio no hay nada que instalar.
    if ON_ANDROID {
        setup_updates(&ui);
    }

    // Android dibuja bajo la barra de estado y la de navegación: se deja ese margen.
    #[cfg(target_os = "android")]
    {
        ui.set_inset_top(36.0);
        ui.set_inset_bottom(56.0);
    }

    {
        let weak = ui.as_weak();
        ui.on_copy(move |text| {
            let Some(ui) = weak.upgrade() else { return };
            match copy_to_clipboard(&ui, &text) {
                Ok(()) => toast(&ui, "Copiado.", false),
                Err(e) => toast(&ui, &format!("No se pudo copiar: {e:#}"), true),
            }
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_share_key(move || {
            let Some(ui) = weak.upgrade() else { return };
            if let Err(e) = share(&ui.get_public_key()) {
                toast(&ui, &format!("No se pudo compartir: {e:#}"), true);
            }
        });
    }

    ui.on_describe_form(|form| describe(&from_form(&form)).into());
    {
        let request = request.clone();
        ui.on_run_now(move |images| request(Some(Action::Backup { images }), "Respaldo iniciado."));
    }
    {
        let request = request.clone();
        ui.on_set_paused(move |p| {
            request(Some(Action::SetPaused(p)), if p { "Respaldos en pausa." } else { "Respaldos reanudados." })
        });
    }
    {
        let request = request.clone();
        ui.on_save_schedule(move |form| request(Some(Action::Configure(from_form(&form))), "Horario guardado."));
    }
    {
        let request = request.clone();
        ui.on_verify(move |name| request(Some(Action::Verify(name.into())), "Comprobando el archivo…"));
    }
    ui.on_delete_snapshot(move |name| request(Some(Action::Delete(name.into())), "Respaldo eliminado."));

    refresh();
    ui.run()
}

/// Dibuja cada pantalla con datos de ejemplo y la entrega como RGBA (para revisar el diseño sin servidor).
#[cfg(feature = "capturas")]
pub fn captures(save: impl Fn(&str, u32, u32, &[u8]) + 'static) -> Result<(), slint::PlatformError> {
    use holos_server_core::medicion::{parse_report, SAMPLE as MEASURED};
    use holos_server_core::status::{parse_status, SAMPLE};
    fn show(ui: &MainWindow, changes: &[(&str, &str)]) {
        let text = changes.iter().fold(SAMPLE.to_string(), |t, (a, b)| t.replace(a, b));
        show_status(ui, &parse_status(&text).expect("ejemplo"), "Tailscale".into());
    }
    let ui = MainWindow::new()?;
    ui.on_describe_form(|form| describe(&from_form(&form)).into());
    ui.set_app_version(env!("CARGO_PKG_VERSION").into());
    let scenes: [(&str, fn(&MainWindow)); 26] = [
        ("00-conectando", |ui| ui.set_busy(true)),
        ("01-sin-conexion", |ui| {
            ui.set_busy(false);
            show_failure(ui, &diagnose(true, true, &Err("No se pudo conectar".into())));
        }),
        ("02-inicio", |ui| show(ui, &[])),
        ("03-confirmar", |ui| ui.set_confirm_run(true)),
        ("04-en-curso", |ui| {
            ui.set_confirm_run(false);
            show(ui, &[("EN_CURSO=no", "EN_CURSO=si\nPASO=3\nPASOS=6\nPASO_TEXTO=Stack y configuración\nINICIO=1798643990")]);
        }),
        ("05-fallo", |ui| {
            show(ui, &[("RESULTADO=ok", "RESULTADO=error"), ("DETALLE=1518 MB en 395 s", "DETALLE=El pendrive no está disponible")]);
        }),
        ("06-pausado", |ui| show(ui, &[("PAUSADO=no", "PAUSADO=si")])),
        ("07-historial", |ui| {
            show(ui, &[]);
            ui.set_tab(1);
            ui.set_open_row("2026-12-27_0300".into());
        }),
        ("08-eliminar", |ui| {
            ui.set_open_row("2026-12-20_0300".into());
            ui.set_confirm_delete("2026-12-20_0300".into());
        }),
        ("09-horario", |ui| ui.set_tab(2)),
        ("10-horario-cambiado", |ui| {
            let mut form = ui.get_form();
            form.weekly = false;
            ui.set_form(form);
            toast(ui, "Hay una operación en curso. Inténtalo cuando termine.", true);
        }),
        ("11-ajustes", |ui| {
            ui.set_toast("".into());
            show_connection(ui, ServerConfig {
                host: "192.168.1.20".into(),
                tailscale_host: Some("100.64.0.10".into()),
                port: 2222,
                user: "usuario".into(),
                key_path: PathBuf::new(),
                host_fingerprint: Some("SHA256:abcdefghijklmnopqrstuvwxyz0123456789ABCDEFG".into()),
            });
            ui.set_public_key("ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIEjemploEjemploEjemploEjemploEjemploEjemplo holos-server-desk".into());
            ui.set_tab(4);
        }),
        ("12-con-avisos", |ui| {
            ui.set_form(ui.get_saved());
            ui.set_tab(0);
            show(ui, &[("1518 MB en 395 s", "1518 MB en 395 s. Faltan: claves-api windows-energia")]);
        }),
        ("13-poco-espacio", |ui| {
            show(ui, &[("LIBRE_MB=235408", "LIBRE_MB=5120")]);
            ui.set_confirm_run(true);
            ui.set_run_images(true);
        }),
        ("14-datos-viejos", |ui| {
            ui.set_confirm_run(false);
            show(ui, &[]);
            ui.set_updated_text("hace 12 min".into());
            show_failure(ui, &diagnose(true, true, &Err("No se pudo conectar".into())));
        }),
        ("15-huella", |ui| {
            ui.set_has_data(false);
            ui.set_offline_text("".into());
            let seen = "Huella del servidor no confirmada (SHA256:abcdefghijklmnopqrstuvwxyz0123456789ABCDEFG)";
            show_failure(ui, &diagnose(true, true, &Err(seen.into())));
            ui.set_update_visible(true);
            ui.set_update_text("Versión 0.1.11\n• feat: ejemplo de novedad de la versión".into());
        }),
        ("16-ajustes-sin-conexion", |ui| {
            ui.set_update_visible(false);
            ui.set_tab(4);
        }),
        ("17-ajustes-error", |ui| {
            show(ui, &[]);
            ui.set_cfg_fingerprint("SHA256:corta".into());
            settings_error(ui, 5, "Debe ser SHA256: seguido de 43 caracteres.");
        }),
        ("18-ajustes-nuevo", |ui| {
            ui.set_route_text("".into());
            show_connection(ui, ServerConfig { host: "".into(), tailscale_host: None, port: 2222, user: "".into(), key_path: PathBuf::new(), host_fingerprint: None });
            ui.set_public_key("".into());
            ui.set_settings_field(0);
        }),
        ("19-horario-pausa", |ui| {
            show(ui, &[("PAUSADO=no", "PAUSADO=si")]);
            ui.set_tab(2);
        }),
        ("21-app-al-dia", |ui| {
            show(ui, &[]);
            show_connection(ui, ServerConfig { host: "".into(), tailscale_host: Some("100.64.0.10".into()), port: 2222, user: "usuario".into(), key_path: PathBuf::new(), host_fingerprint: Some("SHA256:abcdefghijklmnopqrstuvwxyz0123456789ABCDEFG".into()) });
            ui.set_settings_field(0);
            ui.set_can_update(true);
            show_update(ui, None);
            ui.set_tab(4);
        }),
        ("22-app-nueva", |ui| {
            let found = update::parse_manifest(r#"{"versionCode":9,"versionName":"0.1.13","apkUrl":"a.apk","sha256":"0000000000000000000000000000000000000000000000000000000000000000","notes":"• feat: ejemplo de novedad"}"#);
            show_update(ui, Some(&found.expect("ejemplo")));
        }),
        ("23-mejoras", |ui| {
            show(ui, &[]);
            show_measurement(ui, &parse_report(MEASURED).expect("ejemplo"));
            ui.set_tab(3);
        }),
        ("24-mejoras-midiendo", |ui| {
            let mut measurement = parse_report(MEASURED).expect("ejemplo");
            measurement.images.retain(|i| i.version != "b59b110");
            measurement.last = measurement.since + 7200;
            measurement.now = measurement.last;
            let last = measurement.last;
            measurement.images.iter_mut().for_each(|i| i.last = last);
            show_measurement(ui, &measurement);
        }),
        ("25-mejoras-sin-instalar", |ui| show_measurement_error(ui, NOT_INSTALLED)),
        ("26-mejoras-quitar", |ui| {
            show_measurement(ui, &parse_report(MEASURED).expect("ejemplo"));
            ui.set_m_confirm_remove(true);
        }),
        ("20-ancha", |ui| {
            show(ui, &[]);
            ui.set_confirm_delete("".into());
            ui.set_tab(1);
            ui.window().set_size(slint::LogicalSize::new(1100.0, 800.0));
        }),
    ];
    let (weak, step) = (ui.as_weak(), std::cell::Cell::new(0usize));
    let timer = slint::Timer::default();
    timer.start(slint::TimerMode::Repeated, Duration::from_millis(700), move || {
        let ui = weak.unwrap();
        let n = step.replace(step.get() + 1);
        if let Some((name, _)) = n.checked_sub(1).and_then(|i| scenes.get(i)) {
            let image = ui.window().take_snapshot().expect("captura");
            save(name, image.width(), image.height(), image.as_bytes());
        }
        match scenes.get(n) {
            Some((_, set)) => set(&ui),
            None => slint::quit_event_loop().expect("salir"),
        }
    });
    ui.run()
}

fn show_update(ui: &MainWindow, found: Option<&update::Manifest>) {
    ui.set_update_visible(found.is_some());
    let Some(m) = found else { return ui.set_update_status("Tienes la última versión.".into()) };
    let news: Vec<&str> = m.notes.lines().take(3).collect();
    ui.set_update_text(format!("Versión {}\n{}", m.version_name, news.join("\n")).trim_end().into());
}

/// Busca actualizaciones al abrir y cuando se pide; el botón descarga, verifica el SHA-256 e instala.
fn setup_updates(ui: &MainWindow) {
    use std::sync::Mutex;
    let pending: Arc<Mutex<Option<update::Manifest>>> = Arc::new(Mutex::new(None));

    {
        let weak = ui.as_weak();
        let pending = pending.clone();
        ui.on_check_updates(move || {
            let Some(ui) = weak.upgrade() else { return };
            if ui.get_update_checking() || ui.get_update_busy() {
                return;
            }
            ui.set_update_checking(true);
            let (weak, pending) = (weak.clone(), pending.clone());
            std::thread::spawn(move || {
                let result = update::check(update::UPDATE_URL, update::current_version_code());
                let _ = weak.upgrade_in_event_loop(move |ui| {
                    ui.set_update_checking(false);
                    match result {
                        Ok(found) => {
                            show_update(&ui, found.as_ref());
                            *pending.lock().unwrap() = found;
                        }
                        Err(_) => ui.set_update_status("No se pudo comprobar. Revisa tu conexión a internet.".into()),
                    }
                });
            });
        });
    }
    ui.invoke_check_updates();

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
fn copy_to_clipboard(_: &MainWindow, text: &str) -> anyhow::Result<()> {
    update::android::copy_text(text)
}
#[cfg(not(target_os = "android"))]
fn copy_to_clipboard(ui: &MainWindow, text: &str) -> anyhow::Result<()> {
    ui.invoke_put_on_clipboard(text.into());
    Ok(())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valida_los_ajustes_campo_a_campo() {
        let fp = format!("SHA256:{}", "a".repeat(43));
        let field = |h, t, p, u, f| parse_settings(h, t, p, u, f).err().map(|e| e.0);
        assert_eq!(field("", " ", "22", "u", &fp), Some(1));
        assert_eq!(field("", "http://x", "22", "u", &fp), Some(1));
        assert_eq!(field("a b", "", "22", "u", &fp), Some(2));
        assert_eq!(field("h", "", "0", "u", &fp), Some(3));
        assert_eq!(field("h", "", "70000", "u", &fp), Some(3));
        assert_eq!(field("h", "", "22", " ", &fp), Some(4));
        assert_eq!(field("h", "", "22", "u", "SHA256:x"), Some(5));
        let ok = parse_settings(" h ", "", " 2222 ", "u", &format!("256 {fp} root (ED25519)")).unwrap();
        assert_eq!((ok.host.as_str(), ok.tailscale_host, ok.port, ok.host_fingerprint), ("h", None, 2222, Some(fp)));
    }
}
