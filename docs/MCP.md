# Mine Mail MCP

Mine Mail exposes a local Streamable HTTP MCP server for paired agents:

```text
http://127.0.0.1:46321/mcp
```

This document is the setup guide for Codex, ChatGPT Desktop, Claude Code,
OpenClaw, and Hermes.

## Pairing

1. Start the full desktop application; the browser demo does not host MCP.
2. Open **设置 → Agent 配置 → 开启 MCP** and confirm.
3. Name the client, choose one account and its permissions, then select
   **配对并导出连接配置**. Attachment grants prompt for a directory.
4. Save a new connection descriptor file using the system dialog. Its
   `url` and `headers.Authorization` fields configure the agent connection.
5. Keep Mine Mail open or in the tray. Fully exiting stops MCP.

Every request, including discovery, requires the client's Bearer token. Keep the
exported descriptor private. Rust generates the token and writes the file directly;
React receives only safe client metadata. Grant records and token hashes live in
the OS credential store. Unreadable authorization fails closed. A token grants
capabilities to whoever holds it; it is not process identity.

Existing tokenless connections must pair again. Legacy global information/send
settings no longer grant access. The master switch preserves grants when off.
**撤销** invalidates a client's token and sessions; already-started operations
may finish. To change permissions or account, revoke and pair again. Failed export
may leave an unused grant visible for revocation. Existing files are not overwritten.

The server binds only to loopback, rejects browser Origin requests, checks Host,
and bounds request sizes and concurrent tool calls. Credentials and raw RFC822
are never returned.

## Agent configuration contract

When configuring Mine Mail on behalf of a user:

1. Read this file and detect the current client and operating system.
2. Inspect the existing `mine-mail` connection; preserve unrelated settings
   and avoid duplicate entries.
3. Use the user-selected exported descriptor. Merge its URL and Authorization
   header using the installed client's HTTP configuration schema. Never print,
   log, commit, or pass the token in command-line arguments. If no paired
   descriptor exists, the user must pair a client in Mine Mail first.
4. Reload the client and verify initialization and tool discovery only. Setup
   must not read, mutate, draft, download, or send mail.
5. If discovery fails, check that Mine Mail is running, MCP is enabled, port
   `46321` is available, the Authorization header is present, and the grant has
   not been revoked. URL-only configuration receives HTTP 401.

## Client configuration

The exported JSON is a connection descriptor, not a replacement for a client's
entire configuration. Copy its URL into the HTTP server entry and its
`Authorization` value into the client's request-header setting. Use the schema
supported by the installed client version and preserve unrelated entries.

For Codex and ChatGPT Desktop, inspect `mine-mail` in `~/.codex/config.toml`.
For Claude Code and OpenClaw, inspect their existing named MCP connection.
For Hermes, preserve `mcp_servers` in `~/.hermes/config.yaml`.
On Windows, `~` means `%USERPROFILE%`. Reload or restart the client after saving.

Client references: [Codex](https://learn.chatgpt.com/docs/extend/mcp),
[Claude Code](https://code.claude.com/docs/en/mcp),
[OpenClaw](https://docs.openclaw.ai/cli/mcp),
[Hermes](https://github.com/NousResearch/hermes-agent/blob/main/website/docs/user-guide/features/mcp.md).

## Permissions and tools

Each client accesses exactly one account and defaults to reading only. Discovery
lists supported tools; execution rechecks the current grant after waiting for
concurrency capacity. Omitting account filters never widens access.

### 读取邮件（基础授权）

- `list_accounts` — return only the authorized account's safe identity and ID.
- `sync_mail` — synchronize recent Inbox and Sent data, without uploading drafts.
- `search_messages` — search synchronized metadata and cached complete bodies.
- `index_message_bodies` — hydrate synchronized bodies in bounded batches.
- `get_message` — return bounded plain text and attachment metadata, without
  HTML or raw RFC822.

### 整理邮件（单独授权）

- `set_message_read`, `set_message_starred` — queue read/star changes.
- `archive_message`, `move_message_to_inbox`, `move_message_to_trash` — queue
  reversible organization. Permanent deletion is not exposed.

### 管理草稿（单独授权）

- `list_drafts`, `get_draft`, `create_draft`, `update_draft`, `delete_draft` —
  manage versioned drafts. Stale writes create conflict copies; stale deletion
  cannot remove a newer version.
- `remove_draft_attachment`, `create_reply_draft`, `create_forward_draft` —
  manage draft content. Draft permission alone never permits sending.

### 发送邮件（单独授权，需同时允许管理草稿）

- `send_draft` — send one exact reviewed version to an exact confirmed recipient
  list. Unknown SMTP delivery is never automatically retried.

### 附件目录（单独授权）

- `download_attachment` requires a destination inside the selected download
  directory. Existing files are not overwritten.
- `add_draft_attachments` requires draft permission and sources inside the
  selected import directory. Rust canonicalizes paths and rejects traversal and
  links outside the grant. No directory permission means no file access.

Every tool uses the granted stable account ID, never the active UI account.
Selected paths remain Rust-only; subsequent access to downloaded files also
depends on the agent client's own file permissions. Directory grants are not a
sandbox against another local process concurrently replacing files.
