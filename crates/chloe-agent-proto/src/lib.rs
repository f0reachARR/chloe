//! ホストと guest-agent のあいだのプロトコル。
//!
//! 一つの接続で一つのプロセスを扱う。ホストは接続してすぐに [`ClientMessage::Exec`] を送り、
//! 以後は標準入力と端末の大きさを送る。guest-agent はプロセスの出力を送り、
//! プロセスが終わったら [`AgentMessage::Exited`] を送って接続を閉じる。
//!
//! ポート転送では、ホストは最初に [`ClientMessage::Connect`] を送る。guest-agent が VM の中で
//! TCP で接続して [`AgentMessage::Connected`] を返したら、以後はメッセージではなく生のバイト列を
//! やり取りする ([`Connection::into_raw`])。
//!
//! メッセージは 4 バイトの長さ (ビッグエンディアン) のあとに postcard で符号化した本体を置く。

pub mod firecracker;

use bytes::Bytes;
use futures::stream::{SplitSink, SplitStream};
use futures::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio_util::codec::{Framed, LengthDelimitedCodec};

/// guest-agent が待ち受ける vsock のポート。
pub const AGENT_PORT: u32 = 7000;

/// プロトコルの版。互換性のない変更をしたら上げる。
pub const PROTOCOL_VERSION: u32 = 1;

/// 1 メッセージの上限。標準入出力はこれより小さく分けて送る。
pub const MAX_FRAME_LEN: usize = 1 << 20;

/// ホストから guest-agent へのメッセージ。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClientMessage {
    /// 接続して最初に送る。
    Exec(ExecRequest),
    Stdin(Vec<u8>),
    /// 標準入力を閉じる。端末つきのときは何もしない。
    CloseStdin,
    Resize(WindowSize),
    /// プロセスにシグナルを送る。
    Signal(i32),
    /// エージェントが作業中かを尋ねる。[`ClientMessage::Exec`] の代わりに接続して最初に送り、
    /// [`AgentMessage::Activity`] を受け取ったら接続を閉じる。
    Activity,
    /// VM の中から TCP で接続する。[`ClientMessage::Exec`] の代わりに接続して最初に送る。
    Connect(ConnectRequest),
    /// ランナーが渡す環境変数 (プレースホルダーなど) を入れ替える。このあとに起動するプロセスと
    /// ログインシェルに入る。[`ClientMessage::Exec`] の代わりに接続して最初に送り、
    /// [`AgentMessage::EnvUpdated`] を受け取ったら接続を閉じる。
    SetEnv(Vec<(String, String)>),
    /// ランナーが置くファイル (プレースホルダーを入れた設定ファイルなど) を入れ替える。前に置いて
    /// 今回にないファイルは消す。[`ClientMessage::Exec`] の代わりに接続して最初に送り、
    /// [`AgentMessage::FilesUpdated`] を受け取ったら接続を閉じる。
    SetFiles(Vec<GuestFile>),
    /// Operates the persistent shell sessions and jobs that guest-agent keeps across
    /// connections. Sent instead of [`ClientMessage::Exec`] as the first message; the agent
    /// answers with one [`AgentMessage::Shell`] (or [`AgentMessage::Error`]) and closes.
    /// Closing the connection early cancels a wait but never stops a session or a job.
    Shell(ShellRequest),
}

