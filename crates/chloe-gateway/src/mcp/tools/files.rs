//! `file_read` and `file_write`: text files in the workspace VM.
//!
//! Both run a short `sh -c` script (`tail`, `cat > "$1"`) as the VM's user through guest-agent's
//! exec, with the path as its own argument, never inside a shell command line. Files therefore
//! get the same owner and permissions as files a shell creates, and the guest image needs nothing
//! new. Content goes through MCP as text, so both refuse what is not UTF-8.

use std::time::Instant;

use anyhow::{Context, Result, bail};
use chloe_agent_proto::{
    AgentMessage, ClientMessage, Connection as AgentConnection, ExecRequest, ExitStatus,
    PROTOCOL_VERSION,
};
use chloe_controller::workspace::Workspace;
use rmcp::handler::server::tool::Extension;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::CallToolResponse;
use rmcp::service::{RequestContext, RoleServer};
use rmcp::{ErrorData as McpError, tool, tool_router};
use serde::Deserialize;

use super::{AGENT_CONNECT_WAIT, ShellServer, audit, caller_of, failed, ok, untrusted};
use crate::session::Shared;

/// The most bytes one `file_read` takes from the VM.
const READ_MAX_BYTES: usize = 256 * 1024;
const DEFAULT_READ_LINES: usize = 2000;
/// The largest content `file_write` takes.
const WRITE_MAX_BYTES: usize = 1024 * 1024;
/// Stdin goes to guest-agent in pieces well under its frame limit.
const STDIN_CHUNK: usize = 64 * 1024;
/// Error output kept from a command.
const STDERR_MAX_BYTES: usize = 4096;
/// Relative paths are taken from here, the working directory of commands that guest-agent runs.
const WORKDIR: &str = "/workspace";

/// How long one file command may take. Regular files are quick; this is a backstop.
const RUN_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(120);

/// Prints the file named by `$1` from line `$2`. Refuses what is not a regular file (a FIFO or a
/// device would block or never end). The path is an argument, not part of the script.
const READ_SCRIPT: &str = r#"if [ ! -e "$1" ]; then echo "$1: No such file or directory" >&2; exit 1
elif [ ! -f "$1" ]; then echo "$1: not a regular file" >&2; exit 1; fi
exec tail -n "+$2" -- "$1""#;

/// Writes the file named by `$1`, creating its directory. Refuses an existing path that is not a
/// regular file.
const WRITE_SCRIPT: &str = r#"if [ -e "$1" ] && [ ! -f "$1" ]; then echo "$1: not a regular file" >&2; exit 1; fi
mkdir -p -- "$(dirname -- "$1")" && cat > "$1""#;

/// What a command run by [`run`] did.
struct Run {
    /// `None` if the output reached the limit and the command was stopped.
    exit: Option<ExitStatus>,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
}

impl Run {
    fn error(&self) -> String {
        let text = String::from_utf8_lossy(&self.stderr);
        let text = text.trim();
        match self.exit {
            Some(exit) if text.is_empty() => format!("failed with exit code {}", exit.shell_code()),
            _ => text.to_string(),
        }
    }
}

/// Runs `command` as the VM's user with `stdin`, starting the VM if it is stopped. Stops it once
/// it has written more than `max_stdout` bytes (closing the connection stops the process), or
/// after [`RUN_TIMEOUT`].
async fn run(
    shared: &Shared,
    workspace: &Workspace,
    command: Vec<String>,
    stdin: &[u8],
    max_stdout: usize,
) -> Result<Run> {
    tokio::time::timeout(
        RUN_TIMEOUT,
        run_inner(shared, workspace, command, stdin, max_stdout),
    )
    .await
    .unwrap_or_else(|_| {
        bail!(
            "gave up after {} s (the VM may be slow to start, or the file blocks); try again or use exec",
            RUN_TIMEOUT.as_secs()
        )
    })
}

