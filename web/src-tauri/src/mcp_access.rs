//! Client-scoped MCP grants. Secrets and selected paths stay in Rust.
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use axum::{
    extract::{Request, State},
    http::{Method, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use keyring::Entry;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Manager, State as TauriState};
use tauri_plugin_dialog::DialogExt;
use zeroize::Zeroizing;

use crate::{
    account::BackendState,
    diagnostics::{self, Fields},
};

const STORE_ERROR: &str = "MCP 授权无法保存或读取，请检查系统凭据存储后重试。";
const DENIED: &str = "此 MCP 客户端未获准执行该操作，请在 Mine Mail 中检查授权。";
const MAX_CLIENTS: usize = 16;

#[derive(Clone, Default, Deserialize, Serialize)]
pub(crate) struct Permissions {
    pub organize: bool,
    pub drafts: bool,
    pub send: bool,
}

#[derive(Clone, Deserialize, Serialize)]
pub(crate) struct ClientGrant {
    pub id: String,
    name: String,
    pub account_id: String,
    permissions: Permissions,
    token_hash: String,
    source_root: Option<PathBuf>,
    download_root: Option<PathBuf>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ClientDto {
    id: String,
    name: String,
    account_id: String,
    permissions: Permissions,
    attachment_import_allowed: bool,
    attachment_download_allowed: bool,
}

impl From<&ClientGrant> for ClientDto {
    fn from(value: &ClientGrant) -> Self {
        Self {
            id: value.id.clone(),
            name: value.name.clone(),
            account_id: value.account_id.clone(),
            permissions: value.permissions.clone(),
            attachment_import_allowed: value.source_root.is_some(),
            attachment_download_allowed: value.download_root.is_some(),
        }
    }
}

#[derive(Default)]
pub(crate) struct AccessRegistry {
    mutations: tokio::sync::Mutex<()>,
    clients: Mutex<Option<Vec<ClientGrant>>>,
    sessions: Mutex<HashMap<String, String>>,
}

impl AccessRegistry {
    fn entry() -> Result<Entry, String> {
        Entry::new("com.minemail.desktop.mcp", "client-grants-v1")
            .map_err(|_| STORE_ERROR.to_owned())
    }

    fn clients(&self) -> Result<std::sync::MutexGuard<'_, Option<Vec<ClientGrant>>>, String> {
        let mut clients = self.clients.lock().map_err(|_| STORE_ERROR.to_owned())?;
        if clients.is_none() {
            let loaded = match Self::entry()?.get_password() {
                Ok(value) => serde_json::from_str::<Vec<ClientGrant>>(&Zeroizing::new(value))
                    .map_err(|_| STORE_ERROR.to_owned())?,
                Err(keyring::Error::NoEntry) => Vec::new(),
                Err(_) => return Err(STORE_ERROR.to_owned()),
            };
            if loaded.len() > MAX_CLIENTS {
                return Err(STORE_ERROR.to_owned());
            }
            *clients = Some(loaded);
        }
        Ok(clients)
    }

    fn persist(&self, next: Vec<ClientGrant>) -> Result<(), String> {
        self.persist_with(next, |encoded| {
            Self::entry()?
                .set_password(encoded)
                .map_err(|_| STORE_ERROR.to_owned())
        })
    }

    fn persist_with(
        &self,
        next: Vec<ClientGrant>,
        save: impl FnOnce(&str) -> Result<(), String>,
    ) -> Result<(), String> {
        let mut clients = self.clients()?;
        let encoded =
            Zeroizing::new(serde_json::to_string(&next).map_err(|_| STORE_ERROR.to_owned())?);
        save(&encoded)?;
        *clients = Some(next);
        Ok(())
    }

    pub(crate) fn list(&self) -> Result<Vec<ClientDto>, String> {
        Ok(self
            .clients()?
            .as_ref()
            .unwrap()
            .iter()
            .map(ClientDto::from)
            .collect())
    }

    pub(crate) fn grant(&self, id: &str) -> Result<ClientGrant, String> {
        self.clients()?
            .as_ref()
            .unwrap()
            .iter()
            .find(|grant| grant.id == id)
            .cloned()
            .ok_or_else(|| DENIED.to_owned())
    }

    fn authenticate(&self, authorization: Option<&str>) -> Result<ClientGrant, String> {
        let token = authorization
            .and_then(|value| value.strip_prefix("Bearer "))
            .filter(|token| token.len() == 64 && token.bytes().all(|b| b.is_ascii_hexdigit()))
            .ok_or_else(|| DENIED.to_owned())?;
        let digest = format!("{:x}", Sha256::digest(token.as_bytes()));
        self.clients()?
            .as_ref()
            .unwrap()
            .iter()
            .find(|grant| constant_time_equal(grant.token_hash.as_bytes(), digest.as_bytes()))
            .cloned()
            .ok_or_else(|| DENIED.to_owned())
    }

    pub(crate) fn clear_sessions(&self) {
        if let Ok(mut sessions) = self.sessions.lock() {
            sessions.clear();
        }
    }
}

fn constant_time_equal(left: &[u8], right: &[u8]) -> bool {
    left.len() == right.len()
        && left
            .iter()
            .zip(right)
            .fold(0u8, |diff, (a, b)| diff | (a ^ b))
            == 0
}

#[derive(Clone)]
pub(crate) struct AuthenticatedClient(pub String);

pub(crate) async fn authenticate_request(
    State(registry): State<Arc<AccessRegistry>>,
    mut request: Request,
    next: Next,
) -> Response {
    // Browser-originated requests never reach discovery or tool dispatch.
    if request.headers().contains_key(header::ORIGIN) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let authorization = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok());
    let grant = match registry.authenticate(authorization) {
        Ok(grant) => grant,
        Err(_) => {
            return (
                StatusCode::UNAUTHORIZED,
                [(header::WWW_AUTHENTICATE, "Bearer")],
            )
                .into_response();
        }
    };
    let session_id = request
        .headers()
        .get("mcp-session-id")
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    if let Some(session) = &session_id {
        let valid = registry
            .sessions
            .lock()
            .is_ok_and(|sessions| sessions.get(session) == Some(&grant.id));
        if !valid {
            return StatusCode::FORBIDDEN.into_response();
        }
    }
    let deleting = request.method() == Method::DELETE;
    request.headers_mut().remove(header::AUTHORIZATION);
    request
        .extensions_mut()
        .insert(AuthenticatedClient(grant.id.clone()));
    let response = next.run(request).await;
    if let Some(session) = response
        .headers()
        .get("mcp-session-id")
        .and_then(|value| value.to_str().ok())
    {
        if let Ok(mut sessions) = registry.sessions.lock() {
            sessions.insert(session.to_owned(), grant.id);
        }
    }
    if deleting && response.status().is_success() {
        if let (Some(session), Ok(mut sessions)) = (session_id, registry.sessions.lock()) {
            sessions.remove(&session);
        }
    }
    response
}

