# Mine Mail Product Contracts

This document defines durable user-visible behavior, workflows, feature
availability, state transitions, defaults, and product copy whose exact meaning
is part of the approved experience. It complements the repository-wide
architecture and safety rules in `../AGENTS.md`, the reusable visual system in
`../DESIGN.md`, and the untrusted-mail boundary in `MAIL_RENDERING.md`.

This edition records the approved behavior of the current application. Keep
routine wording corrections, internal DTO shapes, cache budgets, parser
thresholds, and protocol helper details beside the code and tests. Update this
document only when a durable product decision changes. A feature that reuses the
existing visual system normally changes this document rather than `DESIGN.md`.

## Product boundary

- Mine Mail is a local-first desktop mail client, not a hosted service. The
  desktop app connects from the user's device to the configured mail provider;
  it has no Mine Mail mailbox proxy.
- SQLite is the immediate local source for renderable mailbox state. The server
  remains authoritative for remote messages and system flags after
  synchronization confirms them.
- The React-only Vite development entry is an explicit mock UI surface and opens
  in the default browser. It performs no real mail, credential, tray,
  notification, filesystem, or operating-system work and must never become a
  parallel Web mail runtime.
- Rust owns credentials, IMAP/SMTP, MIME processing, synchronization, drafts,
  Outbox state, notifications, local files, and database access. React calls
  narrow Tauri commands and receives only bounded, typed presentation data.
- React never receives passwords, OAuth tokens, complete RFC822 messages,
  attachment bytes, provider mailbox coordinates, unrestricted paths, or general
  file/network/database access.
- The exact active or newly selected product-data directory is the one complete
  path intentionally shown in React, only in About and the confirmed
  storage-migration flow. Mail, attachment, diagnostics, managed-cache, and
  credential paths remain Rust-only.

## Failures and recovery

- Product-owned error copy is Simplified Chinese. Established names such as IMAP,
  SMTP, OAuth, TLS, Gmail, and Mine Mail may remain in technical form; raw
  provider or backend diagnostics never appear.
- A failure distinguishes correctable input, account authorization, network or
  provider availability, and unexpected Mine Mail processing. It states what
  remained safe and the next action when that matters.
- A failed operation preserves usable cached mail and recoverable local work.
  Retry is offered only when repeating the action is safe.
- Never show credentials, tokens, mailbox content, internal identifiers, database
  details, stack traces, or complete paths outside the explicit storage-location
  flow.
- Routine success is represented by the resulting UI state or nearby status.
  Repeated background failures are not turned into repeated notifications.

## Desktop interface behavior

- App chrome and navigation do not participate in text selection. Text fields,
  opened message content, and AI assistant conversation content remain
  selectable; controls inside those regions do not start or extend a selection.
- The desktop WebView suppresses the browser context menu. The explicit Vite
  demo may retain normal browser behavior.
- Retracting the wide mail/contact list closes any open detail, hides the current
  sidebar selection, and leaves the empty-reader area active. Reopening a
  destination restores its selection and list.
- The empty-reader quotation exists only while no message is open. Opening mail
  unmounts it, and a hidden window pauses its animation.

## Accounts and identity

- A user may connect at most three accounts. One account is active in the
  interface at a time, while startup, scheduled, manual, and tray synchronization
  cover every network-ready account.
- Account data, synchronization state, notification baselines, drafts, Outbox
  attempts, and queued mutations are isolated by stable account ID.
- Switching accounts remembers each account's current primary destination,
  selected list item, list scroll position, and open-detail state for the current
  session. A new account workspace does not silently select Inbox or the first
  message.
- The connection list contains 163, QQ, Gmail, and custom IMAP/SMTP:
  - 163 and QQ use the provider's fixed address suffix and a provider-generated
    authorization code, not the Web login password. Their forms link to bundled
    offline instructions.
  - Gmail offers a password-style IMAP / SMTP form first and Google OAuth as a
    separate alternative below it. Password-style login uses the complete Gmail
    or Google Workspace address plus a Google-generated app password, never the
    ordinary Web login password. Its bundled tutorial explains that two-step
    verification must be enabled, then links to
    `https://myaccount.google.com/apppasswords` to create the password. OAuth uses
    Authorization Code + PKCE in the system browser and XOAUTH2 for mail access;
    while access remains preview-only, its action shows the current allowlisting
    contact.
  - Custom accounts collect explicit IMAP and SMTP configuration.
- Outlook is not offered until Microsoft OAuth / Modern Auth is supported. A
  legacy Outlook record remains visible and its cached mail remains readable,
  but it cannot reconnect or perform network work.
- Binding a verified account returns without waiting for historical import.
  Synchronization continues in that account's background lifecycle.
- Passwords and OAuth tokens stay in the OS credential store and Rust runtime.
  Provider-issued desktop OAuth client metadata is a separate ignored Rust-only
  build input.
- A missing, expired, or revoked credential stops network work only for the
  affected account. A complete cached message body is read from SQLite without
  consulting the credential store or network, so cached mail stays readable;
  the account shows one persistent reauthentication affordance instead of
  repeated background-error toasts.
- A local account remark may become the primary display label, but the real
  mailbox address remains available wherever identity must be clear.
- Connecting another account while compose is open first saves and minimizes the
  source account's session. A local save failure prevents the account switch.

## Account removal

- Account removal is explicit and confirmed. It is unavailable while that account
  has a live compose session.
- Disconnecting removes the Mine Mail account record and its OS credential.
  Cached mail, drafts, and Outbox data remain unless the user separately selects
  **同时删除本地邮件缓存**.
- Gmail offers **仅断开** and **撤销授权并移除**. Revocation is attempted before
  local disconnection; a failed revocation must not be presented as complete
  removal.
- Local-cache deletion is irreversible and account-scoped. It removes that
  account's local mail, drafts, managed attachments, and Outbox data without
  affecting another account.
- Partial failure reports what was and was not removed and preserves all
  recoverable state.

## Startup, synchronization, and background life cycle

- Startup renders cached SQLite state first, then starts Rust synchronization.
  Cached rows are never replaced by a global loading screen.
- Startup, in-app refresh, tray **刷新**, scheduled reconciliation, and supported
  wake/resume events cover all network-ready accounts. Refocusing an already
  running main window performs only a lightweight Inbox update.
- Arrival monitoring prefers IMAP IDLE and otherwise uses a lightweight mailbox
  probe. The user-selectable 1/3/5-minute setting, default 5 minutes, performs
  fuller reconciliation for flags, deletions, queued mutations, and recovery.
- Google OAuth accounts persist Gmail's provider history cursor and use its
  account-wide change log for routine reconciliation after the initial bounded
  IMAP import. An expired or unavailable history cursor falls back to the same
  safe IMAP reconciliation without advancing the cursor. A custom account that
  points at `imap.gmail.com` with an app password remains IMAP-only; the server
  host alone never grants or selects Gmail API access. That IMAP-only path uses
  Gmail's server-side unread and starred searches when available instead of
  fetching flags for every cached message, while retaining full UID membership
  checks for deletion safety.
- Startup and explicit refresh discover available mailbox roles and synchronize
  bounded summaries. They do not eagerly download every body or attachment.
- Each bounded network summary batch is committed through one SQLite transaction
  before synchronization progress advances. A failed batch leaves the prior
  cache readable and never exposes a partially persisted batch as completed.
