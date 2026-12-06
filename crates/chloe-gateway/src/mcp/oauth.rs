//! The OAuth authorization server for the MCP server.
//!
//! oauth-as speaks the protocol (client registration, the token endpoint, refresh rotation,
//! revocation, metadata). chloe owns the authorization endpoint: the user signs in to the web UI,
//! picks one of their workspaces on the consent page, and the code is issued for a new grant
//! (user, workspace, client) whose id is the subject of every token it leads to.

use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use axum::Json;
use axum::extract::{RawQuery, Request, State};
use axum::http::header::{self, HeaderMap, HeaderValue};
use axum::http::{Method, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chloe_controller::mcp::{OAuthStore, grant_subject};
use chloe_controller::store::token_hash;
use chloe_controller::workspace::Workspace;
use oauth_as::http::{ApprovalDecision, AuthorizationService, ServiceBuilder};
use oauth_as::registration::{
    RegistrationAttempt, RegistrationConfig, RegistrationDecision, RegistrationPolicy,
};
use oauth_as::scope::ScopeSet;
use oauth_as::server::{AuthorizationServer, ServerConfig, SystemClock, UserApproval};
use oauth_as::{AuthorizationError, AuthorizationRequest, GrantType, Storage as _};
use reqwest::Url;
use tracing::{info, warn};

use crate::session::Shared;
use crate::web::{self, WebConfig};

pub type Server = AuthorizationServer<OAuthStore>;

/// The one scope: operating the workspace's shell.
pub const SCOPE: &str = "shell";
const ACCESS_TOKEN_TTL: Duration = Duration::from_secs(60 * 60);
/// A refresh token chain ends after this; the user connects again.
const REFRESH_TOKEN_TTL: Duration = Duration::from_secs(90 * 24 * 60 * 60);
/// The authorization request waiting for the user to sign in, base64url of its query.
const RETURN_COOKIE: &str = "chloe_mcp_return";
const RETURN_COOKIE_PATH: &str = "/api/auth";
const RETURN_TTL_SECS: i64 = 10 * 60;

pub fn authorization_server(issuer: &str, store: OAuthStore) -> Server {
    let mut config = ServerConfig::new(issuer, format!("{issuer}/oauth/device"));
    config.authorization_endpoint = Some(format!("{issuer}/oauth/authorize"));
    config.token_endpoint = Some(format!("{issuer}/oauth/token"));
    config.device_authorization_endpoint = Some(format!("{issuer}/oauth/device_authorization"));
    config.introspection_endpoint = Some(format!("{issuer}/oauth/introspect"));
    config.revocation_endpoint = Some(format!("{issuer}/oauth/revoke"));
    let mut registration = RegistrationConfig::new();
    registration.registration_endpoint = Some(format!("{issuer}/oauth/register"));
    registration.allowed_grant_types = vec![GrantType::AuthorizationCode, GrantType::RefreshToken];
    registration.allowed_scopes = ScopeSet::parse(SCOPE).expect("a valid scope");
    config.registration = Some(Box::new(registration));
    config.scopes_supported = Some(vec![SCOPE.into()]);
    config.allowed_resources =
        Some(vec![format!("{issuer}/mcp").into_boxed_str()].into_boxed_slice());
    config.access_token_ttl = ACCESS_TOKEN_TTL;
    config.refresh_token_ttl = Some(REFRESH_TOKEN_TTL);
    AuthorizationServer::new(config, store).with_registration_policy(Box::new(Registration))
}

/// The protocol endpoints. The authorization endpoint is chloe's ([`authorize`]); the service's
/// own would need a subject before the user picks a workspace, so it refuses everything.
pub fn service(server: Arc<Server>) -> Result<AuthorizationService<OAuthStore, SystemClock>> {
    ServiceBuilder::new(server)
        .with_subject_resolver(|_| None)
        .with_approval_resolver(|_| ApprovalDecision::Deny)
        .build()
        .map_err(|e| anyhow::anyhow!("the OAuth service: {e:?}"))
}

/// Which clients may register: the authorization code grant to an https redirect URI, or to
/// loopback for desktop clients (RFC 8252). Anyone can register a client, so the consent page
/// shows its name and where it sends the user back.
struct Registration;

impl RegistrationPolicy for Registration {
    fn authorize(&self, attempt: &RegistrationAttempt<'_>) -> RegistrationDecision {
        let uris = &attempt.metadata.redirect_uris;
        if !uris.is_empty() && uris.iter().all(|uri| allowed_redirect(uri)) {
            RegistrationDecision::Allow
        } else {
            RegistrationDecision::Deny
        }
    }
}

fn allowed_redirect(uri: &str) -> bool {
    let Ok(url) = Url::parse(uri) else {
        return false;
    };
    if url.fragment().is_some() || !url.username().is_empty() || url.password().is_some() {
        return false;
    }
    match url.scheme() {
        "https" => url.host().is_some(),
        "http" => matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]")),
        _ => false,
    }
}