pub(crate) fn client_from_context(
    context: &rmcp::service::RequestContext<rmcp::RoleServer>,
) -> Result<String, String> {
    context
        .extensions
        .get::<axum::http::request::Parts>()
        .and_then(|parts| parts.extensions.get::<AuthenticatedClient>())
        .map(|client| client.0.clone())
        .ok_or_else(|| DENIED.to_owned())
}

pub(crate) fn authorize_tool(
    grant: &ClientGrant,
    name: &str,
    arguments: &mut Map<String, Value>,
) -> Result<(), String> {
    let permitted = match name {
        "list_accounts"
        | "search_messages"
        | "get_message"
        | "index_message_bodies"
        | "sync_mail" => true,
        "download_attachment" => grant.download_root.is_some(),
        "set_message_read"
        | "set_message_starred"
        | "archive_message"
        | "move_message_to_inbox"
        | "move_message_to_trash" => grant.permissions.organize,
        "list_drafts"
        | "get_draft"
        | "create_draft"
        | "update_draft"
        | "delete_draft"
        | "remove_draft_attachment"
        | "create_reply_draft"
        | "create_forward_draft" => grant.permissions.drafts,
        "add_draft_attachments" => grant.permissions.drafts && grant.source_root.is_some(),
        "send_draft" => grant.permissions.send,
        _ => false,
    };
    if !permitted {
        return Err(DENIED.to_owned());
    }
    if name == "search_messages" {
        let ids = arguments.get("account_ids");
        if let Some(ids) = ids.filter(|ids| !ids.is_null()) {
            let ids = ids.as_array().ok_or_else(|| DENIED.to_owned())?;
            if ids
                .iter()
                .any(|id| id.as_str() != Some(grant.account_id.as_str()))
            {
                return Err(DENIED.to_owned());
            }
        }
        arguments.insert("account_ids".to_owned(), json!([grant.account_id]));
    } else if name != "list_accounts"
        && arguments.get("account_id").and_then(Value::as_str) != Some(grant.account_id.as_str())
    {
        return Err(DENIED.to_owned());
    }
    if name == "download_attachment" {
        let requested = arguments
            .get("destination_path")
            .and_then(Value::as_str)
            .ok_or_else(|| DENIED.to_owned())?;
        let destination =
            authorized_destination(grant.download_root.as_deref(), Path::new(requested))?;
        arguments.insert("destination_path".to_owned(), json!(destination));
    }
    if name == "add_draft_attachments" {
        let paths = arguments
            .get("file_paths")
            .and_then(Value::as_array)
            .ok_or_else(|| DENIED.to_owned())?;
        if paths.is_empty() || paths.len() > 20 {
            return Err(DENIED.to_owned());
        }
        let paths = paths
            .iter()
            .map(|value| {
                let path = value.as_str().ok_or_else(|| DENIED.to_owned())?;
                authorized_source(grant.source_root.as_deref(), Path::new(path))
            })
            .collect::<Result<Vec<_>, _>>()?;
        arguments.insert("file_paths".to_owned(), json!(paths));
    }
    Ok(())
}