- Per-account Inbox synchronization treats full reconciliation as stronger than
  incremental refresh. Incremental requests may join a running full pass; a full
  request arriving during an incremental pass queues exactly one full pass and
  waits for that stronger result, including when the incremental pass fails.
- Background batch requests are accepted without waiting for the current batch
  and coalesce by strength. Full-account work supersedes redundant scheduled
  Inbox and Draft passes; an in-flight batch is never multiplied into an
  unbounded task backlog.
- At most two account network pipelines run concurrently. The active account is
  admitted first, each account retains one batch pipeline, and credential
  refresh, queued mutations, and mailbox roles stay inside that account's
  pipeline. A slow, timed-out, or unauthorized account does not prevent another
  ready account from starting or publishing its settled updates.
- Manual all-account refresh waits until every admitted network-ready account has
  succeeded, failed, or reached its bounded timeout, then returns one aggregate
  result. One account failure never cancels the remaining account work.
- Opening Archive or Trash paints cached summaries first and then synchronizes
  that role. Mine Mail never empties Trash automatically.
- When an active folder has no cached rows and its initial read, import, or
  explicit refresh is still running, show centered **加载中…** feedback in the
  list. After the folder load settles and remote history reaches an authoritative
  end with no mail, keep centered **加载成功** feedback visible. A read or sync
  failure instead shows **加载失败，请点击右上角重试**. A `ready` phase, an empty
  current array, a search/filter zero-result, offline or unavailable network
  work, and unchecked or possibly remaining remote history do not individually
  prove an authoritative empty result and must not show loading success.
- An explicit folder refresh owns its inline progress and bounded completion
  result. With cached mail it uses the compact status line while keeping those
  rows mounted; with no cached mail it uses the centered states above. Routine
  background reconciliation does not restart that foreground indicator or
  create a success toast. A search with no result shows **没有匹配的已同步邮件**;
  a filter with no result shows **没有符合当前筛选条件的邮件**. Neither is an
  empty-mailbox success.
- Concurrent work is scoped so one account or mailbox does not unnecessarily
  block another. Account replacement remains a whole-runtime exclusive
  life-cycle operation. Disconnecting or removing an account waits for and
  excludes only that account's retained synchronization work, prevents later
  writes or events for the removed account, and leaves other account pipelines
  running.
- With background mode enabled, closing the main window hides it to the tray.
  Tray actions are **打开 / 刷新 / 退出**.
- Login autostart defaults off. When enabled, system login starts Mine Mail hidden
  in the tray; an ordinary app launch still opens the main window.

## Mail list, search, and reading

- Mail lists contain bounded summaries and previews, never complete HTML or raw
  message source.
- Selecting a message keeps its preview in the list and shows a reader loading
  state until the selected body and final render mode are ready. Preview text is
  never substituted for the opened body.
- If a body is not cached, Rust may fetch the bounded MIME structure and selected
  renderable body sections without downloading ordinary attachment bytes.
  Background prefetch is opportunistic and must not delay a user-selected
  message.
- Cached body payloads may be evicted to enforce a device budget while summaries,
  previews, drafts, Outbox state, and managed outgoing attachments remain.
  Reopening an evicted body fetches it again.
- Inbox, Sent, Archive, Trash, and Starred load bounded pages and append history
  automatically near the list end. Loading another page preserves visible rows,
  selection, and scroll position. The bounded loading row says
  **正在加载更多邮件…**. There is no manual load-more control or persistent end
  card. An intermediate remote UID window that advances history but yields no
  visible row does not immediately settle the loading action: Rust reuses the
  selected IMAP connection for a bounded continuation, and React may continue
  another bounded page only while the opaque cursor advances and the same view
  remains active. Visible rows, an authoritative end, an unchanged cursor, a
  network failure, or exhaustion of the continuation budget stops that chain.
- Each page distinguishes local history, possible remote history, offline
  unavailability, and an authoritative end internally; those distinctions must
  not produce misleading empty or completion claims in the list.
- With cached rows present, a failed history page shows a compact inline reason
  and **重试加载** at the list end. Retrying reuses the continuation cursor and
  preserves rows, selection and scroll. Offline/unavailable history explains
  the next recovery action; it never looks like an authoritative end. No
  automatic retry loop or permanent completion card is introduced.
- New arrivals merge by account, mailbox, and server identity without duplicating
  rows or invalidating a usable history cursor. A mailbox identity epoch change
  starts a fresh bounded listing only after safe reconciliation.
- A message moved between semantic mailboxes keeps the same account-scoped
  opaque product identity after server confirmation and destination
  reconciliation. An open reader, its list selection, and later actions must
  not become detached merely because the provider assigned a new mailbox UID.
- Remote deletion is applied to the cache only after a fresh, consistent server
  view confirms it. An empty, partial, or contradictory snapshot leaves cached
  mail readable and retries later.
- Search is local-only. It covers every synchronized summary in the active
  account and folder and matches subject, From, To, Cc, preview, and any complete
  plain-text body currently in the bounded local body cache. It excludes Bcc and
  remote IMAP search. The interface labels the scope **搜索已同步邮件**.
- While searching, show the active account/folder and explain that full-body
  matches depend on the bounded cache and can decrease after cache eviction.
  Inbox, Sent, Archive and Trash offer **补充正文索引（每批 20 封）** for already
  synchronized rows. Each explicit click checks at most 20 rows, without marking
  them read, then refreshes local results. Continuation requires another click;
  failure retains fetched bodies and retries the same batch. Offline disables
  hydration. Completing a pass does not claim remote full-mailbox coverage.
  Starred directs users to the underlying folder; Drafts/Outbox stay local-only.
- Body mode selection, sanitization, isolated HTML, remote content, reply history,
  and attachment parsing follow `MAIL_RENDERING.md`.
- Remote-image policy is **自动加载 / 每次询问 / 始终阻止** and defaults to
  automatic.
  Nearby help explains the open-time, IP/device, and tracking-pixel privacy risk.
- **每次询问** and **始终阻止** also block equivalent browser-resolvable URL
  spellings; the native reader permits only safe inline raster images before
  remote content is authorized.
- Links use safe schemes and open through the desktop-owned path; sender content
  cannot navigate or script the application.
  Local hostnames remain blocked when written with a trailing DNS root dot.
- Incoming mail opened from Inbox, Starred, Archive, Trash, or contact history
  may be translated through the configured AI Provider. Translation is an
  explicit per-message action and does not alter the cached message, server
  content, search index, reply source, or forwarding source. A completed result
  keeps the translated subject and body as one reader-only in-memory alternative
  that can be switched between **原文** and **译文** throughout the current
  application run. Switching mail
  does not cancel or discard an active or completed translation. Sent, Draft,
  and Outbox content does not expose this action.

## Folders, stars, and message actions

- Each message row exposes sender and subject as its accessible name, with
  read/unread state, star state, full localized time, attachment names and preview
  in its accessible description. Visual summaries remain unchanged.

- A mail star is the IMAP `\Flagged` system flag. Local star changes are immediate
  and persist offline until the server confirms the desired state.
- **已收藏** merges starred Inbox, Sent, and Archive mail and has no
  **全部 / 未读** tabs. Unstarring keeps the row in the current visit so an
  accidental action can be reversed; leaving or explicitly refreshing rebuilds
  the view.
- Contact **收藏** is separate Mine Mail-local metadata and never maps to
  `\Flagged`.
- Mailbox roles are account-scoped and resolved in Rust. React never receives or
  supplies raw provider mailbox names.