fn mcp(shared: &Shared) -> &super::Mcp {
    shared
        .mcp
        .as_deref()
        .expect("routes exist only with the MCP server")
}

/// oauth-as's endpoints: metadata, registration, token, revocation, introspection.
pub async fn protocol(State(shared): State<Arc<Shared>>, request: Request) -> Response {
    let response = mcp(&shared).service.handle(request).await;
    let (parts, body) = response.into_parts();
    Response::from_parts(parts, axum::body::Body::from(body.into_bytes()))
}

/// RFC 9728: where clients get tokens for `/mcp`.
pub async fn resource_metadata(State(shared): State<Arc<Shared>>) -> Response {
    let mcp = mcp(&shared);
    Json(serde_json::json!({
        "resource": mcp.resource(),
        "authorization_servers": [mcp.issuer],
        "scopes_supported": [SCOPE],
        "bearer_methods_supported": ["header"],
        "resource_name": "chloe workspace shell",
    }))
    .into_response()
}

/// The URL of the resource metadata, for `WWW-Authenticate`.
pub fn resource_metadata_url(mcp: &super::Mcp) -> String {
    format!("{}/.well-known/oauth-protected-resource/mcp", mcp.issuer)
}

fn parse_request(query: &str) -> AuthorizationRequest<'static> {
    let url = Url::parse(&format!("http://localhost/?{query}")).expect("a query parses");
    let pairs: Vec<(String, String)> = url
        .query_pairs()
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    AuthorizationRequest::from_pairs(pairs)
}

fn page(status: StatusCode, title: &str, body: &str) -> Response {
    page_with_redirect(status, title, body, None)
}

