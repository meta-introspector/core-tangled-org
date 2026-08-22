use crate::command::{self, Spec};
use crate::exec;
use crate::protocol::{self, Message, v1};
use anyhow::{Context, Result};
use nix::sys::signal::{Signal, kill};
use nix::unistd::Pid;
use pty_process::Size;
use tokio::io::{AsyncReadExt, BufReader};
use tokio_vsock::{VsockAddr, VsockStream};
use tracing::{info, warn};

const READ_CHUNK: usize = 32 * 1024;

pub async fn run(host_cid: u32, open: v1::OpenDebugShell) {
    if let Err(error) = serve(host_cid, open).await {
        warn!(%error, "debug shell session failed");
    }
}

async fn serve(host_cid: u32, open: v1::OpenDebugShell) -> Result<()> {
    let conn = VsockStream::connect(VsockAddr::new(host_cid, open.vsock_port))
        .await
        .with_context(|| format!("dial host debug vsock port {}", open.vsock_port))?;
    info!(port = open.vsock_port, "debug shell connected");

    let rows = clamp_tty_dim(open.rows);
    let cols = clamp_tty_dim(open.cols);

    let spec = debug_shell_spec(&open)?;

    let (mut pty_reader, mut pty_writer, mut child) =
        command::spawn_pty(spec, rows, cols).context("spawn pty shell")?;
    let pid = child.id();

    let (conn_reader, conn_writer) = tokio::io::split(conn);
    let mut conn_reader = BufReader::new(conn_reader);
    let mut conn_writer = conn_writer;

    let mut buf = vec![0u8; READ_CHUNK];
    let client_gone = loop {
        tokio::select! {
            read = pty_reader.read(&mut buf) => match read {
                Ok(0) => break false, // shell exited
                Ok(n) => {
                    let msg = Message {
                        id: "pty".to_owned(),
                        pty_data: Some(v1::PtyData { data: buf[..n].to_vec().into() }),
                        ..Default::default()
                    };
                    if protocol::write_message(&mut conn_writer, &msg).await.is_err() {
                        break true;
                    }
                }
                Err(error) => {
                    // linux returns EIO (not a clean EOF) on the master once the
                    // slave side is fully closed, so treat that as the shell
                    // exiting normally rather than a real read failure.
                    if error.raw_os_error() != Some(nix::libc::EIO) {
                        warn!(%error, "pty master read failed");
                    }
                    break false;
                }
            },
            incoming = protocol::read_message(&mut conn_reader) => match incoming {
                Ok(Some(msg)) => {
                    if let Some(data) = msg.pty_data {
                        use tokio::io::AsyncWriteExt;
                        if pty_writer.write_all(&data.data).await.is_err() {
                            break false;
                        }
                    } else if let Some(resize) = msg.pty_resize {
                        let size = Size::new(clamp_tty_dim(resize.rows), clamp_tty_dim(resize.cols));
                        if let Err(error) = pty_writer.resize(size) {
                            warn!(%error, "pty resize failed");
                        }
                    }
                    // anything else on the debug channel is ignored
                }
                Ok(None) => break true, // client closed the connection
                Err(error) => {
                    warn!(%error, "debug channel read failed");
                    break true;
                }
            },
        }
    };

    // if the client disconnected first, hang up the shell's process group so we
    // don't leak a detached session. (pty-process calls setsid in the child, so
    // it leads a new session and process group => pgid == pid.)
    if client_gone && let Some(pid) = pid {
        let _ = kill(Pid::from_raw(-(pid as i32)), Signal::SIGHUP);
    }

    let exit_code = match child.wait().await {
        Ok(status) => {
            use std::os::unix::process::ExitStatusExt;
            status
                .code()
                .or_else(|| status.signal().map(|signal| 128 + signal))
                .unwrap_or(1)
        }
        Err(error) => {
            warn!(%error, "waiting on debug shell failed");
            1
        }
    };

    let exit = Message {
        id: "pty".to_owned(),
        exec_exit: Some(v1::ExecExit {
            exit_code,
            error: String::new(),
            timed_out: false,
        }),
        ..Default::default()
    };
    let _ = protocol::write_message(&mut conn_writer, &exit).await;
    info!(exit_code, "debug shell session ended");
    Ok(())
}

fn debug_shell_spec(open: &v1::OpenDebugShell) -> Result<Spec> {
    let failed_step = open
        .failed_step
        .as_ref()
        .context("debug shell request is missing failed step context")?;
    let user = exec::resolve_user(&failed_step.user).map_err(anyhow::Error::msg)?;
    Ok(debug_shell_spec_for_user(open, failed_step, &user))
}

fn debug_shell_spec_for_user(
    open: &v1::OpenDebugShell,
    failed_step: &v1::ExecStart,
    user: &exec::ResolvedUser,
) -> Spec {
    let shell = user.shell().to_string_lossy().into_owned();
    let command = format!("{}exec \"$0\" -l", open.shell_prelude);

    let mut request = failed_step.clone();
    request.argv = vec![shell.clone(), "-lc".to_owned(), command, shell];
    request.timeout_seconds = 0;
    let mut spec = exec::request_spec_for_user(&request, user);
    let term = if open.term.is_empty() {
        "xterm-256color"
    } else {
        &open.term
    };
    spec.env.push(("TERM".into(), term.into()));
    spec
}

fn clamp_tty_dim(value: u32) -> u16 {
    value.clamp(1, u16::MAX as u32) as u16
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::ffi::{OsStr, OsString};
    use std::path::Path;

    use super::*;

    #[test]
    fn debug_shell_uses_failed_step_environment_and_devshell() {
        let open = v1::OpenDebugShell {
            term: "xterm".to_owned(),
            failed_step: Some(v1::ExecStart {
                argv: vec!["/run/current-system/sw/bin/bash".to_owned()],
                env: vec![
                    "HOME=/workspace".to_owned(),
                    "CI=true".to_owned(),
                    "SECRET=value".to_owned(),
                ],
                cwd: "/workspace/repo".to_owned(),
                user: "65534".to_owned(),
                timeout_seconds: 60,
            }),
            shell_prelude: ". /run/spindle/devshell-env.sh; ".to_owned(),
            ..Default::default()
        };

        let user = exec::ResolvedUser {
            name: "spindle-workflow".to_owned(),
            uid: 1000,
            gid: 1000,
            home: OsString::from("/workspace"),
            shell: OsString::from("/bin/bash"),
        };

        let failed_step = open.failed_step.as_ref().unwrap();
        let spec = debug_shell_spec_for_user(&open, failed_step, &user);
        let env: HashMap<_, _> = spec.env.into_iter().collect();

        assert_eq!(spec.program, "/bin/bash");
        assert_eq!(spec.cwd, Some(Path::new("/workspace/repo").to_path_buf()));
        assert_eq!(
            env.get(OsStr::new("XDG_CACHE_HOME")).unwrap(),
            "/workspace/.cache"
        );
        assert_eq!(env.get(OsStr::new("CI")).unwrap(), "true");
        assert_eq!(env.get(OsStr::new("SECRET")).unwrap(), "value");
        assert_eq!(env.get(OsStr::new("TERM")).unwrap(), "xterm");
        assert_eq!(spec.timeout, None);
        assert_eq!(spec.args[0], "-lc");
        assert_eq!(spec.args[2], "/bin/bash");
        assert!(
            spec.args[1]
                .to_string_lossy()
                .contains(". /run/spindle/devshell-env.sh")
        );
    }
}
