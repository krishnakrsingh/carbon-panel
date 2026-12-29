use axum::{
    extract::ws::{Message, WebSocket, WebSocketUpgrade},
    response::IntoResponse,
};
#[cfg(unix)]
use futures_util::{SinkExt, StreamExt};

/// Cap on concurrent PTY sessions: each session forks a root shell, so an
/// unbounded number is a trivial fork/DoS surface even for one operator.
pub const MAX_TERMINAL_SESSIONS: usize = 4;

/// Shared semaphore limiting concurrent PTY sessions, owned by `AppState`.
#[derive(Clone)]
pub struct TerminalSlots(
    #[cfg_attr(not(unix), allow(dead_code))] pub std::sync::Arc<tokio::sync::Semaphore>,
);

impl Default for TerminalSlots {
    fn default() -> Self {
        Self(std::sync::Arc::new(tokio::sync::Semaphore::new(
            MAX_TERMINAL_SESSIONS,
        )))
    }
}

pub async fn terminal_ws(
    axum::Extension(slots): axum::Extension<TerminalSlots>,
    ws: WebSocketUpgrade,
) -> impl IntoResponse {
    ws.on_upgrade(move |socket| handle_terminal(socket, slots))
}

#[cfg(unix)]
async fn handle_terminal(mut socket: WebSocket, slots: TerminalSlots) {
    use std::io::{Read, Write};
    use std::os::unix::io::FromRawFd;
    use tokio::sync::mpsc;

    let _permit = match slots.0.try_acquire_owned() {
        Ok(p) => p,
        Err(_) => {
            let _ = socket
                .send(Message::Text(
                    format!(
                        "terminal session limit ({MAX_TERMINAL_SESSIONS}) reached; close another terminal first"
                    )
                    .into(),
                ))
                .await;
            return;
        }
    };

    let mut master_fd: libc::c_int = -1;
    let mut slave_fd: libc::c_int = -1;
    let mut ws_size = libc::winsize {
        ws_row: 24,
        ws_col: 80,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };

    let rc = unsafe {
        libc::openpty(
            &mut master_fd,
            &mut slave_fd,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut ws_size,
        )
    };
    if rc != 0 {
        return;
    }

    let pid = unsafe { libc::fork() };
    if pid < 0 {
        unsafe {
            libc::close(master_fd);
            libc::close(slave_fd);
        }
        return;
    }
    if pid == 0 {
        unsafe {
            libc::close(master_fd);
            libc::setsid();
            libc::ioctl(slave_fd, libc::TIOCSCTTY as _, 0);
            libc::dup2(slave_fd, 0);
            libc::dup2(slave_fd, 1);
            libc::dup2(slave_fd, 2);
            if slave_fd > 2 {
                libc::close(slave_fd);
            }
            std::env::set_var("TERM", "xterm-256color");
            let home = crate::platform::paths::home_dir()
                .to_string_lossy()
                .into_owned();
            std::env::set_var("HOME", &home);
            let _ = std::env::set_current_dir(&home);
            let shell = std::ffi::CString::new("/bin/bash").unwrap();
            let arg0 = std::ffi::CString::new("-bash").unwrap();
            let argv = [arg0.as_ptr(), std::ptr::null()];
            libc::execv(shell.as_ptr(), argv.as_ptr());
            libc::_exit(127);
        }
    }

    unsafe { libc::close(slave_fd) };
    let mut master_read = unsafe { std::fs::File::from_raw_fd(master_fd) };
    let mut master_write = match master_read.try_clone() {
        Ok(f) => f,
        Err(_) => {
            unsafe {
                libc::close(master_fd);
            }
            let _ = tokio::task::spawn_blocking(move || unsafe {
                libc::kill(pid, libc::SIGHUP);
                libc::waitpid(pid, std::ptr::null_mut(), 0);
            })
            .await;
            return;
        }
    };
    let fd_for_resize = master_fd;

    let (tx, mut rx) = mpsc::channel::<Vec<u8>>(64);
    let reader_task = tokio::task::spawn_blocking(move || {
        let mut buf = [0u8; 4096];
        loop {
            match master_read.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if tx.blocking_send(buf[..n].to_vec()).is_err() {
                        break;
                    }
                }
            }
        }
    });

    let (mut ws_tx, mut ws_rx) = socket.split();
    let send_task = tokio::spawn(async move {
        while let Some(chunk) = rx.recv().await {
            if ws_tx.send(Message::Binary(chunk.into())).await.is_err() {
                break;
            }
        }
    });

    while let Some(Ok(msg)) = ws_rx.next().await {
        match msg {
            Message::Text(txt) => {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&txt) {
                    if v.get("type").and_then(|t| t.as_str()) == Some("resize") {
                        let cols = v.get("cols").and_then(|c| c.as_u64()).unwrap_or(80) as u16;
                        let rows = v.get("rows").and_then(|r| r.as_u64()).unwrap_or(24) as u16;
                        let sz = libc::winsize {
                            ws_row: rows,
                            ws_col: cols,
                            ws_xpixel: 0,
                            ws_ypixel: 0,
                        };
                        unsafe {
                            libc::ioctl(fd_for_resize, libc::TIOCSWINSZ as _, &sz);
                        }
                        continue;
                    }
                }
                if master_write.write_all(txt.as_bytes()).is_err() {
                    break;
                }
            }
            Message::Binary(bin) => {
                if master_write.write_all(&bin).is_err() {
                    break;
                }
            }
            Message::Close(_) => break,
            _ => {}
        }
    }

    // Reap the child off the async runtime (blocking waitpid), then let the
    // reader thread finish naturally: killing the session leader closes the
    // slave side, so its blocking `read` returns. `abort()` cannot cancel a
    // thread parked in `read()` and would leak it per session.
    drop(master_write);
    let _ = tokio::task::spawn_blocking(move || unsafe {
        libc::kill(pid, libc::SIGHUP);
        libc::waitpid(pid, std::ptr::null_mut(), 0);
    })
    .await;
    send_task.abort();
    let _ = tokio::time::timeout(std::time::Duration::from_secs(2), reader_task).await;
}

#[cfg(not(unix))]
async fn handle_terminal(mut socket: WebSocket, _slots: TerminalSlots) {
    let _ = socket
        .send(Message::Text("PTY terminal requires Linux.".into()))
        .await;
}
