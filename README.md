# Holos Server Desk

Cliente ligero (Rust + Slint) para ver y gestionar los respaldos de la laptop servidor de Holos, en escritorio y Android.

- **Inicio:** estado, respaldo a mano con progreso, próximo respaldo y espacio.
- **Historial:** cada respaldo con su tamaño; comprobar su huella o eliminarlo.
- **Horario:** diario o semanal, hora, pausa, imágenes de Docker y cuánto se conserva.
- **Ajustes:** conexión, clave del dispositivo y diagnóstico.

La app no hace los respaldos: los hace `holos-respaldo.sh` en el servidor (repo HolosCoreOps, `scripts/respaldos`).
La app lee `--estado` y da órdenes (`--lanzar`, `--configurar`, `--eliminar`). Horario, reintentos y retención viven allí.
Restaurar se hace en el servidor con `holos-restaurar.sh`, a propósito: reemplaza el servidor real.

- `crates/core`: SSH (russh, backend `ring`), estado y órdenes. Sin interfaz.
- `crates/app`: pantallas Slint, compartidas por escritorio y Android.

## Seguridad
- Se conecta al sshd de Debian (puerto 2222) con una clave dedicada y **exige la huella del servidor** (`host_fingerprint`).
- Nada de claves, IP ni configuración real en el repositorio (es público): ver `config.example.toml` y `.gitignore`.
- Las órdenes se construyen con valores validados, nunca con texto libre, y el servidor los valida otra vez.

## Probar
```
cargo test
cargo run -p holos_server_app --bin holos-server-desk -- carpeta/con/config
cargo run -p holos_server_app --features capturas --example capturas -- carpeta/de/salida
cargo run -p holos_server_core --example estado -- ruta/a/config.toml
```