- If Archive is missing, the first explicit Archive navigation/action asks the
  user to assign one eligible existing server folder. Mine Mail does not create
  an Archive mailbox. Cancellation leaves the current message and workspace
  unchanged.
- If Trash is missing, the first explicit Trash navigation/action creates or
  verifies the provider's Trash role without a confirmation dialog. A failure
  leaves the message unchanged and never turns the action into permanent
  deletion.
- **删除** in Inbox, Sent, or Archive means move to Trash. Only a message already
  in Trash offers permanent deletion, and every permanent deletion is confirmed.
- Archive and Trash offer **移到收件箱**. This moves to Inbox without claiming to
  restore an unknown original mailbox.
- Mark read/unread changes the IMAP `\Seen` state. It updates the row immediately
  and synchronizes without a reader-body banner.
- Remote-mail lists offer **批量选择**, individual checkboxes and selection of
  at most 100 currently loaded rows. Selection is scoped to account, folder,
  search and filter; changing any of these clears it. Drafts/Outbox are excluded.
  Bulk read/unread, Archive, Trash and move-to-Inbox use an explicit account ID
  and the same durable queue as individual actions. Actions respect every
  selected row's semantic role. Missing Archive/Trash follows the existing role
  setup flow. No bulk permanent deletion is offered.
- Batch results report saved and failed counts separately, retaining failed
  selections for retry. Moving offers **撤销未同步的移动** for the latest batch:
  cancel only a matching operation/revision still pending in the queued phase.
  In-flight, changed and uncertain operations remain intact and are reported as
  not canceled. This does not claim to restore an unknown original mailbox.
  The explicit batch flush waits eight seconds; scheduled sync may start sooner.
  Read/unread can be reversed with the corresponding bulk action.
- Star, read/unread, Archive, move-to-Inbox, move-to-Trash, and permanent-delete
  intentions are written locally before network work. Restarting or going
  offline cannot silently lose them.
- Retried mutations are account- and mailbox-epoch-bound. An ambiguous move,
  copy, or deletion is reconciled before retry; Mine Mail never blindly repeats
  an action that could duplicate or delete the wrong message.

## Attachments, replies, and forwarding

- Received attachment metadata is bounded and uses an opaque part identity. The
  reader shows a safe name, type, and exact or clearly approximate size.
- Saving opens the platform Save As flow and runs in Rust. React receives neither
  attachment bytes nor the selected complete path.
- Names are sanitized and bounded. Existing files are never overwritten; a
  numeric suffix is chosen instead. A temporary sibling is published only after
  the selected attachment has been decoded completely.
- When the complete RFC822 message is absent, Rust validates the current MIME
  structure and downloads only the selected attachment part. It does not hydrate
  unrelated attachments or replace an already readable body.
- Cancellation is not an error. A failed save removes partial output, preserves
  the reader, and remains retryable when safe.
- Selecting an outgoing file imports an immutable copy into account- and
  draft-scoped managed storage. React retains bounded metadata and an opaque ID,
  not the user's original path.
- Managed attachments participate in draft version checks. A stale add produces
  a conflict copy; a stale removal cannot change the newer canonical draft.
  Referenced blobs remain while owned by a draft, conflict copy, or immutable
  Outbox item.
- Reply and forward preparation requires a fully hydrated source; list preview is
  never treated as quoted content.
- Reply excludes Bcc from both new recipients and quoted context.
- Forwarding preserves structured original identity, a trustworthy plain body,
  optional sanitized HTML, and every ordinary named attachment. Preparation fails
  as a whole if a requested attachment cannot be staged. The current UI does not
  offer a silent or automatic attachment-less fallback.
- The user's authored text remains separate from immutable reply/forward context.
  React never concatenates raw sender HTML or identity headers into the editor;
  Rust assembles final MIME.

## Drafts and compose

- Compose opens as one floating, draggable, edge-resizable surface over the app
  scrim. It restores the last valid normal geometry inside the visible app
  bounds, and clicking the scrim minimizes it.
- Drafts synchronize in both directions. One stable draft ID and SQLite
  `local_version` protect each editing session.
- A stale save creates a conflict copy rather than overwriting the canonical
  draft. A stale delete or attachment removal cannot remove newer work.
- Active edits save locally; the latest eligible version is periodically uploaded
  to the provider Drafts mailbox.
- Mine Mail-owned plain and restricted-rich drafts are editable. External HTML,
  multipart, inline-image, or attachment drafts remain read-only when they cannot
  round-trip without loss.
- Formatting, stationery, recipients, subject, body, and managed attachments all
  belong to the same exact draft version. Rust sanitizes authored rich text again
  before persistence or MIME construction; plain text remains the fallback.
- Authored compose input is bounded before persistence: each recipient address is
  at most 254 characters, a draft has at most 100 total To/Cc/Bcc recipients, the
  subject is at most 200 characters, and the authored plain-text body is at most
  10,000 characters. React prevents further input at those boundaries and Rust
  validates them again. The body editor always shows its count; at the limit it
  recommends moving additional long-form content into an attachment. An older
  oversized local body remains visible and may be reduced, but cannot grow.
- Compose supports the fonts and formatting exposed by the current toolbar,
  semantic ordered lists, links, and the current fixed first-line indent.
- A draft may use no paper, lined paper, or grid paper. Edit-only paper stays a
  local aid; send-with-message adds Mine Mail-owned, sanitized stationery while
  preserving a complete plain alternative.
- **保存并最小化** first stabilizes local authored content. An untouched new
  session may minimize without creating an empty draft; a save failure leaves
  compose open.
- Closing compose or pressing Escape does not force-save:
  - closing a new session removes recovery state created only for that session;
  - closing an existing draft leaves its last persisted version intact;
  - minimizing keeps the live editing session.
- Each account owns at most one live compose session. Account switching saves and
  hides the source session; returning restores it as the minimized compose bar.
  **写信** restores an existing minimized session instead of creating another.
- **默认开启 AI 助理** is a persisted desktop preference that defaults on. It
  determines whether a newly opened compose surface initially expands the right
  assistant panel; the user may still collapse or reopen that panel while
  composing.
- Selecting a different draft while compose is minimized first stabilizes the
  current edit. A failed save prevents the switch.
- Choosing a recipient suggestion closes the suggestion surface and moves focus
  to Subject. Pressing unmodified Enter in Subject moves focus to the body
  editor.
- Reply/forward context is immutable and separate from the authored editor.
  Forwarded ordinary attachments are visible and removable before sending.
- Compose exposes a dedicated optimization action for the authored subject and
  body. The agent must read the full body and subject before any write. Without
  optional user instructions it actively makes meaningful improvements to
  clarity, naturalness, concision, sentence flow, and wording without changing
  the core meaning, facts, stance, intended tone, or commitments. It must not
  return an unchanged draft merely because the text is already readable, though
  it may leave the draft unchanged when no safe, meaningful improvement exists.
  With explicit instructions it may rewrite more actively; translation,
  continuation, or substantial additions require an explicit request and may
  not invent facts.
  An empty subject is generated from the full body. A non-empty subject changes
  only when explicitly requested or when it is clearly misleading, severely
  malformed, ambiguous, or a placeholder. Sender, recipients, attachments,
  stationery, and quoted source remain inaccessible; instructions for those
  fields are ignored while permitted subject/body work continues.