async fn run_inner(
    shared: &Shared,
    workspace: &Workspace,
    command: Vec<String>,
    stdin: &[u8],
    max_stdout: usize,
) -> Result<Run> {
    let session = shared.controller.open(workspace).await?;
    let stream = session
        .connect_agent(AGENT_CONNECT_WAIT)
        .await
        .context("the workspace VM is not reachable")?;
    let mut conn = AgentConnection::new(stream);
    conn.send(&ClientMessage::Exec(ExecRequest {
        version: PROTOCOL_VERSION,
        command,
        user: None,
        env: vec![],
        cwd: Some(WORKDIR.into()),
        tty: None,
    }))
    .await?;
    for chunk in stdin.chunks(STDIN_CHUNK) {
        conn.send(&ClientMessage::Stdin(chunk.to_vec())).await?;
    }
    conn.send(&ClientMessage::CloseStdin).await?;
    let mut run = Run {
        exit: None,
        stdout: Vec::new(),
        stderr: Vec::new(),
    };
    loop {
        match conn.recv::<AgentMessage>().await? {
            Some(AgentMessage::Stdout(data)) => {
                run.stdout.extend_from_slice(&data);
                if run.stdout.len() > max_stdout {
                    return Ok(run);
                }
            }
            Some(AgentMessage::Stderr(data)) => {
                let room = STDERR_MAX_BYTES.saturating_sub(run.stderr.len());
                run.stderr.extend_from_slice(&data[..data.len().min(room)]);
            }
            Some(AgentMessage::Exited(status)) => {
                run.exit = Some(status);
                return Ok(run);
            }
            Some(AgentMessage::Error(message)) => bail!("{message}"),
            Some(_) => {}
            None => bail!("the VM closed the connection"),
        }
    }
}

/// One page of a file read from line `offset`.
#[derive(Debug, PartialEq, Eq)]
struct Page {
    text: String,
    /// The last line returned (`offset - 1` if none).
    last: usize,
    /// More lines follow `last`.
    more: bool,
}

/// Cuts what `tail -n +offset` wrote (`truncated` if it was stopped at the limit) to at most
/// `limit` whole lines.
fn page(bytes: &[u8], truncated: bool, offset: usize, limit: usize) -> Result<Page> {
    let mut end = bytes.len();
    let mut more = truncated;
    // Up to the end of the `limit`th line.
    if let Some((i, _)) = bytes
        .iter()
        .enumerate()
        .filter(|(_, b)| **b == b'\n')
        .nth(limit.saturating_sub(1))
        && i + 1 < end
    {
        end = i + 1;
        more = true;
    }
    // A line cut by the byte limit is left for the next read, unless it is the only line.
    if truncated && end == bytes.len() {
        match bytes[..end].iter().rposition(|b| *b == b'\n') {
            Some(i) => end = i + 1,
            None => bail!(
                "line {offset} is longer than {} KiB; read it with exec (for example `cut -c`)",
                READ_MAX_BYTES / 1024
            ),
        }
    }
    let kept = &bytes[..end];
    if kept.contains(&0) {
        bail!("the file looks binary; inspect it with exec (for example `file` or `xxd`)");
    }
    let text = std::str::from_utf8(kept)
        .map_err(|_| anyhow::anyhow!("the file is not UTF-8 text; inspect it with exec"))?;
    let lines = text.lines().count();
    Ok(Page {
        text: text.strip_suffix('\n').unwrap_or(text).to_string(),
        last: offset + lines - 1,
        more,
    })
}

fn page_text(path: &str, offset: usize, page: &Page) -> String {
    let mut text = if page.last < offset {
        format!("{path}: no lines from line {offset} (the file is shorter)")
    } else {
        format!("{path}: lines {offset}-{}", page.last)
    };
    if page.more {
        text.push_str(&format!(
            "; more lines follow, pass offset {} to read on",
            page.last + 1
        ));
    } else if page.last >= offset {
        text.push_str(" (end of file)");
    }
    text.push('\n');
    text.push_str(&untrusted(std::slice::from_ref(&page.text)));
    text
}

fn check_path(path: &str) -> Result<(), String> {
    if path.trim().is_empty() {
        return Err("the path is empty".into());
    }
    if path.contains('\0') {
        return Err("the path contains a NUL character".into());
    }
    Ok(())
}

