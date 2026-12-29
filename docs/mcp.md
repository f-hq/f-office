---
slug: "mcp"
title: "MCP Server"
description: "Connect any AI coding agent or chat app to F-Office via https://f-office.org/mcp for F-Office Drive files, or locally with foffice mcp."
section: "Guides"
order: 4
---

F-Office provides a Model Context Protocol (MCP) server so AI agents can create, read, edit, redline, validate, and visually inspect Microsoft Word (`.docx`) documents without Microsoft Word installed. Connect to the hosted server for files in F-Office Drive, or run it locally for files on your computer with no account.

To add the hosted server in your agent's settings or custom connector menu, copy this URL:

```text
https://f-office.org/mcp
```

Or paste this prompt into your agent:

```text
Add this remote MCP server, named f-office:

https://f-office.org/mcp

If you cannot add MCP servers from chat, give me the shortest steps to add it in your settings. See https://f-office.org/dev/mcp if you need setup or usage instructions, then ask me what document to work on.
```

Your agent will open F-Office in your browser once so you can sign in and click **Allow**. No API key or secret link is needed. On a remote server over SSH (where your browser cannot reach the server's loopback callback), click **On a remote server? Allow and copy command.** under **Allow**, then run the copied `curl` command in another shell on that server.

For local files on your computer with no account, paste this prompt instead (or open **Connect agent** in [F-Office Desktop](https://f-office.org/download)):

```text
Add this local stdio MCP server, named f-office:

foffice mcp --allow .

Run `foffice mcp --help` or `foffice skill` if you need setup or usage instructions, then ask me what document to work on.
```

For the editing workflow and real JSON edit examples, see [Agents & Editing Workflow](agents.md).

## Hosted vs. local

| | Hosted (`https://f-office.org/mcp`) | Local (`foffice mcp` / Desktop app) |
| --- | --- | --- |
| **Files** | Your F-Office Drive | Local `.docx` files on your computer |
| **Account** | F-Office account (browser sign-in) | None |
| **Install** | Nothing to install | F-Office CLI or [F-Office Desktop](https://f-office.org/download) |
| **Live viewer** | Open [F-Office Docs](https://f-office.org/docs) tab | Open F-Office Desktop window |
| **Access control** | Disconnect anytime in `/docs` | Sandboxed to `--allow <DIR>` folders |

## Setup by harness

### Terminal coding agents

**Antigravity**

```sh
# Hosted
agy mcp add f-office https://f-office.org/mcp

# Local
agy mcp add f-office -- foffice mcp --allow .
```

**Claude Code**

```sh
# Hosted
claude mcp add --transport http f-office https://f-office.org/mcp

# Local
claude mcp add f-office -- foffice mcp --allow .
```

**Codex (CLI and desktop app)**

In the **Codex desktop app** (manual setup):

1. Open **Codex -> Settings -> Plugins** (or **MCP**) and add a remote server named `f-office` at `https://f-office.org/mcp`.
2. Click **Authenticate** on **f-office**, then sign in and click **Allow** in the browser.
3. Start a **new chat** so Codex loads the F-Office tools.

In **Codex CLI** (or agent-driven setup):

```sh
# Hosted
codex mcp add f-office --url https://f-office.org/mcp

# Local
codex mcp add f-office -- foffice mcp --allow .
```

If you are an agent setting this up inside the **Codex desktop app** (especially on macOS), do not stop after running `codex mcp add` in the shell. On macOS, the Codex CLI binary stores its sign-in token in a separate Keychain entry that the Codex desktop app cannot read, so new chats will still get `401` and see no F-Office tools until the user authenticates in the desktop app itself. After configuring `f-office` in `~/.codex/config.toml` (or via `codex mcp add`), you must tell the user step by step to:

1. Open **Codex -> Settings -> Plugins** (or **MCP**), find **f-office**, and click **Authenticate**.
2. Sign in and click **Allow** in the browser.
3. Start a **new chat** so Codex loads the F-Office tools.

To share a single sign-in between Codex CLI and the Codex desktop app on macOS, add `mcp_oauth_credentials_store = "file"` to `~/.codex/config.toml` before authenticating. Over SSH in Codex CLI, either click **On a remote server? Allow and copy command.** on the F-Office sign-in page, or run `codex mcp login --no-browser f-office`.

**Gemini CLI**

```sh
# Hosted
gemini mcp add --transport http f-office https://f-office.org/mcp

# Local
gemini mcp add f-office foffice mcp --allow .
```

**OpenCode**

```sh
# Hosted
opencode mcp add f-office --url https://f-office.org/mcp
```

Or in `opencode.json`:

```json
{
  "mcp": {
    "f-office": {
      "type": "remote",
      "url": "https://f-office.org/mcp"
    }
  }
}
```

For local files in `opencode.json`, set `"type": "local"` and `"command": ["foffice", "mcp", "--allow", "."]`.

**Pi**

```sh
# Hosted
pi mcp add f-office --url https://f-office.org/mcp
pi mcp login f-office

# Local
pi mcp add f-office -- foffice mcp --allow .
```

**Shell-only agents**

Harnesses that run shell commands without MCP (such as Aider or custom agent loops) can use the CLI directly and print the built-in skill guide:

```sh
foffice skill
```

### Editors and IDE agents

Antigravity, Cline, Cursor, Roo Code, VS Code, Windsurf, Zed, and other JSON-configured MCP clients use `mcpServers` (or `servers` in VS Code).

**Hosted:**

```json
{
  "mcpServers": {
    "f-office": {
      "url": "https://f-office.org/mcp"
    }
  }
}
```

*(In Antigravity `mcp_config.json`, use `"serverUrl"` instead of `"url"`; in Gemini CLI `settings.json`, use `"httpUrl"`.)*

**Local:**

```json
{
  "mcpServers": {
    "f-office": {
      "command": "foffice",
      "args": ["mcp", "--allow", "."]
    }
  }
}
```

### Chat apps

**Claude (web and desktop)**

F-Office is listed in the Claude Connectors Directory:

1. Open [F-Office in the Claude Directory](https://claude.ai/directory/f-office) (or search for **F-Office** under **Customize → Connectors** in Claude).
2. Click **Connect**, sign in to your F-Office account, and click **Allow**.

**ChatGPT, Grok, Open WebUI, and other chat apps**

In any chat app that supports custom connectors:

1. Open **Settings → Connectors** (or **MCP Servers**) and add a custom connector.
2. Paste `https://f-office.org/mcp` as the server URL.
3. Sign in to your F-Office account when the browser opens and click **Allow**.

## Live editor

- **F-Office Desktop:** When F-Office Desktop is running, local MCP connects to it automatically so your agent can `open` and `focus` documents right in your window with no cloud account.
- **F-Office Docs:** On the hosted server, storage and editing tools (`list`, `read`, `edit`, `check`, `redline`) run on the server. Page-rendering tools (`convert`, `diff`, `read` with page numbers) run in an open [F-Office Docs](https://f-office.org/docs) tab; if no tab is open, the tool gives you a link to open one.

## Security and revoking access

- **No secret URLs:** You sign in through your browser. Old `/mcp/<token>` links no longer work.
- **Long-lived sessions:** Once connected, an agent stays signed in until you disconnect it or stop using it for 90 days.
- **Disconnect anytime:** Open **Connect agent** in [F-Office Docs](https://f-office.org/docs) and click **Disconnect**.
- **Local sandbox:** Always pass `--allow <DIR>` to `foffice mcp`. Paths outside allowed folders are rejected.

## Tools

### Document tools (hosted and local)

| Tool | What it does |
| --- | --- |
| `new` | Create a blank `.docx` document (`letter` or `a4`). |
| `read` | Return paragraphs, tables, headers, and footers with block addresses (`p1`, `t1/r2/c1/p1`), text, styles, and optional page numbers. |
| `edit` | Apply a JSON list of targeted edits, tracked changes, comments, or inline images; validates the file before saving. |
| `check` | Validate package integrity, XML schemas, and internal references. |
| `convert` | Render pages to PDF or PNG so multimodal agents can inspect layout changes. |
| `diff` | Compare two `.docx` versions page by page and report changed regions. |
| `redline` | Generate a Word-compatible tracked-change redline `.docx`. |
| `report` | Generate a side-by-side fidelity report. |

### Drive tools (hosted only)

File arguments accept a Drive path (such as `Contracts/NDA.docx`) or a file handle from `list`. Every write returns a direct editor link (`https://f-office.org/docs/<handle>`).

| Tool | What it does |
| --- | --- |
| `list` | List files and folders in Drive or Trash. |
| `new_folder` | Create a folder in Drive. |
| `move` | Move or rename a file or folder. |
| `trash` / `restore` | Move an item to Trash or restore it. |
| `upload` / `download` | Create a short-lived upload or download link (15 minutes). |
| `account` | Show the signed-in account, storage usage, and limits. |

### Live viewer tools (F-Office Docs and Desktop)

| Tool | What it does |
| --- | --- |
| `status` | List open tabs/windows, the active document, current page, and connected agents. |
| `open` | Open a `.docx` file in the active browser tab or Desktop window. |
| `focus` | Scroll the viewer to a page number or block address (`p12`, `t1/r2/c1/p1`). |