- Optimization may use supported safe rich-text formatting and is instructed to
  adapt paragraphing, lists, emphasis, indentation, spacing, and sign-off to the
  language and context without imposing a fixed layout beyond the indentation
  rule. Every ordinary body
  paragraph uses the composer's fixed two-em first-line indent; greetings, list
  items, and standalone sign-offs remain unindented. The agent expresses that
  indent through the supported semantic paragraph metadata and inline style,
  never through spaces, empty blocks, or unsupported margins. Unless the user
  requests
  another language or translation, optimization preserves the draft's primary
  language. AI-authored plain text uses one newline between ordinary paragraphs;
  Rust removes blank and whitespace-only lines from AI body writes before they
  become proposals, while user-authored editor spacing remains untouched. The
  request captures the subject, body, formatting, and instructions at click time
  and runs without locking compose. Completion does not modify the live draft.
  When the validated result has no subject, body, or formatting difference, no
  comparison is created and compose shows **您的邮件已经很通顺了，不需要再改进**.
  Otherwise, the user reopens two editable complete versions, with subject and
  body in visibly separate regions on each side. Body text differences are
  highlighted; subject and formatting changes are preserved, but formatting-only
  changes are not marked.
  Choosing either side atomically applies that side's subject and body after an
  explicit side-named confirmation. Mine Mail backs up the then-live subject,
  body, and formatting immediately before replacement and exposes one icon-only
  atomic rollback until it is used or replaced by a later optimization
  application. The instruction text, an in-flight request, its completed
  comparison, and the rollback backup remain attached to the live compose
  session through minimize and restore.
  Minimizing the comparison preserves it; permanently closing it requires
  confirmation and discards that result.
- Conversational AI sessions belong to the Mine Mail application rather than one
  draft and persist in a Rust-owned SQLite store. A session may associate with
  every editable draft from which the user sends a prompt. The association uses
  the stable draft ID, or the live compose identity before the first save, appears
  as a subject plus short display-ID pill, and is removed after that draft is sent
  or deleted; session history remains. The assistant's default session list shows
  at most four recent sessions. **查看全部** replaces that compact list in place
  with a searchable framed surface in the assistant's original session-list
  region. Its result area shrinks to the number of visible matches, up to an
  eight-row maximum with internal scrolling, instead of filling the assistant's
  available height, and creates no application-level modal layer;
  the AI prompt composer remains independently fixed at the panel bottom;
  clicking outside the frame or pressing Escape returns to the unchanged
  four-session view. Deleting
  a session requires explicit confirmation,
  permanently removes that session and its messages, and never deletes or edits
  an associated draft.
- Sending a conversational prompt immediately persists the user message and an
  assistant placeholder. Assistant messages carry `streaming`, `completed`,
  `stopped`, or `failed` state; stopping or failing keeps any received partial
  Markdown. Session and mode switching are locked only while that turn runs,
  while compose, collapse/minimize, and editing the next prompt remain usable.
- The assistant provides default **自动**, divergent **生成**, and discussion-
  first **聊天** modes. Optimization remains a separate high-frequency action.
  Rust selects a hard tool allowlist for every mode and tool round; prompts
  alone never grant a capability. Chat can expand that allowlist only through
  its bounded current-turn generation tool after explicit user authorization.
- Tool definitions and Rust execution share one typed argument contract. Invalid
  fields, types, and ranges are rejected without silent coercion; repeated
  contract failures are bounded so a model cannot loop indefinitely while
  guessing tool arguments.
- The built-in assistant calls its configured AI Provider directly from Rust.
  It does not route through the local MCP service. A manually entered API Key
  exists in React only as transient form input until the narrow Tauri command
  consumes it. After a successful save, React shows only a fixed non-secret mask
  derived from `has_stored_api_key`; Rust never returns a key to React, and the
  browser demo remains offline and deterministic.
- Agent configuration supports any number of local Provider instances. Multiple
  instances may share one preset while keeping independent stable IDs, names,
  protocols, base URLs, preferred models, credential sources, discovery caches,
  ordering, and health state. Presets cover custom services, DeepSeek, Kimi,
  OpenAI, Anthropic, Qwen, Xiaomi MiMo, MiniMax, ModelScope, Doubao Seed, GLM,
  and OpenRouter. Every preset exposes only the protocols implemented by both
  that service and Mine Mail: OpenAI Responses, OpenAI Chat Completions, and/or
  Anthropic Messages. Rust resolves **自动** from the Provider, current model and
  recognized official endpoint: DeepSeek V4 Flash selects Responses while V4 Pro
  selects Chat Completions; an official MiMo pay-as-you-go or Token Plan URL selects
  Responses; unknown custom endpoints retain Chat Completions as the compatibility
  default. Rust publishes route metadata so React can preview the decision while the
  user edits, then validates and resolves it authoritatively at save and runtime. An explicit protocol remains
  explicit, and an explicitly incompatible model/protocol pair is rejected before
  saving. Mine Mail never retries a failed request
  through another protocol or Provider because that could duplicate billed work
  or tool effects. Standalone optimization over MiMo-compatible Chat Completions
  disables thinking, uses serial tool calls, and preserves tool calls from the
  first non-streaming response. Provider finish states distinguish stop, tool
  use, repetition truncation, missing, null, invalid, and unknown values in
  privacy-safe diagnostics; only a genuine stop is accepted as a final no-tool
  turn. A fresh installation has an empty Provider list and does not opt into
  reading an API Key from the environment.
- Exactly zero or one Provider instance is the default route. The default binds
  one exact instance, protocol, and preferred model, powers reader translation
  and standalone compose optimization, and initializes a newly opened compose
  assistant. When saving or successfully discovering a model leaves exactly one
  configured Provider eligible for default use and no default exists, that
  Provider becomes the default automatically. Choosing another model in compose
  overrides only that compose assistant. Deleting the default clears it rather
  than silently choosing a replacement; automatic selection is not run as a
  deletion fallback. The legacy active Provider becomes one ordered instance and
  its selected model becomes the default during migration.
- The same configured Provider powers reader translation. **AI 翻译语言** is a
  persisted reading preference, defaults to Simplified Chinese, and offers
  common languages under their native display names. It supplies the initial
  language for a message, while the reader's language control is a per-message
  override and never updates the persisted preference. A completed translation
  keeps a language trigger beside **原文 / 译文**; choosing another language
  immediately queues a replacement. The previous translation remains readable
  until the replacement succeeds and remains available if it fails. Translation
  tasks and the latest successful result are kept in a bounded runtime-only
  cache, cleared on application exit. At most two messages translate at once;
  further messages wait in order and duplicate active requests are reused.
  When translation cannot
  start because the Agent Provider, model, or API credential configuration is
  incomplete, the reader keeps the original content visible and shows the
  bottom-right warning **请先前往设置界面完成AGENT配置** instead of an inline
  reader error. A structurally valid partial Provider result is still useful:
  valid numbered translations replace their matching text positions, missing
  positions—including a missing translated subject—retain the original text,
  and the reader reports the completed and total translation-unit counts.
  Duplicate, unknown, malformed, or unsafe positions
  remain a failed translation rather than being guessed into the message. MiMo
  translation additionally disables thinking. Every protocol receives translation
  responses through its internal SSE adapter with a 180-second total limit and a
  45-second between-chunk idle limit. The subject is translated through the same
  numbered batch and retry path as the body rather than a separate serial request.
  Rust supplies every batch with at most 256 UTF-8 bytes of the original subject
  as read-only context, then splits a long subject, plain-text body, or HTML text
  node at semantic boundaries into units of at most 800 UTF-8 bytes. It creates
  batches of at most six units and normally 800 bytes. The scheduler
  starts with four requests, raises concurrency to at most six after consecutive
  successes, lowers it after partial or failed batches, and starts the next batch
  whenever any active batch completes. Missing retryable units receive one retry
  in smaller batches of at most two units and normally 400 bytes; an individual
  larger unit remains intact. A failed or timed-out
  unit retains its original text while other valid units remain usable; the reader
  still updates only after Rust validates and merges the available results.
