//! Persistent shell sessions and jobs.
//!
//! A session is a login shell on a PTY that guest-agent keeps after the connection that opened it
//! closes. Its output goes through a terminal emulator, so reads return plain text: the screen,
//! or the lines that scrolled off it followed by the screen. A job is a command line run without
//! a terminal whose output ends are kept. Both last until the VM stops, and while a session runs a
//! foreground command or a job runs, the VM counts as busy.

use std::collections::{BTreeMap, VecDeque};
use std::os::fd::{AsFd, OwnedFd};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use anyhow::{Context, Result, bail};
use chloe_agent_proto::{
    ExecRequest, ExitStatus, JobInfo, Output, PROTOCOL_VERSION, ReadQuery, ReadSource, SessionInfo,
    SessionState, ShellRequest, ShellResponse, Tail, TtyRequest, WaitUntil, WindowSize,
};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::sync::watch;
use tracing::{info, warn};

use crate::{command_line, exit_status, process_env, working_dir};

const TERM: &str = "xterm-256color";
/// Lines kept after they scroll off the screen.
const SCROLLBACK_LINES: usize = 10_000;
/// The most lines and bytes one read returns, so the answer fits in a frame.
const MAX_READ_LINES: usize = 2_000;
const MAX_READ_BYTES: usize = 512 * 1024;
/// Bytes kept from the end of each output stream of a job.
const JOB_TAIL_BYTES: usize = 64 * 1024;
const MAX_SESSIONS: usize = 16;
/// Finished jobs kept for reading their results.
const FINISHED_JOBS: usize = 32;
/// The output and the input must be quiet this long before an idle shell counts as idle, so
/// that a wait right after typing a command does not see the prompt before the command starts.
const QUIET: Duration = Duration::from_millis(300);
/// How often a wait checks the foreground process when nothing is written.
const WAIT_POLL: Duration = Duration::from_millis(100);
/// Longest wait one request may ask for.
const MAX_WAIT: Duration = Duration::from_secs(60 * 60);
const READ_BUF_LEN: usize = 32 * 1024;
/// A line longer than this is cut (a file without newlines, for example).
const MAX_LINE_BYTES: usize = 16 * 1024;
/// After SIGTERM for a timeout, how long a job has before SIGKILL.
const KILL_GRACE: Duration = Duration::from_secs(5);
/// After bash ends, how long to keep reading pipes that a background process may hold.
const DRAIN_GRACE: Duration = Duration::from_millis(500);

#[derive(Default)]
pub struct Shells {
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    sessions: BTreeMap<String, Arc<Session>>,
    jobs: BTreeMap<String, Arc<Job>>,
    next_session: u64,
    next_job: u64,
}

impl Shells {
    pub async fn handle(&self, request: ShellRequest) -> Result<ShellResponse> {
        match request {
            ShellRequest::Open { name, cwd, size } => {
                let session = self.open(name, cwd, size)?;
                Ok(ShellResponse::Session(session.info()))
            }
            ShellRequest::List => {
                let state = self.state.lock().unwrap();
                Ok(ShellResponse::List {
                    sessions: state.sessions.values().map(|s| s.info()).collect(),
                    jobs: state.jobs.values().map(|j| j.summary()).collect(),
                })
            }
            ShellRequest::Write { session, data } => {
                self.session(&session)?.write(&data).await?;
                Ok(ShellResponse::Done)
            }
            ShellRequest::Resize { session, size } => {
                self.session(&session)?.resize(size)?;
                Ok(ShellResponse::Done)
            }
            ShellRequest::Read { session, query } => {
                let session = self.session(&session)?;
                let output = session.read(&query);
                Ok(ShellResponse::Output {
                    session: session.info(),
                    output,
                    matched: false,
                })
            }
            ShellRequest::Wait {
                session,
                until,
                timeout_ms,
                query,
            } => {
                let session = self.session(&session)?;
                let matched = session.wait(&until, &query, timeout_ms).await?;
                Ok(ShellResponse::Output {
                    session: session.info(),
                    output: session.read(&query),
                    matched,
                })
            }
            ShellRequest::Close { session } => {
                let removed = self.state.lock().unwrap().sessions.remove(&session);
                let session = removed.with_context(|| format!("no session {session:?}"))?;
                session.hang_up();
                info!(session = %session.name, "shell session closed");
                Ok(ShellResponse::Done)
            }
            ShellRequest::Exec {
                command,
                cwd,
                wait_ms,
                timeout_ms,
            } => {
                let job = self.exec(command, cwd, timeout_ms.map(Duration::from_millis))?;
                job.wait(wait_ms).await;
                Ok(ShellResponse::Job(job.info()))
            }
            ShellRequest::Job { job, wait_ms } => {
                let job = self.job(&job)?;
                job.wait(wait_ms).await;
                Ok(ShellResponse::Job(job.info()))
            }
            ShellRequest::Signal { job, signal } => {
                self.job(&job)?.signal(signal)?;
                Ok(ShellResponse::Done)
            }
        }
    }

