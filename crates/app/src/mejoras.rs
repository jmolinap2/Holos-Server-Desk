//! Traduce la medición del servidor a las tarjetas de la pestaña Mejoras. Sin dependencias de Slint.
use crate::viewmodel::{human_size, span, when};
use holos_server_core::medicion::{Image, Measurement, Mode, Pair, MIN_REST_SAMPLES};

/// Hacia dónde fue una cifra. En todas, menos es mejor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trend {
    Better = 0,
    Same = 1,
    Worse = 2,
    Unknown = 3,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Metric {
    pub label: String,
    /// Vacío si no hay con qué comparar.
    pub before: String,
    pub after: String,
    pub delta: String,
    pub trend: Trend,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Card {
    pub name: String,
    pub versions: String,
    pub note: String,
    pub metrics: Vec<Metric>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub headline: String,
    pub detail: String,
    pub warning: String,
    pub cards: Vec<Card>,
}

/// Por debajo de este porcentaje una diferencia es ruido de medición.
const NOISE_PERCENT: u64 = 5;
/// Cuánto pedir antes de fiarse: en lite, dos de sus medias horas; en normal, tres horas de reposo.
const SETTLED_SAMPLES_LITE: u32 = 10;
const SETTLED_SAMPLES: u32 = 36;
/// Lo que dura la primera tanda de muestras en lite, en segundos.
const FIRST_WINDOW: i64 = 25 * 60;

/// Base 1000, como `docker images`.
pub fn disk_size(bytes: u64) -> String {
    let mb = bytes as f64 / 1e6;
    let text = if mb >= 1000.0 {
        format!("{:.2} GB", mb / 1000.0)
    } else if mb >= 10.0 {
        format!("{mb:.0} MB")
    } else {
        format!("{mb:.1} MB")
    };
    text.replace('.', ",")
}

fn compare(before: u64, after: u64) -> (String, Trend) {
    if before == 0 {
        return (String::new(), Trend::Unknown);
    }
    let diff = after.abs_diff(before);
    if diff * 100 < before * NOISE_PERCENT {
        return ("igual".into(), Trend::Same);
    }
    let percent = (diff * 100 + before / 2) / before;
    if after < before {
        (format!("−{percent} %"), Trend::Better)
    } else {
        (format!("+{percent} %"), Trend::Worse)
    }
}

fn metric(label: &str, before: Option<u64>, after: Option<u64>, changed: bool, show: fn(u64) -> String) -> Option<Metric> {
    let after = after?;
    let (before, delta, trend) = match before.filter(|_| changed) {
        Some(b) => {
            let (delta, trend) = compare(b, after);
            (show(b), delta, trend)
        }
        None => (String::new(), String::new(), Trend::Unknown),
    };
    Some(Metric { label: label.into(), before, after: show(after), delta, trend })
}

/// Errores o reinicios: cada versión se midió un tiempo distinto, así que se compara el ritmo.
fn events(label: &str, pair: &Pair, count: fn(&Image) -> u32) -> Metric {
    let window = |i: &Image| (i.last - i.first).max(3600) as f64;
    let rate = |i: &Image| f64::from(count(i)) / window(i);
    let text = |i: &Image| format!("{} en {}", count(i), span(i.last - i.first));
    let (before, after) = (rate(pair.base), rate(pair.current));
    let trend = match pair.changed() {
        false => Trend::Unknown,
        true if (after - before).abs() * 100.0 <= before * NOISE_PERCENT as f64 => Trend::Same,
        true if after < before => Trend::Better,
        true => Trend::Worse,
    };
    let delta = match trend {
        Trend::Better => "menos",
        Trend::Worse => "más",
        Trend::Same => "igual",
        Trend::Unknown => "",
    };
    Metric {
        label: label.into(),
        before: if pair.changed() { text(pair.base) } else { String::new() },
        after: text(pair.current),
        delta: delta.into(),
        trend,
    }
}

fn service_name(service: &str) -> String {
    match service {
        "api" => "API".into(),
        "worker" => "Worker".into(),
        "front" => "Front".into(),
        "postgres" => "PostgreSQL".into(),
        "redis" => "Redis".into(),
        other => other.to_string(),
    }
}

/// `any_change`: solo entonces se marca qué servicios se quedaron igual.
fn card(pair: &Pair, any_change: bool) -> Card {
    let (base, current, changed) = (pair.base, pair.current, pair.changed());
    let mut metrics: Vec<Metric> = [
        metric("Memoria en reposo", base.rest_memory, current.rest_memory, changed, human_size),
        metric("Memoria máxima", Some(base.peak_memory), Some(current.peak_memory), changed, human_size),
        metric("Peso de la imagen", Some(base.size), Some(current.size), changed, disk_size),
        // Solo hay descarga si llegó una versión nueva desde un registro.
        metric("Descarga del pase", None, current.download.filter(|_| changed), false, disk_size),
    ]
    .into_iter()
    .flatten()
    .collect();
    metrics.push(events("Errores", pair, |i| i.errors));
    if base.restarts + current.restarts > 0 {
        metrics.push(events("Reinicios", pair, |i| i.restarts));
    }
    let note = if current.rest_memory.is_none() {
        "Todavía no ha estado en reposo desde que se mide."
    } else if changed && current.rest_samples < MIN_REST_SAMPLES {
        "Poco reposo medido todavía."
    } else {
        ""
    };
    Card {
        name: service_name(&current.service),
        versions: match (changed, any_change) {
            (true, _) => format!("{} → {}", base.version, current.version),
            (false, true) => format!("{} · sin cambios", current.version),
            (false, false) => current.version.clone(),
        },
        note: note.into(),
        metrics,
    }
}

/// «A → B (−x %)» de la suma de los pares que tienen las dos cifras.
fn total(pairs: &[Pair], pick: fn(&Image) -> Option<u64>, show: fn(u64) -> String) -> Option<String> {
    let (before, after) = pairs
        .iter()
        .filter_map(|p| Some((pick(p.base)?, pick(p.current)?)))
        .fold((0, 0), |(a, b), (x, y)| (a + x, b + y));
    let (delta, _) = compare(before, after);
    (before > 0).then(|| format!("{} → {} ({delta})", show(before), show(after)))
}

pub fn build(m: &Measurement) -> Report {
    let pairs = m.pairs();
    // Un servidor sin modos medía como normal.
    let lite = m.mode == Some(Mode::Lite);
    let stopped = if m.clock_ok || m.last == 0 {
        String::new()
    } else {
        format!("El servidor no mide desde hace {}: revisa que cron esté activo.", span(m.now - m.last))
    };
    if pairs.is_empty() {
        return Report {
            headline: "Todavía no hay mediciones".into(),
            detail: if lite {
                "La primera se toma al instalar y después media hora al día.".into()
            } else {
                "La primera se toma al instalar y después cada 5 minutos.".into()
            },
            warning: stopped,
            cards: Vec::new(),
        };
    }
    let changed: Vec<Pair> = pairs.iter().copied().filter(Pair::changed).collect();
    // «Hoy» y «Ayer» van aquí a media frase.
    let start = when(m.since, m.offset, m.now).replacen("Hoy", "hoy", 1).replacen("Ayer", "ayer", 1);
    let since = format!("Midiendo desde {start} ({}).", span(m.last - m.since));
    let (headline, detail) = if changed.is_empty() {
        ("Midiendo lo que hay ahora".to_string(), format!("{since} Un pase nuevo aparece aquí en la siguiente medición."))
    } else {
        // Los servicios sin cambios suman lo mismo a los dos lados: el total es el de todo Holos.
        let memory = total(&pairs, |i| i.rest_memory, human_size);
        let images = total(&changed, |i| Some(i.size), disk_size);
        (
            memory.map_or_else(|| "Versión nueva, aún sin reposo medido".into(), |t| format!("Memoria total en reposo: {t}")),
            images.map_or_else(|| since.clone(), |t| format!("Imágenes cambiadas: {t}. {since}")),
        )
    };
    let (enough, advice) = if lite {
        (FIRST_WINDOW, "Espera a que termine la primera media hora de medición antes del pase.")
    } else {
        (86_400, "Deja medir al menos un día antes del pase, para tener con qué comparar.")
    };
    let settled = if lite { SETTLED_SAMPLES_LITE } else { SETTLED_SAMPLES };
    let warning = if !stopped.is_empty() {
        stopped
    } else if changed.is_empty() && m.last - m.since < enough {
        advice.into()
    } else if changed.iter().any(|p| p.current.rest_samples < settled) {
        "La versión nueva lleva poco medido: las cifras aún pueden moverse.".into()
    } else if changed.iter().any(|p| p.base.rest_samples < MIN_REST_SAMPLES) {
        "La versión anterior se midió muy poco: compara con cautela.".into()
    } else {
        String::new()
    };
    let cards = pairs.iter().map(|p| card(p, !changed.is_empty())).collect();
    Report { headline, detail, warning, cards }
}

/// El informe en texto, para pegarlo en un chat.
pub fn as_text(r: &Report) -> String {
    let mut out = format!("Medición de Holos\n{}\n{}\n", r.headline, r.detail);
    if !r.warning.is_empty() {
        out += &format!("{}\n", r.warning);
    }
    for c in &r.cards {
        out += &format!("\n{} ({})\n", c.name, c.versions);
        for m in &c.metrics {
            let values = if m.before.is_empty() { m.after.clone() } else { format!("{} → {}", m.before, m.after) };
            let delta = if m.delta.is_empty() { String::new() } else { format!(" ({})", m.delta) };
            out += &format!("- {}: {values}{delta}\n", m.label);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use holos_server_core::medicion::{parse_report, SAMPLE};

    fn find<'a>(c: &'a Card, label: &str) -> &'a Metric {
        c.metrics.iter().find(|m| m.label == label).unwrap_or_else(|| panic!("falta {label}"))
    }

    #[test]
    fn compara_antes_y_despues() {
        let r = build(&parse_report(SAMPLE).unwrap());
        assert_eq!(r.headline, "Memoria total en reposo: 527 MB → 456 MB (−13 %)");
        assert!(r.detail.starts_with("Imágenes cambiadas: 1,32 GB → 855 MB (−35 %). Midiendo desde "), "{}", r.detail);
        assert_eq!(r.warning, "");
        let api = &r.cards[0];
        assert_eq!((api.name.as_str(), api.versions.as_str(), api.note.as_str()), ("API", "3ba22fa → b59b110", ""));
        let memory = find(api, "Memoria en reposo");
        assert_eq!((memory.before.as_str(), memory.after.as_str(), memory.delta.as_str(), memory.trend), ("297 MB", "240 MB", "−19 %", Trend::Better));
        assert_eq!(find(api, "Peso de la imagen").delta, "−37 %");
        let download = find(api, "Descarga del pase");
        assert_eq!((download.before.as_str(), download.after.as_str()), ("", "13 MB"));
        assert_eq!(find(api, "Errores").trend, Trend::Better);
        // PostgreSQL no cambió: solo lo actual, sin flechas ni porcentajes.
        let postgres = &r.cards[2];
        assert_eq!(postgres.versions, "15-alpine · sin cambios");
        assert!(postgres.metrics.iter().all(|m| m.before.is_empty() && m.delta.is_empty()));
    }

    #[test]
    fn solo_la_version_de_partida() {
        let mut m = parse_report(SAMPLE).unwrap();
        m.images.retain(|i| i.version != "b59b110");
        m.last = m.since + 600;
        let r = build(&m);
        assert_eq!(r.headline, "Midiendo lo que hay ahora");
        assert!(r.warning.starts_with("Espera a que termine la primera media hora"), "{}", r.warning);
        m.last = m.since + FIRST_WINDOW;
        assert_eq!(build(&m).warning, "");
        // En normal (o con un servidor sin modos) se sigue pidiendo un día.
        m.mode = None;
        assert!(build(&m).warning.starts_with("Deja medir al menos un día"));
        assert!(r.cards.iter().all(|c| c.metrics.iter().all(|x| x.before.is_empty())));
        assert_eq!(r.cards[0].versions, "3ba22fa");
        assert!(r.detail.starts_with("Midiendo desde hoy · ") || r.detail.starts_with("Midiendo desde vie "), "{}", r.detail);
    }

    #[test]
    fn avisa_si_dejo_de_medir_o_no_hay_nada() {
        let mut m = parse_report(SAMPLE).unwrap();
        m.clock_ok = false;
        m.now = m.last + 7200;
        assert!(build(&m).warning.contains("no mide desde hace 2 h"));
        let empty = build(&parse_report("PROTOCOLO=1\nAHORA=100\nDESDE=0\nULTIMA=0\nRELOJ=no\n").unwrap());
        assert_eq!((empty.headline.as_str(), empty.warning.as_str(), empty.cards.len()), ("Todavía no hay mediciones", "", 0));
    }

    #[test]
    fn el_ruido_no_cuenta_y_empeorar_se_ve() {
        assert_eq!(compare(1000, 1049), ("igual".into(), Trend::Same));
        assert_eq!(compare(1000, 1200), ("+20 %".into(), Trend::Worse));
        assert_eq!(compare(0, 10), (String::new(), Trend::Unknown));
        assert_eq!((disk_size(5_001_788), disk_size(97_300_000), disk_size(1_290_000_000)), ("5,0 MB".into(), "97 MB".into(), "1,29 GB".into()));
    }

    #[test]
    fn el_texto_para_pegar_lleva_las_cifras() {
        let text = as_text(&build(&parse_report(SAMPLE).unwrap()));
        assert!(text.contains("API (3ba22fa → b59b110)"));
        assert!(text.contains("- Memoria en reposo: 297 MB → 240 MB (−19 %)"));
    }
}