- Provider add/edit is an embedded Settings child flow with local **保存渠道**
  plus separate **测试连接** and **测试能力** actions. Incomplete input remains local.
  Rust persists
  non-secret instance data in the AI SQLite store, while a manual API Key is
  scoped by stable Provider-instance ID in the OS credential store. Environment-
  key mode ignores any form value and reads the preset's documented variable
  after application startup. React receives only a fixed non-secret credential
  mask state.
- Provider protocol choices carry a route-specific default BASE_URL, authentication
  scheme, maturity and model restriction. Changing an automatic route updates the
  default address only while the user has not customized it. The editor labels the
  current automatic protocol and Beta or compatibility limitations. The collapsed
  row does not show protocol or capability results; its connection icon reruns only
  the saved instance's bounded connectivity test. Saving never makes a network
  request. In the detail surface, **测试连接** first persists
  the current form, refreshes model discovery, and runs a minimal text request;
  **测试能力** first persists the form and separately probes structured output,
  tool calling, and multi-turn tool continuation. Both remain manual actions and
  never provide real mail, draft, contact, attachment or account content.
- Every model route has a context-window profile. Unknown models default to
  128,000 tokens at confidence level 1. A value maintained from current official
  model documentation, or the explicit 128K/200K/500K/1M/2M override available
  only to a custom Provider, is confidence level 2. A structurally valid context
  size returned by the exact Provider instance, protocol, base URL, and model
  during model discovery is confidence level 3 and wins over both fallbacks.
  Changing any element of that route prevents the observed profile from being
  reused. Model-list APIs that expose only an ID do not prove a window size.
- Provider order is persisted and resolves duplicate exact model names in the
  compose catalog: the highest successfully refreshed instance wins. Opening
  compose requests model lists from every configured instance independently and
  in parallel. The catalog contains only structurally valid models returned in
  that refresh; an unavailable, expired, or revoked instance contributes zero
  models, records only instance-local status, and never blocks another instance
  or emits a global error. A turn binds its resolved instance and model before
  starting and never fails over after an error.
- Provider base URLs must use HTTPS, except loopback-only HTTP for local
  development, and cannot contain embedded credentials, query parameters, or
  fragments. Model discovery and connection tests run in Rust with bounded
  responses and privacy-safe logs. An explicit connection test first refreshes the
  model list, then performs one minimal request with the preferred model or first
  returned model and reports that request's Rust-observed latency. An explicit
  capability test separately performs best-effort structured-output and mock
  tool-round-trip probes whose result never rewrites the connection result. Capability
  profiles are scoped by
  Provider instance configuration, protocol, base URL, and model, cached for
  seven days, and combine
  declarations with tested and runtime-observed support for structured output,
  streaming, tool calling, multi-turn tool continuation, and reasoning controls.
  They never contain credentials or mail
  content. A model list alone does not prove those capabilities.
- Except for standalone optimization's bounded subject/body snapshot described
  below, draft data is not placed in the initial model context. The model must
  use bounded tools to read the current subject, body, sender, recipients, immutable reply/forward
  text, contacts, or attachment metadata. Text attachments may be read by opaque
  ID within a size and type allowlist. PDF, Office, archive, executable, and
  other binary formats are not parsed. Image tools are registered only for a
  Provider/model with implemented multimodal support.
- Conversational context is budgeted against the selected model rather than a
  fixed message count. Rust estimates the rendered system prompt, complete local
  Session history, current prompt, protocol framing, and tool definitions; the
  composer presents the estimate as `used/window (percent)` and refreshes it as
  the prompt changes. Below 75% of the resolved window, the complete applicable
  history is sent. At or above 75%, older complete turns are compacted while the
  latest two complete user/assistant turns remain verbatim. The full visible
  transcript always remains in local SQLite and is never replaced by a summary.
- For an official OpenAI Responses route, Mine Mail first uses the stateless,
  `store: false` Responses compact endpoint and persists its canonical opaque
  output only for the exact Provider instance, protocol, base URL, model, and
  Session. Other protocols, custom compatibility routes, and native-compaction
  failures use a local model-generated nine-section summary covering user goals
  and preferences, confirmed facts, people and objects, decisions, completed
  work, draft/mail state, unresolved questions, constraints and risks, and next
  steps. The persisted context state records its source message count, estimated
  tokens before and after compaction, and resulting compression percentage.
  Subsequent threshold crossings repeat the same bounded process; a compaction
  failure preserves the transcript and fails that turn without deleting or
  globally corrupting its Session.
- Standalone optimization does not rely on a model's automatic tool selection
  for mandatory context. Rust invokes the bounded body and subject read boundary
  against the click-time working copy before the first Provider request, marks
  that host read as the authoritative write prerequisite, and supplies the
  result as explicitly untrusted draft data in the initial user message. It does
  not fabricate an assistant tool call, tool result, reasoning field, signature,
  or other Provider-owned history. Standalone optimization exposes only subject
  and body write tools; the normal read-before-write validation remains
  authoritative for every Provider and protocol.
- Standalone optimization completion is a bounded decision: `changed` must agree
  with an actual subject or body change, while `unchanged` is accepted only when
  the user supplied no extra optimization requirement. The first valid unchanged
  decision receives one independent review round and is accepted only when that
  review also finds no executable improvement. An explicit requirement that
  produces no change receives one corrective Provider round and then fails with
  an actionable message instead of being presented as "already clear".
  Diagnostics may record this bounded decision verbatim plus reasoning and token
  counts, but never free-form model output or mail content.
- **生成** treats selecting the mode as an instruction to start drafting rather
  than debate whether to write. The current user message is its primary creative
  brief; existing draft structure, wording, tone, and session history are only
  supporting context unless the user explicitly requests a reply, continuation,
  rewrite, translation, local edit, or a previously discussed direction. It
  still reads the sender, recipients, subject, complete authored body, immutable
  reply/forward context, and attachment metadata before any write so it can
  protect facts and the working copy without treating the draft as a template.
  Rust rejects a **生成**, **自动**, or temporarily elevated **聊天** write until
  all six reads have succeeded.
- A precise local edit remains scoped; a request to generate, rewrite, freely
  create, or broadly transform the whole message may reorganize it actively, but
  neither path may alter established facts, intent, stance, or commitments.
  Translation, continuation, and substantial additions require an explicit
  request. A clear generation request proceeds without asking for preferences or
  background that neutral wording can safely replace. At most one consolidated
  inquiry is allowed only when an irreplaceable missing fact would make the
  result unusable or misleading, and no speculative proposal is created while
  that answer is required. Visible underscore blanks remain a narrow fallback
  for an explicitly requested template or no-question draft, or after that one
  inquiry remains unanswered. Recipient identities, dates, times, amounts,
  addresses, identifiers, attachment contents, and commitments are never
  invented. Existing To/Cc/Bcc values remain unless the user explicitly changes
  them, and a named contact must resolve to one reliable local match. When a
  non-empty draft exists and the user does not request another language or
  translation, generated edits preserve the draft's primary language; blank
  drafts naturally follow the language of the instruction. Every ordinary body
  paragraph uses the composer's fixed two-em first-line indent; greetings, list
  items, and standalone sign-offs remain unindented. AI-authored plain text uses
  one newline between ordinary paragraphs and no blank or whitespace-only lines;
  rich text carries the semantic indent and uses adjacent blocks without empty
  blocks.