    /// Markers of what keeps the VM busy, in the form of the activity markers.
    pub fn busy(&self) -> Vec<String> {
        let state = self.state.lock().unwrap();
        let sessions = state
            .sessions
            .values()
            .filter(|s| s.state().0 == SessionState::Running)
            .map(|s| format!("mcp-session-{}", s.name));
        let jobs = state
            .jobs
            .values()
            .filter(|j| j.exit().is_none())
            .map(|j| format!("mcp-job-{}", j.id));
        sessions.chain(jobs).collect()
    }

    fn session(&self, name: &str) -> Result<Arc<Session>> {
        let state = self.state.lock().unwrap();
        state
            .sessions
            .get(name)
            .cloned()
            .with_context(|| format!("no session {name:?}"))
    }

    fn job(&self, id: &str) -> Result<Arc<Job>> {
        let state = self.state.lock().unwrap();
        state
            .jobs
            .get(id)
            .cloned()
            .with_context(|| format!("no job {id:?}"))
    }

    fn open(
        &self,
        name: Option<String>,
        cwd: Option<String>,
        size: WindowSize,
    ) -> Result<Arc<Session>> {
        let size = clamp_size(size);
        let mut state = self.state.lock().unwrap();
        if state.sessions.len() >= MAX_SESSIONS {
            bail!("too many sessions ({MAX_SESSIONS}); close one first");
        }
        let name = match name {
            Some(name) => {
                check_name(&name)?;
                if state.sessions.contains_key(&name) {
                    bail!("session {name:?} already exists");
                }
                name
            }
            None => loop {
                state.next_session += 1;
                let name = state.next_session.to_string();
                if !state.sessions.contains_key(&name) {
                    break name;
                }
            },
        };
        let session = Session::spawn(name.clone(), cwd, size)?;
        info!(session = %name, pid = session.pid, "shell session opened");
        state.sessions.insert(name, session.clone());
        Ok(session)
    }

    fn exec(
        &self,
        command: String,
        cwd: Option<String>,
        timeout: Option<Duration>,
    ) -> Result<Arc<Job>> {
        if command.trim().is_empty() {
            bail!("empty command");
        }
        let mut state = self.state.lock().unwrap();
        state.next_job += 1;
        let id = format!("j{}", state.next_job);
        let job = Job::spawn(id.clone(), command, cwd, timeout)?;
        info!(job = %id, pid = job.pid, "job started");
        state.jobs.insert(id, job.clone());
        // Forget the oldest finished jobs beyond the limit.
        let finished: Vec<String> = state
            .jobs
            .iter()
            .filter(|(_, j)| j.exit().is_some())
            .map(|(id, _)| id.clone())
            .collect();
        let excess = finished.len().saturating_sub(FINISHED_JOBS);
        for id in finished.into_iter().take(excess) {
            state.jobs.remove(&id);
        }
        Ok(job)
    }
}

/// Session names appear in markers and tool arguments; keep them short and plain.
fn check_name(name: &str) -> Result<()> {
    let valid = !name.is_empty()
        && name.len() <= 32
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if !valid {
        bail!("invalid session name {name:?} (letters, digits, - and _, up to 32)");
    }
    Ok(())
}

fn clamp_size(size: WindowSize) -> WindowSize {
    WindowSize {
        rows: size.rows.clamp(4, 500),
        cols: size.cols.clamp(20, 1000),
    }
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default()
}

struct Session {
    name: String,
    /// The process started on the PTY: the shell, or runuser that started it.
    pid: u32,
    /// `pid` is runuser, and the shell is its child.
    via_runuser: bool,
    created_at: u64,
    /// A copy of the PTY's controller side, to ask for the foreground process group.
    controller: OwnedFd,
    input: tokio::sync::Mutex<pty_process::OwnedWritePty>,
    term: Arc<Mutex<Term>>,
    /// Bumped on every output and when the shell exits.
    changed: watch::Receiver<u64>,
}

impl Session {
    fn spawn(name: String, cwd: Option<String>, size: WindowSize) -> Result<Arc<Self>> {
        let request = ExecRequest {
            version: PROTOCOL_VERSION,
            command: vec![],
            user: None,
            // Turns on the OSC 133 marks in /etc/profile.d (exit codes of commands).
            env: vec![("CHLOE_SHELL_SESSION".into(), "1".into())],
            cwd,
            tty: Some(TtyRequest {
                term: TERM.into(),
                size,
            }),
        };
        let (program, args) = command_line(&request);
        let command = pty_process::Command::new(&program)
            .args(&args)
            .env("TERM", TERM)
            .envs(process_env(&request))
            .current_dir(working_dir(&request));
        let via_runuser = program.ends_with("/runuser");
        Self::start(name, command, via_runuser, size)
    }