/// `redirect_origin` is where the consent form's answer redirects: browsers apply `form-action`
/// to the redirects after a form submission too.
fn page_with_redirect(
    status: StatusCode,
    title: &str,
    body: &str,
    redirect_origin: Option<&str>,
) -> Response {
    let html = format!(
        "<!DOCTYPE html><html><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
         <title>{title} - chloe</title><style>{STYLE}</style></head>\
         <body><main><h1>{title}</h1>{body}</main></body></html>",
        title = escape(title),
    );
    let mut response = (status, html).into_response();
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    // The consent page must not be framed (clickjacking the Allow button).
    let form_action = match redirect_origin {
        Some(origin) => format!("'self' {origin}"),
        None => "'self'".to_string(),
    };
    let csp = format!(
        "default-src 'none'; style-src 'unsafe-inline'; form-action {form_action}; frame-ancestors 'none'"
    );
    if let Ok(value) = HeaderValue::from_str(&csp) {
        headers.insert(header::CONTENT_SECURITY_POLICY, value);
    }
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

const STYLE: &str = "body{font-family:system-ui,sans-serif;margin:0;background:#f6f7f9;color:#1d2125}\
main{max-width:34rem;margin:3rem auto;padding:2rem;background:#fff;border-radius:12px;box-shadow:0 1px 3px #0002}\
h1{font-size:1.4rem;margin-top:0}code{background:#eef0f3;padding:0 .3em;border-radius:4px}\
select,button{font-size:1rem;padding:.5rem .8rem;border-radius:8px;border:1px solid #c4c9d0}\
select{width:100%;margin:.3rem 0 1rem}.actions{display:flex;gap:.8rem}\
button[value=allow]{background:#1c7ed6;color:#fff;border-color:#1c7ed6}.warn{color:#c92a2a}";

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn error_page(message: &str) -> Response {
    page(
        StatusCode::BAD_REQUEST,
        "Cannot connect",
        &format!("<p>{}</p>", escape(message)),
    )
}

fn authorization_error(error: AuthorizationError) -> Response {
    match error {
        AuthorizationError::Redirect(redirect) => {
            Redirect::to(&redirect.location()).into_response()
        }
        AuthorizationError::Direct(error) => {
            let detail = error
                .error_description
                .clone()
                .unwrap_or_else(|| format!("{:?}", error.error).into());
            error_page(&format!("The authorization request is invalid: {detail}"))
        }
    }
}

/// The signed-in web UI session: its value and the user.
async fn signed_in(shared: &Shared, headers: &HeaderMap) -> Result<Option<(String, String)>> {
    let Some(value) = web::session_cookie(headers) else {
        return Ok(None);
    };
    let session = shared
        .controller
        .store()
        .authenticate_web_session(&value)
        .await?;
    Ok(session.map(|s| (value, s.login)))
}

/// Binds the consent form to the session and to the exact authorization request, so that a page
/// elsewhere cannot submit it (it does not know the session) and an approval cannot be replayed
/// for another request.
fn csrf_token(session: &str, query: &str) -> String {
    token_hash(&format!("chloe-mcp-consent\0{session}\0{query}"))
}

/// After sign-in, `/api/auth/continue` asks here where to go.
pub fn oauth_resume(headers: &HeaderMap) -> Option<String> {
    let value = web::cookie_value(headers, RETURN_COOKIE).filter(|v| !v.is_empty())?;
    let query = String::from_utf8(URL_SAFE_NO_PAD.decode(value).ok()?).ok()?;
    Some(format!("/oauth/authorize?{query}"))
}

/// Clears the cookie that [`oauth_resume`] reads.
pub fn clear_resume_cookie(shared: &Shared) -> Option<HeaderValue> {
    let web = WebConfig::of(shared)?;
    Some(web.cookie(RETURN_COOKIE, "", RETURN_COOKIE_PATH, 0))
}

async fn workspaces_for(shared: &Shared, login: &str) -> Result<Vec<Workspace>> {
    Ok(shared
        .controller
        .store()
        .list(&shared.owners_for(login).await?)
        .await?)
}

/// The authorization endpoint: validates the request, sends the user to sign in, then shows the
/// consent page.
pub async fn authorize(
    State(shared): State<Arc<Shared>>,
    headers: HeaderMap,
    RawQuery(query): RawQuery,
) -> Response {
    let mcp = mcp(&shared);
    let query = query.unwrap_or_default();
    let request = parse_request(&query);
    let validated = match mcp.server.validate_authorization_request(&request).await {
        Ok(validated) => validated,
        Err(error) => return authorization_error(error),
    };
    let (session, login) = match signed_in(&shared, &headers).await {
        Ok(Some(found)) => found,
        Ok(None) => {
            let Some(web) = WebConfig::of(&shared) else {
                return error_page("the web UI is not configured");
            };
            let mut response = Redirect::to("/login").into_response();
            let value = URL_SAFE_NO_PAD.encode(query.as_bytes());
            response.headers_mut().append(
                header::SET_COOKIE,
                web.cookie(RETURN_COOKIE, &value, RETURN_COOKIE_PATH, RETURN_TTL_SECS),
            );
            return response;
        }
        Err(e) => return error_page(&format!("{e:#}")),
    };
    match shared.is_allowed(&login).await {
        Ok(true) => {}
        Ok(false) => return error_page(&format!("{login} may not use this server")),
        Err(e) => return error_page(&format!("{e:#}")),
    }
    let workspaces = match workspaces_for(&shared, &login).await {
        Ok(workspaces) => workspaces,
        Err(e) => return error_page(&format!("{e:#}")),
    };
    let client_name = client_name(mcp, validated.client_id.as_str()).await;
    let redirect_host = Url::parse(&validated.redirect_uri)
        .ok()
        .and_then(|u| u.host_str().map(str::to_string))
        .unwrap_or_default();
    if workspaces.is_empty() {
        return error_page("You have no workspaces. Create one in the web UI first.");
    }
    let options: String = workspaces
        .iter()
        .map(|ws| {
            format!(
                "<option value=\"{}\">{}</option>",
                ws.id,
                escape(&ws.display_name())
            )
        })
        .collect();
    let body = format!(
        "<p><strong>{client}</strong> asks to operate a workspace's shell as <strong>{login}</strong>.</p>\
         <p>It will be able to run any command in the workspace you choose, read what the \
         terminal shows, and start the workspace's VM. It will not see secret values.</p>\
         <p>After you allow it, you go back to <code>{host}</code>.</p>\
         <form method=\"post\" action=\"/oauth/authorize\">\
         <label for=\"workspace\">Workspace</label>\
         <select id=\"workspace\" name=\"workspace\">{options}</select>\
         <input type=\"hidden\" name=\"query\" value=\"{query}\">\
         <input type=\"hidden\" name=\"csrf\" value=\"{csrf}\">\
         <div class=\"actions\">\
         <button type=\"submit\" name=\"action\" value=\"allow\">Allow</button>\
         <button type=\"submit\" name=\"action\" value=\"deny\">Deny</button>\
         </div></form>\
         <p class=\"warn\">Allow only clients you started connecting yourself.</p>",
        client = escape(&client_name),
        login = escape(&login),
        host = escape(&redirect_host),
        query = escape(&query),
        csrf = csrf_token(&session, &query),
    );
    let redirect_origin = Url::parse(&validated.redirect_uri)
        .ok()
        .map(|u| u.origin().ascii_serialization())
        .filter(|origin| origin != "null");
    page_with_redirect(
        StatusCode::OK,
        "Connect to chloe",
        &body,
        redirect_origin.as_deref(),
    )
}

async fn client_name(mcp: &super::Mcp, client_id: &str) -> String {
    let client = mcp
        .server
        .store()
        .get_client(&oauth_as::ClientId::new(client_id))
        .await
        .ok()
        .flatten();
    client
        .and_then(|c| c.name.clone())
        .unwrap_or_else(|| format!("An unnamed client ({client_id})"))
}

#[derive(serde::Deserialize)]
pub struct ConsentForm {
    query: String,
    csrf: String,
    action: String,
    #[serde(default)]
    workspace: Option<i64>,
}

/// The consent form: on Allow, creates the grant and redirects with the code.
pub async fn consent(
    State(shared): State<Arc<Shared>>,
    method: Method,
    headers: HeaderMap,
    axum::Form(form): axum::Form<ConsentForm>,
) -> Response {
    debug_assert_eq!(method, Method::POST);
    let mcp = mcp(&shared);
    let Some(web) = WebConfig::of(&shared) else {
        return error_page("the web UI is not configured");
    };
    if !web.same_origin(&headers) {
        return error_page("the form did not come from this server");
    }
    let (session, login) = match signed_in(&shared, &headers).await {
        Ok(Some(found)) => found,
        Ok(None) => return error_page("your session has expired; start connecting again"),
        Err(e) => return error_page(&format!("{e:#}")),
    };
    if !constant_time_eq(&form.csrf, &csrf_token(&session, &form.query)) {
        return error_page("the form has expired; start connecting again");
    }
    let request = parse_request(&form.query);
    let validated = match mcp.server.validate_authorization_request(&request).await {
        Ok(validated) => validated,
        Err(error) => return authorization_error(error),
    };
    if form.action != "allow" {
        info!(target: "audit", via = "mcp", login, client = validated.client_id.as_str(), "MCP authorization denied");
        return Redirect::to(&validated.denied().location()).into_response();
    }
    match shared.is_allowed(&login).await {
        Ok(true) => {}
        Ok(false) => return error_page(&format!("{login} may not use this server")),
        Err(e) => return error_page(&format!("{e:#}")),
    }
    // The workspace must be one the user can open now, not merely one named in the form.
    let workspaces = match workspaces_for(&shared, &login).await {
        Ok(workspaces) => workspaces,
        Err(e) => return error_page(&format!("{e:#}")),
    };
    let Some(workspace) = form
        .workspace
        .and_then(|id| workspaces.into_iter().find(|ws| ws.id == id))
    else {
        return error_page("choose one of your workspaces");
    };
    let client_name = client_name(mcp, validated.client_id.as_str()).await;
    let grant = match shared
        .controller
        .store()
        .create_mcp_grant(
            &login,
            workspace.id,
            validated.client_id.as_str(),
            Some(&client_name),
        )
        .await
    {
        Ok(grant) => grant,
        Err(e) => return error_page(&e.to_string()),
    };
    let approval = UserApproval::granted(&validated, grant_subject(grant.id));
    match mcp.server.issue_authorization_code(approval).await {
        Ok(response) => {
            info!(
                target: "audit",
                via = "mcp",
                login,
                grant = grant.id,
                client = validated.client_id.as_str(),
                client_name,
                workspace = workspace.display_name(),
                "MCP authorization granted"
            );
            Redirect::to(&response.location(&validated.redirect_uri)).into_response()
        }
        Err(error) => {
            warn!("failed to issue an authorization code: {error:?}");
            let _ = shared
                .controller
                .store()
                .delete_mcp_grant(&login, grant.id)
                .await;
            authorization_error(error)
        }
    }
}

fn constant_time_eq(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |acc, (x, y)| acc | (x ^ y))
            == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allows_https_and_loopback_redirects_only() {
        assert!(allowed_redirect("https://claude.ai/api/mcp/auth_callback"));
        assert!(allowed_redirect("http://localhost:33418/callback"));
        assert!(allowed_redirect("http://127.0.0.1/cb"));
        assert!(!allowed_redirect("http://example.com/cb"));
        assert!(!allowed_redirect("https://user@example.com/cb"));
        assert!(!allowed_redirect("https://example.com/cb#x"));
        assert!(!allowed_redirect("javascript:alert(1)"));
        assert!(!allowed_redirect("myapp://cb"));
    }

    #[test]
    fn csrf_tokens_bind_session_and_request() {
        let token = csrf_token("s1", "client_id=a");
        assert_eq!(token, csrf_token("s1", "client_id=a"));
        assert_ne!(token, csrf_token("s2", "client_id=a"));
        assert_ne!(token, csrf_token("s1", "client_id=b"));
        assert!(constant_time_eq(&token, &csrf_token("s1", "client_id=a")));
        assert!(!constant_time_eq(&token, "x"));
    }

    async fn server() -> (Arc<Server>, sqlx::SqlitePool) {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        chloe_secrets::MIGRATOR.run(&pool).await.unwrap();
        (reopen(&pool).await, pool)
    }

    /// A server over the same database, as after a gateway restart.
    async fn reopen(pool: &sqlx::SqlitePool) -> Arc<Server> {
        let store = OAuthStore::open(pool.clone()).await.unwrap();
        Arc::new(authorization_server("https://chloe.test", store))
    }

    async fn call(
        service: &AuthorizationService<OAuthStore, SystemClock>,
        path: &str,
        content_type: &str,
        body: String,
    ) -> (u16, serde_json::Value) {
        let request = axum::http::Request::builder()
            .method("POST")
            .uri(path)
            .header(header::CONTENT_TYPE, content_type)
            .body(axum::body::Body::from(body))
            .unwrap();
        let response = service.handle(request).await;
        let status = response.status().as_u16();
        let bytes = response.into_body().into_bytes();
        (status, serde_json::from_slice(&bytes).unwrap_or_default())
    }

    fn form(pairs: &[(&str, &str)]) -> String {
        let mut url = Url::parse("http://x/").unwrap();
        url.query_pairs_mut().extend_pairs(pairs);
        url.query().unwrap().to_string()
    }

    /// The whole flow an MCP client goes through: register, authorize (as the consent page does),
    /// redeem the code, refresh, and lose access when the grant is revoked.
    #[tokio::test]
    async fn issues_tokens_for_a_grant_and_revokes_them() {
        use base64::Engine as _;
        use sha2::Digest as _;
        let (server, pool) = server().await;
        let service = service(server.clone()).unwrap();

        // RFC 7591: an http redirect to a non-loopback host is refused.
        let (status, _) = call(
            &service,
            "/oauth/register",
            "application/json",
            serde_json::json!({"redirect_uris": ["http://evil.test/cb"], "token_endpoint_auth_method": "none"}).to_string(),
        )
        .await;
        assert!(status >= 400, "{status}");
        let (status, client) = call(
            &service,
            "/oauth/register",
            "application/json",
            serde_json::json!({
                "redirect_uris": ["https://client.test/cb"],
                "token_endpoint_auth_method": "none",
                "grant_types": ["authorization_code", "refresh_token"],
                "response_types": ["code"],
                "client_name": "Test client",
                "scope": "shell",
            })
            .to_string(),
        )
        .await;
        assert_eq!(status, 201, "{client}");
        let client_id = client["client_id"].as_str().unwrap().to_string();

        let verifier = "a".repeat(43);
        let challenge = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .encode(sha2::Sha256::digest(verifier.as_bytes()));
        let query = form(&[
            ("response_type", "code"),
            ("client_id", &client_id),
            ("redirect_uri", "https://client.test/cb"),
            ("scope", "shell"),
            ("state", "st"),
            ("code_challenge", &challenge),
            ("code_challenge_method", "S256"),
            ("resource", "https://chloe.test/mcp"),
        ]);
        let validated = server
            .validate_authorization_request(&parse_request(&query))
            .await
            .unwrap();
        let approval = UserApproval::granted(&validated, grant_subject(7));
        let code = server
            .issue_authorization_code(approval)
            .await
            .unwrap()
            .code;

        let (status, tokens) = call(
            &service,
            "/oauth/token",
            "application/x-www-form-urlencoded",
            form(&[
                ("grant_type", "authorization_code"),
                ("code", &code),
                ("redirect_uri", "https://client.test/cb"),
                ("client_id", &client_id),
                ("code_verifier", &verifier),
                ("resource", "https://chloe.test/mcp"),
            ]),
        )
        .await;
        assert_eq!(status, 200, "{tokens}");
        let access = tokens["access_token"].as_str().unwrap().to_string();
        let refresh = tokens["refresh_token"].as_str().unwrap().to_string();
        let found = server.introspect(&access).await.unwrap().unwrap();
        assert_eq!(found.subject.as_deref(), Some("mcp-grant:7"));
        assert_eq!(found.resource, ["https://chloe.test/mcp"]);

        // A resource that is not chloe's MCP endpoint is refused.
        let other = query.replace("chloe.test%2Fmcp", "other.test%2Fmcp");
        assert!(
            server
                .validate_authorization_request(&parse_request(&other))
                .await
                .is_err()
        );

        let (status, rotated) = call(
            &service,
            "/oauth/token",
            "application/x-www-form-urlencoded",
            form(&[
                ("grant_type", "refresh_token"),
                ("refresh_token", &refresh),
                ("client_id", &client_id),
            ]),
        )
        .await;
        assert_eq!(status, 200, "{rotated}");
        let access2 = rotated["access_token"].as_str().unwrap().to_string();
        assert!(server.introspect(&access2).await.unwrap().is_some());

        // After a restart, the registered client, the access token and the refresh token work.
        let server = reopen(&pool).await;
        let service = super::service(server.clone()).unwrap();
        assert!(server.introspect(&access2).await.unwrap().is_some());
        let (status, rotated) = call(
            &service,
            "/oauth/token",
            "application/x-www-form-urlencoded",
            form(&[
                ("grant_type", "refresh_token"),
                ("refresh_token", rotated["refresh_token"].as_str().unwrap()),
                ("client_id", &client_id),
            ]),
        )
        .await;
        assert_eq!(status, 200, "{rotated}");
        let access2 = rotated["access_token"].as_str().unwrap().to_string();

        server.store().revoke_subject("mcp-grant:7").await.unwrap();
        assert!(server.introspect(&access2).await.unwrap().is_none());
        let (status, _) = call(
            &service,
            "/oauth/token",
            "application/x-www-form-urlencoded",
            form(&[
                ("grant_type", "refresh_token"),
                ("refresh_token", rotated["refresh_token"].as_str().unwrap()),
                ("client_id", &client_id),
            ]),
        )
        .await;
        assert_eq!(status, 400);
    }

    #[test]
    fn escapes_html() {
        assert_eq!(
            escape("<a href=\"x\">'&"),
            "&lt;a href=&quot;x&quot;&gt;&#39;&amp;"
        );
    }
}
