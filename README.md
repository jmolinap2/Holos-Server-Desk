# Holos Server Desk

Cliente ligero (Rust + Slint) para ver y operar los respaldos de la laptop servidor de Holos, en escritorio y Android.
Repositorio privado.

- `crates/core`: SSH (russh, backend `ring`) y lectura del estado. Sin interfaz.
- `crates/app`: pantalla Slint, compartida por escritorio y Android.

## Seguridad
- Se conecta al sshd de Debian (puerto 2222) con una clave dedicada y **exige la huella del servidor** (`host_fingerprint`).
- Nada de claves, IP ni configuración real en el repositorio: ver `config.example.toml` y `.gitignore`.
- Esta versión es de **solo lectura**: no ejecuta respaldos ni cambia la programación.

## Probar
```
cargo test
cargo run -p holos_server_app -- ruta/a/config.toml
cargo run -p holos_server_core --example estado -- ruta/a/config.toml
```