    fn start(
        name: String,
        command: pty_process::Command,
        via_runuser: bool,
        size: WindowSize,
    ) -> Result<Arc<Self>> {
        let (pty, pts) = pty_process::open().context("failed to open a pty")?;
        pty.resize(pty_process::Size::new(size.rows, size.cols))?;
        let controller = pty
            .as_fd()
            .try_clone_to_owned()
            .context("failed to copy the pty")?;
        let mut child = command.spawn(pts).context("failed to spawn the shell")?;
        let pid = child.id().context("the shell exited at once")?;
        let (output, input) = pty.into_split();
        let term = Arc::new(Mutex::new(Term::new(size)));
        let (notify, changed) = watch::channel(0);
        let session = Arc::new(Self {
            name,
            pid,
            via_runuser,
            created_at: unix_now(),
            controller,
            input: tokio::sync::Mutex::new(input),
            term: term.clone(),
            changed,
        });
        tokio::spawn(async move {
            pump(output, &term, &notify).await;
            let status = match child.wait().await {
                Ok(status) => exit_status(status),
                Err(error) => {
                    warn!("failed to wait for a shell: {error}");
                    ExitStatus {
                        code: None,
                        signal: None,
                    }
                }
            };
            term.lock().unwrap().exited = Some(status);
            notify.send_modify(|n| *n += 1);
        });
        Ok(session)
    }

    async fn write(&self, data: &[u8]) -> Result<()> {
        if let Some(status) = self.term.lock().unwrap().exited {
            bail!("the shell has exited ({})", status.shell_code());
        }
        {
            let mut term = self.term.lock().unwrap();
            term.last_input = Instant::now();
            if data.iter().any(|b| *b == b'\r' || *b == b'\n') {
                term.parser.callbacks_mut().armed = true;
            }
        }
        let mut input = self.input.lock().await;
        input
            .write_all(data)
            .await
            .context("write to the terminal")?;
        input.flush().await?;
        Ok(())
    }

    fn resize(&self, size: WindowSize) -> Result<()> {
        let size = clamp_size(size);
        let input = self
            .input
            .try_lock()
            .context("the terminal is busy; try again")?;
        input.resize(pty_process::Size::new(size.rows, size.cols))?;
        self.term.lock().unwrap().resize(size);
        Ok(())
    }

    /// The state and the foreground command.
    fn state(&self) -> (SessionState, Option<String>) {
        if let Some(status) = self.term.lock().unwrap().exited {
            return (SessionState::Exited(status), None);
        }
        let Ok(group) = rustix::termios::tcgetpgrp(&self.controller) else {
            return (SessionState::Idle, None);
        };
        let group = group.as_raw_nonzero().get() as u32;
        // The shell is the process on the PTY, or its child when runuser started it. Any other
        // foreground process group is a command the shell runs.
        let shell = group == self.pid || (self.via_runuser && parent_of(group) == Some(self.pid));
        if shell {
            (SessionState::Idle, None)
        } else {
            (SessionState::Running, command_of(group))
        }
    }

    fn info(&self) -> SessionInfo {
        let (state, command) = self.state();
        let term = self.term.lock().unwrap();
        SessionInfo {
            name: self.name.clone(),
            state,
            command,
            last_exit: term.parser.callbacks().last_exit,
            size: term.size,
            created_at: self.created_at,
        }
    }

    fn read(&self, query: &ReadQuery) -> Output {
        self.term.lock().unwrap().read(query)
    }

    async fn wait(&self, until: &WaitUntil, query: &ReadQuery, timeout_ms: u64) -> Result<bool> {
        let pattern = match until {
            WaitUntil::Idle => None,
            WaitUntil::Pattern(pattern) => Some(
                regex::RegexBuilder::new(pattern)
                    .size_limit(1 << 20)
                    .build()
                    .context("invalid pattern")?,
            ),
        };
        let deadline = Instant::now() + Duration::from_millis(timeout_ms).min(MAX_WAIT);
        let mut changed = self.changed.clone();
        loop {
            let done = match &pattern {
                Some(pattern) => self.term.lock().unwrap().matches(pattern, query.after),
                None => self.settled(),
            };
            if done {
                return Ok(true);
            }
            if matches!(self.state().0, SessionState::Exited(_)) {
                return Ok(false);
            }
            let now = Instant::now();
            if now >= deadline {
                return Ok(false);
            }
            let step = (deadline - now).min(WAIT_POLL);
            let _ = tokio::time::timeout(step, changed.changed()).await;
        }
    }

    /// At the prompt, and neither output nor input for a moment.
    fn settled(&self) -> bool {
        let quiet = {
            let term = self.term.lock().unwrap();
            term.last_output.elapsed() >= QUIET && term.last_input.elapsed() >= QUIET
        };
        quiet && self.state().0 == SessionState::Idle
    }

