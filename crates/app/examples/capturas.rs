//! Guarda cada pantalla como `<nombre>.ppm` en la carpeta indicada, con datos de ejemplo.
use std::io::Write;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).ok_or("Uso: capturas <carpeta>")?);
    std::fs::create_dir_all(&dir)?;
    holos_server_app::captures(move |name, w, h, rgba| {
        let rgb: Vec<u8> = rgba.chunks(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
        let mut file = std::fs::File::create(dir.join(format!("{name}.ppm"))).expect("crear");
        write!(file, "P6 {w} {h} 255\n").and_then(|()| file.write_all(&rgb)).expect("escribir");
    })?;
    Ok(())
}
