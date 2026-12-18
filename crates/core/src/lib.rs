//! Núcleo de Holos Server Desk: conexión SSH al servidor y lectura del estado de los respaldos.
//! Sin interfaz: lo usan la app de escritorio y la de Android.

pub mod config;
pub mod control;
pub mod keygen;
pub mod snapshots;
pub mod ssh;
pub mod status;
