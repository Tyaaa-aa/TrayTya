//! Linux: systemd, /proc, the journal and the XDG folders.
mod desktop;
mod files;
mod journal;
mod processes;
mod services;

pub use desktop::{DESKTOP_PROGRAMS, SESSION_SCRIPTS, applications, desktop_entry, is_system_program, set_login_entry};
pub use files::{appimage, close_folder, create_private, file_id, folders, home, is_passing, keep_program, lockable, private_folder, read_own};
pub use journal::{Tied, become_tied, follow_log, read_log, reader_gone};
pub use processes::{SESSION_SETTINGS, SESSION_SETTINGS_START, become_program, merged, processes_and_ports, read_process, settings_of, shell, temp_file_of, temp_in, written_by};
pub use services::{app_of, docker_is_on, in_container, kept_by, launch, let_go, log_name, owner, states, stop, supported, take_in, usual_settings, within};
