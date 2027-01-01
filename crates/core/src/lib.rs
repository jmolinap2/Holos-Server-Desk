//! Núcleo de Holos Server Desk: conexión SSH al servidor, estado de los respaldos y órdenes sobre ellos.
//! Sin interfaz: lo usan la app de escritorio y la de Android. Toda la lógica de respaldos (horario, retención,
//! reintentos) vive en `holos-respaldo.sh`, en el servidor; aquí solo se le pregunta y se le ordena.
//! La medición de versiones la toma `holos-medir.sh`; aquí solo se lee (`medicion`).

pub mod config;
pub mod control;
pub mod keygen;
pub mod medicion;
pub mod ssh;
pub mod status;
