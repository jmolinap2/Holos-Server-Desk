//! Actualización OTA: consulta `version.json` en GitHub Releases, verifica el SHA-256 y lanza el instalador.
//! Mismo canal y formato que VPS Desk: `{versionCode, versionName, apkUrl, sha256, notes, commit}`.

use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::Path;

pub const UPDATE_URL: &str = "https://github.com/jmolinap2/Holos-Server-Desk/releases/download/latest/version.json";

/// versionCode de esta compilación (lo fija el CI con HOLOS_VERSION_CODE; 0 en compilaciones locales).
pub fn current_version_code() -> u64 {
    option_env!("HOLOS_VERSION_CODE").and_then(|v| v.parse().ok()).unwrap_or(0)
}

#[derive(Debug, Clone, Deserialize)]
pub struct Manifest {
    #[serde(rename = "versionCode")]
    pub version_code: u64,
    #[serde(rename = "versionName")]
    pub version_name: String,
    #[serde(rename = "apkUrl")]
    pub apk_url: String,
    pub sha256: String,
    #[serde(default)]
    pub notes: String,
}

impl Manifest {
    /// URL absoluta del APK; solo https.
    pub fn apk_full_url(&self, manifest_url: &str) -> anyhow::Result<String> {
        let url = if self.apk_url.starts_with("http") {
            self.apk_url.clone()
        } else {
            let base = manifest_url.rsplit_once('/').map(|(b, _)| b).unwrap_or(manifest_url);
            format!("{base}/{}", self.apk_url)
        };
        anyhow::ensure!(url.starts_with("https://"), "La URL del APK debe ser https.");
        Ok(url)
    }
}

pub fn parse_manifest(text: &str) -> anyhow::Result<Manifest> {
    let m: Manifest = serde_json::from_str(text.trim_start_matches('\u{feff}'))?;
    anyhow::ensure!(m.sha256.len() == 64 && m.sha256.chars().all(|c| c.is_ascii_hexdigit()), "SHA-256 no válido.");
    Ok(m)
}

/// Devuelve la versión nueva si el canal tiene un versionCode mayor.
pub fn check(manifest_url: &str, current: u64) -> anyhow::Result<Option<Manifest>> {
    anyhow::ensure!(manifest_url.starts_with("https://"), "El canal de actualización debe ser https.");
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_nanos();
    // Con límite: sin él, una red colgada dejaría la búsqueda sin terminar nunca.
    let request = ureq::get(format!("{manifest_url}?cache={stamp}"));
    let mut response = request.config().timeout_global(Some(std::time::Duration::from_secs(20))).build().call()?;
    let text = response.body_mut().read_to_string()?;
    let manifest = parse_manifest(&text)?;
    Ok((manifest.version_code > current).then_some(manifest))
}

pub fn sha256_file(path: &Path) -> anyhow::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    const JSON: &str = r#"{"versionCode":5,"versionName":"0.1.5","apkUrl":"holos-5.apk","sha256":"63E7882B5D6AE5B9C59F20A78289133128D6819EB1E207EE9D54C60894BAFF6D","notes":"x","commit":"abc"}"#;

    #[test]
    fn lee_el_manifiesto_y_resuelve_la_url() {
        let m = parse_manifest(JSON).unwrap();
        assert_eq!(m.version_code, 5);
        assert_eq!(m.apk_full_url("https://h/x/latest/version.json").unwrap(), "https://h/x/latest/holos-5.apk");
    }

    #[test]
    fn rechaza_http_y_sha_invalido() {
        let m = parse_manifest(JSON).unwrap();
        assert!(Manifest { apk_url: "http://h/a.apk".into(), ..m }.apk_full_url("https://h/v.json").is_err());
        assert!(parse_manifest(&JSON.replace("63E7", "ZZZZ")).is_err());
    }
}

/// Descarga con DownloadManager e instala con el instalador del sistema (JNI). Solo Android.
#[cfg(target_os = "android")]
pub mod android {
    use jni::objects::{JObject, JValue};
    use jni::{JNIEnv, JavaVM};
    use std::path::PathBuf;