    /// Sends SIGHUP to every process in the terminal's session, as when a terminal closes, and
    /// SIGKILL to what is left after a grace period. runuser ignores SIGHUP, so it goes to all.
    fn hang_up(&self) {
        let sid = self.pid;
        for pid in processes_in_session(sid) {
            send_signal(pid as i32, rustix::process::Signal::HUP);
        }
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(async move {
                tokio::time::sleep(KILL_GRACE).await;
                for pid in processes_in_session(sid) {
                    send_signal(pid as i32, rustix::process::Signal::KILL);
                }
            });
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // Sessions leave the map only through Close, which hangs up; this catches the rest.
        if self.term.lock().unwrap().exited.is_none() {
            self.hang_up();
        }
    }
}

async fn pump(mut output: impl AsyncRead + Unpin, term: &Mutex<Term>, notify: &watch::Sender<u64>) {
    let mut buf = vec![0; READ_BUF_LEN];
    loop {
        match output.read(&mut buf).await {
            // The terminal closes (EIO) when the shell and everything on it are gone.
            Ok(0) | Err(_) => return,
            Ok(n) => {
                let mut term = term.lock().unwrap();
                term.parser.process(&buf[..n]);
                term.last_output = Instant::now();
                drop(term);
                notify.send_modify(|n| *n += 1);
            }
        }
    }
}

/// The emulated terminal of a session and the lines that scrolled off it.
struct Term {
    parser: vt100::Parser<Capture>,
    size: WindowSize,
    last_output: Instant,
    last_input: Instant,
    exited: Option<ExitStatus>,
}

impl Term {
    fn new(size: WindowSize) -> Self {
        let rows = std::num::NonZeroU16::new(size.rows).unwrap_or(std::num::NonZeroU16::MIN);
        let cols = std::num::NonZeroU16::new(size.cols).unwrap_or(std::num::NonZeroU16::MIN);
        // No scrollback in the emulator: rows that leave the screen go to the capture instead.
        let parser = vt100::Parser::new_with_callbacks(rows, cols, 0, Capture::default());
        Self {
            parser,
            size,
            last_output: Instant::now(),
            last_input: Instant::now(),
            exited: None,
        }
    }

    fn resize(&mut self, size: WindowSize) {
        let rows = std::num::NonZeroU16::new(size.rows).unwrap_or(std::num::NonZeroU16::MIN);
        let cols = std::num::NonZeroU16::new(size.cols).unwrap_or(std::num::NonZeroU16::MIN);
        self.parser.set_size(rows, cols);
        self.size = size;
    }

    /// The screen's rows down to the cursor or the last non-blank row, without trailing spaces.
    fn screen_lines(&self) -> Vec<String> {
        let screen = self.parser.screen();
        let (cursor_row, _) = screen.cursor_position();
        let mut rows: Vec<String> = screen
            .rows(0, self.size.cols)
            .map(|row| row.trim_end().to_string())
            .collect();
        let last_text = rows.iter().rposition(|row| !row.is_empty()).unwrap_or(0);
        rows.truncate(last_text.max(cursor_row as usize) + 1);
        rows
    }

    /// Lines with their positions: the captured lines, the half-captured wrapped line, the screen.
    fn lines(&self) -> (u64, Vec<String>) {
        let capture = self.parser.callbacks();
        let mut lines: Vec<String> = capture.lines.iter().cloned().collect();
        if let Some(partial) = capture.partial() {
            lines.push(partial);
        }
        lines.extend(self.screen_lines());
        (capture.first, lines)
    }

    fn read(&self, query: &ReadQuery) -> Output {
        let max_lines = (query.max_lines as usize).clamp(1, MAX_READ_LINES);
        let (first, lines) = self.lines();
        let end = first + lines.len() as u64;
        let next = end.saturating_sub(1);
        let (start, mut truncated) = match query.source {
            ReadSource::Screen => (end - self.screen_lines().len() as u64, false),
            ReadSource::Scrollback => match query.after {
                Some(after) if after >= first => (after.min(next), false),
                Some(_) => (first, true),
                None => (first, false),
            },
        };
        let mut selected: Vec<String> = lines[(start - first) as usize..].to_vec();
        for line in &mut selected {
            if line.len() > MAX_LINE_BYTES {
                let mut end = MAX_LINE_BYTES;
                while !line.is_char_boundary(end) {
                    end -= 1;
                }
                line.truncate(end);
                truncated = true;
            }
        }
        if selected.len() > max_lines {
            selected.drain(..selected.len() - max_lines);
            truncated = true;
        }
        let mut bytes: usize = selected.iter().map(|l| l.len() + 1).sum();
        while bytes > MAX_READ_BYTES && selected.len() > 1 {
            bytes -= selected.remove(0).len() + 1;
            truncated = true;
        }
        Output {
            lines: selected,
            next,
            truncated,
        }
    }

    fn matches(&self, pattern: &regex::Regex, after: Option<u64>) -> bool {
        let (first, lines) = self.lines();
        let skip = after.map_or(0, |after| after.saturating_sub(first) as usize);
        lines.iter().skip(skip).any(|line| pattern.is_match(line))
    }
}

