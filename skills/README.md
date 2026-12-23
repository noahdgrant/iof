# Agent skills

[Agent Skills](https://agentskills.io) that teach a coding agent to work with IoF, one for each audience:

| Skill | For | What it covers |
|---|---|---|
| [`iof-operator`](iof-operator/SKILL.md) | Operator | The `iof` command: flags, groups, devices, disabling a flag everywhere, why a device refused a flag set or reverted a flag, the change log, and the MCP server |
| [`iof-firmware`](iof-firmware/SKILL.md) | Firmware developer | Adding the agent on any platform with a port, the settings IoF gives no default, reading and confirming a flag, recording a crash, connecting a transport and how signatures are checked |
| [`iof-integrator`](iof-integrator/SKILL.md) | Integrator | Writing a connector and passing the conformance suite |

Each skill points to the [install guide](../docs/install.md), the [firmware guides](../docs/firmware.md), the [connector guide](../docs/connector.md) and the Terms of the [requirements](../requirements/iof.md#terms) instead of repeating them, so a skill says what to do and the guides say how.

## Install

Each skill is a plain folder with a `SKILL.md`, with no plugin packaging. Copy or link the folders you need, from the release tag that matches your IoF server and agent, into the skills folder your coding agent reads, such as `.claude/skills/` in your project for Claude Code:

<!-- x-release-please-start-version -->
```sh
git clone --depth 1 --branch v0.4.0 https://github.com/noahdgrant/iof
mkdir -p .claude/skills
cp -r iof/skills/iof-operator .claude/skills/
```
<!-- x-release-please-end -->

