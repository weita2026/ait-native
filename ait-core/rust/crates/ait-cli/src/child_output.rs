//! Own child pipes and preserve the native Output while emitting scoped events.
use ait_core::diagnostics::{current_sink, NativeDiagnostic, NativeDiagnosticSink};
use ait_core::json_support::json;
use std::io::{self, Read};
use std::process::{Command, Output, Stdio};
mod redaction;

pub(crate) fn output(command: &mut Command, phase: &str) -> io::Result<Output> {
    let Some(sink) = current_sink() else {
        return command.output();
    };
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| io::Error::other("Child stdout pipe is unavailable."))?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| io::Error::other("Child stderr pipe is unavailable."))?;
    let stdout_reader = reader(stdout, phase.to_string(), "stdout", sink.clone());
    let stderr_reader = reader(stderr, phase.to_string(), "stderr", sink);
    let status = child.wait()?;
    let stdout = stdout_reader
        .join()
        .map_err(|_| io::Error::other("Child stdout reader panicked."))??;
    let stderr = stderr_reader
        .join()
        .map_err(|_| io::Error::other("Child stderr reader panicked."))??;
    Ok(Output {
        status,
        stdout,
        stderr,
    })
}

fn reader(
    mut pipe: impl Read + Send + 'static,
    phase: String,
    stream: &'static str,
    sink: NativeDiagnosticSink,
) -> std::thread::JoinHandle<io::Result<Vec<u8>>> {
    std::thread::spawn(move || {
        const EVENT_EXCERPT_BYTES: usize = 4096;
        let mut output = Vec::new();
        let mut redactor = redaction::StreamRedactor::default();
        let mut buffer = [0; EVENT_EXCERPT_BYTES];
        loop {
            let read = match pipe.read(&mut buffer) {
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                result => result?,
            };
            if read == 0 {
                break;
            }
            output.extend_from_slice(&buffer[..read]);
            for excerpt in buffer[..read].split_inclusive(|byte| matches!(byte, b'\n' | b'\r')) {
                let message = redactor
                    .push(excerpt)
                    .trim_end_matches(['\r', '\n'])
                    .to_string();
                let _ = sink(&NativeDiagnostic {
                    level: "info",
                    phase: phase.clone(),
                    message,
                    details: Some(
                        json!({"stream":stream,"bytes":excerpt.len(),"line_complete":excerpt.last().is_some_and(|byte|matches!(byte,b'\n'|b'\r')),"excerpt_truncated":false}),
                    ),
                });
            }
        }
        let message = redactor.finish();
        if !message.is_empty() {
            let _ = sink(&NativeDiagnostic {
                level: "info",
                phase,
                message,
                details: Some(
                    json!({"stream":stream,"bytes":0,"line_complete":false,"excerpt_truncated":false,"source_eof":true}),
                ),
            });
        }
        Ok(output)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeMap, VecDeque};
    use std::sync::{Arc, Mutex};

    fn redaction_scenarios() -> Vec<(String, Vec<Vec<u8>>, String)> {
        const SECRET: &str = "SYNTHETIC_PRIVATE_VALUE_1179";
        let mut cases = crate::cli_result::SECRET_TEXT_OPTIONS
            .iter()
            .map(|option| {
                (
                    format!("ready {option} {SECRET} tail\n"),
                    format!("ready {option} [REDACTED] tail"),
                )
            })
            .collect::<Vec<_>>();
        cases.extend([
            (
                format!("--ToKeN={SECRET} tail\r\n"),
                "--ToKeN=[REDACTED] tail".into(),
            ),
            (
                format!("--password \"first {SECRET} \\\"more\\\"\" tail\n"),
                "--password [REDACTED] tail".into(),
            ),
            (
                format!("--secret 'first\n{SECRET} last' tail\n"),
                "--secret [REDACTED] tail".into(),
            ),
            (
                format!("--token {SECRET}\\ suffix tail\n"),
                "--token [REDACTED] tail".into(),
            ),
            (
                crate::test_text::text("redaction_input").replace("{SECRET}", SECRET),
                crate::test_text::text("redaction_expected").into(),
            ),
            (
                format!("read https://user:{SECRET}@example.test/path done\n"),
                "read https://[REDACTED]@example.test/path done".into(),
            ),
            (
                format!("https://{SECRET}@example.test"),
                "https://[REDACTED]@example.test".into(),
            ),
            (
                format!("https://user:{SECRET}"),
                "https://[REDACTED]".into(),
            ),
            (format!("--token {SECRET}"), "--token [REDACTED]".into()),
            (format!("--secret '{SECRET}"), "--secret [REDACTED]".into()),
            (
                "plain --tokens value https://example.test/path done".into(),
                "plain --tokens value https://example.test/path done".into(),
            ),
            ("progress --tok".into(), "progress --tok".into()),
            (
                format!("https://user:{}@example.test/path\n", SECRET.repeat(300)),
                "https://[REDACTED]/path".into(),
            ),
            (
                format!("--token {} tail\n", SECRET.repeat(300)),
                "--token [REDACTED] tail".into(),
            ),
        ]);
        let mut scenarios = Vec::new();
        for (case, (input, expected)) in cases.into_iter().enumerate() {
            let mut splits = if input.len() <= 256 {
                (0..=input.len()).collect::<Vec<_>>()
            } else {
                vec![0, 1, 4095, 4096, input.len() - 1, input.len()]
            };
            splits.sort_unstable();
            splits.dedup();
            let mut partitions = splits
                .into_iter()
                .map(|split| {
                    vec![
                        input.as_bytes()[..split].to_vec(),
                        input.as_bytes()[split..].to_vec(),
                    ]
                })
                .collect::<Vec<_>>();
            if input.len() <= 256 {
                partitions.push(input.as_bytes().iter().map(|byte| vec![*byte]).collect());
            }
            for (partition, chunks) in partitions.into_iter().enumerate() {
                for stream in ["stdout", "stderr"] {
                    scenarios.push((
                        format!("child_redaction/{case}/{partition}/{stream}"),
                        chunks.clone(),
                        expected.clone(),
                    ));
                }
            }
        }
        scenarios
    }

    #[test]
    fn split_credentials_never_reach_serialized_events_and_raw_bytes_remain_exact() {
        const CHILD: &str = "AIT_TEST_CLI_REDACTION_CHILD";
        if std::env::var_os(CHILD).is_some() {
            struct Chunks(VecDeque<Vec<u8>>);
            impl Read for Chunks {
                fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
                    while let Some(mut chunk) = self.0.pop_front() {
                        if chunk.is_empty() {
                            continue;
                        }
                        let length = buffer.len().min(chunk.len());
                        buffer[..length].copy_from_slice(&chunk[..length]);
                        if length < chunk.len() {
                            self.0.push_front(chunk.split_off(length));
                        }
                        return Ok(length);
                    }
                    Ok(0)
                }
            }
            for (phase, chunks, _) in redaction_scenarios() {
                let original = chunks.concat();
                let stream = if phase.ends_with("/stdout") {
                    "stdout"
                } else {
                    "stderr"
                };
                let sink: NativeDiagnosticSink = Arc::new(|event| {
                    crate::cli_result::diagnostic(
                        event.level,
                        &event.phase,
                        &event.message,
                        event.details.clone(),
                    )
                });
                assert_eq!(
                    reader(Chunks(chunks.into()), phase, stream, sink)
                        .join()
                        .unwrap()
                        .unwrap(),
                    original
                );
            }
            return;
        }
        let output = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                std::thread::current().name().unwrap(),
                "--nocapture",
            ])
            .env(CHILD, "1")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let mut messages = BTreeMap::<String, (String, u64)>::new();
        for line in std::str::from_utf8(&output.stderr).unwrap().lines() {
            let event: serde_json::Value = serde_json::from_str(line)
                .expect("Actual diagnostic serialization must remain NDJSON");
            assert_eq!(event["contract"], "ait-cli-event/v1");
            let entry = messages
                .entry(event["phase"].as_str().unwrap().into())
                .or_default();
            entry.0.push_str(event["message"].as_str().unwrap());
            entry.1 += event["details"]["bytes"].as_u64().unwrap();
        }
        let scenarios = redaction_scenarios();
        assert_eq!(messages.len(), scenarios.len());
        for (phase, chunks, expected) in scenarios {
            assert_eq!(
                messages[&phase],
                (
                    expected,
                    chunks.iter().map(|chunk| chunk.len() as u64).sum()
                ),
                "{phase}"
            );
        }
    }

    #[test]
    fn owned_pipes_keep_exact_output_and_exit_while_scoped_events_stream() {
        const CHILD: &str = "AIT_TEST_CLI_CHILD_PIPE";
        if std::env::var_os(CHILD).is_some() {
            print!("native stdout without newline");
            eprint!("native stderr without newline");
            std::process::exit(7);
        }
        let events = Arc::new(Mutex::new(Vec::new()));
        let recorded = events.clone();
        let sink: NativeDiagnosticSink = Arc::new(move |event| {
            recorded.lock().unwrap().push(event.clone());
            Ok(())
        });
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .args([
                "--exact",
                std::thread::current().name().unwrap(),
                "--nocapture",
            ])
            .env(CHILD, "1");
        let output =
            ait_core::diagnostics::with_sink(sink, || output(&mut command, "child_test")).unwrap();
        assert_eq!(output.status.code(), Some(7));
        assert!(String::from_utf8(output.stdout)
            .unwrap()
            .contains("native stdout without newline"));
        assert_eq!(
            String::from_utf8(output.stderr).unwrap(),
            "native stderr without newline"
        );
        let events = events.lock().unwrap();
        for stream in ["stdout", "stderr"] {
            assert!(events.iter().any(|event| event.phase == "child_test"
                && event.details.as_ref().unwrap()["stream"] == stream));
        }
    }

    #[test]
    fn unterminated_child_progress_is_visible_before_exit() {
        use std::io::Write;
        use std::net::{TcpListener, TcpStream};
        use std::sync::atomic::{AtomicBool, Ordering};
        const CHILD: &str = "AIT_TEST_CLI_PROGRESS_CHILD";
        const MARKER: &str = "progress before exit";
        if let Ok(address) = std::env::var(CHILD) {
            let mut peer = TcpStream::connect(address).unwrap();
            peer.set_read_timeout(Some(std::time::Duration::from_secs(2)))
                .unwrap();
            print!("{MARKER}");
            std::io::stdout().flush().unwrap();
            let mut reply = [0];
            peer.read_exact(&mut reply).unwrap();
            assert_eq!(&reply, b"q");
            return;
        }
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let seen = Arc::new(AtomicBool::new(false));
        let observed = seen.clone();
        let mut text = String::new();
        let text = Mutex::new(std::mem::take(&mut text));
        let sink: NativeDiagnosticSink = Arc::new(move |event| {
            if event
                .details
                .as_ref()
                .is_some_and(|details| details["stream"] == "stdout")
            {
                let mut text = text.lock().unwrap();
                text.push_str(&event.message);
                if text.contains(MARKER) && !observed.swap(true, Ordering::SeqCst) {
                    let (mut peer, _) = listener.accept().map_err(|error| error.to_string())?;
                    peer.write_all(b"q").map_err(|error| error.to_string())?;
                }
            }
            Ok(())
        });
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .args([
                "--exact",
                std::thread::current().name().unwrap(),
                "--nocapture",
            ])
            .env(CHILD, address.to_string());
        let output =
            ait_core::diagnostics::with_sink(sink, || output(&mut command, "child_progress"))
                .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(seen.load(Ordering::SeqCst));
        assert!(String::from_utf8(output.stdout).unwrap().contains(MARKER));
    }
}