/// Receives the rows that scroll off the screen and the OSC 133 marks.
#[derive(Default)]
struct Capture {
    lines: VecDeque<String>,
    /// The position of `lines[0]`.
    first: u64,
    /// Formatted text of the rows after the last complete line (a line wrapped over rows).
    buf: String,
    state: vt100::capture::BasicFormattedCaptureState,
    last_exit: Option<i32>,
    /// A command line was entered since the last exit mark; the first prompt's mark is not one.
    armed: bool,
}

impl Capture {
    fn push(&mut self, line: String) {
        self.lines.push_back(line);
        if self.lines.len() > SCROLLBACK_LINES {
            self.lines.pop_front();
            self.first += 1;
        }
    }

    fn partial(&self) -> Option<String> {
        let text: String = vt100::capture::basic_formatted_to_plain(&self.buf).collect();
        let text = text.trim_end();
        (!text.is_empty()).then(|| text.to_string())
    }
}

impl vt100::Callbacks for Capture {
    fn on_scroll(&mut self, contents: vt100::capture::RowContents<'_>, alternate_screen: bool) {
        // Full-screen programs (editors, pagers) redraw the alternate screen; it is not history.
        if alternate_screen {
            return;
        }
        let _ = contents.write_formatted_basic(&mut self.buf, &mut self.state);
        // A row's newline is written before the next row, so complete lines end at a '\n'.
        while let Some(end) = self.buf.find('\n') {
            let line: String = vt100::capture::basic_formatted_to_plain(&self.buf[..end]).collect();
            self.buf.drain(..=end);
            self.push(line.trim_end().to_string());
        }
    }

    fn unhandled_osc(&mut self, _: &mut vt100::Screen, params: &[&[u8]]) {
        // OSC 133 ; D ; <exit code>: a command finished (written by /etc/profile.d).
        if let [b"133", kind, rest @ ..] = params
            && kind.first() == Some(&b'D')
        {
            if self.armed {
                self.last_exit = rest
                    .first()
                    .and_then(|code| std::str::from_utf8(code).ok())
                    .and_then(|code| code.parse().ok());
            }
            self.armed = false;
        }
    }
}

struct Job {
    id: String,
    command: String,
    pid: u32,
    started_at: u64,
    started: Instant,
    output: Arc<Mutex<JobOutput>>,
    done: watch::Receiver<bool>,
}

#[derive(Default)]
struct JobOutput {
    stdout: TailBuf,
    stderr: TailBuf,
    exit: Option<ExitStatus>,
    duration: Option<Duration>,
    timed_out: bool,
}

impl Job {
    fn spawn(
        id: String,
        command: String,
        cwd: Option<String>,
        timeout: Option<Duration>,
    ) -> Result<Arc<Self>> {
        let request = ExecRequest {
            version: PROTOCOL_VERSION,
            command: vec![
                "/bin/bash".into(),
                "--login".into(),
                "-c".into(),
                command.clone(),
            ],
            user: None,
            env: vec![],
            cwd,
            tty: None,
        };
        let (program, args) = command_line(&request);
        let mut process = tokio::process::Command::new(&program);
        process
            .args(&args)
            .envs(process_env(&request))
            .current_dir(working_dir(&request));
        Self::start(id, command, process, timeout)
    }

    fn start(
        id: String,
        command: String,
        mut process: tokio::process::Command,
        timeout: Option<Duration>,
    ) -> Result<Arc<Self>> {
        let mut child = process
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            // Its own process group, so that a signal reaches everything it started.
            .process_group(0)
            .spawn()
            .context("failed to spawn the job")?;
        let pid = child.id().context("the job exited at once")?;
        let stdout = child.stdout.take().context("missing stdout")?;
        let stderr = child.stderr.take().context("missing stderr")?;
        let output = Arc::new(Mutex::new(JobOutput::default()));
        let (notify, done) = watch::channel(false);
        let started = Instant::now();
        let job = Arc::new(Self {
            id,
            command,
            pid,
            started_at: unix_now(),
            started,
            output: output.clone(),
            done,
        });
        tokio::spawn(async move {
            let mut out = tokio::spawn(collect(stdout, output.clone(), |o| &mut o.stdout));
            let mut err = tokio::spawn(collect(stderr, output.clone(), |o| &mut o.stderr));
            let status = match timeout {
                Some(timeout) => match tokio::time::timeout(timeout, child.wait()).await {
                    Ok(status) => status,
                    Err(_) => {
                        output.lock().unwrap().timed_out = true;
                        send_signal(-(pid as i32), rustix::process::Signal::TERM);
                        match tokio::time::timeout(KILL_GRACE, child.wait()).await {
                            Ok(status) => status,
                            Err(_) => {
                                send_signal(-(pid as i32), rustix::process::Signal::KILL);
                                child.wait().await
                            }
                        }
                    }
                },
                None => child.wait().await,
            };
            // A process left in the background may keep the pipes open; the job ends with bash.
            let drain = async {
                let _ = (&mut out).await;
                let _ = (&mut err).await;
            };
            let _ = tokio::time::timeout(DRAIN_GRACE, drain).await;
            out.abort();
            err.abort();
            let status = match status {
                Ok(status) => exit_status(status),
                Err(error) => {
                    warn!("failed to wait for a job: {error}");
                    ExitStatus {
                        code: None,
                        signal: None,
                    }
                }
            };
            {
                let mut output = output.lock().unwrap();
                output.exit = Some(status);
                output.duration = Some(started.elapsed());
            }
            let _ = notify.send(true);
        });
        Ok(job)
    }

