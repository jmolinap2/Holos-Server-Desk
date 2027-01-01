# Holos Server Desk

Cliente ligero (Rust + Slint) para ver y gestionar los respaldos de la laptop servidor de Holos, en escritorio y Android.

- **Inicio:** estado (también avisa si al último respaldo le faltó algo o queda poco espacio), respaldo a mano con tamaño previsto y progreso, próximo respaldo y espacio.
- **Historial:** cada respaldo con su tamaño; comprobar su huella, copiar la orden que prueba su restauración o eliminarlo. Registro del servidor.
- **Horario:** diario o semanal, hora, pausa, imágenes de Docker y cuánto se conserva.
- **Mejoras:** memoria en reposo, peso de las imágenes, descarga, errores y reinicios de cada servicio, la versión
  de antes contra la actual. Las mide `holos-medir.sh` en el servidor (repo HolosCoreOps, `scripts/medicion`).
- **Ajustes:** conexión, clave del dispositivo, diagnóstico y actualizaciones de la app (Android).

La app no hace los respaldos: los hace `holos-respaldo.sh` en el servidor (repo HolosCoreOps, `scripts/respaldos`).
La app lee `--estado` y da órdenes (`--lanzar`, `--configurar`, `--eliminar`). Horario, reintentos y retención viven allí.
Restaurar se hace en el servidor con `holos-restaurar.sh`, a propósito: reemplaza el servidor real.

- `crates/core`: SSH (russh, backend `ring`), estado y órdenes. Sin interfaz.
- `crates/app`: pantallas Slint, compartidas por escritorio y Android.

En escritorio: `F5` actualiza, `Ctrl+1`…`Ctrl+5` cambia de pestaña, `Esc` cierra o vuelve a Inicio, y los botones se recorren con `Tab`.
Los datos se vuelven a leer solos cada 5 minutos (en Android no, por la batería).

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
cargo run -p holos_server_core --example medicion -- ruta/a/config.toml
```
