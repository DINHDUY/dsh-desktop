use crate::error::{Error, Result};
use std::{path::PathBuf, process::Stdio, time::Duration};
use tokio::{io::AsyncReadExt, process::Command};
use tokio_util::sync::CancellationToken;

/// Bounded command execution; command output never enters public errors or logs.
#[derive(Clone)]
pub struct Runner {
    pub podman: PathBuf,
    pub provider: PathBuf,
    pub connection: Option<String>,
    pub cancel: CancellationToken,
}
impl Runner {
    pub fn command(&self) -> Command {
        let mut command = Command::new(&self.podman);
        command
            .env_remove("CONTAINER_HOST")
            .env_remove("CONTAINER_CONNECTION");
        if let Some(connection) = &self.connection {
            command.args(["--connection", connection]);
        }
        if let Some(config) = crate::tools::configuration(&self.podman) {
            command.env("CONTAINERS_CONF_OVERRIDE", config);
        }
        command
    }
    pub async fn podman(&self, args: &[&str], seconds: u64) -> Result<Vec<u8>> {
        let mut command = self.command();
        command.args(args);
        execute(command, seconds, &self.cancel)
            .await
            .map_err(|mut error| {
                if let Some(operation) = args
                    .first()
                    .filter(|s| s.bytes().all(|b| b.is_ascii_alphabetic()))
                {
                    error.message = format!("Podman {operation}: {}", error.message);
                }
                error
            })
    }
    pub async fn json(&self, args: &[&str]) -> Result<serde_json::Value> {
        serde_json::from_slice(&self.podman(args, 30).await?).map_err(|_| {
            Error::new(
                "runtime_response",
                "Podman returned an unsupported response. Update the runtime and retry.",
            )
        })
    }
    pub async fn compose(
        &self,
        file: &std::path::Path,
        project: &str,
        args: &[&str],
    ) -> Result<Vec<u8>> {
        let mut command = Command::new(&self.provider);
        if let Some(config) = crate::tools::configuration(&self.podman) {
            command.env("CONTAINERS_CONF_OVERRIDE", config);
        }
        command.args(["--podman-path"]).arg(&self.podman);
        if let Some(connection) = &self.connection {
            // Connection names are generated identifiers, never shell text.
            if !connection
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            {
                return Err(Error::new(
                    "connection",
                    "The selected Podman connection name is unsupported.",
                ));
            }
        }
        command
            .args(["--in-pod", "false", "--no-ansi", "-p", project, "-f"])
            .arg(file)
            .args(args);
        // Prevent developer credentials and external compose overrides leaking into the sandbox.
        for key in [
            "DEEPSEEK_API_KEY",
            "EXA_API_KEY",
            "DSH_WEB_SEARCH_PROVIDER",
            "COMPOSE_FILE",
            "COMPOSE_PROFILES",
            "DOCKER_HOST",
            "CONTAINER_HOST",
            "CONTAINER_CONNECTION",
        ] {
            command.env_remove(key);
        }
        // podman-compose 1.6 places --podman-args after the subcommand, where
        // Podman rejects --connection. The explicit connection environment is inherited by its children.
        if let Some(connection) = &self.connection {
            command.env("CONTAINER_CONNECTION", connection);
        }
        execute(command, 180, &self.cancel)
            .await
            .map_err(|mut error| {
                error.message = format!("Compose: {}", error.message);
                error
            })
    }
}

pub async fn execute(
    mut command: Command,
    seconds: u64,
    cancel: &CancellationToken,
) -> Result<Vec<u8>> {
    if cancel.is_cancelled() {
        return Err(Error::new(
            "cancelled",
            "Operation cancelled before the runtime command started.",
        ));
    }
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.as_std_mut().process_group(0);
    }
    let mut child = command.spawn().map_err(|_| {
        Error::new(
            "executable",
            "Cannot run a required runtime component. Repair the runtime and retry.",
        )
    })?;
    let pid = child.id();
    let stdout = child.stdout.take().expect("piped stdout");
    let stderr = child.stderr.take().expect("piped stderr");
    // Drain both streams concurrently; bounded retained output prevents runaway diagnostics.
    let read = |mut stream: Box<dyn tokio::io::AsyncRead + Unpin + Send>| async move {
        let mut kept = Vec::new();
        let mut buf = [0; 8192];
        loop {
            let n = stream.read(&mut buf).await?;
            if n == 0 {
                break;
            }
            if kept.len() + n <= 8 * 1024 * 1024 {
                kept.extend_from_slice(&buf[..n]);
            }
        }
        Ok::<_, std::io::Error>(kept)
    };
    let out_task = tokio::spawn(read(Box::new(stdout)));
    let err_task = tokio::spawn(read(Box::new(stderr)));
    let outcome = tokio::select! {
        status = child.wait() => status.map_err(Error::io),
        _ = cancel.cancelled() => Err(Error::new("cancelled", "Operation cancelled. Retry when ready.")),
        _ = tokio::time::sleep(Duration::from_secs(seconds)) => Err(Error::new("timeout", "The runtime did not respond in time. Check the machine and retry.")),
    };
    if outcome.is_err() {
        terminate_tree(pid).await;
        let _ = child.kill().await;
        let _ = child.wait().await;
    }
    let mut out_task = out_task;
    let mut err_task = err_task;
    let streams = tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(&mut out_task, &mut err_task)
    })
    .await;
    let (output, diagnostics) = match streams {
        Ok(streams) => streams,
        Err(_) => {
            terminate_tree(pid).await;
            out_task.abort();
            err_task.abort();
            let _ = out_task.await;
            let _ = err_task.await;
            return Err(Error::new(
                "process_teardown",
                "A runtime child retained its output streams after exit. Its process tree was stopped; retry the operation.",
            ));
        }
    };
    let output = output
        .map_err(|_| Error::new("process", "Runtime output could not be read."))?
        .map_err(Error::io)?;
    let diagnostics = diagnostics
        .map_err(|_| Error::new("process", "Runtime output could not be read."))?
        .map_err(Error::io)?;
    if !outcome?.success() {
        // Diagnostics only reach stderr for explicitly opted-in test runs;
        // public errors and logs never carry runtime output.
        if std::env::var_os("DSH_DEBUG_RUNTIME").is_some() {
            eprintln!(
                "runtime diagnostics ({}): {}",
                command
                    .as_std()
                    .get_args()
                    .map(|arg| arg.to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join(" "),
                String::from_utf8_lossy(&diagnostics),
            );
        }
        return Err(Error::new(
            "runtime_command",
            "A runtime operation failed. Check Podman connectivity and available resources, then retry.",
        ));
    }
    Ok(output)
}
async fn terminate_tree(pid: Option<u32>) {
    let Some(pid) = pid else { return };
    #[cfg(unix)]
    {
        let _ = Command::new("/bin/kill")
            .args(["-KILL", "--", &format!("-{pid}")])
            .status()
            .await;
    }
    #[cfg(windows)]
    {
        let _ = Command::new("taskkill.exe")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await;
    }
}