    fn exit(&self) -> Option<ExitStatus> {
        self.output.lock().unwrap().exit
    }

    async fn wait(&self, wait_ms: u64) {
        let mut done = self.done.clone();
        let wait = Duration::from_millis(wait_ms).min(MAX_WAIT);
        let _ = tokio::time::timeout(wait, done.wait_for(|done| *done)).await;
    }

    fn signal(&self, signal: i32) -> Result<()> {
        if self.exit().is_some() {
            bail!("job {} has ended", self.id);
        }
        let signal = rustix::process::Signal::from_named_raw(signal).context("unknown signal")?;
        send_signal(-(self.pid as i32), signal);
        Ok(())
    }

    fn info(&self) -> JobInfo {
        let output = self.output.lock().unwrap();
        JobInfo {
            id: self.id.clone(),
            command: self.command.clone(),
            exit: output.exit,
            stdout: output.stdout.tail(),
            stderr: output.stderr.tail(),
            started_at: self.started_at,
            duration_ms: output
                .duration
                .unwrap_or_else(|| self.started.elapsed())
                .as_millis() as u64,
            timed_out: output.timed_out,
        }
    }

    /// [`Job::info`] without the output, only its size.
    fn summary(&self) -> JobInfo {
        let mut info = self.info();
        info.stdout.text.clear();
        info.stderr.text.clear();
        info
    }
}

async fn collect(
    mut reader: impl AsyncRead + Unpin,
    output: Arc<Mutex<JobOutput>>,
    stream: fn(&mut JobOutput) -> &mut TailBuf,
) {
    let mut buf = vec![0; READ_BUF_LEN];
    loop {
        match reader.read(&mut buf).await {
            Ok(0) | Err(_) => return,
            Ok(n) => stream(&mut output.lock().unwrap()).push(&buf[..n]),
        }
    }
}

/// The last [`JOB_TAIL_BYTES`] of a stream.
#[derive(Default)]
struct TailBuf {
    data: VecDeque<u8>,
    total: u64,
}

impl TailBuf {
    fn push(&mut self, bytes: &[u8]) {
        self.total += bytes.len() as u64;
        self.data.extend(bytes);
        let excess = self.data.len().saturating_sub(JOB_TAIL_BYTES);
        self.data.drain(..excess);
    }

    fn tail(&self) -> Tail {
        let bytes: Vec<u8> = self.data.iter().copied().collect();
        Tail {
            text: String::from_utf8_lossy(&bytes).into_owned(),
            total_bytes: self.total,
            truncated: self.total > bytes.len() as u64,
        }
    }
}

/// The fields of /proc/<pid>/stat after the command name: state, ppid, pgrp, session, ...
fn stat_fields(pid: u32) -> Option<Vec<String>> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let rest = &stat[stat.rfind(')')? + 1..];
    Some(rest.split_whitespace().map(str::to_string).collect())
}

fn parent_of(pid: u32) -> Option<u32> {
    stat_fields(pid)?.get(1)?.parse().ok()
}

fn command_of(pid: u32) -> Option<String> {
    let comm = std::fs::read_to_string(format!("/proc/{pid}/comm")).ok()?;
    Some(comm.trim().to_string())
}

/// The processes whose session is `sid`.
fn processes_in_session(sid: u32) -> Vec<u32> {
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return vec![sid];
    };
    entries
        .filter_map(Result::ok)
        .filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok())
        .filter(|pid| {
            stat_fields(*pid)
                .and_then(|f| f.get(3)?.parse::<u32>().ok())
                .is_some_and(|session| session == sid)
        })
        .collect()
}