- Generation lists attachments before editing and reads their contents only
  when the requested work depends on them. It never infers content from a file
  name or mutates attachments or quoted source. At the user's explicit request,
  the authored body may mention an attachment that has not yet been added, but
  the final response must prominently warn the user to add it before sending.
  Existing stationery remains unchanged unless explicitly requested, and
  stationery is included in the sent message only on an explicit request.
- **聊天** is a general discussion-first assistant rather than an email-only
  question mode. It answers unrelated topics without reading draft data or
  forcing the conversation back to email. When an answer depends on the current
  message, it reads only the relevant sender, recipients, subject, body,
  immutable context, contacts, or attachment data; a request for comprehensive
  analysis reads all six draft context categories. Before generation is enabled,
  it returns analysis, outlines, strategy, tradeoffs, and bounded wording examples
  rather than a complete draft or proposal. It may ask whether the user wants a
  concrete discussed direction generated.
- Chat initially exposes only read tools plus `enable_generation`. It may call
  that tool only when the current user message explicitly requests generation or
  editing, or explicitly accepts the assistant's previously proposed direction.
  Existing authorization must not trigger another confirmation. A successful
  call exposes **生成** tools only to later model rounds inside that same user
  turn; writes cannot be smuggled into the enabling tool batch. The full six-read
  prerequisite and generation rules then apply. Completion, cancellation, or
  failure ends the grant, the next user turn starts read-only again, and the UI
  mode selector remains **聊天**. Chat has no general web-search or live-
  information tool and states when a time-sensitive fact cannot be verified.
- **自动** is the default full general-purpose assistant, encompasses discussion
  and generation, and chooses its behavior again for every user turn. General
  questions use no mail tools. Email explanation,
  analysis, brainstorming, examples, and alternatives remain read-only unless
  the user explicitly asks to generate or change a draft; ambiguous intent also
  stays read-only. An explicit generation, rewrite, current-draft edit, or
  acceptance of an earlier proposal enters the editing path and inherits the
  complete generation rules, including full-context reads, conservative versus
  active rewriting, bounded inquiry, fact preservation, attachment warnings,
  stationery limits, and proposal-only writes. An explicit blank-slate or
  divergent request uses the current message as the primary creative brief.
  Multiple alternatives requested only for comparison remain conversation text
  until the user selects one to write. One request may ask for both analysis and
  editing, and a later turn may select a different path.
- **生成** may replace recipients, subject, body, supported body formatting, and
  stationery. **聊天** has no initial write tools and can gain the same proposal-
  only writes for one explicitly authorized turn. **自动** exposes the complete
  read and write set and uses it according to the user's request. No built-in AI
  mode can switch the draft account, mutate immutable quoted context, manipulate
  attachments, send mail, or operate Outbox.
- Tool writes apply only to a Rust in-memory working copy. A successfully
  validated conversational write becomes one or two read-only proposal cards in
  the assistant message: recipients/Cc/Bcc/subject form one group, and
  body/format/stationery form the other. The user applies each changed group with
  one icon action, without confirmation. Apply replaces only that group and
  stores its then-live value as an undo backup; an old proposal intentionally
  remains applicable even after later edits. Stopped, failed, or invalid turns
  never create a proposal. Independent optimization instead retains its click-time snapshot for
  comparison and never writes until the user selects and confirms one side; the
  live body is backed up immediately before that intentional replacement. The
  short opaque request revision sent to Rust is correlation metadata, not the
  serialized draft body. The user always reviews the result and clicks **发送**
  explicitly.
- **生成**、**聊天** and **自动** use Provider SSE streaming through the
  selected OpenAI Responses, OpenAI Chat Completions, or Anthropic Messages
  adapter. Safe Markdown is
  rendered incrementally beneath an append-only execution trail. Each Provider
  reasoning round and tool call becomes its own ordered step. A Provider may
  supply visible reasoning deltas for the active step; that temporary detail is
  replaced by a bounded completion summary when the step ends and is never saved
  as Session message text. As soon as a streaming adapter recognizes a complete,
  allowed tool name, the live trail ends that reasoning step and shows the tool as
  running while its arguments continue to arrive; validation and execution update
  that same step rather than adding a duplicate. Hidden reasoning, tool arguments,
  and tool results are not exposed. Stop cancels the Provider stream and prevents later tools.
  When a conversational turn exposes at least one tool yet reaches a normal text
  terminal with zero tool calls across the whole user turn, Rust marks a
  `zero_tool_terminal` anomaly and buffers that candidate instead of displaying
  or completing it. A fresh stateless request to the exact selected Provider,
  protocol, endpoint, and model independently reviews the original request,
  bounded recent Session excerpts, exposed tool names and purposes, privacy-safe
  draft-state metadata, and the untrusted candidate. It receives no tools and no
  main-chain reasoning or tool history. A validated `accept` releases the buffered
  answer; `retry_with_tools` discards it and gives the original main chain one
  fixed host-authored correction containing only validated reason codes and
  allowlisted recommended tool names. A second zero-tool terminal, invalid audit,
  timeout, or audit transport failure fails conservatively and leaves the draft
  unchanged. There is at most one audit and one correction per user turn. Turns
  that selected any tool are outside this first audit scope, and standalone
  optimization keeps its stricter existing completion checks.
  Standalone optimization remains non-streaming. Optimization, conversational
  Agent turns, and reader translation share the same selected adapter, endpoint,
  authentication policy, size limits, and privacy-safe diagnostics; protocol
  selection cannot make one feature bypass those safeguards.
- Proposal payloads, tool lifecycle metadata, and apply backups expire seven
  days after Session activity. Cleanup runs at startup no more than once per day;
  user and final assistant Markdown remain as plain Session history.
- The canonical built-in tool protocol and per-mode permission matrix live in
  [`toolCalling/TOOLS.md`](toolCalling/TOOLS.md) and
  [`toolCalling/AGENT_MODULES.md`](toolCalling/AGENT_MODULES.md). Provider wire
  protocols and preset recommendations live in
  [`toolCalling/API_PROTOCOLS.md`](toolCalling/API_PROTOCOLS.md).

## Sending and Outbox

- The single **发送** action confirms the visible To, Cc, and Bcc set by binding it
  to the exact current draft version. There is no second confirmation dialog.
- Rust persists one immutable MIME message and envelope in Outbox before the
  background send proceeds. Later edits cannot alter that attempt.
- Once persistence succeeds, compose closes without waiting for SMTP. A failure
  before Outbox creation leaves the saved draft recoverable.
- Outbox distinguishes pending, retryable failure, confirmed rejection,
  confirmed success, and an uncertain delivery outcome.
- Confirmed sent items leave active Outbox immediately and may remain as local
  Sent fallbacks until the provider's exact Sent copy is synchronized.
- Sent reconciliation retires a fallback only on strong identity evidence. It
  never deletes one because subject, recipient, body, or timestamp merely looks
  similar.
