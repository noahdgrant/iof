# Using AI agents with IoF

<!-- group: Operate a fleet -->

Give your coding agent IoF's skills, so it knows how to work with IoF, and connect an AI agent to IoF's MCP server, so it can read and change your flags and devices.

## Give your agent IoF's skills

IoF ships an [Agent Skill](https://agentskills.io) for each kind of reader. A skill tells a coding agent what to do and points it to the guides for how:

| Skill | For | What it covers |
|---|---|---|
| [`iof-operator`](../skills/iof-operator/SKILL.md) | Operator | The `iof` command: flags, groups and devices, why a device refused a flag set or reverted a flag, History, and the MCP server below |
| [`iof-firmware`](../skills/iof-firmware/SKILL.md) | Firmware developer | Adding the agent to a firmware on any platform, the settings IoF gives no default, reading and confirming a flag, and connecting a transport |
| [`iof-integrator`](../skills/iof-integrator/SKILL.md) | Integrator | Writing a connector and passing the conformance suite |

Each skill is a folder with a `SKILL.md`. Copy the ones you need, from the release that matches your IoF server and agent, into the folder your coding agent reads skills from, as the [skills' README](../skills/README.md#install) shows.

## Connect an agent over MCP

Each action of the [operator API](../design/server.md#operator-api) is a tool of IoF's [MCP](https://modelcontextprotocol.io) server. IoF's guides, as of the version your server runs, and those of the plugins its project is granted, are resources the agent can list and read, `iof://guides/<name>` and `iof://plugin-guides/<plugin>`. The [MCP server design](../design/mcp.md) says how it behaves.

### 1. Give the agent a key of its own

The agent can do what its key can, and the change log names the key. Make one with the least [level](../design/roles.md#levels) that does the job. A viewer reads and changes nothing:

```sh
iof key create agent viewer
```

A member creates flags and changes only those it owns:

```sh
iof key create agent member
```

The command prints the key once.

### 2. Connect the agent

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

### What to know

- Every change is real and reaches devices at their next check-in. Have your client ask you before it runs a tool that is not read-only.
- A tool takes a `project` argument. Without it, a call acts in `IOF_PROJECT` or the `IoF-Project` header, else in the key's own project.
- `createKey`, `createWebhook` and `createDecisionHook` answer a new secret, which then sits in the agent's conversation. Make those with `iof` or the web UI if that matters to you.
- `/mcp` counts against the server's [rate limit and size limits](../design/server.md#the-edge) like any request, and refuses requests from a web page.
