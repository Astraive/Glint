//! Runs a system tool with fixed arguments and a time limit. Never a shell.

use std::io::{ErrorKind, Read};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use glint_platform::{CapabilityError, CapabilityErrorCode};

/// Longer than any of these tools needs on a working system.
const TIMEOUT: Duration = Duration::from_secs(10);
/// How often a running tool is looked at.
const STEP: Duration = Duration::from_millis(5);

/// A tool of the system, and the environment it gets on top of Glint's.
#[derive(Debug, Clone)]
pub struct Tool {
    program: PathBuf,
    environment: Vec<(String, String)>,
    patience: Duration,
}

impl Tool {
    /// The tool at `program`, a full path or a name from the search path.
    pub fn new(program: impl Into<PathBuf>, environment: Vec<(String, String)>) -> Self {
        Self {
            program: program.into(),
            environment,
            patience: TIMEOUT,
        }
    }

    /// The same tool with another time limit.
    #[must_use]
    pub fn with_patience(mut self, patience: Duration) -> Self {
        self.patience = patience;
        self
    }

    /// The command itself, for a tool that keeps running. Its output is piped.
    pub fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(&self.program);
        command
            .args(args)
            // The answers are read, so they must not be translated.
            .env("LC_ALL", "C.UTF-8")
            .envs(self.environment.iter().map(|(name, value)| (name, value)))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        command
    }

    fn failed(&self, code: CapabilityErrorCode, why: &str) -> CapabilityError {
        let name = self.program.file_name().unwrap_or_default();
        CapabilityError::new(code, None, format!("{} {why}", name.to_string_lossy()))
    }

    /// What it means that the tool could not be started.
    pub fn start_error(&self, error: &std::io::Error) -> CapabilityError {
        match error.kind() {
            ErrorKind::NotFound => self.failed(
                CapabilityErrorCode::TemporaryUnavailable,
                "is not installed",
            ),
            ErrorKind::PermissionDenied => {
                self.failed(CapabilityErrorCode::PermissionDenied, "may not be run")
            }
            _ => self.failed(CapabilityErrorCode::AdapterFailure, &error.to_string()),
        }
    }

    /// Runs it and returns what it prints.
    ///
    /// # Errors
    ///
    /// `temporary-unavailable` when it is not installed, `timeout`, or
    /// `adapter-failure` when it reports a failure.
    pub fn run(&self, args: &[&str]) -> Result<String, CapabilityError> {
        let mut child = self
            .command(args)
            .spawn()
            .map_err(|error| self.start_error(&error))?;
        let mut output = child.stdout.take().expect("the output is piped");
        // Read beside the wait: a full pipe would stop the tool.
        let reader = thread::spawn(move || {
            let mut bytes = Vec::new();
            output.read_to_end(&mut bytes).map(|_| bytes)
        });
        let deadline = Instant::now() + self.patience;
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if Instant::now() < deadline => thread::sleep(STEP),
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(self.failed(CapabilityErrorCode::Timeout, "did not finish"));
                }
            }
        };
        let output = reader
            .join()
            .ok()
            .and_then(Result::ok)
            .ok_or_else(|| self.failed(CapabilityErrorCode::AdapterFailure, "had no output"))?;
        if !status.success() {
            return Err(self.failed(
                CapabilityErrorCode::AdapterFailure,
                &format!("failed ({status})"),
            ));
        }
        Ok(String::from_utf8_lossy(&output).into_owned())
    }
}
