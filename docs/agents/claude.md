---
slug: "agents/claude"
title: "Use F-Office with Claude"
description: "Set up F-Office in Claude on the web, in Claude Desktop and in Claude Code, make your first tracked edit to a Word file, and disconnect it again."
section: "Guides"
order: 5.1
---

With F-Office connected, Claude can open, edit and redline your Word files. F-Office keeps their layout as Microsoft Word shows it, and you review the changes in F-Office or in Word.

You need a Claude account and an F-Office account. Both can be free, and you can create the F-Office account while you connect.

## Set up in Claude (web and Desktop)

1. Open [F-Office in the Claude directory](https://claude.ai/directory/f-office). In Claude Desktop, you can also select **Customize** in the sidebar, then **Connectors**, and search for **F-Office**. If the sidebar shows **Plugins** instead of **Customize**, select that.
2. Select **Connect to Claude** or **Add**, whichever the page shows.
3. Sign in to your F-Office account with Google or your email address, and click **Allow**. Claude Desktop opens this page in your browser.
4. In a chat, select **+** in the message box and find **F-Office** under **Connectors** or **Plugins**. Turn it on if it is off.

The first time Claude uses one of the F-Office tools, it can ask for your approval. Select **Allow once**, or **Always allow** to skip the question for that tool.

On a Team or Enterprise plan, an Owner adds F-Office for the organization first. If you see **Request** instead of a connect button, use it to ask an Owner.

## Set up in Claude Code

Run these commands in a terminal. The first adds F-Office, and the second opens your browser, where you sign in and click **Allow**:

```sh
claude mcp add --transport http f-office https://f-office.org/mcp
claude mcp login f-office
```

You can also sign in from inside Claude Code. Enter `/mcp`, choose **f-office** and follow the steps.

This adds F-Office for the current project folder only. To have it in every folder, put `--scope user` before the name:

```sh
claude mcp add --transport http --scope user f-office https://f-office.org/mcp
```

Over SSH, run `claude mcp login f-office --no-browser` and open the address that it prints. If you already connected F-Office in Claude and use the same Claude account in Claude Code, the connector is there without these commands.

To work on files on your computer without uploading them to F-Office Drive, use the [local server](../mcp.md#setup-by-harness) instead.

## Your first edit

1. Open [F-Office Drive](https://f-office.org/drive) and upload a Word file.
2. In Claude, name the file and say what to change. Ask for tracked changes if you want to review each edit:

   > Open Mutual NDA.docx in my F-Office Drive. Change the notice period to 30 days, as a tracked change.

3. Open the file from Drive in a desktop browser. Deleted text is struck through and new text is underlined.
4. Use the check mark to accept a change and the cross to reject it. If the buttons are not there yet, click in the text, type a space and delete it.

![A contract in the F-Office editor with two edits by Claude marked as tracked changes, each with a check mark and a cross.](https://f-office.org/claude/tracked-changes.webp)

You can also download the file and review the same changes in Word. Claude records tracked changes when you ask for them. Without that, it edits the text directly.

## Good things to ask Claude

- "Review this contract and comment on anything unusual."
- "Fill in this template with the details from my notes."
- "Fix the typos as tracked changes."
- "Compare these two versions and make a redline."
- "Turn it into a PDF." Keep [F-Office](https://f-office.org/docs) open in a browser tab for this one.

## Limits

- **Accepted changes:** when you accept a tracked change, its markup is removed from the saved `.docx` file. You can undo that while the file is open. F-Office Drive does not keep earlier versions yet, so make a copy first if you need the original.
- **File size:** a file in Drive can be up to 25 MB.
- **PDFs and page images:** F-Office draws the pages in your browser, so Claude needs an open F-Office tab where you are signed in. Reading and editing work without one.
- **Phones and tablets:** you can read files there, but the editor needs a desktop browser.

## Privacy and disconnecting

Claude reaches the files in your F-Office Drive only after you sign in and allow it. Drive files are stored with Cloudflare until you delete them. A file in Trash is deleted for good after 30 days, or right away if you delete it permanently or empty Trash. We never sell your personal data, and we never use your documents to train AI models. What Claude reads becomes part of your conversation, which Anthropic's privacy policy covers. The [F-Office privacy policy](https://f-office.org/privacy) has the details.

To keep files off F-Office Drive, use the [local server](../mcp.md#setup-by-harness) with Claude Code. Claude still reads the text that it works on.

To disconnect F-Office in Claude on the web or Desktop:

1. Open [your connectors](https://claude.ai/customize/connectors/yours) and select **F-Office**.
2. Select **Disconnect**, on the page or in its three-dot menu.
3. To take it off your account as well, open the three-dot menu and select **Remove**.

In Claude Code, sign out first and then remove the server:

```sh
claude mcp logout f-office
claude mcp remove f-office
```

You can also end the access from the F-Office side. Open **Connect agent** in [F-Office Docs](https://f-office.org/docs), or the [MCP server page](https://f-office.org/mcp), and click **Disconnect**. Your files stay in Drive until you delete them.