fn authorized_source(root: Option<&Path>, requested: &Path) -> Result<PathBuf, String> {
    let root = root.ok_or_else(|| DENIED.to_owned())?;
    if !requested.is_absolute() {
        return Err(DENIED.to_owned());
    }
    let resolved = requested.canonicalize().map_err(|_| DENIED.to_owned())?;
    if !resolved.starts_with(root) || !resolved.is_file() {
        return Err(DENIED.to_owned());
    }
    Ok(resolved)
}

fn authorized_destination(root: Option<&Path>, requested: &Path) -> Result<PathBuf, String> {
    let root = root.ok_or_else(|| DENIED.to_owned())?;
    if !requested.is_absolute() {
        return Err(DENIED.to_owned());
    }
    let directory = requested
        .parent()
        .and_then(|parent| parent.canonicalize().ok())
        .ok_or_else(|| DENIED.to_owned())?;
    let name = requested.file_name().ok_or_else(|| DENIED.to_owned())?;
    if !directory.starts_with(root) {
        return Err(DENIED.to_owned());
    }
    Ok(directory.join(name))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PairClientRequest {
    name: String,
    account_id: String,
    permissions: Permissions,
    attachment_import: bool,
    attachment_download: bool,
}

#[tauri::command]
pub(crate) fn list_mcp_clients(
    runtime: TauriState<'_, crate::mcp::McpRuntime>,
) -> Result<Vec<ClientDto>, String> {
    diagnostics::command("list_mcp_clients", Fields::default(), || {
        runtime.access.list()
    })
}

#[tauri::command]
pub(crate) async fn pair_mcp_client(
    app: AppHandle,
    request: PairClientRequest,
) -> Result<Option<ClientDto>, String> {
    diagnostics::command_lifecycle_async("pair_mcp_client", Fields::default(), async {
        let name = request.name.trim();
        if name.is_empty()
            || name.chars().count() > 64
            || name.chars().any(char::is_control)
            || (request.permissions.send && !request.permissions.drafts)
            || (request.attachment_import && !request.permissions.drafts)
        {
            return Err("请填写客户端名称；发送和导入附件需要同时允许管理草稿。".to_owned());
        }
        app.state::<BackendState>().local_for(&request.account_id)?;
        let registry = &app.state::<crate::mcp::McpRuntime>().access;
        let _mutation = registry.mutations.lock().await;
        let mut clients = registry.clients()?.as_ref().unwrap().clone();
        if clients.len() >= MAX_CLIENTS {
            return Err("请先撤销不再使用的 MCP 客户端。".to_owned());
        }
        let choose_root = |title: &str| -> Result<Option<PathBuf>, String> {
            app.dialog()
                .file()
                .set_title(title)
                .blocking_pick_folder()
                .map(|file| {
                    file.into_path()
                        .map_err(|_| DENIED.to_owned())?
                        .canonicalize()
                        .map_err(|_| DENIED.to_owned())
                })
                .transpose()
        };
        let source_root = if request.attachment_import {
            match choose_root("选择此客户端允许导入附件的目录")? {
                Some(path) => Some(path),
                None => return Ok(None),
            }
        } else {
            None
        };
        let download_root = if request.attachment_download {
            match choose_root("选择此客户端允许保存附件的目录")? {
                Some(path) => Some(path),
                None => return Ok(None),
            }
        } else {
            None
        };
        let Some(destination) = app
            .dialog()
            .file()
            .set_title("保存 MCP 连接配置（含私密连接令牌）")
            .set_file_name("mine-mail-mcp.json")
            .blocking_save_file()
        else {
            return Ok(None);
        };
        let destination = destination
            .into_path()
            .map_err(|_| "连接配置保存位置不可用。".to_owned())?;
        let token = Zeroizing::new(format!(
            "{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        ));
        let grant = ClientGrant {
            id: uuid::Uuid::new_v4().to_string(),
            name: name.to_owned(),
            account_id: request.account_id,
            permissions: request.permissions,
            token_hash: format!("{:x}", Sha256::digest(token.as_bytes())),
            source_root,
            download_root,
        };
        let config = Zeroizing::new(
            serde_json::to_string_pretty(&json!({
                "url": crate::desktop::MCP_ENDPOINT,
                "headers": { "Authorization": format!("Bearer {}", token.as_str()) }
            }))
            .map_err(|_| STORE_ERROR.to_owned())?,
        );
        let directory = destination
            .parent()
            .ok_or_else(|| "连接配置保存位置不可用。".to_owned())?;
        let mut output = tempfile::NamedTempFile::new_in(directory)
            .map_err(|_| "连接配置无法保存，请选择其他位置。".to_owned())?;
        use std::io::Write;
        output
            .write_all(config.as_bytes())
            .and_then(|()| output.as_file().sync_all())
            .map_err(|_| "连接配置无法保存，请重试。".to_owned())?;
        // Save the grant before publishing its credential. A failed export
        // leaves an unused revocable grant, never an unregistered secret file.
        let dto = ClientDto::from(&grant);
        clients.push(grant);
        registry.persist(clients)?;
        output.persist_noclobber(destination).map_err(|_| {
            "连接配置未导出（已有文件不会覆盖）。请撤销刚创建的客户端后重试。".to_owned()
        })?;
        Ok(Some(dto))
    })
    .await
}

#[tauri::command]
pub(crate) async fn revoke_mcp_client(
    runtime: TauriState<'_, crate::mcp::McpRuntime>,
    client_id: String,
) -> Result<(), String> {
    diagnostics::command_lifecycle_async("revoke_mcp_client", Fields::default(), async {
        let _mutation = runtime.access.mutations.lock().await;
        let clients = runtime
            .access
            .clients()?
            .as_ref()
            .unwrap()
            .iter()
            .filter(|client| client.id != client_id)
            .cloned()
            .collect();
        runtime.access.persist(clients)?;
        if let Ok(mut sessions) = runtime.access.sessions.lock() {
            sessions.retain(|_, owner| owner != &client_id);
        }
        Ok(())
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grant(id: &str, token: &str) -> ClientGrant {
        ClientGrant {
            id: id.to_owned(),
            name: "Test client".to_owned(),
            account_id: "account-a".to_owned(),
            permissions: Permissions::default(),
            token_hash: format!("{:x}", Sha256::digest(token.as_bytes())),
            source_root: None,
            download_root: None,
        }
    }

    #[tokio::test]
    async fn streamable_http_preserves_authenticated_identity_through_tool_dispatch() {
        use rmcp::{
            ServerHandler,
            model::{
                CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock,
                ServerCapabilities, ServerInfo,
            },
            transport::streamable_http_server::{
                StreamableHttpServerConfig, StreamableHttpService,
                session::local::LocalSessionManager,
            },
        };
        #[derive(Clone)]
        struct Probe;
        impl ServerHandler for Probe {
            fn get_info(&self) -> ServerInfo {
                ServerInfo::new(ServerCapabilities::builder().enable_tools().build())
            }
            async fn call_tool(
                &self,
                _: CallToolRequestParams,
                context: rmcp::service::RequestContext<rmcp::RoleServer>,
            ) -> Result<CallToolResponse, rmcp::ErrorData> {
                let id = client_from_context(&context)
                    .map_err(|error| rmcp::ErrorData::invalid_request(error, None))?;
                Ok(CallToolResult::success(vec![ContentBlock::text(id)]).into())
            }
        }
        let token = "a".repeat(64);
        let registry = Arc::new(AccessRegistry {
            clients: Mutex::new(Some(vec![grant("synthetic-client", &token)])),
            ..Default::default()
        });
        let service: StreamableHttpService<Probe, LocalSessionManager> = StreamableHttpService::new(
            || Ok(Probe),
            Default::default(),
            StreamableHttpServerConfig::default().with_sse_keep_alive(None),
        );
        let router = axum::Router::new().nest_service("/mcp", service).layer(
            axum::middleware::from_fn_with_state(registry, authenticate_request),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}/mcp", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });
        let client = reqwest::Client::builder()
            .no_proxy()
            .timeout(std::time::Duration::from_secs(5))
            .build()
            .unwrap();
        let post = || {
            client
                .post(&endpoint)
                .bearer_auth(&token)
                .header("Accept", "application/json, text/event-stream")
        };
        let initialized = post().json(&json!({"jsonrpc":"2.0", "id":1, "method":"initialize", "params":{
            "protocolVersion":"2025-03-26", "capabilities":{}, "clientInfo":{"name":"synthetic-test", "version":"1"}
        }})).send().await.unwrap();
        assert!(initialized.status().is_success());
        let session = initialized
            .headers()
            .get("mcp-session-id")
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned();
        let notified = post()
            .header("mcp-session-id", &session)
            .json(&json!({"jsonrpc":"2.0", "method":"notifications/initialized"}))
            .send()
            .await
            .unwrap();
        assert!(notified.status().is_success());
        let called = post()
            .header("mcp-session-id", &session)
            .json(&json!({"jsonrpc":"2.0", "id":2,
            "method":"tools/call", "params":{"name":"probe", "arguments":{}}}))
            .send()
            .await
            .unwrap();
        assert!(called.status().is_success());
        assert!(called.text().await.unwrap().contains("synthetic-client"));
        server.abort();
    }

    #[test]
    fn failed_persistence_preserves_the_previous_authorization() {
        let token = "a".repeat(64);
        let registry = AccessRegistry {
            clients: Mutex::new(Some(vec![grant("client-a", &token)])),
            ..Default::default()
        };
        assert!(
            registry
                .persist_with(Vec::new(), |_| Err(STORE_ERROR.to_owned()))
                .is_err()
        );
        assert!(
            registry
                .authenticate(Some(&format!("Bearer {token}")))
                .is_ok()
        );
        registry.persist_with(Vec::new(), |_| Ok(())).unwrap();
        assert!(
            registry
                .authenticate(Some(&format!("Bearer {token}")))
                .is_err()
        );
    }

    #[test]
    fn missing_invalid_and_revoked_credentials_fail_closed() {
        let token = "a".repeat(64);
        let registry = AccessRegistry {
            clients: Mutex::new(Some(vec![grant("client-a", &token)])),
            ..Default::default()
        };
        assert!(registry.authenticate(None).is_err());
        assert!(registry.authenticate(Some("Bearer invalid")).is_err());
        assert!(
            registry
                .authenticate(Some(&format!("Bearer {}", "b".repeat(64))))
                .is_err()
        );
        assert_eq!(
            registry
                .authenticate(Some(&format!("Bearer {token}")))
                .unwrap()
                .id,
            "client-a"
        );
        registry.clients.lock().unwrap().as_mut().unwrap().clear();
        assert!(
            registry
                .authenticate(Some(&format!("Bearer {token}")))
                .is_err()
        );
    }

    #[test]
    fn each_tool_requires_its_own_authority_and_the_granted_account() {
        let mut grant = grant("client-a", &"a".repeat(64));
        let mut arguments = json!({"account_id": "account-a"})
            .as_object()
            .unwrap()
            .clone();
        for name in ["get_message", "index_message_bodies", "sync_mail"] {
            assert!(authorize_tool(&grant, name, &mut arguments).is_ok());
        }
        for name in [
            "set_message_read",
            "move_message_to_trash",
            "create_draft",
            "send_draft",
            "download_attachment",
            "add_draft_attachments",
            "unknown",
        ] {
            assert!(
                authorize_tool(&grant, name, &mut arguments).is_err(),
                "{name}"
            );
        }
        grant.permissions.drafts = true;
        assert!(authorize_tool(&grant, "create_draft", &mut arguments).is_ok());
        assert!(authorize_tool(&grant, "send_draft", &mut arguments).is_err());
        grant.permissions.send = true;
        assert!(authorize_tool(&grant, "send_draft", &mut arguments).is_ok());
        arguments.insert("account_id".to_owned(), json!("account-b"));
        assert!(authorize_tool(&grant, "get_message", &mut arguments).is_err());
        assert!(authorize_tool(&grant, "send_draft", &mut arguments).is_err());
        let mut search = Map::new();
        authorize_tool(&grant, "search_messages", &mut search).unwrap();
        assert_eq!(search["account_ids"], json!(["account-a"]));
        search.insert("account_ids".to_owned(), json!(["account-a", "account-b"]));
        assert!(authorize_tool(&grant, "search_messages", &mut search).is_err());
    }

    #[test]
    fn selected_directories_reject_traversal_and_unselected_sources() {
        let temp = tempfile::tempdir().unwrap();
        let allowed = temp.path().join("allowed");
        let outside = temp.path().join("outside");
        std::fs::create_dir(&allowed).unwrap();
        std::fs::create_dir(&outside).unwrap();
        let root = allowed.canonicalize().unwrap();
        let allowed_file = allowed.join("safe.txt");
        let outside_file = outside.join("private.txt");
        std::fs::write(&allowed_file, "synthetic content").unwrap();
        std::fs::write(&outside_file, "synthetic content").unwrap();
        assert!(authorized_source(Some(&root), &allowed_file).is_ok());
        assert!(authorized_source(None, &allowed_file).is_err());
        assert!(authorized_source(Some(&root), &outside_file).is_err());
        assert!(authorized_source(Some(&root), &allowed.join("../outside/private.txt")).is_err());
        assert!(authorized_destination(Some(&root), &allowed.join("new.txt")).is_ok());
        assert!(authorized_destination(Some(&root), &allowed.join("../outside/new.txt")).is_err());
        assert!(authorized_destination(Some(&root), Path::new("relative.txt")).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn directory_permissions_do_not_follow_links_outside_the_selected_root() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("allowed");
        let outside = temp.path().join("outside");
        std::fs::create_dir(&root).unwrap();
        std::fs::create_dir(&outside).unwrap();
        std::fs::write(outside.join("file.txt"), "synthetic content").unwrap();
        std::os::unix::fs::symlink(&outside, root.join("link")).unwrap();
        let root = root.canonicalize().unwrap();
        assert!(authorized_source(Some(&root), &root.join("link/file.txt")).is_err());
        assert!(authorized_destination(Some(&root), &root.join("link/new.txt")).is_err());
    }

    #[test]
    fn frontend_metadata_never_contains_tokens_or_selected_paths() {
        let mut grant = grant("client-a", &"a".repeat(64));
        grant.source_root = Some(PathBuf::from("private-source-root"));
        let value = serde_json::to_value(ClientDto::from(&grant)).unwrap();
        assert!(value.get("token_hash").is_none());
        assert!(value.get("source_root").is_none());
        assert!(!value.to_string().contains("private-source-root"));
        assert_eq!(value["attachmentImportAllowed"], true);
    }

    #[tokio::test]
    async fn http_boundary_requires_auth_and_binds_sessions_to_clients() {
        use axum::{Router, routing::post};
        let token_a = "a".repeat(64);
        let token_b = "b".repeat(64);
        let registry = Arc::new(AccessRegistry {
            clients: Mutex::new(Some(vec![grant("a", &token_a), grant("b", &token_b)])),
            ..Default::default()
        });
        let router = Router::new()
            .route(
                "/mcp",
                post(|request: Request| async move {
                    assert!(!request.headers().contains_key(header::AUTHORIZATION));
                    assert!(request.extensions().get::<AuthenticatedClient>().is_some());
                    ([("mcp-session-id", "synthetic-session")], "ok")
                }),
            )
            .layer(axum::middleware::from_fn_with_state(
                registry.clone(),
                authenticate_request,
            ));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}/mcp", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });
        let client = reqwest::Client::builder()
            .no_proxy()
            .timeout(std::time::Duration::from_secs(3))
            .build()
            .unwrap();
        assert_eq!(client.post(&endpoint).send().await.unwrap().status(), 401);
        assert_eq!(
            client
                .post(&endpoint)
                .bearer_auth(&token_a)
                .header("Origin", "http://mine-mail.invalid")
                .send()
                .await
                .unwrap()
                .status(),
            403
        );
        assert_eq!(
            client
                .post(&endpoint)
                .bearer_auth(&token_a)
                .send()
                .await
                .unwrap()
                .status(),
            200
        );
        assert_eq!(
            client
                .post(&endpoint)
                .bearer_auth(&token_b)
                .header("mcp-session-id", "synthetic-session")
                .send()
                .await
                .unwrap()
                .status(),
            403
        );
        assert_eq!(
            client
                .post(&endpoint)
                .bearer_auth(&token_a)
                .header("mcp-session-id", "synthetic-session")
                .send()
                .await
                .unwrap()
                .status(),
            200
        );
        registry.clients.lock().unwrap().as_mut().unwrap().clear();
        assert_eq!(
            client
                .post(&endpoint)
                .bearer_auth(&token_a)
                .header("mcp-session-id", "synthetic-session")
                .send()
                .await
                .unwrap()
                .status(),
            401
        );
        server.abort();
    }
}
