use sandbox_controller::process::execute;
use tokio::process::Command;
use tokio_util::sync::CancellationToken;

#[tokio::test]
async fn failed_commands_do_not_disclose_output() {
    #[cfg(unix)]
    let mut command = Command::new("/bin/sh");
    #[cfg(windows)]
    let mut command = Command::new("cmd.exe");
    #[cfg(unix)]
    command.args([
        "-c",
        "echo 'token=private-test-token'; echo 'credential=private' >&2; exit 1",
    ]);
    #[cfg(windows)]
    command.args(["/C", "echo token=private-test-token && exit /b 1"]);
    let error = execute(command, 5, &CancellationToken::new())
        .await
        .unwrap_err();
    assert!(!error.to_string().contains("private"));
    assert_eq!(error.code, "runtime_command");
}
#[tokio::test]
async fn cancelled_operations_do_not_start_commands() {
    let cancel = CancellationToken::new();
    cancel.cancel();
    #[cfg(unix)]
    let mut command = Command::new("/bin/sleep");
    #[cfg(unix)]
    command.arg("60");
    #[cfg(windows)]
    let mut command = Command::new("ping.exe");
    #[cfg(windows)]
    command.args(["-n", "60", "127.0.0.1"]);
    let error = execute(command, 5, &cancel).await.unwrap_err();
    assert_eq!(error.code, "cancelled");
}

#[cfg(unix)]
#[tokio::test]
async fn cancelling_a_running_provider_stops_its_child_processes() {
    let directory = tempfile::tempdir().unwrap();
    let marker = directory.path().join("started");
    let cancel = CancellationToken::new();
    let child_cancel = cancel.clone();
    let mut command = Command::new("/bin/sh");
    command
        .args([
            "-c",
            "sleep 60 & printf '%s %s' \"$$\" \"$!\" > \"$1\"; wait",
            "fixture",
        ])
        .arg(&marker);
    let running = tokio::spawn(async move { execute(command, 10, &child_cancel).await });
    let started = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            if let Ok(bytes) = tokio::fs::read(&marker).await
                && !bytes.is_empty()
            {
                break bytes;
            }
            tokio::task::yield_now().await;
        }
    })
    .await;
    cancel.cancel();
    let result = running.await.unwrap();
    let pids = String::from_utf8(started.expect("provider readiness marker")).unwrap();
    assert_eq!(result.unwrap_err().code, "cancelled");
    for pid in pids.split_whitespace() {
        let exited = tokio::time::timeout(std::time::Duration::from_secs(5), async {
            loop {
                if !Command::new("/bin/kill")
                    .args(["-0", pid])
                    .stderr(std::process::Stdio::null())
                    .status()
                    .await
                    .unwrap()
                    .success()
                {
                    break;
                }
                tokio::task::yield_now().await;
            }
        })
        .await;
        assert!(exited.is_ok(), "A provider process survived cancellation");
    }
}