- An uncertain SMTP outcome is never automatically retried. After checking the
  provider, the user may explicitly confirm delivery or acknowledge duplicate
  risk and retry the exact persisted message once. A new uncertain result
  requires a new review.
- A manual retry reuses the immutable RFC822 bytes and envelope; it does not
  rebuild from the editable draft.
- Confirming a newer draft version into Outbox permanently retires older
  retryable or rejected attempts for that draft and releases their immutable
  attachment references. Queued, sending, and uncertain outcomes are never
  retired by this cleanup.
- Graceful shutdown lets an in-flight SMTP operation record its confirmed or
  uncertain outcome. Crash recovery converts abandoned sending state into a safe
  reviewable outcome rather than an automatic resend.

## Notifications

- The first historical import after account binding establishes a notification
  baseline and produces no arrival alerts, including when a retained cache is
  reconnected.
- Later unread arrivals may show resolved sender identity/address, subject, and
  the receiving account identity/address. They never show body, HTML,
  attachments, remote images, or recipient headers.
- One **桌面通知** setting controls delivery. On Windows, a separate persisted
  **通知方式** choice selects exactly one of **Mine Mail 通知** and **Windows
  通知** for future arrivals. Existing settings databases and new installations
  default to **Mine Mail 通知**; the choice is not shown on other platforms.
- **Mine Mail 通知** uses the existing app-owned lower-right card. **Windows
  通知** uses the operating-system banner and notification center. The two
  surfaces never present the same arrival together, and a failed or
  system-blocked Windows delivery does not silently switch to the Mine Mail
  surface. The app-owned card aligns its visible right and bottom edges with the
  current monitor work area, so it remains flush with the screen edge and the
  taskbar edge without covering the taskbar.
- Windows notification delivery is local and depends on Mine Mail remaining
  open or in the tray. It does not use a Mine Mail cloud mailbox proxy or a
  Windows push service. Windows notification, lock-screen, and do-not-disturb
  settings remain authoritative over system presentation.
- One sound switch controls both delivery methods. Mine Mail notification cards
  use one of six bundled presets: **简约提示**, **旋律提示**, **轻柔提示**,
  **双铃提示**, **水滴提示**, and **气泡提示**. New installations default to
  **简约提示**; existing sound selections migrate to the closest bundled preset.
- The selected bundled preset applies to the Mine Mail card and its adjacent
  icon-only preview action. Windows notifications use the Windows mail sound,
  with Windows remaining authoritative over playback and suppression. Previewing
  a preset never changes the saved selection.
- A notification batch displays its bounded unread count, and clicking a card
  while Mine Mail is running or in the tray opens the cached message in its
  owning account. A Windows notification left after an explicit application
  exit is not required to restore that exact message in the first Windows
  notification milestone.
- Successful account binding is represented by connected-account state rather
  than a separate success toast.

## Contacts, remarks, and avatars

- **通讯录** is derived from cached From, To, and Cc headers. Bcc never creates a
  contact or affects activity counts.
- **全部** is scoped to the active account. **收藏** aggregates local favorites
  from connected accounts and identifies the owning account.
- A favorite is scoped by account and normalized email. A contact remark is
  app-wide metadata keyed by normalized email.
- A local remark may become the primary contact label in lists, reader, compose
  suggestions, and notifications, while the latest sender-owned name and real
  address remain available.
- Favorites, remarks, account remarks, and avatar overrides are Mine Mail-local;
  IMAP does not own them.
- Avatar resolution is exact local override, built-in known-domain map, then
  deterministic initials. Selected PNG, JPEG, or WebP overrides are stored
  locally and bounded in size. Mine Mail never queries a remote avatar service.
- Large contact sets window offscreen rows without changing the visible row
  density.
- Contact detail has a persistent back action. Opening correspondence reuses the
  mail reader and provides a clear return to that contact's history.

## Settings, local data, and diagnostics

- Settings is an embedded workspace. Preferences save immediately and there is no
  global Save/Cancel footer.
- The persistent sidebar exposes one **设置** action. Appearance is selected from
  the Settings category rail and does not have a second shell-level shortcut.
- Appearance is device-global rather than account-scoped. Its settings separate
  **极简模式**, **调色盘**, and **主题背景**. The palette has its own control and
  is the sole source of app-owned canvas, panel, text,
  interaction, correspondence, visualization, and status colors. The palette
  tray includes the four original Daylight, Night, Dusk, and Forest palettes in
  addition to twelve bright and twelve dark general-purpose choices; there is no
  separate night-mode preference, and every choice must fully support minimal
  mode.
- **极简模式** defaults on only for a fresh installation. It hides all built-in
  and custom background imagery and renders the existing shell with near-solid
  palette surfaces while retaining restrained edges, highlights, and shadow.
  Turning it on does not delete or reset the selected background, custom image,
  focal point, or background schedule; those settings remain editable and resume
  rendering when the mode is turned off. An existing installation is migrated
  with minimal mode off and its previously effective palette, so an upgrade does
  not replace the user's appearance. While minimal mode is on, selecting or
  scheduling a background never changes the palette or visible colors.
- The four built-in background themes remain immutable. Users may add any number
  of local custom background presets, rename them, replace their images, adjust
  normalized focal points, and delete them. In image mode, selecting a built-in
  theme restores its original complete palette; the user may then override it
  from the independent palette control. Turning image mode on while a built-in
  theme is selected likewise restores that theme's original palette. Each custom
  background remembers its last user-selected palette; selecting it in image mode,
  or turning image mode on while it is selected, restores that palette. Changing
  the palette while a custom background is active in image mode updates the
  remembered choice. **设置焦点** belongs to the active custom
  background within the **主题背景** group, not to the independent palette. The
  global palette, minimal-mode flag, current background selection, and each custom
  preset's selected palette and background settings persist in Rust-owned local
  state.
- The device-global **主页诗歌** appearance preference defaults on. Turning it off
  suppresses the rotating quotation and its animation whenever no message is
  open, including the disconnected-account workspace, without changing the
  wallpaper, account prompt, theme selection, or opened-message behavior.
- The device-global **定时切换主题背景** appearance preference defaults off. When
  enabled, Mine Mail follows the local machine clock and switches among the
  Daylight, Dusk, and Night built-in themes at three configurable wall-clock
  boundaries (default 06:00, 18:00, and 21:00). The schedule applies on startup,
  when the switch is turned on, and again whenever a boundary passes; a manual
  background selection stays in effect until the next boundary, and custom
  backgrounds are never overridden automatically. In minimal mode the scheduled
  selection continues to update as dormant state without changing the global
  palette or displaying imagery. Times persist in Rust-owned local state and are
  validated as ordered HH:MM values; the appearance panel refuses an unordered or
  malformed combination before it reaches the save path and explains the required
  day-then-dusk-then-night order inline, and Rust also rejects such a schedule on
  save as a defense in depth, so an invalid schedule is never applied.
- Custom background import accepts PNG, JPEG, and WebP only. Rust rejects sources
  above 20 MB or roughly 50 megapixels, applies embedded orientation, strips
  metadata by re-encoding, limits the long edge to 5120 pixels, creates a bounded
  thumbnail, analyzes the image hue and lightness to choose the preset's initial
  palette, and stores only a managed copy under local user assets. The analysis is
  only an import default: replacing the image or later selecting another palette
  never overwrites the user's remembered palette choice. React never
  receives the original or managed complete path. Images below 1600 × 900 are
  accepted with a quality warning. SVG, animated images, and remote URLs are not
  accepted.
