//! HTTP(S) の管理 API。SSH の `chloe` コマンドと同じ操作 ([`crate::ops`]) を JSON で行う。
//!
//! `chloe token create` で作ったトークンを `Authorization: Bearer <token>` で渡す。
//! トークンの権限は、作った利用者の権限と同じ。利用者がログインできなくなったら
//! (Organization から抜けたなど)、トークンも使えない。
//!
//! Web の画面 ([`crate::web`]) からは、トークンの代わりにセッションの cookie で呼ぶ。cookie で
//! 来た GET 以外の要求と WebSocket の切り替えは、`Origin` が公開 URL と一致しなければ断る
//! (CSRF と Cross-Site WebSocket Hijacking の対策)。cookie ではトークンを作らせない。
//! シークレットは登録できるが、登録には必ずすべての値が要り、登録してある値を残して定義だけを
//! 変えることはできない (画面に XSS があっても、本物の値をほかの宛先へ向け直させない)。
//!
//! ```text
//! GET    /api/v1/me
//! GET    /api/v1/events                     依頼の出来事 (SSE)
//! GET    /api/v1/workspaces[?status=true]   status=true なら VM に作業中かを尋ねる (busy)
//! POST   /api/v1/workspaces                 {"name": "acme/web", "root": "persistent", "workspace_disk_gib": 50, "vcpus": 8, "idle_timeout": "2h"}
//! GET    /api/v1/workspaces/{name}[?status=true]   name は SSH と同じ書き方 (acme/dev/tools など)
//! PATCH  /api/v1/workspaces/{name}          {"root": "ephemeral"}、{"docker_disk_gib": 80}、{"memory_mib": 16384}、
//!                                       {"idle_timeout": "never"} か {"running": false}
//! DELETE /api/v1/workspaces/{name}[?disks=true]   disks=true ならディスクも消す
//! GET    /api/v1/owners                     入れる持ち主 (個人、Organization、team)
//! GET    /api/v1/secrets[?owner=acme]       シークレットの名前と定義の一覧
//! GET    /api/v1/secret-templates           シークレットの雛形 (定義だけ)
//! GET    /api/v1/secrets/{name}[?owner=..]  シークレットの定義 (値は返さない)
//! PUT    /api/v1/secrets/{name}[?owner=..]  {"value": "..."} か、定義と値
//! DELETE /api/v1/secrets/{name}[?owner=..]
//! GET    /api/v1/workspace-policies/{name}  ワークスペースの規則 (PUT、DELETE も同じ形。ETag と If-Match)
//! GET    /api/v1/workspace-rules/{name}     ワークスペースで効く規則と出どころ、変えられるか、版
//! GET    /api/v1/policy-scopes              見られる設定の層 (ゲートウェイ、個人、Organization、team)
//! GET    /api/v1/policy-rules?scope=org:acme   層で効く規則と出どころ、層の設定、変えられるか、版
//! GET    /api/v1/workspace-requests/{name}[?lines=200]   HTTP の要求のログの末尾 (古い順)
//! GET    /api/v1/workspace-terminal/{name}?cols=80&rows=24   シェルの端末 (WebSocket、[`crate::terminal`])
//! GET    /api/v1/workspace-ports/{name}     VM の中で公開したポート ([`crate::proxy`])
//! DELETE /api/v1/workspace-ports/{name}?port=5173   ポートの公開を取り消す
//! GET    /api/v1/policy                     個人の設定 (PUT、DELETE も /api/v1/policies と同じ)
//! GET    /api/v1/policies/{owner}           Organization か team の設定
//! PUT    /api/v1/policies/{owner}           設定 (JSON)
//! DELETE /api/v1/policies/{owner}
//! GET    /api/v1/tokens
//! POST   /api/v1/tokens                     {"name": "ci", "expires": "30d"}
//! DELETE /api/v1/tokens/{id}
//! GET    /api/v1/asks[?all=true]            VM の中のエージェントからの依頼 (all=true なら答えたものも)
//! GET    /api/v1/asks/{id}
//! POST   /api/v1/asks/{id}/answer           {"allow": true}、{"deny": true, "message": "..."} か {"answer": "..."}
//! ```

use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Path, Query, Request, State};
use axum::http::{Method, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Extension, Json, Router};
use chloe_controller::asks::AskEvent;
use chloe_controller::catalog::SecretInput;
use chloe_controller::ports::PublishedPort;
use chloe_controller::runner::{PolicyLayer, RuleOrigin, WorkspacePolicy};
use chloe_controller::store::ApiToken;
use chloe_controller::workspace::{DiskSizes, MachineSize, RootMode};
use chloe_secrets::Owner;
use futures::Stream;
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;
use tracing::info;
use utoipa::{IntoParams, ToSchema};

use crate::access::personal;
use crate::ops::{
    self, AskInfo, SecretView, WorkspaceInfo, owner_arg, owner_or_personal, parse_owner,
};
use crate::session::Shared;
use crate::{terminal, web};

/// トークンかセッションで確かめた呼び出し元。
#[derive(Clone)]
pub(crate) struct Caller {
    pub(crate) login: String,
    pub(crate) via: Via,
    /// 渡されたトークンかセッションの値。長く続く接続 (端末) で確かめ直すために持つ。
    secret: Arc<str>,
}

#[derive(Clone, Copy)]
pub(crate) enum Via {
    /// 管理 API のトークン (ID)。
    Token(i64),
    /// Web の画面のセッション (ID)。
    Session(i64),
}

impl Caller {
    /// Web の画面のセッションで来た呼び出しには、させない操作を断る。
    fn refuse_session(&self, what: &str) -> Result<(), ops::Error> {
        match self.via {
            Via::Token(_) => Ok(()),
            Via::Session(_) => Err(ops::Error::Forbidden(format!(
                "{what} is not allowed from the web UI; use `ssh ... chloe` or an API token"
            ))),
        }
    }

    /// Refuses calls made with an API token: what only a person at the web UI should do.
    fn only_session(&self, what: &str) -> Result<(), ops::Error> {
        match self.via {
            Via::Session(_) => Ok(()),
            Via::Token(_) => Err(ops::Error::Forbidden(format!(
                "{what} is allowed only from the web UI"
            ))),
        }
    }

    /// トークンかセッションがまだ使え、利用者がまだログインできるかを確かめ直す。使えなければ
    /// 理由を返す。
    pub(crate) async fn recheck(&self, shared: &Shared) -> Result<(), String> {
        let store = shared.controller.store();
        let valid = match self.via {
            Via::Token(id) => store
                .authenticate_api_token(&self.secret)
                .await
                .map(|found| found.is_some_and(|t| t.id == id)),
            Via::Session(id) => store
                .authenticate_web_session(&self.secret)
                .await
                .map(|found| found.is_some_and(|s| s.id == id)),
        };
        match valid {
            Ok(true) => {}
            Ok(false) => return Err("the session or token has expired or was revoked".into()),
            Err(e) => return Err(e.to_string()),
        }
        match shared.is_allowed(&self.login).await {
            Ok(true) => Ok(()),
            Ok(false) => Err("the user can no longer log in".into()),
            Err(e) => Err(format!("{e:#}")),
        }
    }
}

