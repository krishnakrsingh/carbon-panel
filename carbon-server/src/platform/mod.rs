//! Platform adapters: the host OS surface (paths, distro, systemd, docker
//! socket, nginx) behind the seams features depend on.

pub mod distro;
pub mod docker_client;
pub mod paths;
pub mod privileged;