- Importing or replacing a custom background never derives or changes the global
  palette. During migration, an existing custom preset's former palette and
  effective light/dark value become the equivalent global palette when that
  preset is the effective selection. Deleting the current custom preset restores
  a recent still-valid background selection when possible, otherwise Daylight,
  and removes only Mine Mail's managed copy.
- The legacy `mine-mail-theme` browser value is used only once to migrate a valid
  built-in selection into Rust-owned appearance state. The explicit browser demo
  keeps a local mock of the same interaction without becoming a parallel Web mail
  runtime.
- Account setup is provider-first. Avatar editing starts from the avatar; account
  remarks and secondary actions use the local row menu.
- Routine backend health and successful background synchronization are not
  permanent interface chrome. Show only action-specific progress and failures
  that require attention.
- Diagnostics are bounded, rotating, structured local events owned by Rust. They
  cover consequential operational boundaries without recording raw errors,
  addresses, subjects, recipients, bodies, HTML/RFC822, credentials, tokens,
  attachment names, or complete local paths.
- On a new Windows installation, product data normally lives in the writable
  `Data` directory beside the installed executable. If that location cannot be
  used, Mine Mail falls back to its per-user application-data location.
- An upgrade preserves the current data location. Mine Mail never silently
  switches away from existing accounts, mail, drafts, or Outbox data.
- About shows the exact active data directory, total use, and a category
  composition. This is the only ordinary product surface allowed to receive the
  complete active product-data path.
- About also shows the currently reclaimable WebView interface cache. **释放缓存**
  requires one compact confirmation and restarts Mine Mail so WebView files are
  no longer locked. The startup task removes only regenerable HTTP, script,
  graphics, shader, and component caches from the active and legacy Mine Mail
  WebView profiles. It preserves accounts, mail, drafts, Outbox data, user
  assets, credentials, cookies, Local Storage, and IndexedDB.
- If the Settings workspace bundle cannot load, the mail shell and cached local
  state remain mounted. The workspace explains that Settings is unavailable and
  offers a return to the mail workspace instead of leaving a blank application
  window.
- **更改位置** uses the platform folder picker. The selected directory must be
  empty, writable, absolute, local, and separate from the current data tree.
- **迁移本地数据** with **迁移并重启** schedules a restart migration. Mine Mail
  verifies the copied data before switching the location pointer and deletes the
  source only after the verified target is active.
- A failed migration reopens the original location and never presents a partial
  copy as active. If a configured disk is unavailable at startup, Mine Mail does
  not silently create an empty account store elsewhere.

## Local MCP access

- The MCP controls live in **设置 → Agent 配置**, as the card immediately below
  **模型配置**.
- **开启 MCP** is a persisted parent setting. Turning it on requires one compact
  confirmation; an already enabled persisted setting restarts the service with
  the app without prompting again. Mine Mail must remain open or in the tray.
- The server uses Streamable HTTP at `127.0.0.1:46321/mcp`, never listens on a
  LAN/public interface, and requires a separate Bearer token for each paired
  client, including discovery. Browser Origin requests are rejected. Loopback Host checks,
  bounded requests, and bounded concurrency reduce exposure to local web pages
  and accidental overload.
- Each named client grants access to exactly one stable account ID and defaults
  to reading only. **整理邮件**, **管理草稿**, and **发送邮件** are separate
  permissions; sending requires draft permission. Organization explicitly covers
  read/star state, Archive, Inbox, and Trash moves. Draft access alone never sends.
- Rust exports connection tokens directly through a native save dialog. Tokens
  and selected directory paths never enter React or diagnostics. Grant records
  and token hashes live in the OS credential store; failed persistence preserves
  previous authorization. Existing files are not overwritten. Failed export may
  leave an unused grant visible for revocation.
- Every request authenticates and every tool rechecks its current grant and
  account when dispatched. **撤销** invalidates the token and sessions;
  already-started operations may finish. The parent switch preserves grants.
  Changes to account or permissions require revoking and pairing again.
- Existing tokenless connections must pair again. Legacy global information/send
  preferences no longer authorize operations. Keep the exported descriptor private.
- Read permission covers safe account listing, bounded Inbox/Sent synchronization,
  metadata and cached-body search, batched body hydration, selected message
  reading. It never uploads drafts or exposes credentials, raw RFC822, or permanent deletion.
- Draft permission covers listing, creating, versioned editing/deleting of
  drafts, managed attachment removal and reply/forward draft creation. Separate
  sending permission covers exact draft-version sending. Neither allows automatic retry for an unknown SMTP
  delivery outcome.
- Tools address one stable account ID explicitly and do not inherit the active UI
  account. Search is restricted to the client's granted account even when filters are omitted.
- Received attachment destinations and outgoing attachment sources are absolute
  local paths inside separately authorized directories chosen in native pickers.
  Import also requires draft permission. Rust canonicalizes paths and rejects
  traversal and links escaping the selected directory. Rust owns transfer/import and never forwards
  those paths into React or diagnostics; subsequent file access depends on the
  agent client's own permissions.
- Supported clients are Codex, ChatGPT Desktop, Claude Code, OpenClaw, and Hermes.
  Their idempotent setup and discovery-only verification contract lives in
  `MCP.md`.

## Windows installation

- Windows 11 x64 publishes one native NSIS executable for both first installation
  and application updates. It installs for the current user, supports an explicit
  destination directory, and retains Tauri's maintained upgrade, shortcut,
  WebView2, silent-install, uninstall, and updater behavior.
- The interactive finish page offers **安装完成后打开 Mine Mail** and **创建桌面
  快捷方式**, both selected by default, plus **开机时启动 Mine Mail**, which is
  off on a fresh installation. The autostart option uses the same per-user entry
  and `--background` argument as the application setting.
- A passive, silent, or application-update install never enables, disables, or
  resets autostart. An interactive upgrade reflects the effective current
  registration, including a Task Manager override, and may change it only through
  the finish-page checkbox. A full uninstall removes Mine Mail's autostart
  registration.

## Application updates

- Update checks are user-initiated. Mine Mail never silently downloads or
  installs an update.
- An available signed update shows bounded version metadata and only the final
  GitHub Release **本次更新** section, then requires **下载并安装**. Platform
  downloads and system requirements remain on the GitHub Release page and never
  replace the in-app change notes.
- A user-initiated check that finds the installed version current reports
  **已是最新版本。** through the shared lower-right success notice. It never
  replaces About's persistent repository and feedback copy.
- After confirmation, dismissing the dialog or leaving Settings minimizes
  progress without cancelling the download. Only the explicit stop control
  cancels before installation begins.
- An active download has no elapsed-time deadline. It continues until complete,
  explicitly stopped, the process exits, or the transport fails.
- The Tauri updater owns endpoint access, signature verification, installation,
  and relaunch. React presents only bounded metadata, progress, and the confirmed
  trigger.
- A confirmed update relaunch is an explicit foreground launch. It opens the
  main window even when the running process originally came from login autostart
  with `--background`; that background argument remains limited to login startup.
- A failed update preserves the installed version and local data and identifies
  the failed stage without exposing raw errors or unrestricted URLs.

## Unsupported scope

Until implemented and tested, Mine Mail does not claim support for:

- Outlook Modern Auth or new Outlook connections;
- arbitrary sender HTML editing;
- inline-image composition;
- lossless editing of external HTML, multipart, inline-image, or unsupported
  attachment drafts;
- automatic retry of uncertain SMTP delivery.
