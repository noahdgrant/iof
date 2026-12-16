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
git clone --depth 1 --branch v0.3.1 https://github.com/noahdgrant/iof
mkdir -p .claude/skills
cp -r iof/skills/iof-operator .claude/skills/
```
<!-- x-release-please-end -->

## Evals

A change to the `iof` command, the operator API, the agent or the conformance suite that breaks a skill fails the checks (`scripts/check.sh`):

- [`scripts/check-skills.py`](../scripts/check-skills.py), in the docs part, checks each skill's format and that its links work once its folder is copied, for every skill. A link to a file of the repository is pinned to the release in a reference definition, `[label]: https://github.com/noahdgrant/iof/blob/vX.Y.Z/path`, one to a line between the `x-release-please` markers at the end of the skill's file, since a release moves only the first version on a line. For `iof-firmware` and each platform's guide it also checks that every call and setting of the agent they name is one that platform has and that every setting with no default is named.
- `server/iof-cli/tests/skills.rs`, in the skills part and the server part, runs every `iof` command in a skill through the command's own parser, and checks every field `iof-operator` reads is in the operator API's OpenAPI document.
- `integrator_skill_command_passes` in `tests/conformance/tests/suite.rs`, in the conformance part, runs the suite with the command `iof-integrator` gives, against the suite's stub connector.