pub fn router(shared: Arc<Shared>) -> Router {
    Router::new()
        .route("/api/v1/me", get(me))
        .route("/api/v1/events", get(events))
        .route(
            "/api/v1/workspaces",
            get(list_workspaces).post(create_workspace),
        )
        .route(
            "/api/v1/workspaces/{*name}",
            get(show_workspace)
                .patch(update_workspace)
                .delete(remove_workspace),
        )
        .route("/api/v1/owners", get(list_owners))
        .route("/api/v1/secrets", get(list_secrets))
        .route("/api/v1/secret-templates", get(secret_templates))
        .route(
            "/api/v1/secrets/{name}",
            get(show_secret).put(set_secret).delete(remove_secret),
        )
        .route(
            "/api/v1/workspace-policies/{*name}",
            get(show_workspace_policy)
                .put(set_workspace_policy)
                .delete(remove_workspace_policy),
        )
        .route("/api/v1/workspace-rules/{*name}", get(workspace_rules))
        .route(
            "/api/v1/workspace-requests/{*name}",
            get(workspace_requests),
        )
        .route("/api/v1/workspace-terminal/{*name}", get(terminal::open))
        .route(
            "/api/v1/workspace-ports/{*name}",
            get(workspace_ports).delete(unpublish_port),
        )
        .route(
            "/api/v1/policy",
            get(show_own_policy)
                .put(set_own_policy)
                .delete(remove_own_policy),
        )
        .route(
            "/api/v1/policies/{*owner}",
            get(show_policy).put(set_policy).delete(remove_policy),
        )
        .route("/api/v1/policy-scopes", get(policy_scopes))
        .route("/api/v1/policy-rules", get(policy_rules))
        .route("/api/v1/tokens", get(list_tokens).post(create_token))
        .route("/api/v1/tokens/{id}", delete(revoke_token))
        .route("/api/v1/mcp-grants", get(list_mcp_grants))
        .route("/api/v1/mcp-consent", get(mcp_consent).post(mcp_decide))
        .route("/api/v1/mcp-grants/{id}", delete(revoke_mcp_grant))
        .route("/api/v1/asks", get(list_asks))
        .route("/api/v1/asks/{id}", get(show_ask))
        .route("/api/v1/asks/{id}/answer", post(answer_ask))
        .layer(middleware::from_fn_with_state(shared.clone(), authenticate))
        .with_state(shared)
}

/// 管理 API とログインの OpenAPI のスペック。`chloe-gateway openapi` で書き出し、画面の型を作る
/// (`web/openapi.json`)。
#[derive(utoipa::OpenApi)]
#[openapi(
    info(title = "chloe", description = "chloe のゲートウェイの管理 API"),
    paths(
        me, events, list_workspaces, create_workspace, show_workspace, update_workspace,
        remove_workspace, workspace_requests, list_owners, list_secrets, secret_templates, show_secret, set_secret, remove_secret,
        show_workspace_policy, set_workspace_policy, remove_workspace_policy, workspace_rules,
        policy_scopes, policy_rules, show_own_policy,
        set_own_policy, remove_own_policy, show_policy, set_policy, remove_policy, list_tokens,
        create_token, revoke_token, list_mcp_grants, revoke_mcp_grant, mcp_consent, mcp_decide, list_asks, show_ask, answer_ask, terminal::open, workspace_ports,
        unpublish_port,
        web::methods, web::github_start, web::link, web::logout,
    ),
    components(schemas(AskEventData, terminal::ClientFrame, terminal::ServerFrame)),
    modifiers(&Security),
    security(("token" = []), ("session" = [])),
)]
pub struct ApiDoc;

/// 書き出すスペック (整形した JSON)。
pub fn openapi_json() -> String {
    use utoipa::OpenApi as _;
    ApiDoc::openapi()
        .to_pretty_json()
        .expect("the spec serializes")
}

/// トークン (`Authorization: Bearer`) とセッションの cookie の二つの認証。
struct Security;

impl utoipa::Modify for Security {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        use utoipa::openapi::security::{
            ApiKey, ApiKeyValue, HttpAuthScheme, HttpBuilder, SecurityScheme,
        };
        let components = openapi.components.get_or_insert_with(Default::default);
        components.add_security_scheme(
            "token",
            SecurityScheme::Http(HttpBuilder::new().scheme(HttpAuthScheme::Bearer).build()),
        );
        components.add_security_scheme(
            "session",
            SecurityScheme::ApiKey(ApiKey::Cookie(ApiKeyValue::new("chloe_session"))),
        );
    }
}

/// 誤りの応答。
#[derive(Serialize, ToSchema)]
pub(crate) struct ErrorBody {
    error: String,
}

/// 呼び出し元。トークンで呼べば `token`、Web の画面のセッションなら `session` に ID が入る。
#[derive(Serialize, ToSchema)]
pub(crate) struct Me {
    login: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    token: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    session: Option<i64>,
}

