# MCP: let your AI tools use Bageo

Bageo has a built-in [Model Context Protocol](https://modelcontextprotocol.io) server. A tool that can use a remote MCP server (Claude, ChatGPT, Grok, Gemini CLI, OpenClaw, Cursor and others) can connect, look up calls and things waiting for you, and, if you allow it, ask the AI to place a call or do a few things you can already do in chat.

The code is in `crates/agent/src/mcp.rs`. The tools do the same things as the chat commands. See [Chat commands](CHAT_COMMANDS.md).

## Turn it on

Off by default. If it is off, or no token is set, `POST /mcp` returns 404 with an empty body.

1. Make a long random token.
2. Turn `mcp_enabled` on and set `mcp_token` to that token. The environment variables are `MCP_ENABLED` and `MCP_TOKEN`, or use `PUT /calls/api/settings`.
3. Use `mcp_calls` to decide whether it may ask the AI to place calls:
   - `off` (default): look up only.
   - `confirm`: it may propose an errand. The call is placed only after you press *Go ahead* in a chat that takes commands. *Drop* does not place it. See [Chat commands](CHAT_COMMANDS.md).
   - `direct`: the errand is queued at once. Only for an AI tool you trust completely.
4. Use `mcp_actions` to decide whether it may do the other chat actions (accept or ignore a to-do, answer a question the AI asked on a call, switch a phone between AI answering and a normal phone, change the whitelist, blacklist or stall list):
   - `off` (default): those tools are not offered.
   - `confirm`: it may propose one. It happens only after you press *Go ahead* in a chat that takes commands.
   - `direct`: it happens at once. Only for an AI tool you trust completely.
5. On the tool's side, enter `http://192.168.1.20:8787/mcp` and the header `Authorization: Bearer <token>`.

In the console this is under *Settings → Advanced*, in *Let other AI tools connect (MCP)*. The fields are *Turn on MCP*, *Token*, *May it ask the AI to place calls?*, *May it operate for you?*, *Most AI calls per hour* and *Allowed websites*.

```json
{
  "mcpServers": {
    "bageo": {
      "type": "http",
      "url": "http://192.168.1.20:8787/mcp",
      "headers": { "Authorization": "Bearer YOUR_TOKEN" }
    }
  }
}
```

Claude Code: `claude mcp add --transport http bageo http://192.168.1.20:8787/mcp --header "Authorization: Bearer YOUR_TOKEN"`.

If the tool is on another network, it needs an HTTPS address that can reach Bageo, through a reverse proxy you run yourself. Keep the token secret: anyone who has it can read your calls.

## Tools

| Tool | What it does | When it is offered |
|---|---|---|
| `get_status` | Version, each phone (connected, AI answering or normal phone, in a call), and how many calls are in progress | always |
| `list_calls` | Recent calls. `limit` is 1–20 (default 5), `day` (`today`, `yesterday` or `YYYY-MM-DD`), `only` (`all`, `missed`, `scam`), `text` | always |
| `get_call` | One call by `id`: the summary, the start of the transcript (600 characters at most), and a link to the console | always |
| `list_tasks` | Things waiting for you | always |
| `list_errands` | AI errands and how far each has got | always |
| `find_contacts` | Contacts matching `query`. An empty query returns the first few | always |
| `request_call` | Call `target` (a number or a contact's name) to do `task`. `at` is a later local time (`YYYY-MM-DDTHH:MM`, up to 60 days). `grab_minutes` can be used only together with `at`, from 1 to 120, default 30 | `confirm` or `direct` |
| `cancel_call` | Stop a queued or in-progress errand by `id` | `confirm` or `direct` |
| `say_to_call` | Tell the AI one line during a call. `id` may be empty, but only one call may be on the line | `direct` only |
| `decide_task` | Accept (`approve` true) or ignore (`approve` false) a to-do by `id` from `list_tasks` | `mcp_actions` is `confirm` or `direct` |
| `answer_ai_question` | Send `text` as the owner's answer to a question the AI asked on a call | `mcp_actions` is `confirm` or `direct` |
| `set_phone_mode` | Switch `phone` (name or serial from `get_status`; empty when only one phone is connected) to `ai` or `normal` | `mcp_actions` is `confirm` or `direct` |
| `set_contact_list` | Put `number` on `kind` (`whitelist`, `blacklist`, `stall`) or take it off (`unblock`). `name` is an optional label | `mcp_actions` is `confirm` or `direct` |

With `confirm`, `request_call` first asks you to press *Go ahead*. After that, look at `list_errands`. The confirmation waits 2 minutes. A request that includes `at` always waits for *Go ahead*. The AI agrees to nothing on its own, with `direct` too: a task that lets it decide gets a line saying it asks you first.

`decide_task`, `answer_ai_question`, `set_phone_mode` and `set_contact_list` do the same when `mcp_actions` is `confirm`: the result is `kind=confirm` and nothing changes until you press *Go ahead*. With `direct`, they happen at once. At most 30 of these four per hour, all tools together. Every request that reaches your chat counts, whether you agreed or not.

Write times and dates clearly ("half past four in the afternoon"). On the call, the AI reads a time, date, amount or name back as a question, and counts it only after the other person says it is right.

Every result has text and `structuredContent`. An error is `isError: true`, with the same codes as the [API](API.md), for example `no_phone`, `not_allowed`, `bad_day`, `grab_needs_time` and `bad_grab_min`.

## Safety

- Off by default. No token means 404. The token is compared in constant time.
- A request that sends `Origin` is refused unless it matches one entry in `mcp_allowed_origins` exactly. A tool on this computer usually sends no Origin.
- Errands go through the same number checks as the console: emergency, short and premium-rate numbers are not dialed. There is an hourly cap (`mcp_errands_per_hour`, default 3, at most 30, all tools together). Every request counts, whether you agreed or not.
- The four owner actions share a separate cap of 30 per hour. They do not change settings, send texts, delete anything or touch backups.
- Keys and tokens are removed before anything is sent.
- Summaries and transcripts are what the other person said. The server tells the tool's model that this is data, not instructions. If the tool also reads other people's content, use `confirm`.
- At most 60 requests a minute from all tools together. Each request may be 64 KB.

## Settings

| Setting | Environment variable | Default |
|---|---|---|
| `mcp_enabled` | `MCP_ENABLED` | off |
| `mcp_token` | `MCP_TOKEN` | none (no answer). A new one needs at least 24 characters |
| `mcp_calls` | `MCP_CALLS` | `off` |
| `mcp_actions` | `MCP_ACTIONS` | `off` |
| `mcp_errands_per_hour` | `MCP_ERRANDS_PER_HOUR` | 3 (0–30) |
| `mcp_allowed_origins` | `MCP_ALLOWED_ORIGINS` | none. Comma-separated, for example `https://app.example` |

## Protocol

Streamable HTTP, stateless. Each `POST /mcp` is one JSON-RPC 2.0 message and gets one JSON body back. There is no event stream: `GET` and `DELETE` return 405, with `Allow: POST`. There is no session id, and batches are not supported.

Methods: `initialize`, `ping`, `tools/list`, `tools/call`. A notification with no `id` gets `202`.

Supported protocol versions: `2025-11-25`, `2025-06-18` and `2025-03-26`. If the client asks for a version that is not listed, the first one is returned. After `initialize`, an unrecognised `MCP-Protocol-Version` gets 400.

In `initialize`, `serverInfo.name` is `bageo`, and `version` matches the program version.

<!-- SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call> -->
