//! The one place that knows the operating system. The rest of the crate only uses what is named here:
//!
//! - processes: `processes_and_ports`, `read_process`, `settings_of`, `written_by`, `temp_file_of`, `temp_in`
//! - one group of processes per server, kept alive by the system: `states`, `launch`, `stop`, `take_in`, `let_go`, `owner`
//! - what a group says about a process: `within`, `app_of`, `kept_by`, `in_container`
//! - logs: `read_log`, `follow_log`, `Tied`, `reader_gone`
//! - folders and private files, a copy of this program that stays (`is_passing`, `keep_program`), the entry that starts servers at login, and the installed applications
//!
//! Another system gets a folder next to `linux` with the same functions.
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::*;

#[cfg(not(target_os = "linux"))]
compile_error!("TrayTya only runs on Linux for now. Another system needs its own module in src/platform.");

use std::path::Path;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Off,
    On,
    Ending,
    Failed,
}

/// The processes of one server.
#[derive(Clone, Debug, Default)]
pub struct Group {
    pub phase: Phase,
    /// Taken over while running.
    pub adopted: bool,
    /// What its processes have as `Proc::group`; empty when there are none.
    pub name: String,
    pub since: u64,
    /// How it ended, if that was an error.
    pub failure: Option<String>,
    /// The command itself has ended, only things it started are left.
    pub headless: bool,
}

pub struct Launch<'a> {
    pub prefix: &'a str,
    pub id: &'a str,
    pub title: &'a str,
    pub stop_secs: u32,
    /// Everything in one folder, for tests.
    pub home: Option<&'a Path>,
    pub command: Vec<String>,
}