/// 依頼の出来事 (`/api/v1/events` の `ask` のデータ)。
#[derive(Serialize, ToSchema)]
pub(crate) struct AskEventData {
    #[serde(rename = "type")]
    kind: AskEventKind,
    /// 依頼の ID。
    id: i64,
    workspace: String,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub(crate) enum AskEventKind {
    /// 依頼が出た。
    Created,
    /// 答えたか、取り下げた。
    Resolved,
}

#[derive(Serialize, ToSchema)]
pub(crate) struct SecretNames {
    owner: String,
    names: Vec<String>,
    /// 名前と定義 (値は含まない)。GitHub のユーザートークンは含まない。
    entries: Vec<SecretView>,
}

/// シークレットの雛形 (`deploy/secrets/`)。
#[derive(Serialize, ToSchema)]
pub(crate) struct SecretTemplate {
    name: String,
    spec: chloe_controller::catalog::SecretSpec,
}

/// 設定を送り直した、動いているランナーの数。
#[derive(Serialize, ToSchema)]
pub(crate) struct UpdatedRunners {
    updated_runners: usize,
}

/// 作ったトークン。値はこのときにしか返さない。
#[derive(Serialize, ToSchema)]
pub(crate) struct CreatedToken {
    id: i64,
    token: String,
}

pub(crate) fn error(status: StatusCode, message: impl std::fmt::Display) -> Response {
    (
        status,
        Json(ErrorBody {
            error: message.to_string(),
        }),
    )
        .into_response()
}

impl IntoResponse for ops::Error {
    fn into_response(self) -> Response {
        let status = match &self {
            ops::Error::Invalid(_) => StatusCode::BAD_REQUEST,
            ops::Error::Forbidden(_) => StatusCode::FORBIDDEN,
            ops::Error::NotFound(_) => StatusCode::NOT_FOUND,
            ops::Error::Conflict(_) => StatusCode::CONFLICT,
            ops::Error::Stale(_) => StatusCode::PRECONDITION_FAILED,
            ops::Error::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
        };
        error(status, self)
    }
}

/// トークンかセッションの cookie を確かめ、呼び出しを監査ログに残す (本文は残さない)。
async fn authenticate(
    State(shared): State<Arc<Shared>>,
    mut request: Request,
    next: Next,
) -> Response {
    let token = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(str::trim);
    let session = match token {
        Some(_) => None,
        None => web::session_cookie(request.headers()),
    };
    let (login, via, secret) = if let Some(token) = token {
        match shared
            .controller
            .store()
            .authenticate_api_token(token)
            .await
        {
            Ok(Some(found)) => (found.login, Via::Token(found.id), Arc::from(token)),
            Ok(None) => {
                info!(target: "audit", via = "api", method = %request.method(), path = request.uri().path(), "rejected an API token");
                return error(
                    StatusCode::UNAUTHORIZED,
                    "unknown, expired or revoked token",
                );
            }
            Err(e) => return error(StatusCode::INTERNAL_SERVER_ERROR, e),
        }
    } else if let Some(session) = session
        && let Some(web) = web::WebConfig::of(&shared)
    {
        // cookie はブラウザが勝手に付けるので、ほかのサイトから送らせた要求を断る。WebSocket の
        // 切り替え (端末) は GET で来るが、ほかのサイトのページからも開けるので、同じく確かめる。
        let safe = matches!(*request.method(), Method::GET | Method::HEAD)
            && !request.headers().contains_key(header::UPGRADE);
        if !safe && !web.same_origin(request.headers()) {
            return error(
                StatusCode::FORBIDDEN,
                "the request did not come from the web UI (Origin does not match)",
            );
        }
        match shared
            .controller
            .store()
            .authenticate_web_session(&session)
            .await
        {
            Ok(Some(found)) => (found.login, Via::Session(found.id), Arc::from(session)),
            Ok(None) => return error(StatusCode::UNAUTHORIZED, "the session has expired"),
            Err(e) => return error(StatusCode::INTERNAL_SERVER_ERROR, e),
        }
    } else {
        return error(
            StatusCode::UNAUTHORIZED,
            "pass a token as Authorization: Bearer <token>",
        );
    };
    match shared.is_allowed(&login).await {
        Ok(true) => {}
        Ok(false) => {
            return error(StatusCode::FORBIDDEN, "the user can no longer log in");
        }
        Err(e) => return error(StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")),
    }
    let (method, path) = (request.method().clone(), request.uri().path().to_string());
    let caller = Caller { login, via, secret };
    request.extensions_mut().insert(caller.clone());
    let response = next.run(request).await;
    let status = response.status().as_u16();
    match caller.via {
        Via::Token(token) => info!(
            target: "audit",
            via = "api",
            login = caller.login,
            token,
            %method,
            path,
            status,
            "management command"
        ),
        Via::Session(session) => info!(
            target: "audit",
            via = "web",
            login = caller.login,
            session,
            %method,
            path,
            status,
            "management command"
        ),
    }
    response
}

#[utoipa::path(get, path = "/api/v1/me", tag = "me", responses((status = 200, body = Me), (status = "4XX", description = "誤り", body = ErrorBody), (status = "5XX", description = "ゲートウェイの誤り", body = ErrorBody)))]
async fn me(Extension(caller): Extension<Caller>) -> Response {
    let (token, session) = match caller.via {
        Via::Token(id) => (Some(id), None),
        Via::Session(id) => (None, Some(id)),
    };
    Json(Me {
        login: caller.login,
        token,
        session,
    })
    .into_response()
}

/// 依頼の出来事を流す長さ。これを過ぎたら閉じ、クライアントにつなぎ直させる。つなぎ直すときに
/// トークンやセッションを確かめ直すので、失効したものがいつまでも受け続けることはない。
const EVENTS_LIFETIME: Duration = Duration::from_secs(15 * 60);

/// 依頼が出た、答えた (取り下げた) という出来事を SSE で流す。呼び出し元が入れる
/// ワークスペースの出来事だけを送る。取りこぼしたら `lagged` を送るので、一覧を読み直す。
#[utoipa::path(get, path = "/api/v1/events", tag = "asks", description = "依頼の出来事を SSE (`text/event-stream`) で流す。出来事の名前は `ask` (データは `AskEventData`) と、取りこぼしたときの `lagged`。15 分で閉じるので、つなぎ直す。", responses((status = 200, description = "SSE", content_type = "text/event-stream", body = AskEventData), (status = "4XX", description = "誤り", body = ErrorBody), (status = "5XX", description = "ゲートウェイの誤り", body = ErrorBody)))]
async fn events(
    State(shared): State<Arc<Shared>>,
    Extension(caller): Extension<Caller>,
) -> Response {
    let receiver = shared.controller.asks().subscribe();
    let deadline = tokio::time::Instant::now() + EVENTS_LIFETIME;
    let stream = ask_events(shared, caller.login, receiver, deadline);
    (
        // 手前のリバースプロキシ (nginx) に、溜めずに流させる。
        [("x-accel-buffering", "no")],
        Sse::new(stream).keep_alive(KeepAlive::default()),
    )
        .into_response()
}

fn ask_events(
    shared: Arc<Shared>,
    login: String,
    receiver: broadcast::Receiver<AskEvent>,
    deadline: tokio::time::Instant,
) -> impl Stream<Item = Result<Event, Infallible>> {
    futures::stream::unfold(receiver, move |mut receiver| {
        let (shared, login) = (shared.clone(), login.clone());
        async move {
            loop {
                let event = match tokio::time::timeout_at(deadline, receiver.recv()).await {
                    Ok(Ok(event)) => event,
                    Ok(Err(broadcast::error::RecvError::Lagged(_))) => {
                        return Some((Ok(Event::default().event("lagged").data("{}")), receiver));
                    }
                    Ok(Err(broadcast::error::RecvError::Closed)) | Err(_) => return None,
                };
                if let Some(data) = visible_event(&shared, &login, &event).await {
                    return Some((Ok(Event::default().event("ask").data(data)), receiver));
                }
            }
        }
    })
}

/// 利用者が入れるワークスペースの出来事なら、送る JSON を返す。
async fn visible_event(shared: &Shared, login: &str, event: &AskEvent) -> Option<String> {
    let (kind, workspace_id, id) = match *event {
        AskEvent::Created { workspace_id, id } => (AskEventKind::Created, workspace_id, id),
        AskEvent::Resolved { workspace_id, id } => (AskEventKind::Resolved, workspace_id, id),
    };
    let ws = shared
        .controller
        .store()
        .get(workspace_id)
        .await
        .ok()
        .flatten()?;
    if !shared.can_access(login, &ws.owner).await.unwrap_or(false) {
        return None;
    }
    let data = AskEventData {
        kind,
        id,
        workspace: ws.display_name(),
    };
    serde_json::to_string(&data).ok()
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
struct StatusQuery {
    /// 動いているワークスペースの VM に、作業中かを尋ねる。
    #[serde(default)]
    status: bool,
}

#[utoipa::path(get, path = "/api/v1/workspaces", tag = "workspaces", params(StatusQuery), responses((status = 200, body = Vec<WorkspaceInfo>), (status = "4XX", description = "誤り", body = ErrorBody), (status = "5XX", description = "ゲートウェイの誤り", body = ErrorBody)))]
async fn list_workspaces(
    State(shared): State<Arc<Shared>>,
    Extension(caller): Extension<Caller>,
    Query(query): Query<StatusQuery>,
) -> Result<Response, ops::Error> {
    Ok(Json(ops::list_workspaces(&shared, &caller.login, query.status).await?).into_response())
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
struct CreateWorkspace {
    name: String,
    #[serde(default)]
    root: Option<RootMode>,
    #[serde(default)]
    workspace_disk_gib: Option<u32>,
    #[serde(default)]
    docker_disk_gib: Option<u32>,
    #[serde(default)]
    vcpus: Option<u32>,
    #[serde(default)]
    memory_mib: Option<u32>,
    /// `30m`、`2h`、`never`、`default` (`chloe ws idle` と同じ書き方)。
    #[serde(default)]
    idle_timeout: Option<String>,
}

#[utoipa::path(post, path = "/api/v1/workspaces", tag = "workspaces", request_body = CreateWorkspace, responses((status = 201, body = WorkspaceInfo), (status = "4XX", description = "誤り", body = ErrorBody), (status = "5XX", description = "ゲートウェイの誤り", body = ErrorBody)))]
async fn create_workspace(
    State(shared): State<Arc<Shared>>,
    Extension(caller): Extension<Caller>,
    Json(body): Json<CreateWorkspace>,
) -> Result<Response, ops::Error> {
    let options = ops::NewWorkspace {
        root: body.root,
        disks: DiskSizes {
            workspace_gib: body.workspace_disk_gib,
            docker_gib: body.docker_disk_gib,
        },
        machine: MachineSize {
            vcpus: body.vcpus,
            memory_mib: body.memory_mib,
        },
        idle_stop: match &body.idle_timeout {
            Some(text) => ops::parse_idle_stop(text)?,
            None => Default::default(),
        },
    };
    let ws = ops::create_workspace(&shared, &caller.login, &body.name, options).await?;
    Ok((StatusCode::CREATED, Json(ws)).into_response())
}

#[utoipa::path(get, path = "/api/v1/workspaces/{name}", tag = "workspaces", params(("name" = String, Path, description = "ワークスペース (SSH と同じ書き方。`/` は `%2F` にする)"), StatusQuery), responses((status = 200, body = WorkspaceInfo), (status = "4XX", description = "誤り", body = ErrorBody), (status = "5XX", description = "ゲートウェイの誤り", body = ErrorBody)))]
async fn show_workspace(
    State(shared): State<Arc<Shared>>,
    Extension(caller): Extension<Caller>,
    Path(name): Path<String>,
    Query(query): Query<StatusQuery>,
) -> Result<Response, ops::Error> {
    let info = ops::workspace_status(&shared, &caller.login, &name, query.status).await?;
    Ok(Json(info).into_response())
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
struct UpdateWorkspace {
    #[serde(default)]
    root: Option<RootMode>,
    /// ディスクの大きさ (GiB)。大きくするだけで、次の起動から効く。
    #[serde(default)]
    workspace_disk_gib: Option<u32>,
    #[serde(default)]
    docker_disk_gib: Option<u32>,
    /// VM の大きさ。次の起動から効く。
    #[serde(default)]
    vcpus: Option<u32>,
    #[serde(default)]
    memory_mib: Option<u32>,
    /// 最後の接続が閉じてから止めるまで。`30m`、`2h`、`never`、`default`。
    #[serde(default)]
    idle_timeout: Option<String>,
    /// `false` で止める。起動は SSH でつないだときに行うので、`true` は受け付けない。
    #[serde(default)]
    running: Option<bool>,
}

#[utoipa::path(patch, path = "/api/v1/workspaces/{name}", tag = "workspaces", params(("name" = String, Path, description = "ワークスペース (SSH と同じ書き方。`/` は `%2F` にする)")), request_body = UpdateWorkspace, responses((status = 200, body = WorkspaceInfo), (status = "4XX", description = "誤り", body = ErrorBody), (status = "5XX", description = "ゲートウェイの誤り", body = ErrorBody)))]
async fn update_workspace(
    State(shared): State<Arc<Shared>>,
    Extension(caller): Extension<Caller>,
    Path(name): Path<String>,
    Json(body): Json<UpdateWorkspace>,
) -> Result<Response, ops::Error> {
    if body.running == Some(true) {
        return Err(ops::Error::Invalid(
            "a workspace starts when you connect to it; only \"running\": false is accepted".into(),
        ));
    }
    let disks = DiskSizes {
        workspace_gib: body.workspace_disk_gib,
        docker_gib: body.docker_disk_gib,
    };
    let machine = MachineSize {
        vcpus: body.vcpus,
        memory_mib: body.memory_mib,
    };
    // 書き方の誤りは、何かを変える前に返す。
    let idle_stop = body
        .idle_timeout
        .as_deref()
        .map(ops::parse_idle_stop)
        .transpose()?;
    if disks != DiskSizes::default() {
        ops::set_disks(&shared, &caller.login, &name, disks).await?;
    }
    if machine != MachineSize::default() {
        ops::set_machine(&shared, &caller.login, &name, machine).await?;
    }
    if let Some(idle_stop) = idle_stop {
        ops::set_idle_stop(&shared, &caller.login, &name, idle_stop).await?;
    }
    if let Some(root) = body.root {
        ops::set_root(&shared, &caller.login, &name, root).await?;
    }
    if body.running == Some(false) {
        ops::stop_workspace(&shared, &caller.login, &name).await?;
    }
    Ok(Json(ops::workspace_info(&shared, &caller.login, &name).await?).into_response())
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
struct RemoveQuery {
    /// ランナーのホストにあるディスクも消す。
    #[serde(default)]
    disks: bool,
}

#[utoipa::path(delete, path = "/api/v1/workspaces/{name}", tag = "workspaces", params(("name" = String, Path, description = "ワークスペース (SSH と同じ書き方。`/` は `%2F` にする)"), RemoveQuery), responses((status = 204, description = "消した"), (status = "4XX", description = "誤り", body = ErrorBody), (status = "5XX", description = "ゲートウェイの誤り", body = ErrorBody)))]
async fn remove_workspace(
    State(shared): State<Arc<Shared>>,
    Extension(caller): Extension<Caller>,
    Path(name): Path<String>,
    Query(query): Query<RemoveQuery>,
) -> Result<Response, ops::Error> {
    ops::remove_workspace(&shared, &caller.login, &name, query.disks).await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
struct OwnerQuery {
    #[serde(default)]
    owner: Option<String>,
}

#[utoipa::path(get, path = "/api/v1/secrets", tag = "secrets", params(OwnerQuery), responses((status = 200, body = SecretNames), (status = "4XX", description = "誤り", body = ErrorBody), (status = "5XX", description = "ゲートウェイの誤り", body = ErrorBody)))]
async fn list_secrets(
    State(shared): State<Arc<Shared>>,
    Extension(caller): Extension<Caller>,
    Query(query): Query<OwnerQuery>,
) -> Result<Response, ops::Error> {
    let owner = owner_or_personal(&caller.login, query.owner.as_deref())?;
    let names = ops::list_secrets(&shared, &caller.login, &owner).await?;
    let entries = ops::secret_entries(&shared, &caller.login, &owner).await?;
    Ok(Json(SecretNames {
        owner: owner_arg(&owner),
        names,
        entries,
    })
    .into_response())
}

#[utoipa::path(get, path = "/api/v1/secret-templates", tag = "secrets", description = "管理の TUI と同じシークレットの雛形。登録するときは、定義に値を添える。", responses((status = 200, body = Vec<SecretTemplate>), (status = "4XX", description = "誤り", body = ErrorBody), (status = "5XX", description = "ゲートウェイの誤り", body = ErrorBody)))]
async fn secret_templates() -> Response {
    let templates: Vec<SecretTemplate> = crate::templates::template_specs()
        .into_iter()
        .map(|(name, spec)| SecretTemplate {
            name: name.to_string(),
            spec,
        })
        .collect();
    Json(templates).into_response()
}

#[utoipa::path(get, path = "/api/v1/secrets/{name}", tag = "secrets", params(("name" = String, Path), OwnerQuery), responses((status = 200, body = SecretView), (status = "4XX", description = "誤り", body = ErrorBody), (status = "5XX", description = "ゲートウェイの誤り", body = ErrorBody)))]
async fn show_secret(
    State(shared): State<Arc<Shared>>,
    Extension(caller): Extension<Caller>,
    Path(name): Path<String>,
    Query(query): Query<OwnerQuery>,
) -> Result<Response, ops::Error> {
    let owner = owner_or_personal(&caller.login, query.owner.as_deref())?;
    let view = ops::show_secret(&shared, &caller.login, &owner, &name).await?;
    Ok(Json(view).into_response())
}

#[utoipa::path(put, path = "/api/v1/secrets/{name}", tag = "secrets", description = "定義を書けば、すべての欄の値も要る。定義を書かなければ値だけを替える (欄がいくつもあるものは、値を定義と一緒に送る)。", params(("name" = String, Path), OwnerQuery), request_body(content = SecretInput, description = "`{\"value\": \"...\"}` か、定義と値"), responses((status = 204, description = "登録した"), (status = "4XX", description = "誤り", body = ErrorBody), (status = "5XX", description = "ゲートウェイの誤り", body = ErrorBody)))]
async fn set_secret(
    State(shared): State<Arc<Shared>>,
    Extension(caller): Extension<Caller>,
    Path(name): Path<String>,
    Query(query): Query<OwnerQuery>,
    Json(body): Json<SecretInput>,
) -> Result<Response, ops::Error> {
    let owner = owner_or_personal(&caller.login, query.owner.as_deref())?;
    ops::set_secret(&shared, &caller.login, &owner, &name, body).await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

#[utoipa::path(delete, path = "/api/v1/secrets/{name}", tag = "secrets", params(("name" = String, Path), OwnerQuery), responses((status = 204, description = "消した"), (status = "4XX", description = "誤り", body = ErrorBody), (status = "5XX", description = "ゲートウェイの誤り", body = ErrorBody)))]
async fn remove_secret(
    State(shared): State<Arc<Shared>>,
    Extension(caller): Extension<Caller>,
    Path(name): Path<String>,
    Query(query): Query<OwnerQuery>,
) -> Result<Response, ops::Error> {
    let owner = owner_or_personal(&caller.login, query.owner.as_deref())?;
    ops::remove_secret(&shared, &caller.login, &owner, &name).await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

#[utoipa::path(get, path = "/api/v1/policies/{owner}", tag = "policies", params(("owner" = String, Path, description = "Organization (`acme`) か team (`acme/dev`)。`/` は `%2F` にする")), responses((status = 200, description = "設定。`ETag` は版 (`PUT` の `If-Match` に渡す)", body = PolicyLayer), (status = "4XX", description = "誤り", body = ErrorBody), (status = "5XX", description = "ゲートウェイの誤り", body = ErrorBody)))]
async fn show_policy(
    State(shared): State<Arc<Shared>>,
    Extension(caller): Extension<Caller>,
    Path(owner): Path<String>,
) -> Result<Response, ops::Error> {
    respond_policy(&shared, &caller, parse_owner(&owner)?).await
}

#[utoipa::path(put, path = "/api/v1/policies/{owner}", tag = "policies", params(("owner" = String, Path, description = "Organization (`acme`) か team (`acme/dev`)。`/` は `%2F` にする"), ("If-Match" = Option<String>, Header, description = "読んだときの版。違えば 412")), request_body(content = PolicyLayer, description = "設定"), responses((status = 200, body = UpdatedRunners), (status = 412, description = "読んだあとに書き換えられていた", body = ErrorBody), (status = "4XX", description = "誤り", body = ErrorBody), (status = "5XX", description = "ゲートウェイの誤り", body = ErrorBody)))]
async fn set_policy(
    State(shared): State<Arc<Shared>>,
    Extension(caller): Extension<Caller>,
    Path(owner): Path<String>,
    headers: axum::http::HeaderMap,
    body: axum::body::Bytes,
) -> Result<Response, ops::Error> {
    save_policy(&shared, &caller, parse_owner(&owner)?, &headers, &body).await
}

#[utoipa::path(delete, path = "/api/v1/policies/{owner}", tag = "policies", params(("owner" = String, Path, description = "Organization (`acme`) か team (`acme/dev`)。`/` は `%2F` にする")), responses((status = 200, body = UpdatedRunners), (status = "4XX", description = "誤り", body = ErrorBody), (status = "5XX", description = "ゲートウェイの誤り", body = ErrorBody)))]
async fn remove_policy(
    State(shared): State<Arc<Shared>>,
    Extension(caller): Extension<Caller>,
    Path(owner): Path<String>,
) -> Result<Response, ops::Error> {
    drop_policy(&shared, &caller, parse_owner(&owner)?).await
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
struct RequestsQuery {
    lines: Option<usize>,
}

#[utoipa::path(get, path = "/api/v1/workspace-requests/{name}", tag = "workspaces", params(("name" = String, Path, description = "ワークスペース (SSH と同じ書き方。`/` は `%2F` にする)"), RequestsQuery), responses((status = 200, description = "HTTP の要求の記録 (古い順)", body = Vec<Object>), (status = "4XX", description = "誤り", body = ErrorBody), (status = "5XX", description = "ゲートウェイの誤り", body = ErrorBody)))]
async fn workspace_requests(
    State(shared): State<Arc<Shared>>,
    Extension(caller): Extension<Caller>,
    Path(name): Path<String>,
    Query(query): Query<RequestsQuery>,
) -> Result<Response, ops::Error> {
    let records = ops::tail_requests(&shared, &caller.login, &name, query.lines).await?;
    Ok(Json(records).into_response())
}

#[utoipa::path(get, path = "/api/v1/workspace-ports/{name}", tag = "workspaces", description = "VM の中で `chloe-ask port publish` で公開したポート (ポートの順)。`url` をブラウザで開くと、Web の画面のログインを通って VM の中のサーバーに届く。", params(("name" = String, Path, description = "ワークスペース (SSH と同じ書き方。`/` は `%2F` にする)")), responses((status = 200, body = Vec<PublishedPort>), (status = "4XX", description = "誤り", body = ErrorBody), (status = "5XX", description = "ゲートウェイの誤り", body = ErrorBody)))]
async fn workspace_ports(
    State(shared): State<Arc<Shared>>,
    Extension(caller): Extension<Caller>,
    Path(name): Path<String>,
) -> Result<Response, ops::Error> {
    let (_, ports) = ops::workspace_ports(&shared, &caller.login, &name).await?;
    Ok(Json(ports).into_response())
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
struct PortQuery {
    /// 取り消すポート。
    port: u16,
}

#[utoipa::path(delete, path = "/api/v1/workspace-ports/{name}", tag = "workspaces", params(("name" = String, Path, description = "ワークスペース (SSH と同じ書き方。`/` は `%2F` にする)"), PortQuery), responses((status = 204, description = "取り消した"), (status = "4XX", description = "誤り", body = ErrorBody), (status = "5XX", description = "ゲートウェイの誤り", body = ErrorBody)))]
async fn unpublish_port(
    State(shared): State<Arc<Shared>>,
    Extension(caller): Extension<Caller>,
    Path(name): Path<String>,
    Query(query): Query<PortQuery>,
) -> Result<Response, ops::Error> {
    ops::unpublish_port(&shared, &caller.login, &name, query.port).await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
struct AsksQuery {
    #[serde(default)]
    all: bool,
}

#[utoipa::path(get, path = "/api/v1/asks", tag = "asks", params(AsksQuery), responses((status = 200, body = Vec<AskInfo>), (status = "4XX", description = "誤り", body = ErrorBody), (status = "5XX", description = "ゲートウェイの誤り", body = ErrorBody)))]
async fn list_asks(
    State(shared): State<Arc<Shared>>,
    Extension(caller): Extension<Caller>,
    Query(query): Query<AsksQuery>,
) -> Result<Response, ops::Error> {
    let asks = ops::list_asks(&shared, &caller.login, query.all).await?;
    Ok(Json(asks).into_response())
}

#[utoipa::path(get, path = "/api/v1/asks/{id}", tag = "asks", params(("id" = i64, Path)), responses((status = 200, body = AskInfo), (status = "4XX", description = "誤り", body = ErrorBody), (status = "5XX", description = "ゲートウェイの誤り", body = ErrorBody)))]
async fn show_ask(
    State(shared): State<Arc<Shared>>,
    Extension(caller): Extension<Caller>,
    Path(id): Path<i64>,
) -> Result<Response, ops::Error> {
    Ok(Json(ops::show_ask(&shared, &caller.login, id).await?).into_response())
}

/// 依頼への答え。`allow`、`deny`、`answer` のどれか一つを書く。
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
struct AnswerBody {
    #[serde(default)]
    allow: bool,
    #[serde(default)]
    deny: bool,
    /// 断るときにエージェントへ渡す言葉。
    message: Option<String>,
    answer: Option<String>,
}

#[utoipa::path(post, path = "/api/v1/asks/{id}/answer", tag = "asks", params(("id" = i64, Path)), request_body = AnswerBody, responses((status = 200, body = AskInfo), (status = "4XX", description = "誤り", body = ErrorBody), (status = "5XX", description = "ゲートウェイの誤り", body = ErrorBody)))]
async fn answer_ask(
    State(shared): State<Arc<Shared>>,
    Extension(caller): Extension<Caller>,
    Path(id): Path<i64>,
    Json(body): Json<AnswerBody>,
) -> Result<Response, ops::Error> {
    let reply = match (body.allow, body.deny, body.answer) {
        (true, false, None) if body.message.is_none() => ops::Reply::Allow,
        (false, true, None) => ops::Reply::Deny(body.message),
        (false, false, Some(answer)) if body.message.is_none() => ops::Reply::Answer(answer),
        _ => {
            return Err(ops::Error::Invalid(
                "write one of allow, deny (with an optional message) or answer".into(),
            ));
        }
    };
    Ok(Json(ops::answer_ask(&shared, &caller.login, id, reply).await?).into_response())
}

#[utoipa::path(get, path = "/api/v1/workspace-policies/{name}", tag = "policies", params(("name" = String, Path, description = "ワークスペース (SSH と同じ書き方。`/` は `%2F` にする)")), responses((status = 200, description = "ワークスペースの規則。`ETag` は版 (`PUT` の `If-Match` に渡す)", body = WorkspacePolicy), (status = "4XX", description = "誤り", body = ErrorBody), (status = "5XX", description = "ゲートウェイの誤り", body = ErrorBody)))]
async fn show_workspace_policy(
    State(shared): State<Arc<Shared>>,
    Extension(caller): Extension<Caller>,
    Path(name): Path<String>,
) -> Result<Response, ops::Error> {
    let ws = ops::find_workspace(&shared, &caller.login, &name).await?;
    match shared
        .controller
        .store()
        .workspace_policy_versioned(ws.id)
        .await?
    {
        (Some(policy), version) => {
            Ok(([(header::ETAG, format!("\"{version}\""))], Json(policy)).into_response())
        }
        (None, _) => Err(ops::Error::NotFound(format!(
            "no rules for {}",
            ws.display_name()
        ))),
    }
}

/// `If-Match` の版。引用符を外す。`*` は版を問わないので、ないものとして扱う。
fn if_match(headers: &axum::http::HeaderMap) -> Result<Option<String>, ops::Error> {
    let Some(value) = headers.get(header::IF_MATCH) else {
        return Ok(None);
    };
    let value = value
        .to_str()
        .map_err(|_| ops::Error::Invalid("invalid If-Match".into()))?
        .trim();
    if value == "*" {
        return Ok(None);
    }
    Ok(Some(
        value.trim_start_matches("W/").trim_matches('"').to_string(),
    ))
}

#[utoipa::path(put, path = "/api/v1/workspace-policies/{name}", tag = "policies", description = "ワークスペースの規則を置き換える。`If-Match` に版 (`GET` の `ETag`、`/api/v1/workspace-rules` の `version`) を付けると、そのあとに書き換えられていれば 412 で断る。", params(("name" = String, Path, description = "ワークスペース (SSH と同じ書き方。`/` は `%2F` にする)"), ("If-Match" = Option<String>, Header, description = "読んだときの版")), request_body(content = WorkspacePolicy, description = "ワークスペースの規則"), responses((status = 200, body = UpdatedRunners), (status = 412, description = "読んだあとに書き換えられていた", body = ErrorBody), (status = "4XX", description = "誤り", body = ErrorBody), (status = "5XX", description = "ゲートウェイの誤り", body = ErrorBody)))]
async fn set_workspace_policy(
    State(shared): State<Arc<Shared>>,
    Extension(caller): Extension<Caller>,
    Path(name): Path<String>,
    headers: axum::http::HeaderMap,
    body: axum::body::Bytes,
) -> Result<Response, ops::Error> {
    let ws = ops::find_workspace(&shared, &caller.login, &name).await?;
    // 権限のない利用者には、書き方の誤りより先に権限がないことを伝える。
    ops::check_workspace_policy_admin(&shared, &caller.login, &ws).await?;
    let expected = if_match(&headers)?;
    let policy: WorkspacePolicy = serde_json::from_slice(&body)
        .map_err(|e| ops::Error::Invalid(format!("invalid rules: {e}")))?;
    let updated =
        ops::set_workspace_policy(&shared, &caller.login, &ws, &policy, expected.as_deref())
            .await?;
    Ok(Json(UpdatedRunners {
        updated_runners: updated,
    })
    .into_response())
}

/// 規則の出どころ。
#[derive(Serialize, ToSchema)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum RuleSource {
    /// ゲートウェイの設定ファイルの `[policy]`。
    Gateway,
    /// 個人、Organization か team の設定 (`acme`、`acme/dev`、個人ならログイン名)。
    Owner { owner: String },
    /// ワークスペースの規則。
    Workspace,
    /// シークレットの差し替えと署名の宛先として足した規則。
    Secret,
}

impl From<&RuleOrigin> for RuleSource {
    fn from(origin: &RuleOrigin) -> Self {
        match origin {
            RuleOrigin::Gateway => Self::Gateway,
            RuleOrigin::Owner(owner) => Self::Owner {
                owner: ops::owner_arg(owner),
            },
            RuleOrigin::Workspace => Self::Workspace,
            RuleOrigin::Secret => Self::Secret,
        }
    }
}

#[derive(Serialize, ToSchema)]
struct EffectiveRule {
    source: RuleSource,
    rule: chloe_policy::PathRuleConfig,
}

/// ワークスペースで効く規則。
#[derive(Serialize, ToSchema)]
struct WorkspaceRules {
    /// 評価する順の規則 (上の層から)。最初に一致した規則で決まる。
    rules: Vec<EffectiveRule>,
    /// ワークスペース自身の規則 (変えるもの)。
    own: Vec<chloe_policy::PathRuleConfig>,
    /// 利用者がワークスペースの規則を変えられるか。
    editable: bool,
    /// ワークスペースの規則の版。`PUT /api/v1/workspace-policies/{name}` の `If-Match` に渡す。
    version: String,
}

#[utoipa::path(get, path = "/api/v1/workspace-rules/{name}", tag = "policies", params(("name" = String, Path, description = "ワークスペース (SSH と同じ書き方。`/` は `%2F` にする)")), responses((status = 200, body = WorkspaceRules), (status = "4XX", description = "誤り", body = ErrorBody), (status = "5XX", description = "ゲートウェイの誤り", body = ErrorBody)))]
async fn workspace_rules(
    State(shared): State<Arc<Shared>>,
    Extension(caller): Extension<Caller>,
    Path(name): Path<String>,
) -> Result<Response, ops::Error> {
    let view = ops::workspace_rules(&shared, &caller.login, &name).await?;
    Ok(Json(WorkspaceRules {
        rules: view
            .rules
            .iter()
            .map(|(origin, rule)| EffectiveRule {
                source: origin.into(),
                rule: rule.clone(),
            })
            .collect(),
        own: view.own,
        editable: view.editable,
        version: view.version,
    })
    .into_response())
}

/// 持ち主の種類。
#[derive(Serialize, ToSchema)]
#[serde(rename_all = "lowercase")]
enum OwnerKind {
    User,
    Org,
    Team,
}

/// 利用者が入れる持ち主。
#[derive(Serialize, ToSchema)]
struct OwnerEntry {
    /// `user:alice`、`org:acme`、`team:acme/dev` (設定の層と同じ書き方)。
    owner: String,
    kind: OwnerKind,
    /// 画面に出す名前 (`alice`、`acme`、`acme/dev`)。
    name: String,
    /// ワークスペースの名前の前に付ける部分 (``、`acme/`、`acme/dev/`)。
    prefix: String,
    /// 利用者がこの持ち主のシークレットを登録、変更、削除できるか。
    can_manage_secrets: bool,
}

#[utoipa::path(get, path = "/api/v1/owners", tag = "workspaces", description = "利用者が入れる持ち主 (ワークスペースを作れる先) を、個人、Organization、その team の順に返す。", responses((status = 200, body = Vec<OwnerEntry>), (status = "4XX", description = "誤り", body = ErrorBody), (status = "5XX", description = "ゲートウェイの誤り", body = ErrorBody)))]
async fn list_owners(
    State(shared): State<Arc<Shared>>,
    Extension(caller): Extension<Caller>,
) -> Result<Response, ops::Error> {
    let mut entries = Vec::new();
    for owner in ops::owners(&shared, &caller.login).await? {
        let (kind, prefix) = match &owner {
            Owner::User(_) => (OwnerKind::User, String::new()),
            Owner::Org(org) => (OwnerKind::Org, format!("{org}/")),
            Owner::Team { org, team } => (OwnerKind::Team, format!("{org}/{team}/")),
        };
        entries.push(OwnerEntry {
            can_manage_secrets: shared.can_manage_secrets(&caller.login, &owner).await?,
            owner: owner.to_string(),
            kind,
            name: owner_arg(&owner),
            prefix,
        });
    }
    Ok(Json(entries).into_response())
}

/// 設定の層の種類。
#[derive(Serialize, ToSchema)]
#[serde(rename_all = "lowercase")]
enum ScopeKind {
    Gateway,
    User,
    Org,
    Team,
}

/// 利用者が見られる設定の層。
#[derive(Serialize, ToSchema)]
struct PolicyScope {
    /// `gateway`、`user:alice`、`org:acme`、`team:acme/dev`。`/api/v1/policy-rules` の `scope=` に渡す。
    scope: String,
    kind: ScopeKind,
    /// 画面に出す名前 (`gateway`、`alice`、`acme`、`acme/dev`)。
    name: String,
    /// 利用者がこの層の設定を変えられるか。
    editable: bool,
    /// この層自身の規則の数。
    rules: usize,
    /// この持ち主のワークスペース (ゲートウェイの層では空)。
    workspaces: Vec<String>,
}

#[utoipa::path(get, path = "/api/v1/policy-scopes", tag = "policies", description = "利用者が見られる設定の層を、ゲートウェイ、個人、Organization、その team の順に返す。", responses((status = 200, body = Vec<PolicyScope>), (status = "4XX", description = "誤り", body = ErrorBody), (status = "5XX", description = "ゲートウェイの誤り", body = ErrorBody)))]
async fn policy_scopes(
    State(shared): State<Arc<Shared>>,
    Extension(caller): Extension<Caller>,
) -> Result<Response, ops::Error> {
    let store = shared.controller.store();
    let mut scopes: Vec<PolicyScope> = Vec::new();
    for entry in ops::rule_scopes(&shared, &caller.login).await? {
        match entry.scope {
            ops::RuleScope::Gateway => scopes.push(PolicyScope {
                scope: "gateway".into(),
                kind: ScopeKind::Gateway,
                name: "gateway".into(),
                editable: false,
                rules: shared.controller.base_policy().rules.len(),
                workspaces: vec![],
            }),
            ops::RuleScope::Owner(owner) => scopes.push(PolicyScope {
                scope: owner.to_string(),
                kind: match owner {
                    Owner::User(_) => ScopeKind::User,
                    Owner::Org(_) => ScopeKind::Org,
                    Owner::Team { .. } => ScopeKind::Team,
                },
                name: owner_arg(&owner),
                editable: entry.editable,
                rules: store
                    .policy(&owner)
                    .await?
                    .map_or(0, |layer| layer.rules.len()),
                workspaces: vec![],
            }),
            // 持ち主のすぐあとに並ぶ。
            ops::RuleScope::Workspace(ws) => {
                if let Some(last) = scopes.last_mut() {
                    last.workspaces.push(ws.display_name());
                }
            }
        }
    }
    Ok(Json(scopes).into_response())
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
struct ScopeQuery {
    /// `gateway`、`user:alice`、`org:acme`、`team:acme/dev`。
    scope: String,
}

/// 層で効く規則。
#[derive(Serialize, ToSchema)]
struct PolicyRules {
    /// 評価する順の規則 (上の層から)。最初に一致した規則で決まる。
    rules: Vec<EffectiveRule>,
    /// この層自身の設定 (変えるもの)。設定がなければ空。
    own: PolicyLayer,
    /// 利用者がこの層の設定を変えられるか。
    editable: bool,
    /// この層の設定の版。`PUT /api/v1/policies/{owner}` と `PUT /api/v1/policy` の `If-Match` に渡す。
    version: String,
}

#[utoipa::path(get, path = "/api/v1/policy-rules", tag = "policies", params(ScopeQuery), responses((status = 200, body = PolicyRules), (status = "4XX", description = "誤り", body = ErrorBody), (status = "5XX", description = "ゲートウェイの誤り", body = ErrorBody)))]
async fn policy_rules(
    State(shared): State<Arc<Shared>>,
    Extension(caller): Extension<Caller>,
    Query(query): Query<ScopeQuery>,
) -> Result<Response, ops::Error> {
    let scope = ops::parse_scope(&query.scope)?;
    let view = ops::policy_rules(&shared, &caller.login, &scope).await?;
    Ok(Json(PolicyRules {
        rules: view
            .rules
            .iter()
            .map(|(origin, rule)| EffectiveRule {
                source: origin.into(),
                rule: rule.clone(),
            })
            .collect(),
        own: view.own,
        editable: view.editable,
        version: view.version,
    })
    .into_response())
}

#[utoipa::path(delete, path = "/api/v1/workspace-policies/{name}", tag = "policies", params(("name" = String, Path, description = "ワークスペース (SSH と同じ書き方。`/` は `%2F` にする)")), responses((status = 200, body = UpdatedRunners), (status = "4XX", description = "誤り", body = ErrorBody), (status = "5XX", description = "ゲートウェイの誤り", body = ErrorBody)))]
async fn remove_workspace_policy(
    State(shared): State<Arc<Shared>>,
    Extension(caller): Extension<Caller>,
    Path(name): Path<String>,
) -> Result<Response, ops::Error> {
    let ws = ops::find_workspace(&shared, &caller.login, &name).await?;
    let updated = ops::remove_workspace_policy(&shared, &caller.login, &ws).await?;
    Ok(Json(UpdatedRunners {
        updated_runners: updated,
    })
    .into_response())
}

#[utoipa::path(get, path = "/api/v1/policy", tag = "policies", responses((status = 200, description = "個人の設定。`ETag` は版 (`PUT` の `If-Match` に渡す)", body = PolicyLayer), (status = "4XX", description = "誤り", body = ErrorBody), (status = "5XX", description = "ゲートウェイの誤り", body = ErrorBody)))]
async fn show_own_policy(
    State(shared): State<Arc<Shared>>,
    Extension(caller): Extension<Caller>,
) -> Result<Response, ops::Error> {
    respond_policy(&shared, &caller, personal(&caller.login)).await
}

#[utoipa::path(put, path = "/api/v1/policy", tag = "policies", params(("If-Match" = Option<String>, Header, description = "読んだときの版。違えば 412")), request_body(content = PolicyLayer, description = "個人の設定"), responses((status = 200, body = UpdatedRunners), (status = 412, description = "読んだあとに書き換えられていた", body = ErrorBody), (status = "4XX", description = "誤り", body = ErrorBody), (status = "5XX", description = "ゲートウェイの誤り", body = ErrorBody)))]
async fn set_own_policy(
    State(shared): State<Arc<Shared>>,
    Extension(caller): Extension<Caller>,
    headers: axum::http::HeaderMap,
    body: axum::body::Bytes,
) -> Result<Response, ops::Error> {
    save_policy(&shared, &caller, personal(&caller.login), &headers, &body).await
}

#[utoipa::path(delete, path = "/api/v1/policy", tag = "policies", responses((status = 200, body = UpdatedRunners), (status = "4XX", description = "誤り", body = ErrorBody), (status = "5XX", description = "ゲートウェイの誤り", body = ErrorBody)))]
async fn remove_own_policy(
    State(shared): State<Arc<Shared>>,
    Extension(caller): Extension<Caller>,
) -> Result<Response, ops::Error> {
    drop_policy(&shared, &caller, personal(&caller.login)).await
}

async fn respond_policy(
    shared: &Shared,
    caller: &Caller,
    owner: Owner,
) -> Result<Response, ops::Error> {
    // 見られるかを確かめてから、版と一緒に読み直す。
    ops::show_policy(shared, &caller.login, &owner).await?;
    match shared.controller.store().policy_versioned(&owner).await? {
        (Some(layer), version) => {
            Ok(([(header::ETAG, format!("\"{version}\""))], Json(layer)).into_response())
        }
        (None, _) => Err(ops::Error::NotFound(format!(
            "no settings for {}",
            owner_arg(&owner)
        ))),
    }
}

async fn save_policy(
    shared: &Shared,
    caller: &Caller,
    owner: Owner,
    headers: &axum::http::HeaderMap,
    body: &[u8],
) -> Result<Response, ops::Error> {
    // 権限のない利用者には、設定の書き方の誤りより先に権限がないことを伝える。
    ops::check_policy_admin(shared, &caller.login, &owner).await?;
    let expected = if_match(headers)?;
    let layer: PolicyLayer = serde_json::from_slice(body)
        .map_err(|e| ops::Error::Invalid(format!("invalid settings: {e}")))?;
    let updated =
        ops::set_policy(shared, &caller.login, &owner, &layer, expected.as_deref()).await?;
    Ok(Json(UpdatedRunners {
        updated_runners: updated,
    })
    .into_response())
}

async fn drop_policy(
    shared: &Shared,
    caller: &Caller,
    owner: Owner,
) -> Result<Response, ops::Error> {
    let updated = ops::remove_policy(shared, &caller.login, &owner).await?;
    Ok(Json(UpdatedRunners {
        updated_runners: updated,
    })
    .into_response())
}

#[utoipa::path(get, path = "/api/v1/tokens", tag = "tokens", responses((status = 200, body = Vec<ApiToken>), (status = "4XX", description = "誤り", body = ErrorBody), (status = "5XX", description = "ゲートウェイの誤り", body = ErrorBody)))]
async fn list_tokens(
    State(shared): State<Arc<Shared>>,
    Extension(caller): Extension<Caller>,
) -> Result<Response, ops::Error> {
    Ok(Json(ops::list_tokens(&shared, &caller.login).await?).into_response())
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
struct CreateToken {
    name: String,
    /// `30d` や `12h`。なければ期限なし。
    #[serde(default)]
    expires: Option<String>,
}

#[utoipa::path(post, path = "/api/v1/tokens", tag = "tokens", description = "Web の画面のセッションからは使えない。", request_body = CreateToken, responses((status = 201, body = CreatedToken), (status = "4XX", description = "誤り", body = ErrorBody), (status = "5XX", description = "ゲートウェイの誤り", body = ErrorBody)))]
async fn create_token(
    State(shared): State<Arc<Shared>>,
    Extension(caller): Extension<Caller>,
    Json(body): Json<CreateToken>,
) -> Result<Response, ops::Error> {
    // 画面に XSS があっても、期限のあるセッションから期限のないトークンを作らせない。
    caller.refuse_session("creating an API token")?;
    let ttl = body
        .expires
        .as_deref()
        .map(ops::parse_duration)
        .transpose()?;
    let (id, token) = ops::create_token(&shared, &caller.login, &body.name, ttl).await?;
    Ok((StatusCode::CREATED, Json(CreatedToken { id, token })).into_response())
}

#[utoipa::path(delete, path = "/api/v1/tokens/{id}", tag = "tokens", params(("id" = i64, Path)), responses((status = 204, description = "失効させた"), (status = "4XX", description = "誤り", body = ErrorBody), (status = "5XX", description = "ゲートウェイの誤り", body = ErrorBody)))]
async fn revoke_token(
    State(shared): State<Arc<Shared>>,
    Extension(caller): Extension<Caller>,
    Path(id): Path<i64>,
) -> Result<Response, ops::Error> {
    ops::revoke_token(&shared, &caller.login, id).await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

#[utoipa::path(get, path = "/api/v1/mcp-grants", tag = "mcp", description = "Chat AIs you allowed to operate a workspace through the MCP server.", responses((status = 200, body = Vec<ops::McpGrantInfo>), (status = "4XX", description = "誤り", body = ErrorBody), (status = "5XX", description = "ゲートウェイの誤り", body = ErrorBody)))]
async fn list_mcp_grants(
    State(shared): State<Arc<Shared>>,
    Extension(caller): Extension<Caller>,
) -> Result<Response, ops::Error> {
    Ok(Json(ops::list_mcp_grants(&shared, &caller.login).await?).into_response())
}

#[utoipa::path(delete, path = "/api/v1/mcp-grants/{id}", tag = "mcp", description = "Revokes the access and its tokens at once.", params(("id" = i64, Path)), responses((status = 204), (status = "4XX", description = "誤り", body = ErrorBody), (status = "5XX", description = "ゲートウェイの誤り", body = ErrorBody)))]
async fn revoke_mcp_grant(
    State(shared): State<Arc<Shared>>,
    Extension(caller): Extension<Caller>,
    Path(id): Path<i64>,
) -> Result<Response, ops::Error> {
    ops::revoke_mcp_grant(&shared, &caller.login, id).await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
struct ConsentQuery {
    /// The authorization request: the query of the consent page (`/connect`).
    request: String,
}

#[utoipa::path(get, path = "/api/v1/mcp-consent", tag = "mcp", description = "What the consent page shows for an MCP client's authorization request. Web UI sessions only.", params(ConsentQuery), responses((status = 200, body = crate::mcp::ConsentInfo), (status = "4XX", description = "誤り", body = ErrorBody), (status = "5XX", description = "ゲートウェイの誤り", body = ErrorBody)))]
async fn mcp_consent(
    State(shared): State<Arc<Shared>>,
    Extension(caller): Extension<Caller>,
    Query(query): Query<ConsentQuery>,
) -> Result<Response, ops::Error> {
    caller.only_session("answer an MCP authorization request")?;
    Ok(
        Json(crate::mcp::consent_info(&shared, &caller.login, &query.request).await?)
            .into_response(),
    )
}

#[utoipa::path(post, path = "/api/v1/mcp-consent", tag = "mcp", description = "Allows or denies an MCP client's authorization request; allowing creates the access for the chosen workspace. Web UI sessions only. Send the browser to `redirect`.", request_body = crate::mcp::ConsentDecision, responses((status = 200, body = crate::mcp::ConsentResult), (status = "4XX", description = "誤り", body = ErrorBody), (status = "5XX", description = "ゲートウェイの誤り", body = ErrorBody)))]
async fn mcp_decide(
    State(shared): State<Arc<Shared>>,
    Extension(caller): Extension<Caller>,
    Json(body): Json<crate::mcp::ConsentDecision>,
) -> Result<Response, ops::Error> {
    caller.only_session("answer an MCP authorization request")?;
    Ok(Json(crate::mcp::decide(&shared, &caller.login, body).await?).into_response())
}

#[cfg(test)]
mod tests {
    /// リポジトリに置いたスペック (画面の型の元) が、コードと同じか。
    #[test]
    fn openapi_spec_is_up_to_date() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../web/openapi.json");
        let saved = std::fs::read_to_string(path).unwrap_or_default();
        assert!(
            saved.trim_end() == super::openapi_json(),
            "web/openapi.json is out of date; run `cargo run -p chloe-gateway -- openapi > web/openapi.json`"
        );
    }
}