/// A negative `pid` is a process group.
fn send_signal(pid: i32, signal: rustix::process::Signal) {
    let result = if pid < 0 {
        rustix::process::Pid::from_raw(-pid)
            .map(|group| rustix::process::kill_process_group(group, signal))
    } else {
        rustix::process::Pid::from_raw(pid).map(|pid| rustix::process::kill_process(pid, signal))
    };
    if let Some(Err(error)) = result {
        warn!(pid, "failed to send a signal: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn term(rows: u16, cols: u16) -> Term {
        Term::new(WindowSize { rows, cols })
    }

    fn scrollback(after: Option<u64>, max_lines: u32) -> ReadQuery {
        ReadQuery {
            source: ReadSource::Scrollback,
            after,
            max_lines,
        }
    }

    #[test]
    fn keeps_lines_that_scroll_off_without_escapes() {
        let mut t = term(3, 20);
        t.parser
            .process(b"\x1b[31mone\x1b[0m\r\ntwo\r\nthree\r\nfour\r\n$ ");
        let out = t.read(&scrollback(None, 100));
        assert_eq!(out.lines, ["one", "two", "three", "four", "$"]);
        assert_eq!(out.next, 4);
        assert!(!out.truncated);
        let screen = t.read(&ReadQuery {
            source: ReadSource::Screen,
            after: None,
            max_lines: 100,
        });
        assert_eq!(screen.lines, ["three", "four", "$"]);
    }

    #[test]
    fn reads_from_a_position() {
        let mut t = term(3, 20);
        t.parser.process(b"a\r\nb\r\nc\r\n$ ");
        let first = t.read(&scrollback(None, 100));
        t.parser.process(b"ls\r\nx\r\ny\r\n$ ");
        // The line at `next` (the prompt where the command was typed) is returned again.
        let out = t.read(&scrollback(Some(first.next), 100));
        assert_eq!(out.lines, ["$ ls", "x", "y", "$"]);
        // Only the last lines when there are more than asked for.
        let out = t.read(&scrollback(Some(first.next), 2));
        assert_eq!(out.lines, ["y", "$"]);
        assert!(out.truncated);
    }

    #[test]
    fn joins_wrapped_rows_into_one_line() {
        let mut t = term(2, 5);
        t.parser.process(b"abcdefgh\r\nnext\r\n$ ");
        let out = t.read(&scrollback(None, 100));
        assert_eq!(out.lines, ["abcdefgh", "next", "$"]);
    }

    #[test]
    fn drops_old_lines_and_reports_it() {
        let mut t = term(2, 20);
        for i in 0..SCROLLBACK_LINES + 10 {
            t.parser.process(format!("{i}\r\n").as_bytes());
        }
        let out = t.read(&scrollback(Some(0), 3));
        assert!(out.truncated);
        let out = t.read(&scrollback(None, 1));
        assert_eq!(out.lines.len(), 1);
        assert_eq!(t.parser.callbacks().lines.len(), SCROLLBACK_LINES);
    }

    #[test]
    fn ignores_the_alternate_screen() {
        let mut t = term(2, 20);
        t.parser
            .process(b"keep\r\n\x1b[?1049hvim1\r\nvim2\r\nvim3\r\n\x1b[?1049l");
        let out = t.read(&scrollback(None, 100));
        assert!(out.lines.iter().all(|l| !l.starts_with("vim")), "{out:?}");
    }

    #[test]
    fn records_exit_codes_only_after_a_command() {
        let mut t = term(5, 40);
        t.parser.process(b"\x1b]133;D;1\x07$ ");
        assert_eq!(t.parser.callbacks().last_exit, None);
        t.parser.callbacks_mut().armed = true;
        t.parser.process(b"false\r\n\x1b]133;D;2\x07$ ");
        assert_eq!(t.parser.callbacks().last_exit, Some(2));
    }

    #[test]
    fn matches_patterns_after_a_position() {
        let mut t = term(3, 20);
        t.parser.process(b"done\r\n$ ");
        let pattern = regex::Regex::new("^done$").unwrap();
        assert!(t.matches(&pattern, None));
        let next = t.read(&scrollback(None, 10)).next;
        assert!(!t.matches(&pattern, Some(next)));
    }

    #[test]
    fn tail_keeps_the_end() {
        let mut tail = TailBuf::default();
        tail.push(&vec![b'a'; JOB_TAIL_BYTES]);
        tail.push(b"end");
        let t = tail.tail();
        assert!(t.truncated);
        assert!(t.text.ends_with("end"));
        assert_eq!(t.total_bytes, JOB_TAIL_BYTES as u64 + 3);
    }

    #[test]
    fn checks_names() {
        assert!(check_name("build-1").is_ok());
        assert!(check_name("").is_err());
        assert!(check_name("a/b").is_err());
        assert!(check_name(&"x".repeat(33)).is_err());
    }

    fn sh(script: &str) -> tokio::process::Command {
        let mut process = tokio::process::Command::new("/bin/sh");
        process.args(["-c", script]);
        process
    }

    #[tokio::test]
    async fn runs_jobs_and_keeps_their_output() {
        let job = Job::start(
            "j1".into(),
            "x".into(),
            sh("echo out; echo err >&2; exit 3"),
            None,
        )
        .unwrap();
        job.wait(10_000).await;
        let info = job.info();
        assert_eq!(info.exit.map(|e| e.shell_code()), Some(3));
        assert_eq!(info.stdout.text, "out\n");
        assert_eq!(info.stderr.text, "err\n");
        assert!(!info.timed_out);
        let summary = job.summary();
        assert!(summary.stdout.text.is_empty());
        assert_eq!(summary.stdout.total_bytes, 4);
    }

    #[tokio::test]
    async fn a_background_process_does_not_keep_the_job_running() {
        let job = Job::start("j1".into(), "x".into(), sh("sleep 30 & echo hi"), None).unwrap();
        job.wait(5_000).await;
        let info = job.info();
        // Stop the sleep left behind (it shares the job's process group).
        send_signal(-(job.pid as i32), rustix::process::Signal::KILL);
        assert_eq!(info.exit.map(|e| e.shell_code()), Some(0), "{info:?}");
        assert_eq!(info.stdout.text, "hi\n");
        assert!(info.duration_ms < 5_000);
    }

    #[tokio::test]
    async fn stops_jobs_past_their_timeout() {
        let timeout = Some(Duration::from_millis(200));
        let job = Job::start("j1".into(), "x".into(), sh("sleep 30"), timeout).unwrap();
        job.wait(10_000).await;
        let info = job.info();
        assert!(info.timed_out);
        assert_eq!(info.exit.and_then(|e| e.signal), Some(15));
    }

    #[tokio::test]
    async fn signals_reach_the_whole_job() {
        let job = Job::start(
            "j1".into(),
            "x".into(),
            sh("sleep 30 & sleep 30; wait"),
            None,
        )
        .unwrap();
        job.wait(100).await;
        assert!(job.exit().is_none());
        job.signal(rustix::process::Signal::TERM.as_raw()).unwrap();
        job.wait(5_000).await;
        assert!(job.exit().is_some());
        assert!(job.signal(15).is_err());
    }

    #[test]
    fn cuts_long_lines() {
        let mut t = term(3, 20);
        let mut long = vec![b'x'; MAX_LINE_BYTES * 2];
        long.extend(b"\r\n$ ");
        t.parser.process(&long);
        let out = t.read(&scrollback(None, 100));
        assert!(out.truncated);
        assert!(out.lines.iter().all(|l| l.len() <= MAX_LINE_BYTES));
    }

    /// The shape of a session in the VM: runuser (here sh) on the PTY, the shell its child.
    #[tokio::test]
    async fn sessions_under_another_process_and_hanging_up() {
        let command = pty_process::Command::new("/bin/sh")
            .args(["-c", "bash --norc --noprofile -i; :"])
            .env("PS1", "$ ")
            .env("TERM", TERM);
        let size = WindowSize { rows: 10, cols: 80 };
        let session = Session::start("t".into(), command, true, size).unwrap();
        let query = ReadQuery {
            source: ReadSource::Screen,
            after: None,
            max_lines: 10,
        };
        assert!(session.wait(&WaitUntil::Idle, &query, 5_000).await.unwrap());
        assert_eq!(session.info().state, SessionState::Idle);

        session.write(b"sleep 100\r").await.unwrap();
        tokio::time::sleep(Duration::from_millis(500)).await;
        let info = session.info();
        assert_eq!(info.state, SessionState::Running, "{info:?}");
        assert_eq!(info.command.as_deref(), Some("sleep"));
        assert_eq!(processes_in_session(session.pid).len(), 3);

        // Closing ends the shell and the command, not only the process on the PTY.
        session.hang_up();
        let pattern = WaitUntil::Pattern("never".into());
        session.wait(&pattern, &query, 10_000).await.unwrap();
        assert!(matches!(session.info().state, SessionState::Exited(_)));
        assert!(processes_in_session(session.pid).is_empty());
    }

    /// A real PTY: the state follows the foreground process group, and waits see the output.
    #[tokio::test]
    async fn sessions_report_running_commands() {
        let command = pty_process::Command::new("/bin/bash")
            .args(["--norc", "--noprofile", "-i"])
            .env("PS1", "$ ")
            .env("TERM", TERM);
        let size = WindowSize { rows: 10, cols: 80 };
        let session = Session::start("t".into(), command, false, size).unwrap();
        let idle = ReadQuery {
            source: ReadSource::Screen,
            after: None,
            max_lines: 10,
        };
        assert!(session.wait(&WaitUntil::Idle, &idle, 5_000).await.unwrap());

        session.write(b"sleep 2; echo fin\r").await.unwrap();
        let running = session
            .wait(&WaitUntil::Pattern("never".into()), &idle, 700)
            .await
            .unwrap();
        assert!(!running);
        let info = session.info();
        assert_eq!(info.state, SessionState::Running, "{info:?}");
        assert_eq!(info.command.as_deref(), Some("sleep"));

        let pattern = WaitUntil::Pattern("^fin$".into());
        assert!(session.wait(&pattern, &idle, 5_000).await.unwrap());
        assert!(session.wait(&WaitUntil::Idle, &idle, 5_000).await.unwrap());
        assert_eq!(session.info().state, SessionState::Idle);

        session.write(b"exit 4\r").await.unwrap();
        session.wait(&WaitUntil::Idle, &idle, 5_000).await.unwrap();
        assert!(matches!(session.info().state, SessionState::Exited(s) if s.shell_code() == 4));
        assert!(session.write(b"x").await.is_err());
    }
}