    const APK_NAME: &str = "holos-update.apk";

    pub(crate) fn with_env<T>(f: impl FnOnce(&mut JNIEnv, &JObject) -> jni::errors::Result<T>) -> anyhow::Result<T> {
        let ctx = ndk_context::android_context();
        let vm = unsafe { JavaVM::from_raw(ctx.vm().cast()) }?;
        let mut env = vm.attach_current_thread()?;
        let activity = unsafe { JObject::from_raw(ctx.context().cast()) };
        let result = f(&mut env, &activity);
        if result.is_err() {
            let _ = env.exception_clear();
        }
        Ok(result?)
    }

    fn download_manager<'a>(env: &mut JNIEnv<'a>, activity: &JObject) -> jni::errors::Result<JObject<'a>> {
        let name = env.new_string("download")?;
        env.call_method(activity, "getSystemService", "(Ljava/lang/String;)Ljava/lang/Object;", &[JValue::Object(&name)])?
            .l()
    }

    /// Carpeta externa privada de la app (no requiere permisos).
    pub fn apk_path() -> anyhow::Result<PathBuf> {
        with_env(|env, activity| {
            let dir = env
                .call_method(activity, "getExternalFilesDir", "(Ljava/lang/String;)Ljava/io/File;", &[JValue::Object(&JObject::null())])?
                .l()?;
            let path = env.call_method(&dir, "getAbsolutePath", "()Ljava/lang/String;", &[])?.l()?;
            let path: String = env.get_string(&path.into())?.into();
            Ok(PathBuf::from(path).join(APK_NAME))
        })
    }

    /// Encola la descarga y devuelve su id.
    pub fn start_download(url: &str) -> anyhow::Result<i64> {
        let _ = std::fs::remove_file(apk_path()?);
        with_env(|env, activity| {
            let dm = download_manager(env, activity)?;
            let jurl = env.new_string(url)?;
            let uri = env
                .call_static_method("android/net/Uri", "parse", "(Ljava/lang/String;)Landroid/net/Uri;", &[JValue::Object(&jurl)])?
                .l()?;
            let req = env.new_object("android/app/DownloadManager$Request", "(Landroid/net/Uri;)V", &[JValue::Object(&uri)])?;
            let name = env.new_string(APK_NAME)?;
            env.call_method(
                &req,
                "setDestinationInExternalFilesDir",
                "(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;)Landroid/app/DownloadManager$Request;",
                &[JValue::Object(activity), JValue::Object(&JObject::null()), JValue::Object(&name)],
            )?;
            let title = env.new_string("Holos Server Desk")?;
            env.call_method(&req, "setTitle", "(Ljava/lang/CharSequence;)Landroid/app/DownloadManager$Request;", &[JValue::Object(&title)])?;
            env.call_method(&dm, "enqueue", "(Landroid/app/DownloadManager$Request;)J", &[JValue::Object(&req)])?.j()
        })
    }

    /// Estado de DownloadManager: 2 en curso, 8 completa, 16 fallida (0 si no existe).
    pub fn download_status(id: i64) -> anyhow::Result<i32> {
        with_env(|env, activity| {
            let dm = download_manager(env, activity)?;
            let query = env.new_object("android/app/DownloadManager$Query", "()V", &[])?;
            let ids = env.new_long_array(1)?;
            env.set_long_array_region(&ids, 0, &[id])?;
            env.call_method(&query, "setFilterById", "([J)Landroid/app/DownloadManager$Query;", &[JValue::Object(&ids)])?;
            let cursor = env
                .call_method(&dm, "query", "(Landroid/app/DownloadManager$Query;)Landroid/database/Cursor;", &[JValue::Object(&query)])?
                .l()?;
            let found = env.call_method(&cursor, "moveToFirst", "()Z", &[])?.z()?;
            let status = if found {
                let col = env.new_string("status")?;
                let idx = env.call_method(&cursor, "getColumnIndex", "(Ljava/lang/String;)I", &[JValue::Object(&col)])?.i()?;
                env.call_method(&cursor, "getInt", "(I)I", &[JValue::Int(idx)])?.i()?
            } else {
                0
            };
            env.call_method(&cursor, "close", "()V", &[])?;
            Ok(status)
        })
    }

    /// Copia texto al portapapeles del sistema.
    pub fn copy_text(text: &str) -> anyhow::Result<()> {
        with_env(|env, activity| {
            let name = env.new_string("clipboard")?;
            let manager = env
                .call_method(activity, "getSystemService", "(Ljava/lang/String;)Ljava/lang/Object;", &[JValue::Object(&name)])?
                .l()?;
            let label = env.new_string("Holos Server Desk")?;
            let value = env.new_string(text)?;
            let clip = env
                .call_static_method(
                    "android/content/ClipData",
                    "newPlainText",
                    "(Ljava/lang/CharSequence;Ljava/lang/CharSequence;)Landroid/content/ClipData;",
                    &[JValue::Object(&label), JValue::Object(&value)],
                )?
                .l()?;
            env.call_method(&manager, "setPrimaryClip", "(Landroid/content/ClipData;)V", &[JValue::Object(&clip)])?;
            Ok(())
        })
    }

    /// Abre el menú «Compartir» del sistema con el texto (Telegram, WhatsApp, correo…).
    pub fn share_text(text: &str) -> anyhow::Result<()> {
        with_env(|env, activity| {
            let action = env.new_string("android.intent.action.SEND")?;
            let intent = env.new_object("android/content/Intent", "(Ljava/lang/String;)V", &[JValue::Object(&action)])?;
            let mime = env.new_string("text/plain")?;
            env.call_method(&intent, "setType", "(Ljava/lang/String;)Landroid/content/Intent;", &[JValue::Object(&mime)])?;
            let extra = env.new_string("android.intent.extra.TEXT")?;
            let value = env.new_string(text)?;
            env.call_method(
                &intent,
                "putExtra",
                "(Ljava/lang/String;Ljava/lang/CharSequence;)Landroid/content/Intent;",
                &[JValue::Object(&extra), JValue::Object(&value)],
            )?;
            let title = env.new_string("Enviar clave pública")?;
            let chooser = env
                .call_static_method(
                    "android/content/Intent",
                    "createChooser",
                    "(Landroid/content/Intent;Ljava/lang/CharSequence;)Landroid/content/Intent;",
                    &[JValue::Object(&intent), JValue::Object(&title)],
                )?
                .l()?;
            env.call_method(activity, "startActivity", "(Landroid/content/Intent;)V", &[JValue::Object(&chooser)])?;
            Ok(())
        })
    }

    /// Abre el instalador del sistema sobre el APK descargado (el usuario confirma).
    pub fn install(id: i64) -> anyhow::Result<()> {
        with_env(|env, activity| {
            let dm = download_manager(env, activity)?;
            let uri = env
                .call_method(&dm, "getUriForDownloadedFile", "(J)Landroid/net/Uri;", &[JValue::Long(id)])?
                .l()?;
            let action = env.new_string("android.intent.action.VIEW")?;
            let intent = env.new_object("android/content/Intent", "(Ljava/lang/String;)V", &[JValue::Object(&action)])?;
            let mime = env.new_string("application/vnd.android.package-archive")?;
            env.call_method(
                &intent,
                "setDataAndType",
                "(Landroid/net/Uri;Ljava/lang/String;)Landroid/content/Intent;",
                &[JValue::Object(&uri), JValue::Object(&mime)],
            )?;
            // FLAG_GRANT_READ_URI_PERMISSION | FLAG_ACTIVITY_NEW_TASK
            env.call_method(&intent, "addFlags", "(I)Landroid/content/Intent;", &[JValue::Int(0x1 | 0x1000_0000)])?;
            env.call_method(activity, "startActivity", "(Landroid/content/Intent;)V", &[JValue::Object(&intent)])?;
            Ok(())
        })
    }
}