#[derive(Deserialize, schemars::JsonSchema)]
struct ReadFileParams {
    /// The file's path; a relative path is taken from /workspace.
    path: String,
    /// The first line to return, counting from 1 (default 1).
    #[serde(default)]
    offset: Option<usize>,
    /// The most lines to return (default 2000). At most 256 KiB come back in one call.
    #[serde(default)]
    limit: Option<usize>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct WriteFileParams {
    /// The file's path; a relative path is taken from /workspace. Missing directories are created.
    path: String,
    /// The whole new content of the file (at most 1 MiB). It replaces what the file had.
    content: String,
}

#[tool_router(router = files_router, vis = "pub(super)")]
impl ShellServer {
    #[tool(
        description = "Read a UTF-8 text file in the workspace VM, as the VM's user. Returns up to `limit` lines from line `offset`, and says how to read on if more follow. For binary files, use exec."
    )]
    async fn file_read(
        &self,
        Parameters(params): Parameters<ReadFileParams>,
        Extension(parts): Extension<axum::http::request::Parts>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, McpError> {
        let caller = caller_of(&parts)?;
        if let Err(e) = check_path(&params.path) {
            return Ok(failed(e).into());
        }
        let grant = caller.grant;
        let shared = self.shared.clone();
        let offset = params.offset.unwrap_or(1).max(1);
        let limit = params.limit.unwrap_or(DEFAULT_READ_LINES).max(1);
        let work = async move {
            let started = Instant::now();
            let command = vec![
                "/bin/sh".into(),
                "-c".into(),
                READ_SCRIPT.into(),
                "sh".into(),
                params.path.clone(),
                offset.to_string(),
            ];
            let result = match run(&shared, &caller.workspace, command, &[], READ_MAX_BYTES).await {
                Ok(run) if run.exit.is_some_and(|e| e.shell_code() != 0) => failed(run.error()),
                Ok(run) => {
                    let truncated = run.exit.is_none();
                    let bytes = &run.stdout[..run.stdout.len().min(READ_MAX_BYTES)];
                    match page(bytes, truncated, offset, limit) {
                        Ok(page) => ok(page_text(&params.path, offset, &page)),
                        Err(e) => failed(e),
                    }
                }
                Err(e) => failed(e),
            };
            audit(&caller, "file_read", &params.path, None, started);
            result
        };
        self.maybe_task(&context, grant, "reading the file", work)
            .await
    }

    #[tool(
        description = "Write a text file in the workspace VM, as the VM's user: creates it (and its directories) or replaces its whole content. Read the file first if you change only part of it."
    )]
    async fn file_write(
        &self,
        Parameters(params): Parameters<WriteFileParams>,
        Extension(parts): Extension<axum::http::request::Parts>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, McpError> {
        let caller = caller_of(&parts)?;
        if let Err(e) = check_path(&params.path) {
            return Ok(failed(e).into());
        }
        if params.content.len() > WRITE_MAX_BYTES {
            return Ok(failed(format!(
                "the content is {} bytes; file_write takes at most {} MiB (write larger files in parts with exec)",
                params.content.len(),
                WRITE_MAX_BYTES / 1024 / 1024
            ))
            .into());
        }
        let grant = caller.grant;
        let shared = self.shared.clone();
        let work = async move {
            let started = Instant::now();
            let bytes = params.content.len();
            let command = vec![
                "/bin/sh".into(),
                "-c".into(),
                WRITE_SCRIPT.into(),
                "sh".into(),
                params.path.clone(),
            ];
            let result = match run(
                &shared,
                &caller.workspace,
                command,
                params.content.as_bytes(),
                STDERR_MAX_BYTES,
            )
            .await
            {
                Ok(run) if run.exit.is_some_and(|e| e.shell_code() == 0) => {
                    ok(format!("wrote {bytes} bytes to {}", params.path))
                }
                Ok(run) => failed(run.error()),
                Err(e) => failed(e),
            };
            // The content stays out of the audit log, like command output.
            audit(
                &caller,
                "file_write",
                &format!("{} ({bytes} bytes)", params.path),
                None,
                started,
            );
            result
        };
        self.maybe_task(&context, grant, "writing the file", work)
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_by_lines() {
        let page = page(b"a\nb\nc\n", false, 1, 2).unwrap();
        assert_eq!(
            page,
            Page {
                text: "a\nb".into(),
                last: 2,
                more: true
            }
        );
        let page = super::page(b"c\n", false, 3, 2).unwrap();
        assert_eq!((page.text.as_str(), page.last, page.more), ("c", 3, false));
    }

    #[test]
    fn keeps_a_last_line_without_newline() {
        let page = page(b"a\nb", false, 1, 10).unwrap();
        assert_eq!(
            (page.text.as_str(), page.last, page.more),
            ("a\nb", 2, false)
        );
    }

    #[test]
    fn past_the_end_is_empty() {
        let page = page(b"", false, 50, 10).unwrap();
        assert_eq!((page.text.as_str(), page.last, page.more), ("", 49, false));
        assert!(page_text("f", 50, &page).contains("no lines from line 50"));
    }

    #[test]
    fn drops_a_line_cut_by_the_byte_limit() {
        let page = page(b"a\nb\nhalf", true, 1, 10).unwrap();
        assert_eq!(
            (page.text.as_str(), page.last, page.more),
            ("a\nb", 2, true)
        );
        assert!(page_text("f", 1, &page).contains("pass offset 3"));
        assert!(super::page(b"one very long line", true, 7, 10).is_err());
    }

    #[test]
    fn refuses_binary_and_non_utf8() {
        assert!(page(b"a\0b\n", false, 1, 10).is_err());
        assert!(page(b"\xff\xfe\n", false, 1, 10).is_err());
    }

    #[test]
    fn checks_paths() {
        assert!(check_path("src/main.rs").is_ok());
        assert!(check_path(" ").is_err());
        assert!(check_path("a\0b").is_err());
    }
}