/// A request about the persistent shell sessions and jobs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ShellRequest {
    /// Starts a login shell on a new PTY. Answers [`ShellResponse::Session`].
    Open {
        /// The session's name; guest-agent picks one if `None`.
        name: Option<String>,
        cwd: Option<String>,
        size: WindowSize,
    },
    /// Answers [`ShellResponse::List`].
    List,
    /// Writes raw bytes (text or key sequences) to a session. Answers [`ShellResponse::Done`].
    Write { session: String, data: Vec<u8> },
    /// Answers [`ShellResponse::Done`].
    Resize { session: String, size: WindowSize },
    /// Answers [`ShellResponse::Output`].
    Read { session: String, query: ReadQuery },
    /// Waits until the condition holds or `timeout_ms` passes, then reads like
    /// [`ShellRequest::Read`]. Answers [`ShellResponse::Output`].
    Wait {
        session: String,
        until: WaitUntil,
        timeout_ms: u64,
        query: ReadQuery,
    },
    /// Hangs up the session's terminal and forgets it. Answers [`ShellResponse::Done`].
    Close { session: String },
    /// Runs a command line with `bash --login -c` and no terminal, as a job.
    /// Waits up to `wait_ms` for it to end. Answers [`ShellResponse::Job`].
    Exec {
        command: String,
        cwd: Option<String>,
        wait_ms: u64,
        /// Stops the job (SIGTERM, then SIGKILL) if it runs longer than this.
        timeout_ms: Option<u64>,
    },
    /// Waits up to `wait_ms` for a job to end. Answers [`ShellResponse::Job`].
    Job { job: String, wait_ms: u64 },
    /// Sends a signal to a job's process group. Answers [`ShellResponse::Done`].
    Signal { job: String, signal: i32 },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadQuery {
    pub source: ReadSource,
    /// For [`ReadSource::Scrollback`]: return only lines from this position, as returned in
    /// [`Output::next`]. `None` returns the last `max_lines`.
    pub after: Option<u64>,
    pub max_lines: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReadSource {
    /// What the terminal shows now.
    Screen,
    /// Lines that scrolled off the screen, followed by the screen.
    Scrollback,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum WaitUntil {
    /// The shell is waiting at its prompt and the output has been quiet for a moment.
    Idle,
    /// A regular expression matches a line after [`ReadQuery::after`] (or anywhere if `None`).
    Pattern(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ShellResponse {
    Session(SessionInfo),
    List {
        sessions: Vec<SessionInfo>,
        jobs: Vec<JobInfo>,
    },
    Output {
        session: SessionInfo,
        output: Output,
        /// For [`ShellRequest::Wait`]: whether the condition held before the timeout.
        matched: bool,
    },
    Job(JobInfo),
    Done,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionInfo {
    pub name: String,
    pub state: SessionState,
    /// The foreground command while [`SessionState::Running`].
    pub command: Option<String>,
    /// The exit code of the last command, from the shell's OSC 133 marks.
    pub last_exit: Option<i32>,
    pub size: WindowSize,
    /// Unix time in seconds.
    pub created_at: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SessionState {
    /// The shell is waiting at its prompt.
    Idle,
    /// A command runs in the foreground.
    Running,
    /// The shell has exited.
    Exited(ExitStatus),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Output {
    /// Plain text lines without escape sequences.
    pub lines: Vec<String>,
    /// For [`ReadSource::Scrollback`]: pass this as [`ReadQuery::after`] to read what follows.
    /// The line at `next` (where the cursor is) may still change, so it is returned again.
    pub next: u64,
    /// Lines were left out: older ones than `max_lines`, or ones the scrollback no longer keeps.
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobInfo {
    pub id: String,
    pub command: String,
    /// `None` while the job runs.
    pub exit: Option<ExitStatus>,
    /// Empty `text` in [`ShellResponse::List`], which only counts the bytes.
    pub stdout: Tail,
    pub stderr: Tail,
    /// Unix time in seconds.
    pub started_at: u64,
    pub duration_ms: u64,
    /// The job was stopped because it ran past its timeout.
    pub timed_out: bool,
}

/// The end of an output stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tail {
    pub text: String,
    /// Bytes the stream produced in all.
    pub total_bytes: u64,
    /// `text` is only the end of the stream.
    pub truncated: bool,
}

/// guest-agent からホストへのメッセージ。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AgentMessage {
    Started {
        pid: u32,
    },
    /// 端末つきのときは、端末の出力もここに入る。
    Stdout(Vec<u8>),
    Stderr(Vec<u8>),
    Exited(ExitStatus),
    /// 要求を処理できなかった。このあと接続を閉じる。
    Error(String),
    /// 作業中のエージェントの印 (古いものを除く)。空なら作業中のものはない。
    Activity {
        busy: Vec<String>,
    },
    /// [`ClientMessage::Connect`] の接続ができた。このあとは生のバイト列になる。
    Connected,
    /// [`ClientMessage::SetEnv`] の環境変数を入れ替えた。
    EnvUpdated,
    /// [`ClientMessage::SetFiles`] のファイルを入れ替えた。
    FilesUpdated,
    /// The answer to [`ClientMessage::Shell`].
    Shell(ShellResponse),
}

/// ランナーが VM に置くファイル。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuestFile {
    /// 絶対パス。
    pub path: String,
    pub content: String,
    /// パーミッション (`0o644` など)。
    pub mode: u32,
    /// 持ち主の利用者 (`root` か `user`)。
    pub owner: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectRequest {
    pub version: u32,
    /// VM の中から見た接続先。
    pub host: String,
    pub port: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExecRequest {
    pub version: u32,
    /// 実行するコマンド。空なら利用者のログインシェルを起動する。
    pub command: Vec<String>,
    /// 実行する利用者。`None` なら既定の利用者。
    pub user: Option<String>,
    pub env: Vec<(String, String)>,
    pub cwd: Option<String>,
    /// 端末を割り当てるときに指定する。
    pub tty: Option<TtyRequest>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TtyRequest {
    pub term: String,
    pub size: WindowSize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowSize {
    pub rows: u16,
    pub cols: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExitStatus {
    pub code: Option<i32>,
    pub signal: Option<i32>,
}

impl ExitStatus {
    /// シェルと同じ規則で終了コードに直す (シグナルで終わったら 128 + シグナル番号)。
    pub fn shell_code(&self) -> i32 {
        match (self.code, self.signal) {
            (Some(code), _) => code,
            (None, Some(signal)) => 128 + signal,
            (None, None) => 1,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("invalid message: {0}")]
    Decode(#[from] postcard::Error),
}

/// 長さつきのメッセージを送受信する接続。
pub struct Connection<S> {
    framed: Framed<S, LengthDelimitedCodec>,
}

impl<S: AsyncRead + AsyncWrite + Unpin> Connection<S> {
    pub fn new(stream: S) -> Self {
        let codec = LengthDelimitedCodec::builder()
            .max_frame_length(MAX_FRAME_LEN)
            .new_codec();
        Self {
            framed: Framed::new(stream, codec),
        }
    }

    pub async fn send<T: Serialize>(&mut self, message: &T) -> Result<(), Error> {
        let bytes = postcard::to_stdvec(message)?;
        self.framed.send(Bytes::from(bytes)).await?;
        Ok(())
    }

    /// 次のメッセージを受け取る。相手が接続を閉じたら `None` を返す。
    pub async fn recv<T: DeserializeOwned>(&mut self) -> Result<Option<T>, Error> {
        decode(self.framed.next().await)
    }

    /// メッセージのやり取りをやめて、下の接続と、読んだがまだメッセージにしていないバイト列を返す。
    /// 返したバイト列は、接続から読むより先に扱う。
    pub fn into_raw(self) -> (S, bytes::BytesMut) {
        let parts = self.framed.into_parts();
        (parts.io, parts.read_buf)
    }

    /// 送信側と受信側に分ける。送信と受信を同時に待つときに使う。
    pub fn split(self) -> (Sender<S>, Receiver<S>) {
        let (sink, stream) = self.framed.split();
        (Sender { sink }, Receiver { stream })
    }
}

type Frames<S> = Framed<S, LengthDelimitedCodec>;

/// [`Connection::split`] で分けた送信側。
pub struct Sender<S> {
    sink: SplitSink<Frames<S>, Bytes>,
}

impl<S: AsyncRead + AsyncWrite + Unpin> Sender<S> {
    pub async fn send<T: Serialize>(&mut self, message: &T) -> Result<(), Error> {
        let bytes = postcard::to_stdvec(message)?;
        self.sink.send(Bytes::from(bytes)).await?;
        Ok(())
    }
}

/// [`Connection::split`] で分けた受信側。
pub struct Receiver<S> {
    stream: SplitStream<Frames<S>>,
}

impl<S: AsyncRead + AsyncWrite + Unpin> Receiver<S> {
    /// 次のメッセージを受け取る。相手が接続を閉じたら `None` を返す。
    /// 取り消しても途中のメッセージは失われない ([`tokio::select!`] で使える)。
    pub async fn recv<T: DeserializeOwned>(&mut self) -> Result<Option<T>, Error> {
        decode(self.stream.next().await)
    }
}

fn decode<T: DeserializeOwned>(
    frame: Option<std::io::Result<bytes::BytesMut>>,
) -> Result<Option<T>, Error> {
    match frame {
        Some(frame) => Ok(Some(postcard::from_bytes(&frame?)?)),
        None => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn roundtrip() {
        let (a, b) = tokio::io::duplex(64 * 1024);
        let mut client = Connection::new(a);
        let mut agent = Connection::new(b);

        let exec = ClientMessage::Exec(ExecRequest {
            version: PROTOCOL_VERSION,
            command: vec!["echo".into(), "hi".into()],
            user: None,
            env: vec![("A".into(), "1".into())],
            cwd: Some("/workspace".into()),
            tty: Some(TtyRequest {
                term: "xterm".into(),
                size: WindowSize { rows: 24, cols: 80 },
            }),
        });
        client.send(&exec).await.unwrap();
        assert_eq!(agent.recv::<ClientMessage>().await.unwrap(), Some(exec));

        let out = AgentMessage::Stdout(vec![0, 1, 2, 255]);
        agent.send(&out).await.unwrap();
        assert_eq!(client.recv::<AgentMessage>().await.unwrap(), Some(out));

        drop(agent);
        assert_eq!(client.recv::<AgentMessage>().await.unwrap(), None);
    }

    #[tokio::test]
    async fn into_raw_keeps_buffered_bytes() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let (a, mut b) = tokio::io::duplex(64 * 1024);
        let mut client = Connection::new(a);
        // 応答のすぐあとに生のバイト列が続き、一度に読まれる。
        let mut agent = Connection::new(&mut b);
        agent.send(&AgentMessage::Connected).await.unwrap();
        drop(agent);
        b.write_all(b"raw").await.unwrap();
        drop(b);
        assert_eq!(
            client.recv::<AgentMessage>().await.unwrap(),
            Some(AgentMessage::Connected)
        );
        let (mut io, buffered) = client.into_raw();
        let mut rest = buffered.to_vec();
        io.read_to_end(&mut rest).await.unwrap();
        assert_eq!(rest, b"raw");
    }

    /// Hosts and guest images are updated separately, so new messages go at the end of the
    /// enums and the existing ones keep their encoding.
    #[test]
    fn existing_messages_keep_their_encoding() {
        assert_eq!(postcard::to_stdvec(&ClientMessage::Activity).unwrap(), [5]);
        assert_eq!(
            postcard::to_stdvec(&AgentMessage::FilesUpdated).unwrap(),
            [8]
        );
    }

    #[tokio::test]
    async fn shell_roundtrip() {
        let (a, b) = tokio::io::duplex(64 * 1024);
        let mut client = Connection::new(a);
        let mut agent = Connection::new(b);
        let request = ClientMessage::Shell(ShellRequest::Wait {
            session: "1".into(),
            until: WaitUntil::Pattern("done$".into()),
            timeout_ms: 1000,
            query: ReadQuery {
                source: ReadSource::Scrollback,
                after: Some(3),
                max_lines: 50,
            },
        });
        client.send(&request).await.unwrap();
        assert_eq!(agent.recv::<ClientMessage>().await.unwrap(), Some(request));
        let answer = AgentMessage::Shell(ShellResponse::Output {
            session: SessionInfo {
                name: "1".into(),
                state: SessionState::Exited(ExitStatus {
                    code: Some(0),
                    signal: None,
                }),
                command: None,
                last_exit: Some(0),
                size: WindowSize {
                    rows: 40,
                    cols: 120,
                },
                created_at: 1,
            },
            output: Output {
                lines: vec!["done".into()],
                next: 4,
                truncated: false,
            },
            matched: true,
        });
        agent.send(&answer).await.unwrap();
        assert_eq!(client.recv::<AgentMessage>().await.unwrap(), Some(answer));
    }

    #[test]
    fn shell_code() {
        let by_signal = ExitStatus {
            code: None,
            signal: Some(9),
        };
        assert_eq!(by_signal.shell_code(), 137);
    }
}
