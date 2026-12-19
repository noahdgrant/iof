# Let an AI agent operate IoF over MCP

<!-- group: Run the server -->

IoF is an [MCP](https://modelcontextprotocol.io) server. Each action of the [operator API](../design/server.md#operator-api) is a tool, so an AI agent can read your flags and devices and change them. IoF's guides, as of the version your server runs, and those of the plugins its project is granted, are resources it can list and read, `iof://guides/<name>` and `iof://plugin-guides/<plugin>`. The [MCP server design](../design/mcp.md) says how it behaves.

## 1. Give the agent a key of its own

The agent can do what its key can, and the change log names the key. Make one with the least [role and limits](../design/roles.md) that do the job. A viewer reads and changes nothing:

```sh
iof key create agent viewer
```

An operator limited to one group changes flags there only:

```sh
iof key create agent operator --group beta
```

The command prints the key once.

## 2. Connect the agent

Pick one. How you register a server differs between MCP clients; many take JSON of this shape.

**Over stdio**, the client starts [`iof`](install.md#7-check-it-with-iof) on the agent's machine:

```json
{
  "mcpServers": {
    "iof": {
      "command": "iof",
      "args": ["mcp"],
      "env": {
        "IOF_SERVER": "https://iof.example.net",
        "IOF_KEY": "<the agent's key>"
      }
    }
  }
}
```

**Over HTTP**, the client connects to the server's `/mcp` with nothing installed:

```json
{
  "mcpServers": {
    "iof": {
      "type": "http",
      "url": "https://iof.example.net/mcp",
      "headers": { "Authorization": "Bearer <the agent's key>" }
    }
  }
}
```

Keep a file that holds the key out of version control.

## What to know

- Every change is real and reaches devices at their next check-in. Have your client ask you before it runs a tool that is not read-only.
- A tool takes a `project` argument. Without it, a call acts in `IOF_PROJECT` or the `IoF-Project` header, else in the key's own project.
- `createKey`, `createWebhook` and `createDecisionHook` answer a new secret, which then sits in the agent's conversation. Make those with `iof` or the web UI if that matters to you.
- `/mcp` counts against the server's [rate limit and size limits](../design/server.md#the-edge) like any request, and refuses requests from a web page.
