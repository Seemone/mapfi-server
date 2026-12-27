//! Starting and stopping the real binary the same way on every OS.

use std::process::{Child, Command, ExitStatus};

/// Clears the inherited environment, keeping only what the OS itself needs, and
/// makes the child stoppable by [`stop`].
pub fn isolate(command: &mut Command) {
    command.env_clear();
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x200;
        // Winsock cannot load its provider without SystemRoot (error 10106).
        if let Some(root) = std::env::var_os("SystemRoot") {
            command.env("SystemRoot", root);
        }
        // A group of its own, so the stop event reaches this child only.
        command.creation_flags(CREATE_NEW_PROCESS_GROUP);
    }
}

/// Asks a child to stop the way an operator would (SIGINT, or Ctrl-Break on
/// Windows) and returns its exit status. A child that has already ended is not
/// signalled again.
pub fn stop(child: &mut Child) -> ExitStatus {
    if let Ok(Some(status)) = child.try_wait() {
        return status;
    }
    interrupt(child);
    child.wait().expect("the child exits")
}

#[cfg(unix)]
fn interrupt(child: &mut Child) {
    let pid = child.id() as libc::pid_t;
    // SAFETY: the pid belongs to the child this test spawned and the call has
    // no memory-safety preconditions.
    unsafe {
        libc::kill(pid, libc::SIGINT);
    }
}

#[cfg(windows)]
fn interrupt(child: &mut Child) {
    #[link(name = "kernel32")]
    extern "system" {
        fn GenerateConsoleCtrlEvent(event: u32, process_group: u32) -> i32;
    }
    const CTRL_BREAK_EVENT: u32 = 1;
    // SAFETY: the group belongs to the child this test spawned and the call has
    // no memory-safety preconditions.
    let sent = unsafe { GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, child.id()) };
    if sent == 0 {
        eprintln!("no console to send Ctrl-Break: the child is killed instead");
        let _ = child.kill();
    }
}
