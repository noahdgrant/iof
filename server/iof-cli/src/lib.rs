//! `iof`, the operator's command-line tool (IOF-44). It has one command for each route of
//! the operator API, and makes each call through the `iof-client` crate, so the command,
//! the crate and the API can't drift: see "Operator API" in `design/server.md` and
//! `design/rust-client.md`. What a command prints is the route's answer, described by the
//! server's OpenAPI document (`iof api show`). `iof mcp` is the exception: it serves those
//! routes to an AI agent as MCP tools (`design/mcp.md`).

use std::collections::{BTreeMap, HashMap};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use clap::{Args, CommandFactory, Parser, Subcommand, ValueEnum};
use iof_client::{
    Attachment, ChangeLogQuery, Client, Condition, DeviceQuery, FieldEdit, FieldTarget, Fields,
    FirmwareLimit, FlagChange, FlagQuery, FlagSelector, FlagState, Health, KeyQuery, Limits,
    ManySetting, NewFlag, OnNoAnswer, Page, Party, PersonQuery, PluginFieldSource, PluginGrant,
    PluginHook, Reported, Role, Scope, Setting, StaleCriteria, StandingChange, TeamLink,
    TemplateParts, TemplateSettings, publisher_fingerprint,
};
use serde::Serialize;
use serde_json::{Value, json};

mod act;
mod check;
pub mod convert;
pub mod docs;
mod mcp;
mod moves;

#[derive(Parser)]
#[command(
    name = "iof",
    version,
    about = "Turn flags on and off through an IoF server's operator API",
    after_help = "\
Settings:
  IOF_SERVER   The server's URL, such as https://iof.example.net (or --server)
  IOF_KEY      An operator key. It is read only from the environment, so it never shows in a
               process list
  IOF_PROJECT  The project to act in (or --project). Without it, the key's own, which for an
               system admin is \"default\"

Output:
  A command prints the route's JSON answer on stdout, as the server's OpenAPI document
  (`iof api show`) describes it, and prints nothing when the route answers with no body.
  Errors go to stderr.

Exit codes:
  0  done
  1  the server refused the request, `flag check` found a flag the server does not
     have or, with --strict, a closed one, `flag sync` needs a template, or `convert`
     left something out without --accept-gaps
  2  iof could not run: a usage mistake, a missing setting, no answer from the
     server, or a change the server may have applied before its answer failed

Example:
  IOF_SERVER=https://iof.example.net IOF_KEY=... iof flag set dark-mode on --group beta"
)]
pub struct Cli {
    /// The server's URL
    #[arg(long, env = "IOF_SERVER", global = true, hide_env_values = true)]
    pub server: Option<String>,

    /// The project to act in
    #[arg(long, env = "IOF_PROJECT", global = true, hide_env_values = true)]
    pub project: Option<String>,

    #[command(subcommand)]
    pub command: Noun,
}

#[derive(Subcommand)]
pub enum Noun {
    /// Create, set, freeze, disable and delete flags, and add and remove their owners
    #[command(subcommand)]
    Flag(FlagVerb),
    /// List, create, edit and delete flag templates, which flags are created from
    #[command(subcommand)]
    Template(TemplateVerb),
    /// Create groups and set their devices
    #[command(subcommand)]
    Group(GroupVerb),
    /// Hold groups off every flag of the project, whatever the flags' settings, as an admin
    #[command(subcommand, name = "standing-exclusion")]
    StandingExclusion(StandingVerb),
    /// List, show and delete devices, and ask one for a full report
    #[command(subcommand)]
    Device(DeviceVerb),
    /// Define the custom fields of devices and flags
    #[command(subcommand)]
    Field(FieldVerb),
    /// Create, list, set the access of and revoke operator and connector keys
    #[command(subcommand)]
    Key(KeyVerb),
    /// List the people who sign in to the web UI, and set their access
    #[command(subcommand)]
    Person(PersonVerb),
    /// List, create, edit and delete teams, and set their members
    #[command(subcommand)]
    Team(TeamVerb),
    /// Create, edit and delete the endpoints IoF tells what it did
    #[command(subcommand)]
    Webhook(WebhookVerb),
    /// See what was sent to a webhook, and what failed
    #[command(subcommand)]
    Delivery(DeliveryVerb),
    /// Create, edit and delete the services asked before a change takes effect
    #[command(subcommand, name = "decision-hook")]
    DecisionHook(DecisionHookVerb),
    /// Install, grant, turn on and off, upgrade and delete plugins, as a system admin
    #[command(subcommand)]
    Plugin(PluginVerb),
    /// Trust the publishers whose signed plugins may be installed, as a system admin
    #[command(subcommand)]
    Publisher(PublisherVerb),
    /// Give a percentage rollout steps, and edit, pause, resume and stop them (needs the
    /// rollout schedules plugin on)
    #[command(subcommand)]
    Schedule(ScheduleVerb),
    /// Read the project's change log
    #[command(subcommand, name = "change-log")]
    ChangeLog(ChangeLogVerb),
    /// Make the project match a file of flags, groups, settings and field values, or
    /// leave it as it is
    #[command(after_help = "Example:\n  iof import fleet.json --dry-run\n\n\
                            The file creates what it names, changes what exists to match it, and removes\n\
                            nothing. One with an error is refused whole, naming the line. A dry run prints\n\
                            the changes first and then counts devices: its `counts` is null, and why is on\n\
                            stderr, when they could not be counted. docs/import.md in\n\
                            IoF's repository describes the format.")]
    Import {
        /// The file, or - to read standard input
        file: PathBuf,
        /// Say what the file would change, what to know of it and how many devices it turns
        /// each flag on and off for, without changing it
        #[arg(long)]
        dry_run: bool,
    },
    /// Print the project's current state as a file `iof import` takes
    #[command(after_help = "Example:\n  iof export > fleet.json")]
    Export,
    /// Write what another flag tool holds as a file `iof import` takes, and say what it
    /// left out. It calls no IoF server and needs no key
    #[command(subcommand)]
    Convert(convert::Invocation),
    /// Read IoF's guides, as of this version, and the project's plugins' guides. IoF's
    /// need no server and no key
    #[command(
        after_help = "Example:\n  iof docs\n  iof docs zephyr\n  iof docs search rollout schedule\n\n\
                            With no guide, it lists them, one a line. A guide prints as Markdown, each link\n\
                            to another guide as the command that prints it. With IOF_SERVER and IOF_KEY it\n\
                            also lists, prints and searches the guides of the plugins the project is granted,\n\
                            and says on stderr when it can't."
    )]
    Docs(docs::Docs),
    /// List and create projects
    #[command(subcommand)]
    Project(ProjectVerb),
    /// Make people system admins, who manage projects, plugins and who else is one
    #[command(subcommand, name = "system-admin")]
    SystemAdmin(SystemAdminVerb),
    /// Read the change log of the install
    #[command(subcommand, name = "install-log")]
    InstallLog(InstallLogVerb),
    /// Read the operator API's OpenAPI document
    #[command(subcommand)]
    Api(ApiVerb),
    /// Serve the operator API to an AI agent as MCP tools, on stdin and stdout
    #[command(after_help = "Example:\n  iof mcp\n\n\
                            An MCP client starts this command and talks to it until it closes stdin. Each tool\n\
                            is one route of the operator API, called with IOF_KEY, so give the agent a key of\n\
                            its own with the least role it needs. stdout carries only MCP messages.")]
    Mcp,
}

#[derive(Subcommand)]
pub enum FlagVerb {
    /// List every flag with its limits, settings, last change and whether it is disabled or
    /// frozen, or those asked for
    #[command(
        after_help = "Example:\n  iof flag list --disabled --sort -created_at \
                            --limit 20"
    )]
    List(FlagList),
    /// Show one flag with its limits, settings, last change and whether it is disabled or
    /// frozen
    #[command(after_help = "Example:\n  iof flag show dark-mode")]
    Show { name: String },
    /// Count the devices a flag is on for, on trial, confirmed, reverted by reason, on for
    /// and not yet reporting it, and off for and still running it
    #[command(after_help = "Example:\n  iof flag status dark-mode")]
    Status { name: String },
    /// Count the devices that reverted a flag by reason, firmware version and hardware
    /// revision. `iof device list --flag NAME --state reverted` lists them
    #[command(after_help = "Example:\n  iof flag reverts dark-mode")]
    Reverts { name: String },
    /// Create a flag. A name already used is refused
    #[command(
        after_help = "Example:\n  iof flag create dark-mode --description \"A darker screen\"\n  \
                      iof flag create dark-mode --template radio\n  \
                      iof flag create dark-mode --firmware-range 2.1.0.. --hardware B\n  \
                      iof flag create dark-mode --field ticket=UI-12"
    )]
    Create {
        name: String,
        /// What the flag turns on. With --template, it takes the place of the template's
        #[arg(long)]
        description: Option<String>,
        /// Create the flag from this flag template, which gives it its limits, owners, field
        /// values and first settings
        #[arg(long)]
        template: Option<String>,
        /// A firmware version the flag may run on, exactly. With --template, the limits
        /// narrow the template's
        #[arg(long = "firmware", value_name = "VERSION")]
        firmware: Vec<String>,
        /// A range of versions of dot-separated numbers, such as 38.30 or 1.2.3.4, the flag
        /// may run on: MIN..MAX, MIN.. or ..MAX
        #[arg(long = "firmware-range", value_name = "RANGE")]
        firmware_range: Vec<String>,
        /// A hardware revision the flag may run on
        #[arg(long = "hardware", value_name = "REVISION")]
        hardware: Vec<String>,
        /// The flag's value of a custom field. With --template, it takes the place of the
        /// template's value of that field
        #[arg(long = "field", value_name = "NAME=VALUE", value_parser = field)]
        fields: Vec<(String, String)>,
        /// A custom field the flag is to have no value of, though the template gives one
        #[arg(long = "no-field", value_name = "NAME", requires = "template")]
        no_fields: Vec<String>,
    },
    /// Delete a flag made by mistake, with its settings, limits and retries. To finish with
    /// a flag, close it: that keeps its record
    #[command(after_help = "Example:\n  iof flag delete dark-mode --yes")]
    Delete {
        name: String,
        /// Delete it although devices still declare it, which turns it off on them
        #[arg(long)]
        force: bool,
        /// Confirm the deletion
        #[arg(long)]
        yes: bool,
        /// Say how many devices the change turns it on and off for, without making it
        #[arg(long)]
        dry_run: bool,
    },
    /// Replace the flag's firmware and hardware limits. With none, the flag has no limits.
    /// With --narrow, narrow the limits of every flag chosen instead, in one change: each
    /// may then run only where both its limits and those given allow. Nothing is narrowed
    /// when any flag would be left nowhere to run
    #[command(
        after_help = "Example:\n  iof flag limit dark-mode --firmware 2.0.0-rc1 --firmware-range 2.1.0.. --hardware B\n  \
                      iof flag limit --narrow --matching 'radio-*' --state active --firmware-range 2.1.0.. --dry-run"
    )]
    Limit {
        /// The flag. With --narrow, the flags to narrow, if any
        #[arg(value_name = "NAME")]
        names: Vec<String>,
        /// Narrow the limits of the flags chosen by name and the options below, which must
        /// all hold, instead of replacing one flag's
        #[arg(long)]
        narrow: bool,
        /// With --narrow, choose every flag
        #[arg(long, requires = "narrow")]
        all: bool,
        /// With --narrow, choose the flags whose name matches, where * stands for any text
        /// and ? for any one character
        #[arg(long, value_name = "PATTERN", requires = "narrow")]
        matching: Option<String>,
        /// With --narrow, choose the flags in this lifecycle state
        #[arg(long, value_enum, requires = "narrow")]
        state: Option<ListedState>,
        /// With --narrow, choose the flags made from this flag template
        #[arg(long, requires = "narrow")]
        template: Option<String>,
        /// With --narrow, choose the flags this owns, as KIND:ID, such as team:3
        #[arg(long, value_name = "KIND:ID", value_parser = owner, requires = "narrow")]
        owner: Option<Party>,
        /// With --narrow, choose the flags with this value of a flag field
        #[arg(long, value_name = "NAME=VALUE", value_parser = pair, requires = "narrow")]
        field: Option<(String, String)>,
        /// A firmware version the flag may run on, exactly
        #[arg(long = "firmware", value_name = "VERSION")]
        firmware: Vec<String>,
        /// A range of versions of dot-separated numbers, such as 38.30 or 1.2.3.4, the flag
        /// may run on: MIN..MAX, MIN.. or ..MAX
        #[arg(long = "firmware-range", value_name = "RANGE")]
        firmware_range: Vec<String>,
        /// A hardware revision the flag may run on
        #[arg(long = "hardware", value_name = "REVISION")]
        hardware: Vec<String>,
        /// Say how many devices the change turns it on and off for, without making it
        #[arg(long)]
        dry_run: bool,
    },
    /// Set the flag on, off, unset or to a percentage, for all devices, a group or one device.
    /// Name several flags, or choose them with --all or the options below, which must all
    /// hold, to set the same on each in one change
    #[command(after_help = "Example:\n  iof flag set dark-mode on --group beta\n  \
                            iof flag set dark-mode 25%\n  \
                            iof flag set --all --state active --group vip-devices off --dry-run")]
    Set {
        #[command(flatten)]
        given: Named,
        /// Set it for this group instead of all devices
        #[arg(long, conflicts_with = "device")]
        group: Option<String>,
        /// Set it for this device instead of all devices
        #[arg(long)]
        device: Option<String>,
        /// Choose every flag
        #[arg(long)]
        all: bool,
        /// Choose the flags whose name matches, where * stands for any text and ? for any
        /// one character
        #[arg(long, value_name = "PATTERN")]
        matching: Option<String>,
        /// Choose the flags in this lifecycle state. Only an active flag takes a setting
        #[arg(long, value_enum)]
        state: Option<ListedState>,
        /// Choose the flags made from this flag template
        #[arg(long)]
        template: Option<String>,
        /// Choose the flags this owns, as KIND:ID, such as team:3
        #[arg(long, value_name = "KIND:ID", value_parser = owner)]
        owner: Option<Party>,
        /// Choose the flags with this value of a flag field
        #[arg(long, value_name = "NAME=VALUE", value_parser = pair)]
        field: Option<(String, String)>,
        /// Leave each chosen flag that has a setting of its own for the group, device or all
        /// devices as it is
        #[arg(long)]
        skip_set: bool,
        /// Say how many devices the change turns it on and off for, without making it
        #[arg(long)]
        dry_run: bool,
    },
    /// Disable the flag: off on every device, whatever its settings say
    #[command(after_help = "Example:\n  iof flag disable dark-mode")]
    Disable {
        name: String,
        /// Say how many devices the change turns it on and off for, without making it
        #[arg(long)]
        dry_run: bool,
    },
    /// Freeze the flag: the devices that have it keep it, and no other device gets it. What you
    /// set while it is frozen takes effect once you unfreeze it
    #[command(after_help = "Example:\n  iof flag freeze dark-mode")]
    Freeze {
        name: String,
        /// Say how many devices keep the flag, without freezing it
        #[arg(long)]
        dry_run: bool,
    },
    /// Unfreeze a frozen flag, which its settings then decide again
    #[command(after_help = "Example:\n  iof flag unfreeze dark-mode --yes")]
    Unfreeze {
        name: String,
        /// Confirm unfreezing it
        #[arg(long)]
        yes: bool,
        /// Say how many devices the change turns it on and off for, without making it
        #[arg(long)]
        dry_run: bool,
    },
    /// Enable a disabled flag. By default this clears its settings and ends its freeze, so it
    /// stays off until you choose who gets it. If the server has restore_on_enable, both stay
    /// and the devices they turn on get it again. A flag closed as kept keeps its settings either way
    /// and is on again for every device that declares it
    #[command(after_help = "Example:\n  iof flag enable dark-mode --yes")]
    Enable {
        name: String,
        /// Confirm enabling it
        #[arg(long)]
        yes: bool,
        /// Say how many devices the change turns it on and off for, without making it
        #[arg(long)]
        dry_run: bool,
    },
    /// Retry the flag on one device, or on every device that reverted it
    #[command(after_help = "Example:\n  iof flag retry dark-mode --device sensor-17")]
    Retry {
        name: String,
        /// Retry on this device only
        #[arg(long)]
        device: Option<String>,
        /// Say how many devices the retry reaches, without making it
        #[arg(long)]
        dry_run: bool,
    },
    /// Close a flag to finish with it. Until devices have firmware without it, they get the
    /// outcome you choose, whatever its settings say
    #[command(
        group = clap::ArgGroup::new("outcome").required(true),
        after_help = "Example:\n  iof flag close dark-mode --kept --yes"
    )]
    Close {
        name: String,
        /// The behaviour stays in the firmware: the flag is on for every device
        #[arg(long, group = "outcome")]
        kept: bool,
        /// The behaviour comes out of the firmware: the flag is off on every device
        #[arg(long, group = "outcome")]
        dropped: bool,
        /// Confirm closing it
        #[arg(long)]
        yes: bool,
        /// Say how many devices the change turns it on and off for, without making it
        #[arg(long)]
        dry_run: bool,
    },
    /// Reopen a closed flag, which works as its settings say again
    #[command(after_help = "Example:\n  iof flag reopen dark-mode --yes")]
    Reopen {
        name: String,
        /// Confirm reopening it
        #[arg(long)]
        yes: bool,
        /// Say how many devices the change turns it on and off for, without making it
        #[arg(long)]
        dry_run: bool,
    },
    /// Report each flag's age, share of devices on and declaring versions, and which
    /// are stale by what you give. With nothing given, none is stale
    #[command(
        after_help = "Example:\n  iof flag stale --kept-days 30 --on-at-least 100 \
                      --not-declared-from 2.0.0"
    )]
    Stale {
        /// An active flag this many days in the state is stale
        #[arg(long, value_name = "DAYS")]
        active_days: Option<u32>,
        /// The same for a flag closed as kept
        #[arg(long, value_name = "DAYS")]
        kept_days: Option<u32>,
        /// The same for a flag closed as dropped
        #[arg(long, value_name = "DAYS")]
        dropped_days: Option<u32>,
        /// Stale when at least this percentage of the devices declaring it have it on
        #[arg(long, value_name = "PERCENT")]
        on_at_least: Option<u8>,
        /// Stale when at most this percentage of the devices declaring it have it on
        #[arg(long, value_name = "PERCENT")]
        on_at_most: Option<u8>,
        /// Stale when no device on this version or later declares it
        #[arg(long, value_name = "VERSION")]
        not_declared_from: Option<String>,
    },
    /// Compare a firmware's folder of flag files with the server's flags, for its CI.
    /// Warns of each flag that is closed, and exits 1 when the server does not have one
    #[command(after_help = "Example:\n  iof flag check flags")]
    Check {
        /// The folder of flag files, one for each flag, NAME.live or NAME.restart
        folder: PathBuf,
        /// Exit 1 for a closed flag too
        #[arg(long)]
        strict: bool,
    },
    /// Create, off, each flag a firmware's folder of flag files declares that the project
    /// lacks, for the firmware's CI. Changes no flag that exists, warns of each declared flag
    /// that is closed, and notes each active flag the folder no longer declares
    #[command(after_help = "Example:\n  iof flag sync flags --dry-run\n  \
                            iof flag sync flags --template radio --min-firmware 2.4.0\n\n\
                            Every flag is created in one change, or none is. A new flag's description\n\
                            is the first # comment line of its file. It prints the flags new to the\n\
                            project, the declared flags that are closed and the active flags the folder\n\
                            no longer declares. docs/ci.md in IoF's repository runs it from CI.")]
    Sync {
        /// The folder of flag files, one for each flag, NAME.live or NAME.restart
        folder: PathBuf,
        /// Create each flag from this flag template
        #[arg(long)]
        template: Option<String>,
        /// Let each new flag run only on this firmware version and later, narrowing the
        /// template's limits: the version the firmware is built as
        #[arg(long, value_name = "VERSION")]
        min_firmware: Option<String>,
        /// Say what it would create, and create nothing
        #[arg(long)]
        dry_run: bool,
    },
    /// Make a key, person or team an owner of the flag
    #[command(after_help = "Example:\n  iof flag own dark-mode team 2")]
    Own {
        name: String,
        owner: OwnerKind,
        /// The key's, person's or team's ID
        id: i64,
    },
    /// Take an owner off the flag
    #[command(after_help = "Example:\n  iof flag disown dark-mode key 3")]
    Disown {
        name: String,
        owner: OwnerKind,
        /// The key's, person's or team's ID
        id: i64,
    },
    /// List the attachments the plugins granted the project declare, each with its title,
    /// its schema and whether its plugin is on
    #[command(after_help = "Example:\n  iof flag attachments")]
    Attachments,
    /// Set one of a plugin's attachments of the flag, from options its schema makes. The
    /// plugin checks the value while it is on
    #[command(
        disable_help_flag = true,
        after_help = "Example:\n  iof flag attach dark-mode rollout-schedules rollout \
                      --schedule-template standard\n\n`iof flag attachments` lists the \
                      attachments, and `iof flag attach <name> <plugin> <attachment> --help` the \
                      options of one."
    )]
    Attach {
        /// Print help: the options of the attachment, when a plugin and an attachment are
        /// named
        #[arg(short, long)]
        help: bool,
        #[arg(required_unless_present = "help")]
        name: Option<String>,
        /// The plugin that declares it
        #[arg(required_unless_present = "help")]
        plugin: Option<String>,
        /// The attachment, as `iof flag attachments` lists it
        #[arg(required_unless_present = "help")]
        attachment: Option<String>,
        /// The value as options its schema makes, such as --schedule-template standard, or
        /// as one JSON object
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        inputs: Vec<String>,
    },
    /// Take one of a plugin's attachments off the flag
    #[command(after_help = "Example:\n  iof flag detach dark-mode rollout-schedules rollout")]
    Detach {
        name: String,
        plugin: String,
        attachment: String,
    },
    /// Replace the flag's custom field values. With none and --yes, they are removed
    #[command(after_help = "Example:\n  iof flag fields dark-mode ticket=UI-12")]
    Fields {
        name: String,
        #[arg(value_name = "NAME=VALUE", value_parser = field)]
        fields: Vec<(String, String)>,
        /// Confirm removing every value, when none is given
        #[arg(long)]
        yes: bool,
    },
}

/// `NAME=VALUE`. The name ends at the first `=`, which no field's name holds.
fn field(text: &str) -> Result<(String, String), String> {
    text.split_once('=')
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .ok_or_else(|| "give name=value".to_owned())
}

#[derive(Clone, Copy, ValueEnum)]
pub enum FieldOn {
    Device,
    Flag,
}

impl From<FieldOn> for FieldTarget {
    fn from(on: FieldOn) -> Self {
        match on {
            FieldOn::Device => FieldTarget::Device,
            FieldOn::Flag => FieldTarget::Flag,
        }
    }
}

/// What `iof field edit` changes.
#[derive(clap::Args)]
pub struct FieldEditing {
    on: FieldOn,
    name: String,
    /// The field's new name. Its values, the groups' conditions and the flag templates follow
    /// it; the firmware, connector or plugin that sends the values must use it too
    #[arg(long = "name", value_name = "NEW_NAME")]
    to: Option<String>,
    /// The device field holds a version, which conditions may compare
    #[arg(long)]
    as_version: bool,
    /// The device field holds any text. Refused while a group compares versions of it
    #[arg(long, conflicts_with = "as_version")]
    as_text: bool,
    /// Operators set the device field
    #[arg(long, group = "source")]
    operators: bool,
    /// Devices report the device field, and no operator sets it
    #[arg(long, group = "source")]
    reported: bool,
    /// The connector sets the device field with a device's check-in, and no operator does.
    /// Give --must-be-known or --may-be-unknown with it
    #[arg(long, group = "source")]
    connector: bool,
    /// The project's field source, a plugin, sets the device field at a device's check-in, and
    /// no operator does. Give --must-be-known or --may-be-unknown with it
    #[arg(long, group = "source")]
    plugin: bool,
    /// A device with no value for the device field gets off a flag that a group using it sets
    /// off, or to a percentage under 100%
    #[arg(long)]
    must_be_known: bool,
    /// A device with no value for the device field is in no group that uses it, and nothing
    /// more
    #[arg(long, conflicts_with = "must_be_known")]
    may_be_unknown: bool,
    /// The device field, one the connector or a plugin sets, makes a group of each of its
    /// values at check-ins
    #[arg(long)]
    makes_groups: bool,
    /// The device field makes no more groups. Those it made stay, as ordinary groups
    #[arg(long, conflicts_with = "makes_groups")]
    makes_no_groups: bool,
    /// How many groups the field may make
    #[arg(long, conflicts_with = "makes_no_groups", value_parser = clap::value_parser!(u64).range(1..))]
    max_groups: Option<u64>,
    /// The field may make any number of groups
    #[arg(long, conflicts_with_all = ["max_groups", "makes_no_groups"])]
    no_max_groups: bool,
    /// A value the field may take, given once for each, in place of those it lists. Refused
    /// while a device, a flag or a flag template has another value, naming each
    #[arg(long = "choice", value_name = "VALUE")]
    choices: Vec<String>,
    /// The field takes any value: its list of choices is taken off
    #[arg(long, conflicts_with = "choices")]
    any_value: bool,
    /// Say how many devices the edit turns each flag on and off for, without making it
    #[arg(long)]
    dry_run: bool,
    /// Confirm what the edit turns on and off
    #[arg(long)]
    yes: bool,
}

impl FieldEditing {
    fn edit(&self) -> FieldEdit {
        let either = |yes: bool, no: bool| (yes || no).then_some(yes);
        let sourced = self.operators || self.reported || self.connector || self.plugin;
        FieldEdit {
            name: self.to.clone(),
            version: either(self.as_version, self.as_text),
            reported: sourced.then_some(self.reported),
            connector: sourced.then_some(self.connector),
            plugin: sourced.then_some(self.plugin),
            must_be_known: either(self.must_be_known, self.may_be_unknown),
            makes_groups: either(self.makes_groups, self.makes_no_groups),
            max_groups: match self.max_groups {
                Some(max) => Some(Some(max)),
                None => self.no_max_groups.then_some(None),
            },
            choices: (self.any_value || !self.choices.is_empty()).then(|| self.choices.clone()),
            was: None,
        }
    }
}

#[derive(Subcommand)]
pub enum FieldVerb {
    /// List the fields defined for devices and for flags
    #[command(after_help = "Example:\n  iof field list")]
    List,
    /// Define a field of devices or of flags, as a project's admin
    #[command(
        after_help = "Example:\n  iof field create device site\n  iof field create device tier --choice standard --choice vip\n  iof field create device modem --as-version\n  iof field create device channel --reported\n  iof field create device tier --must-be-known\n  iof field create device region --connector --may-be-unknown\n  iof field create device tier --plugin --must-be-known"
    )]
    Create {
        on: FieldOn,
        name: String,
        /// The device field holds a version, such as 38.30 or 1.2.3-rc.1, which conditions may compare
        #[arg(long)]
        as_version: bool,
        /// Devices report the device field, and no operator sets it
        #[arg(long)]
        reported: bool,
        /// The connector sets the device field with a device's check-in, and no operator
        /// does. Give --must-be-known or --may-be-unknown with it
        #[arg(long, conflicts_with = "reported", group = "set_by")]
        connector: bool,
        /// The project's field source, a plugin, sets the device field at a device's
        /// check-in, and no operator does. Give --must-be-known or --may-be-unknown with it
        #[arg(long, conflicts_with = "reported", group = "set_by")]
        plugin: bool,
        /// A device with no value for the device field gets off a flag that a group using
        /// it sets off, or to a percentage under 100%
        #[arg(long)]
        must_be_known: bool,
        /// A device with no value for the device field is in no group that uses it, and
        /// nothing more: the answer --connector and --plugin need when the field need not be
        /// known
        #[arg(long, conflicts_with = "must_be_known")]
        may_be_unknown: bool,
        /// A check-in that brings a value of the device field with no group makes the group
        /// NAME=VALUE, defined by the field equal to it. Only with --connector or --plugin
        #[arg(long, requires = "set_by")]
        makes_groups: bool,
        /// How many groups the field may make; with none, no limit
        #[arg(long, requires = "makes_groups", value_parser = clap::value_parser!(u64).range(1..))]
        max_groups: Option<u64>,
        /// A value the field may take, given once for each; with none, it takes any. Only
        /// for a field whose values operators set
        #[arg(long = "choice", value_name = "VALUE", conflicts_with_all = ["reported", "set_by"])]
        choices: Vec<String>,
    },
    /// Edit any part of a field, as a project's admin. What no flag names stays as it is, and
    /// so does every value. A field that must be known, or need no longer be, can turn flags
    /// off or on: that is told first, and made with --yes
    #[command(
        after_help = "Example:\n  iof field edit device tier --name plan\n  iof field edit device tier --choice standard --choice vip\n  iof field edit device modem --as-version\n  iof field edit device tier --connector --must-be-known --any-value --dry-run\n  iof field edit device site --makes-groups --max-groups 50"
    )]
    Edit(FieldEditing),
    /// Delete a field and its values, as a project's admin. One a group's match uses stays
    #[command(after_help = "Example:\n  iof field delete device site --yes")]
    Delete {
        on: FieldOn,
        name: String,
        /// Confirm the removal
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Clone, Copy, ValueEnum)]
pub enum OwnerKind {
    Key,
    Person,
    Team,
    Plugin,
}

impl OwnerKind {
    fn party(self, id: i64) -> Party {
        let kind = match self {
            OwnerKind::Key => iof_client::PartyKind::Key,
            OwnerKind::Person => iof_client::PartyKind::Person,
            OwnerKind::Team => iof_client::PartyKind::Team,
            OwnerKind::Plugin => iof_client::PartyKind::Plugin,
        };
        Party { kind, id }
    }
}

/// `on`, `off`, `unset` or a percentage from `0%` to `100%`.
fn setting(text: &str) -> Result<Setting, String> {
    let percentage = || {
        let digits = text.strip_suffix('%')?;
        let all_digits = digits.bytes().all(|byte| byte.is_ascii_digit());
        let share: u8 = digits.parse().ok()?;
        (all_digits && share <= 100).then_some(Setting::Percentage(share))
    };
    match text {
        "on" => Ok(Setting::On),
        "off" => Ok(Setting::Off),
        "unset" => Ok(Setting::Unset),
        _ => percentage()
            .ok_or_else(|| "give on, off, unset or a percentage from 0% to 100%".to_owned()),
    }
}

#[derive(Subcommand)]
pub enum TemplateVerb {
    /// List every flag template
    #[command(after_help = "Example:\n  iof template list")]
    List,
    /// Show one flag template
    #[command(after_help = "Example:\n  iof template show radio")]
    Show { name: String },
    /// Create a flag template. Every part is optional
    #[command(
        after_help = "Example:\n  iof template create radio --hardware B --owner team:2 \
                      --all-devices off --group beta=on"
    )]
    Create {
        name: String,
        #[command(flatten)]
        parts: TemplateArgs,
    },
    /// Replace the whole flag template: a part left out is gone, but for its attachments,
    /// which `iof template attach` and `detach` change. No flag made from it changes. With
    /// no part and --yes, it gives a new flag nothing
    #[command(after_help = "Example:\n  iof template edit radio --group beta=10%")]
    Edit {
        name: String,
        #[command(flatten)]
        parts: TemplateArgs,
        /// Confirm removing every part
        #[arg(long)]
        yes: bool,
    },
    /// Delete a flag template. The flags made from it keep what they were given
    #[command(after_help = "Example:\n  iof template delete radio --yes")]
    Delete {
        name: String,
        /// Confirm the removal
        #[arg(long)]
        yes: bool,
    },
    /// Set one of a plugin's attachments of the flag template, from options its schema
    /// makes, and leave the rest of the template as it is. No flag made from it changes
    #[command(
        disable_help_flag = true,
        after_help = "Example:\n  iof template attach radio rollout-schedules rollout \
                      --schedule-template standard\n\n`iof flag attachments` lists the \
                      attachments."
    )]
    Attach {
        /// Print help: the options of the attachment, when a plugin and an attachment are
        /// named
        #[arg(short, long)]
        help: bool,
        #[arg(required_unless_present = "help")]
        name: Option<String>,
        /// The plugin that declares it
        #[arg(required_unless_present = "help")]
        plugin: Option<String>,
        /// The attachment, as `iof flag attachments` lists it
        #[arg(required_unless_present = "help")]
        attachment: Option<String>,
        /// The value as options its schema makes, such as --schedule-template standard, or
        /// as one JSON object
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        inputs: Vec<String>,
    },
    /// Take one of a plugin's attachments off the flag template
    #[command(after_help = "Example:\n  iof template detach radio rollout-schedules rollout")]
    Detach {
        name: String,
        plugin: String,
        attachment: String,
    },
    /// Show whether every new flag must be created from a flag template
    #[command(after_help = "Example:\n  iof template requirement")]
    Requirement,
    /// Require every new flag to be created from a flag template. The project needs one
    #[command(after_help = "Example:\n  iof template require")]
    Require,
    /// Stop requiring a flag template for every new flag
    #[command(after_help = "Example:\n  iof template unrequire")]
    Unrequire,
}

/// The parts of a flag template.
#[derive(Args)]
pub struct TemplateArgs {
    /// What a new flag turns on
    #[arg(long)]
    description: Option<String>,
    /// A firmware version a new flag may run on, exactly
    #[arg(long = "firmware", value_name = "VERSION")]
    firmware: Vec<String>,
    /// A range of versions of dot-separated numbers, such as 38.30 or 1.2.3.4, a new flag
    /// may run on: MIN..MAX, MIN.. or ..MAX
    #[arg(long = "firmware-range", value_name = "RANGE")]
    firmware_range: Vec<String>,
    /// A hardware revision a new flag may run on
    #[arg(long = "hardware", value_name = "REVISION")]
    hardware: Vec<String>,
    /// An owner beside whoever creates the flag, as KIND:ID, such as team:2
    #[arg(long = "owner", value_name = "KIND:ID", value_parser = owner)]
    owners: Vec<Party>,
    /// A value of a flag field
    #[arg(long = "field", value_name = "NAME=VALUE", value_parser = pair)]
    fields: Vec<(String, String)>,
    /// A new flag's setting for all devices: on, off or a percentage such as 25%
    #[arg(long = "all-devices", value_name = "VALUE", value_parser = setting)]
    all_devices: Option<Setting>,
    /// A new flag's setting for a group, such as beta=on
    #[arg(long = "group", value_name = "GROUP=VALUE", value_parser = group_setting)]
    groups: Vec<(String, Setting)>,
}

impl TemplateArgs {
    fn parts(&self) -> Result<TemplateParts, Error> {
        let mut groups = BTreeMap::new();
        for (group, value) in &self.groups {
            if groups.insert(group.clone(), *value).is_some() {
                return Err(Error::CannotRun(format!("give the group \"{group}\" once")));
            }
        }
        Ok(TemplateParts {
            description: self.description.clone().unwrap_or_default(),
            limits: limits(&self.firmware, &self.firmware_range, &self.hardware)?,
            owners: self.owners.clone(),
            fields: values(&self.fields)?,
            settings: TemplateSettings {
                all_devices: self.all_devices,
                groups,
            },
            attachments: Vec::new(),
        })
    }
}

/// `GROUP=VALUE`, split at the last `=`, which no value holds.
fn group_setting(text: &str) -> Result<(String, Setting), String> {
    let (group, value) = text
        .rsplit_once('=')
        .ok_or_else(|| format!("\"{text}\" is not GROUP=VALUE"))?;
    Ok((group.to_owned(), setting(value)?))
}

/// The flags `iof flag set` names, then the setting, which clap reads as one list since a
/// list of names before a required value can't be left empty in clap.
pub struct Named {
    names: Vec<String>,
    value: Setting,
}

const NAMED: &str = "given";

impl clap::FromArgMatches for Named {
    fn from_arg_matches(matches: &clap::ArgMatches) -> Result<Self, clap::Error> {
        let given: Vec<String> = matches
            .get_many::<String>(NAMED)
            .map(|given| given.cloned().collect())
            .unwrap_or_default();
        let Some((value, names)) = given.split_last() else {
            let why = "give the value: on, off, unset or a percentage\n";
            return Err(clap::Error::raw(
                clap::error::ErrorKind::MissingRequiredArgument,
                why,
            ));
        };
        let value = setting(value).map_err(|why| {
            let said = format!("invalid value '{value}' for '<NAME>... <VALUE>': {why}\n");
            clap::Error::raw(clap::error::ErrorKind::ValueValidation, said)
        })?;
        Ok(Self {
            names: names.to_vec(),
            value,
        })
    }

    fn update_from_arg_matches(&mut self, matches: &clap::ArgMatches) -> Result<(), clap::Error> {
        *self = Self::from_arg_matches(matches)?;
        Ok(())
    }
}

impl Args for Named {
    fn augment_args(command: clap::Command) -> clap::Command {
        command.arg(
            clap::Arg::new(NAMED)
                .value_name("NAME>... <VALUE")
                .required(true)
                .num_args(1..)
                .help(
                    "The flag or flags, then the value: on, off, unset, or a percentage such as \
                     25%: on for that share of all devices or of the group. All devices' leaves \
                     the rest off; a group's leaves the rest to their other groups, so 0% is not \
                     off. Raising it keeps the devices already in",
                ),
        )
    }

    fn augment_args_for_update(command: clap::Command) -> clap::Command {
        Self::augment_args(command)
    }
}

/// The firmware and hardware limits as given.
fn limits(firmware: &[String], ranges: &[String], hardware: &[String]) -> Result<Limits, Error> {
    let mut limits = Limits {
        firmware: firmware.iter().cloned().map(FirmwareLimit::Exact).collect(),
        hardware: hardware.to_vec(),
    };
    for text in ranges {
        limits.firmware.push(range(text)?);
    }
    Ok(limits)
}

#[derive(Subcommand)]
pub enum GroupVerb {
    /// List every group, with its devices, or those asked for
    #[command(after_help = "Example:\n  iof group list --search lab --limit 20")]
    List(Paging),
    /// Create a group
    #[command(after_help = "Example:\n  iof group create beta")]
    Create { name: String },
    /// Replace the group's devices. With none, the group is emptied
    #[command(after_help = "Example:\n  iof group set beta sensor-17 sensor-18")]
    Set { name: String, devices: Vec<String> },
    /// Add devices to the group's list. A device need not have checked in, and one the
    /// group lists already stays as it is. Prints how many were added
    #[command(after_help = "Example:\n  iof group add beta sensor-17 sensor-18")]
    Add {
        name: String,
        #[arg(required = true)]
        devices: Vec<String>,
    },
    /// Remove devices from the group's list. Prints how many were removed
    #[command(after_help = "Example:\n  iof group remove beta sensor-17")]
    Remove {
        name: String,
        #[arg(required = true)]
        devices: Vec<String>,
    },
    /// Delete the group, with its devices or conditions. Refused while a flag has a setting
    /// for it. A group a field made is made again at the next check-in that brings its value
    #[command(after_help = "Example:\n  iof group delete beta --yes")]
    Delete {
        name: String,
        /// Confirm the deletion
        #[arg(long)]
        yes: bool,
    },
    /// List the group's devices, with what each reported; one that has not checked in
    /// has a null device
    #[command(after_help = "Example:\n  iof group devices beta --search sensor --limit 20")]
    Devices {
        name: String,
        #[command(flatten)]
        paging: Paging,
    },
    /// Define the group by conditions on fields: it holds the devices that meet all of
    /// them, or any one with --any. A condition is name=value, name!=value, "name in a,b",
    /// "name not in a,b", name^=a,b for a value that starts with one of them, case
    /// included, "name>=1.2.0", "name<2.0.0" or "name range 1.2.0..2.0.0", where the name
    /// is a device field, or firmware.version for a version comparison. A device with no
    /// value for a field meets no condition on it. With none and --yes, the match is
    /// removed and the group is empty
    #[command(
        after_help = "Example:\n  iof group match north site=oslo tier=beta\n  \
                      iof group match new --any 'firmware.version>=2.3.0' 'site not in oslo,bergen'\n\n\
                      Quote a condition with a space, < or >, which a shell reads otherwise."
    )]
    Match {
        name: String,
        #[arg(value_name = "CONDITION")]
        conditions: Vec<String>,
        /// One condition is enough; otherwise a device must meet them all
        #[arg(long)]
        any: bool,
        /// Confirm removing the match, when no value is given
        #[arg(long)]
        yes: bool,
    },
}

/// Standing exclusions (IOF-400): groups every flag of the project is off for.
#[derive(Subcommand)]
pub enum StandingVerb {
    /// List the project's standing exclusions, with why each group is held off and who
    /// added it
    #[command(after_help = "Example:\n  iof standing-exclusion list")]
    List,
    /// Make the group a standing exclusion, or give one a new note: every flag of the
    /// project, those made later included, is off on its devices, before a freeze, a
    /// closing as kept and every setting. While it holds a device that declares a flag, that
    /// flag can't be closed as kept. It only turns devices off, so no decision hook is asked
    #[command(
        group = clap::ArgGroup::new("note").required(true),
        after_help = "Example:\n  iof standing-exclusion add lab --why \"Lab units run no new behaviour\" --yes"
    )]
    Add {
        group: String,
        /// Why the project holds the group off every flag, shown beside it
        #[arg(long, group = "note")]
        why: Option<String>,
        /// Confirm adding it
        #[arg(long)]
        yes: bool,
        /// Say how many devices it turns each flag off for, without adding it
        #[arg(long)]
        dry_run: bool,
    },
    /// Remove the standing exclusion of the group, whose devices then get each flag as its
    /// settings say. Each flag it turns on is put to the decision hooks
    #[command(after_help = "Example:\n  iof standing-exclusion remove lab --yes")]
    Remove {
        group: String,
        /// Confirm removing it
        #[arg(long)]
        yes: bool,
        /// Say how many devices it turns each flag on for, without removing it
        #[arg(long)]
        dry_run: bool,
    },
}

#[derive(Subcommand)]
pub enum DeviceVerb {
    /// List every device that has checked in, or those asked for
    #[command(after_help = "Example:\n  iof device list --health reverted --group beta --limit 20")]
    List(Box<DeviceList>),
    /// Show one device: versions, key IDs, each flag's state and pending changes
    #[command(after_help = "Example:\n  iof device show sensor-17")]
    Show { id: String },
    /// Delete a device with its settings and group membership
    #[command(after_help = "Example:\n  iof device delete sensor-17 --yes")]
    Delete {
        id: String,
        /// Confirm the removal
        #[arg(long)]
        yes: bool,
    },
    /// Ask the device for a full report at its next check-in
    #[command(after_help = "Example:\n  iof device report sensor-17")]
    Report { id: String },
    /// Replace the device's custom field values. With none and --yes, they are removed
    #[command(after_help = "Example:\n  iof device fields sensor-17 site=oslo tier=beta")]
    Fields {
        id: String,
        #[arg(value_name = "NAME=VALUE", value_parser = field)]
        fields: Vec<(String, String)>,
        /// Confirm removing every value, when none is given
        #[arg(long)]
        yes: bool,
    },
}

/// Which part of a list to print, searched and sorted how. Without `--limit`, the whole
/// list.
#[derive(Args)]
pub struct Paging {
    /// Print one page of at most this many, with `total`, the number on every page, and
    /// `next_cursor` when another page follows
    #[arg(long)]
    limit: Option<u64>,
    /// Print the page after the one that gave this `next_cursor`. Give the same --limit,
    /// --sort and filters
    #[arg(long)]
    cursor: Option<String>,
    /// Only those that hold this text in a name or other searched column
    #[arg(long, value_name = "TEXT")]
    search: Option<String>,
    /// The column to order by, such as name, with a leading - for the other way round.
    /// The server names the columns each list takes
    #[arg(long, value_name = "COLUMN", allow_hyphen_values = true)]
    sort: Option<String>,
}

impl From<&Paging> for Page {
    fn from(paging: &Paging) -> Self {
        Page {
            limit: paging.limit,
            cursor: paging.cursor.clone(),
            search: paging.search.clone(),
            sort: paging.sort.clone(),
        }
    }
}

#[derive(Args)]
pub struct FlagList {
    #[command(flatten)]
    paging: Paging,
    /// Only flags in this lifecycle state
    #[arg(long, value_enum)]
    state: Option<ListedState>,
    /// Only flags that are disabled; `--disabled false` for those that are not
    #[arg(long, value_name = "BOOL", num_args = 0..=1, default_missing_value = "true")]
    disabled: Option<bool>,
    /// Only flags that are frozen; `--frozen false` for those that are not
    #[arg(long, value_name = "BOOL", num_args = 0..=1, default_missing_value = "true")]
    frozen: Option<bool>,
    /// Only flags this owns, as KIND:ID, such as team:3
    #[arg(long, value_name = "KIND:ID", value_parser = owner)]
    owner: Option<Party>,
    /// Only flags with a setting for this group
    #[arg(long, value_name = "GROUP")]
    group: Option<String>,
    /// Also count each flag's devices, as `iof flag status` does, and those each percentage
    /// takes in. It takes the longer the larger the fleet
    #[arg(long)]
    counts: bool,
}

#[derive(Args)]
pub struct KeyList {
    #[command(flatten)]
    paging: Paging,
    /// Only keys that are revoked; `--revoked false` for those that are not
    #[arg(long, value_name = "BOOL", num_args = 0..=1, default_missing_value = "true")]
    revoked: Option<bool>,
    /// Only the key with this ID
    #[arg(long)]
    id: Option<i64>,
}

#[derive(Args)]
pub struct PersonList {
    #[command(flatten)]
    paging: Paging,
    /// Only the person with this ID
    #[arg(long)]
    id: Option<i64>,
}

/// Every state a flag can be in.
#[derive(Clone, Copy, ValueEnum)]
pub enum ListedState {
    Active,
    Kept,
    Dropped,
}

impl From<ListedState> for FlagState {
    fn from(state: ListedState) -> Self {
        match state {
            ListedState::Active => FlagState::Active,
            ListedState::Kept => FlagState::Kept,
            ListedState::Dropped => FlagState::Dropped,
        }
    }
}

/// `KIND:ID` as an owner.
fn owner(text: &str) -> Result<Party, String> {
    text.split_once(':')
        .and_then(|(kind, id)| {
            let kind = OwnerKind::from_str(kind, false).ok()?;
            Some(kind.party(id.parse().ok()?))
        })
        .ok_or_else(|| {
            format!("\"{text}\" is not KIND:ID, with a kind of key, person, team or plugin")
        })
}

/// A duration such as `7d`, in milliseconds.
fn milliseconds(text: &str) -> Result<i64, String> {
    let units = [("m", 60_000), ("h", 3_600_000), ("d", 86_400_000)];
    units
        .iter()
        .find_map(|(unit, length)| {
            let number = text.strip_suffix(unit)?;
            let digits = number.bytes().all(|byte| byte.is_ascii_digit());
            let number: i64 = number.parse().ok().filter(|number| digits && *number > 0)?;
            number.checked_mul(*length)
        })
        .ok_or_else(|| {
            "a duration is a whole number above 0 and m, h or d, such as 30m, 12h or 7d".to_owned()
        })
}

/// The time `ago` milliseconds before now, in Unix milliseconds.
fn before_now(ago: i64) -> i64 {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
        });
    now.saturating_sub(ago)
}

#[derive(Args)]
pub struct DeviceList {
    #[command(flatten)]
    paging: Paging,
    /// Only devices that reverted a flag, that refused their latest flag set, or neither
    #[arg(long, value_enum)]
    health: Option<ListedHealth>,
    /// Only devices on this firmware version, or on any of them when given more than once
    #[arg(long, value_name = "VERSION")]
    firmware: Vec<String>,
    /// Only devices of this hardware revision, or of any of them when given more than once
    #[arg(long, value_name = "REVISION")]
    hardware: Vec<String>,
    /// Only devices that meet this condition, written as `iof group match` takes it, such as
    /// 'site!=oslo' or 'firmware.version<2.1'. Given more than once, all must hold
    #[arg(long = "where", value_name = "CONDITION")]
    conditions: Vec<String>,
    /// Only devices that have not checked in for this long, such as 30m, 12h or 7d
    #[arg(long, value_name = "DURATION", value_parser = milliseconds)]
    silent_for: Option<i64>,
    /// Only devices that have checked in within this long, such as 30m, 12h or 7d
    #[arg(long, value_name = "DURATION", value_parser = milliseconds)]
    seen_within: Option<i64>,
    /// Only devices in this group
    #[arg(long)]
    group: Option<String>,
    /// Only devices that keep this flag while it is frozen
    #[arg(long, value_name = "FLAG")]
    keeps: Option<String>,
    /// Only devices whose last report has this flag
    #[arg(long, value_name = "FLAG")]
    flag: Option<String>,
    /// Only devices whose last report has the flag of --flag in this state
    #[arg(long, value_enum, requires = "flag")]
    state: Option<ReportedState>,
}

#[derive(Clone, Copy, ValueEnum)]
pub enum ReportedState {
    Off,
    OnTrial,
    Confirmed,
    Reverted,
}

impl From<ReportedState> for Reported {
    fn from(state: ReportedState) -> Self {
        match state {
            ReportedState::Off => Reported::Off,
            ReportedState::OnTrial => Reported::OnTrial,
            ReportedState::Confirmed => Reported::Confirmed,
            ReportedState::Reverted => Reported::Reverted,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
pub enum ListedHealth {
    Ok,
    Reverted,
    Refused,
}

impl From<ListedHealth> for Health {
    fn from(health: ListedHealth) -> Self {
        match health {
            ListedHealth::Ok => Health::Ok,
            ListedHealth::Reverted => Health::Reverted,
            ListedHealth::Refused => Health::Refused,
        }
    }
}

#[derive(Args)]
pub struct ChangeList {
    #[command(flatten)]
    paging: Paging,
    /// Only entries about this flag
    #[arg(long, value_name = "NAME")]
    flag: Option<String>,
    /// Only entries of changes made under this name
    #[arg(long, value_name = "NAME")]
    by: Option<String>,
    /// Only entries of changes made by this kind of holder, with --by-id: a revoked key's
    /// name is free for another, and its ID is not
    #[arg(long, value_parser = ["key", "person", "plugin"], requires = "by_id")]
    by_kind: Option<String>,
    /// Only entries of changes made by the holder with this ID, with --by-kind
    #[arg(long, requires = "by_kind")]
    by_id: Option<i64>,
    /// Only entries of this action, such as disable_flag
    #[arg(long)]
    action: Option<String>,
}

/// What a key or a person may do in the project.
#[derive(Clone, Copy, ValueEnum)]
pub enum RoleArg {
    /// Reads flags, devices, groups, fields and the change log
    Viewer,
    /// A viewer that also creates flags and changes those they or one of their teams own
    Editor,
    /// Everything in the project
    ProjectAdmin,
}

impl From<RoleArg> for Role {
    fn from(role: RoleArg) -> Self {
        match role {
            RoleArg::Viewer => Role::Viewer,
            RoleArg::Editor => Role::Editor,
            RoleArg::ProjectAdmin => Role::ProjectAdmin,
        }
    }
}

/// What a new key may do: a role in the project, or the check-in call alone. No key is made a
/// system admin this way: `iof-server init` makes the first, and a person is made one with
/// `iof system-admin add`.
#[derive(Clone, Copy, ValueEnum)]
pub enum KeyAccess {
    /// An operator key that reads flags, devices, groups, fields and the change log
    Viewer,
    /// An operator key that also creates flags and changes those it or its teams own
    Editor,
    /// An operator key that does everything in the project
    ProjectAdmin,
    /// A key that reaches only the check-in call
    Connector,
}

#[derive(Subcommand)]
pub enum KeyVerb {
    /// Create an operator key with a role, or a connector key. The key is printed once and
    /// never again
    #[command(after_help = "Example:\n  iof key create bob editor")]
    Create {
        name: String,
        #[arg(value_name = "ROLE")]
        access: KeyAccess,
    },
    /// List every key you manage, revoked ones included, or those asked for
    #[command(after_help = "Example:\n  iof key list --search deploy --revoked false")]
    List(KeyList),
    /// Replace an operator key's role
    #[command(after_help = "Example:\n  iof key set 3 viewer")]
    Set { id: i64, role: RoleArg },
    /// Revoke a key, after which it is refused
    #[command(after_help = "Example:\n  iof key revoke 3 --yes")]
    Revoke {
        id: i64,
        /// Confirm the revocation
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Subcommand)]
pub enum PersonVerb {
    /// List every person who has signed in to the web UI that you manage, or those asked for
    #[command(after_help = "Example:\n  iof person list --sort -last_sign_in --limit 20")]
    List(PersonList),
    /// Set a person's role in IoF, so sign-in no longer takes it from the identity provider
    #[command(after_help = "Example:\n  iof person set 2 editor")]
    Set { id: i64, role: RoleArg },
}

#[derive(Subcommand)]
pub enum TeamVerb {
    /// List every team with its members
    #[command(after_help = "Example:\n  iof team list")]
    List,
    /// Create a team
    #[command(after_help = "Example:\n  iof team create radio --provider-group radio-devs")]
    Create {
        name: String,
        /// The identity provider's group whose people join as they sign in
        #[arg(long = "provider-group", value_name = "GROUP")]
        provider_group: Option<String>,
    },
    /// Rename a team, keeping its link to a provider group unless told otherwise
    #[command(after_help = "Example:\n  iof team edit 2 modem --provider-group modem-devs")]
    Edit {
        id: i64,
        name: String,
        /// Link the team to this group of the identity provider instead. The members the
        /// old group gave leave at once
        #[arg(long = "provider-group", value_name = "GROUP")]
        provider_group: Option<String>,
        /// Link the team to no provider group. The members the group gave leave at once
        #[arg(long = "no-provider-group", conflicts_with = "provider_group")]
        no_provider_group: bool,
    },
    /// Replace the members added by hand. With none, only the provider group's remain
    #[command(after_help = "Example:\n  iof team set 2 --key 3 --person 1")]
    Set {
        id: i64,
        /// A key that is a member of the team. Repeat for more
        #[arg(long = "key", value_name = "ID")]
        keys: Vec<i64>,
        /// A person who is a member of the team. Repeat for more
        #[arg(long = "person", value_name = "ID")]
        people: Vec<i64>,
    },
    /// Delete a team that is no flag's only owner
    #[command(after_help = "Example:\n  iof team delete 2 --yes")]
    Delete {
        id: i64,
        /// Confirm the removal
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Subcommand)]
pub enum WebhookVerb {
    /// List every webhook endpoint with the events it gets
    #[command(after_help = "Example:\n  iof webhook list")]
    List,
    /// Register an https endpoint for these events. Its secret is printed once and never
    /// again. A mistyped event is refused with the list of events
    #[command(
        after_help = "Example:\n  iof webhook create https://hooks.example.net/iof flag.disabled device.flag_reverted"
    )]
    Create { url: String, events: Vec<String> },
    /// Replace an endpoint's URL and events, keeping its secret
    #[command(
        after_help = "Example:\n  iof webhook edit 1 https://hooks.example.net/iof flag.disabled"
    )]
    Edit {
        id: i64,
        url: String,
        events: Vec<String>,
    },
    /// Delete an endpoint with its secret and its deliveries
    #[command(after_help = "Example:\n  iof webhook delete 1 --yes")]
    Delete {
        id: i64,
        /// Confirm the removal
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Subcommand)]
pub enum DeliveryVerb {
    /// List an endpoint's latest deliveries, newest first
    #[command(after_help = "Example:\n  iof delivery list 1")]
    List {
        /// The webhook's ID
        webhook: i64,
    },
}

#[derive(Subcommand)]
pub enum DecisionHookVerb {
    /// List every decision hook with its timeout and its rule
    #[command(after_help = "Example:\n  iof decision-hook list")]
    List,
    /// Register an https service that allows or denies each change that can turn a flag on.
    /// Its secret is printed once and never again
    #[command(
        after_help = "Example:\n  iof decision-hook create https://decide.example.net/iof 2000 deny"
    )]
    Create {
        url: String,
        /// How long a change waits for the answer, in milliseconds
        timeout_ms: u64,
        /// What happens to a change when the service gives no answer
        on_no_answer: NoAnswer,
    },
    /// Replace a hook's URL, timeout and rule, keeping its secret
    #[command(
        after_help = "Example:\n  iof decision-hook edit 1 https://decide.example.net/iof 2000 allow"
    )]
    Edit {
        id: i64,
        url: String,
        /// How long a change waits for the answer, in milliseconds
        timeout_ms: u64,
        /// What happens to a change when the service gives no answer
        on_no_answer: NoAnswer,
    },
    /// Delete a hook with its secret. No change is put to it again
    #[command(after_help = "Example:\n  iof decision-hook delete 1 --yes")]
    Delete {
        id: i64,
        /// Confirm the removal
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Clone, Copy, ValueEnum)]
pub enum NoAnswer {
    /// The change takes effect
    Allow,
    /// The change is refused
    Deny,
}

impl From<NoAnswer> for OnNoAnswer {
    fn from(rule: NoAnswer) -> Self {
        match rule {
            NoAnswer::Allow => OnNoAnswer::Allow,
            NoAnswer::Deny => OnNoAnswer::Deny,
        }
    }
}

#[derive(Subcommand)]
pub enum PluginVerb {
    /// List every installed plugin with its state, grant, settings and status
    #[command(after_help = "Example:\n  iof plugin list")]
    List,
    /// Show one plugin: its state and why it failed, grant, limits, settings and status
    #[command(after_help = "Example:\n  iof plugin show watch")]
    Show { name: String },
    /// Install a plugin from its WebAssembly component file, an https URL or a
    /// repository's release, off and granted nothing
    #[command(
        after_help = "Example:\n  iof plugin install watch.wasm\n  iof plugin install watch.wasm \
                      --as watch-beta\n  iof plugin install \
                      https://example.com/iof-plugin-watch-1.2.0.wasm\n  iof plugin install \
                      github:acme/watch@1.2.0\n\nThe plugin declares its \
                      name and the memory and the time of a call it needs, and is installed \
                      under that name and held to them. Give --as to install it under another \
                      name, and --memory or --call-timeout to hold it to other limits.\n\nThe \
                      server downloads a URL, with its checksum at the URL plus .sha256 and its \
                      publisher's signature at the URL plus .minisig. A release is \
                      github:<owner>/<repo>@<version>, or github:<owner>/<repo>/<plugin>@<version> \
                      when it holds several. See `iof publisher`."
    )]
    Install {
        /// The component's file, its https URL or its release
        component: String,
        /// The publisher's .minisig file of a component file
        #[arg(long, value_name = "FILE")]
        signature: Option<PathBuf>,
        /// Hold a URL or a release to the component with this SHA-256
        #[arg(long)]
        sha256: Option<String>,
        /// Install it under this name, in place of the name the plugin declares
        #[arg(long = "as", value_name = "NAME")]
        name: Option<String>,
        /// The most memory one call holds, in bytes, in place of what the plugin declares
        #[arg(long)]
        memory: Option<u64>,
        /// The longest one call runs, in milliseconds, in place of what the plugin declares
        #[arg(long)]
        call_timeout: Option<u64>,
    },
    /// Upgrade a plugin installed from a repository to its newest release. Its grant stays
    #[command(
        after_help = "Example:\n  iof plugin upgrade watch\n\nThe new version has to be higher, \
                      declare the same name and be signed by the same publisher. If the \
                      publisher changed its key, trust the new one and give its fingerprint \
                      as --publisher."
    )]
    Upgrade {
        name: String,
        /// The fingerprint of another trusted publisher, which the new version may be
        /// signed by
        #[arg(long, value_name = "FINGERPRINT")]
        publisher: Option<String>,
    },
    /// Delete a plugin with its grant, settings and storage
    #[command(after_help = "Example:\n  iof plugin delete watch --yes")]
    Delete {
        name: String,
        /// Confirm the removal
        #[arg(long)]
        yes: bool,
    },
    /// Turn a plugin on. A failed one runs again
    #[command(after_help = "Example:\n  iof plugin enable watch")]
    Enable { name: String },
    /// Turn a plugin off. It stops, and is no longer a decision hook
    #[command(after_help = "Example:\n  iof plugin disable watch")]
    Disable { name: String },
    /// Replace all that a plugin is granted. What no option names is not granted
    #[command(
        after_help = "Example:\n  iof plugin grant watch --in-project default --role editor \
                      --event flag.disabled --storage-bytes 65536"
    )]
    Grant {
        name: String,
        #[command(flatten)]
        grant: GrantOptions,
    },
    /// Set a plugin's memory limit and the time limit of each of its calls. A limit not
    /// named is what the plugin declares
    #[command(
        after_help = "Example:\n  iof plugin limit watch --memory 33554432 --call-timeout 2000"
    )]
    Limit {
        name: String,
        /// The most memory one call holds, in bytes
        #[arg(long)]
        memory: Option<u64>,
        /// The longest one call runs, in milliseconds
        #[arg(long)]
        call_timeout: Option<u64>,
    },
    /// Replace a plugin's settings. One not named is not set
    #[command(after_help = "Example:\n  iof plugin set watch group=beta freeze=false")]
    Set {
        name: String,
        /// Each as NAME=VALUE, of the settings `iof plugin show` lists
        #[arg(value_parser = pair)]
        settings: Vec<(String, String)>,
    },
    /// List the actions of each plugin on in the project, with what each takes and answers
    #[command(after_help = "Example:\n  iof plugin actions")]
    Actions,
    /// Ask a plugin that is on in the project for one of its actions, as any operator the
    /// action's access lets in
    #[command(
        disable_help_flag = true,
        after_help = "Example:\n  iof plugin act rollout-schedules list\n  iof plugin act \
                      rollout-schedules pause --flag dark-mode\n  iof plugin act watch change \
                      '{\"flag\":\"dark-mode\"}'\n\n`iof plugin actions` lists the actions, and \
                      `iof plugin act <name> <action> --help` the options of one."
    )]
    Act {
        /// Print help: the options of the action, when a plugin and an action are named
        #[arg(short, long)]
        help: bool,
        #[arg(required_unless_present = "help")]
        name: Option<String>,
        #[arg(required_unless_present = "help")]
        action: Option<String>,
        /// The action's inputs as options, such as --flag dark-mode, or its body as one JSON
        /// object, such as {"flag":"dark-mode"}
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        inputs: Vec<String>,
    },
}

#[derive(Subcommand)]
pub enum PublisherVerb {
    /// List the trusted publishers, IoF's own first
    #[command(after_help = "Example:\n  iof publisher list")]
    List,
    /// Trust a publisher by its minisign public key, once its fingerprint is confirmed
    #[command(
        after_help = "Example:\n  iof publisher add acme RWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3\n\n\
                      Run with no --fingerprint, it prints the key's fingerprint and changes \
                      nothing. Check that with the publisher, then run it again with \
                      --fingerprint. The key is the second line of the publisher's minisign.pub."
    )]
    Add {
        name: String,
        key: String,
        /// The key's fingerprint, as you checked it with the publisher
        #[arg(long)]
        fingerprint: Option<String>,
    },
    /// Stop trusting a publisher. Its plugins stay installed, and are named
    #[command(after_help = "Example:\n  iof publisher remove acme --yes")]
    Remove {
        name: String,
        /// Confirm the removal
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Subcommand)]
pub enum ScheduleVerb {
    /// List the project's schedules with each one's step and why it waits
    #[command(after_help = "Example:\n  iof schedule list")]
    List,
    /// Create a schedule for a flag's percentage rollout: it takes the first step now, and
    /// each next one after its wait, once enough of the step's devices have confirmed the flag
    #[command(
        after_help = "Example:\n  iof schedule create dark-mode --step 5:3600 --step 25:3600 \
                      --step 100:0 --confirmed 90 --revert-limit 2\n\nA step is PERCENT:WAIT_SECONDS. \
                      The schedule pauses when more devices than the revert limit reverted the flag, \
                      and with no limit it never pauses on reverts. `--group` makes it the group's.\n\n  \
                      iof schedule create dark-mode --schedule-template standard\n  \
                      iof schedule create dark-mode\n\n\
                      `--schedule-template` copies a schedule template's steps, share and revert \
                      limit. With neither steps nor a schedule template, the schedule template is the \
                      one the flag's rollout names, which `iof flag attach <flag> \
                      rollout-schedules rollout --schedule-template <name>` sets."
    )]
    Create {
        flag: String,
        /// A step as PERCENT:WAIT_SECONDS; give once for each, in order
        #[arg(long = "step", value_name = "PERCENT:WAIT_SECONDS", value_parser = step)]
        steps: Vec<(u8, u64)>,
        /// The share of a step's devices that must have confirmed the flag, of 100
        #[arg(long, value_name = "PERCENT")]
        confirmed: Option<u8>,
        /// Pause when more devices than this have reverted the flag
        #[arg(long)]
        revert_limit: Option<u64>,
        /// The group the rollout is for; without it, all devices
        #[arg(long)]
        group: Option<String>,
        /// The schedule template whose steps, share and revert limit to copy
        #[arg(long, conflicts_with_all = ["steps", "confirmed", "revert_limit"])]
        schedule_template: Option<String>,
    },
    /// Edit a running or paused schedule: the steps not yet taken, the current step's wait,
    /// the share that must confirm and the revert limit. It sets nothing
    #[command(
        after_help = "Example:\n  iof schedule edit dark-mode 2 --wait 1800 --step 50:3600 \
                      --step 100:0\n\nThe step is the one `iof schedule list` shows the schedule at, \
                      and the edit is refused once the schedule has moved on, so look again. The \
                      steps taken and the current step's percent stay. `--step` gives the steps \
                      after the current one, in place of those there, and the time the current step \
                      has waited counts toward `--wait`. What you do not give stays as it is.\n\n  \
                      iof schedule edit dark-mode 2 --schedule-template standard\n\n\
                      `--schedule-template` takes a schedule template's share and revert limit, and \
                      its steps above the current step's percent in place of the later steps."
    )]
    Edit {
        flag: String,
        /// The step the schedule is at, as `iof schedule list` shows it
        #[arg(value_name = "STEP")]
        at: usize,
        /// The current step's wait, in seconds
        #[arg(long, value_name = "SECONDS")]
        wait: Option<u64>,
        /// A step after the current one as PERCENT:WAIT_SECONDS; give once for each, in order
        #[arg(long = "step", value_name = "PERCENT:WAIT_SECONDS", value_parser = step)]
        steps: Vec<(u8, u64)>,
        /// End the schedule at the current step
        #[arg(long, conflicts_with = "steps")]
        no_later_steps: bool,
        /// The share of a step's devices that must have confirmed the flag, of 100
        #[arg(long, value_name = "PERCENT")]
        confirmed: Option<u8>,
        /// Pause when more devices than this have reverted the flag
        #[arg(long)]
        revert_limit: Option<u64>,
        /// Never pause on reverts
        #[arg(long, conflicts_with = "revert_limit")]
        no_revert_limit: bool,
        /// The group the schedule is for; without it, all devices
        #[arg(long)]
        group: Option<String>,
        /// The schedule template whose share, revert limit and steps above the current one to copy
        #[arg(long, conflicts_with_all = [
            "wait", "steps", "no_later_steps", "confirmed", "revert_limit", "no_revert_limit",
        ])]
        schedule_template: Option<String>,
    },
    /// Pause a schedule, which then takes no step until it is resumed
    #[command(after_help = "Example:\n  iof schedule pause dark-mode")]
    Pause {
        flag: String,
        #[arg(long)]
        group: Option<String>,
    },
    /// Resume a paused schedule from the flag as it is now, waiting its step's time again
    #[command(after_help = "Example:\n  iof schedule resume dark-mode")]
    Resume {
        flag: String,
        #[arg(long)]
        group: Option<String>,
    },
    /// Stop a schedule for good, leaving the flag's setting as it is
    #[command(after_help = "Example:\n  iof schedule stop dark-mode")]
    Stop {
        flag: String,
        #[arg(long)]
        group: Option<String>,
    },
    /// Create, edit, list and remove schedule templates, which a new schedule can name
    #[command(subcommand)]
    Template(ScheduleTemplateVerb),
}

#[derive(Subcommand)]
pub enum ScheduleTemplateVerb {
    /// List the project's schedule templates
    #[command(after_help = "Example:\n  iof schedule template list")]
    List,
    /// Create a schedule template: the steps, share and revert limit a new schedule can name
    #[command(
        after_help = "Example:\n  iof schedule template create standard --step 10:86400 \
                      --step 50:86400 --step 100:0 --confirmed 90 --revert-limit 20"
    )]
    Create(ScheduleTemplateOptions),
    /// Edit a schedule template. A schedule created from it keeps what it copied
    #[command(
        after_help = "Example:\n  iof schedule template edit standard --step 10:86400 --step 100:0 \
                      --confirmed 95"
    )]
    Edit(ScheduleTemplateOptions),
    /// Delete a schedule template. A schedule created from it goes on
    #[command(after_help = "Example:\n  iof schedule template delete standard")]
    Delete { name: String },
    /// Say which schedule template `iof schedule create <flag>` would take from the flag's
    /// rollout, or why none
    #[command(after_help = "Example:\n  iof schedule template for dark-mode")]
    For { flag: String },
}

#[derive(Args)]
pub struct ScheduleTemplateOptions {
    name: String,
    /// A step as PERCENT:WAIT_SECONDS; give once for each, in order
    #[arg(long = "step", value_name = "PERCENT:WAIT_SECONDS", value_parser = step)]
    steps: Vec<(u8, u64)>,
    /// The share of a step's devices that must have confirmed the flag, of 100
    #[arg(long, value_name = "PERCENT")]
    confirmed: Option<u8>,
    /// Pause when more devices than this have reverted the flag
    #[arg(long)]
    revert_limit: Option<u64>,
}

/// What `iof schedule edit` changes of a plan, by hand.
struct Changes<'a> {
    at: usize,
    wait: Option<u64>,
    /// The steps after the current one, or `None` to keep those there.
    later: Option<&'a [(u8, u64)]>,
    confirmed: Option<u8>,
    /// The revert limit, which may be none, or `None` to keep it.
    revert_limit: Option<Option<u64>>,
}

/// The whole plan an edit by hand sends: the schedule's as `held` shows it, with the changes
/// made from the step the edit is made at. The plugin refuses it if the schedule is no longer
/// at that step, so a plan made from steps that moved on is never taken.
fn edited_plan(held: &Value, changes: &Changes) -> Value {
    let steps: Vec<Value> = held["steps"].as_array().cloned().unwrap_or_default();
    let kept = changes.at.min(steps.len());
    let mut plan: Vec<Value> = steps[..kept].to_vec();
    if let (Some(wait), Some(current)) = (changes.wait, plan.last_mut()) {
        current["wait_seconds"] = json!(wait);
    }
    match changes.later {
        Some(later) => plan.extend(steps_body(later)),
        None => plan.extend(steps[kept..].iter().cloned()),
    }
    json!({
        "steps": plan,
        "confirmed_percent": changes.confirmed.map_or_else(|| held["confirmed_percent"].clone(), |share| json!(share)),
        "revert_limit": changes.revert_limit.map_or_else(|| held["revert_limit"].clone(), |limit| json!(limit)),
    })
}

/// The schedule of `flag` for `group`, or for all devices, as `list` answers it.
async fn held_schedule(client: &Client, flag: &str, group: Option<&str>) -> Result<Value, Error> {
    let listed = client
        .plugin_action(iof_client::ROLLOUT_SCHEDULES, "list", &json!({}))
        .await?;
    listed["schedules"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|schedule| schedule["flag"] == flag && schedule["group"].as_str() == group)
        .cloned()
        .ok_or_else(|| {
            Error::CannotRun(format!(
                "there is no schedule for {flag} for {}",
                group.map_or_else(
                    || "all devices".to_owned(),
                    |group| format!("group {group}")
                )
            ))
        })
}

fn steps_body(steps: &[(u8, u64)]) -> Vec<Value> {
    steps
        .iter()
        .map(|(percent, wait)| json!({"percent": percent, "wait_seconds": wait}))
        .collect()
}

fn schedule_template_body(options: &ScheduleTemplateOptions) -> Result<Value, Error> {
    if options.steps.is_empty() {
        return Err(Error::CannotRun(
            "a schedule template needs --step PERCENT:WAIT_SECONDS, once for each step".to_owned(),
        ));
    }
    Ok(json!({
        "name": options.name,
        "steps": steps_body(&options.steps),
        "confirmed_percent": confirmed_share(options.confirmed)?,
        "revert_limit": options.revert_limit,
    }))
}

/// No share is assumed: a wrong default would let a rollout run unwatched.
fn confirmed_share(confirmed: Option<u8>) -> Result<u8, Error> {
    confirmed.ok_or_else(|| {
        Error::CannotRun(
            "--confirmed is the share of a step's devices that must confirm".to_owned(),
        )
    })
}

/// `PERCENT:WAIT_SECONDS`, the percent with or without its `%`.
fn step(text: &str) -> Result<(u8, u64), String> {
    let wrong = || format!("\"{text}\" is not PERCENT:WAIT_SECONDS, such as 25:3600");
    let (percent, wait) = text.split_once(':').ok_or_else(wrong)?;
    let percent: u8 = percent.trim_end_matches('%').parse().map_err(|_| wrong())?;
    if percent > 100 {
        return Err(format!("\"{text}\": a percent is 0 to 100"));
    }
    Ok((percent, wait.parse().map_err(|_| wrong())?))
}

#[derive(Args)]
pub struct GrantOptions {
    /// A project it acts in; give once for each
    #[arg(long = "in-project", value_name = "PROJECT")]
    pub projects: Vec<String>,
    /// Its role in each of them; without one it calls no operation
    #[arg(long)]
    pub role: Option<RoleArg>,
    /// An event it receives; give once for each
    #[arg(long = "event", value_name = "EVENT")]
    pub events: Vec<String>,
    /// The size of its storage; without it, it has none
    #[arg(long)]
    pub storage_bytes: Option<u64>,
    /// Give it a clock and timers
    #[arg(long)]
    pub clock: bool,
    /// A host it may send HTTP requests to, as HOST or HOST:PORT; give once for each
    #[arg(long = "host", value_name = "HOST")]
    pub hosts: Vec<String>,
    /// Ask it before a change that can turn a flag on, with this for when it has failed
    #[arg(long)]
    pub hook: Option<NoAnswer>,
    /// Make it the field source of its projects, asked for the values of the device fields
    /// a plugin sets at each check-in, which waits at most this many milliseconds. Give
    /// --field-source-max-concurrent with it
    #[arg(long, value_name = "MS", requires = "field_source_max_concurrent",
          value_parser = clap::value_parser!(u64).range(1..))]
    pub field_source_timeout: Option<u64>,
    /// How many of its field source calls one server copy runs at once
    #[arg(long, value_name = "COUNT", requires = "field_source_timeout",
          value_parser = clap::value_parser!(u64).range(1..))]
    pub field_source_max_concurrent: Option<u64>,
}

impl From<&GrantOptions> for PluginGrant {
    fn from(options: &GrantOptions) -> Self {
        PluginGrant {
            projects: options.projects.clone(),
            role: options.role.map(Role::from),
            events: options.events.clone(),
            storage_bytes: options.storage_bytes,
            clock: options.clock,
            hosts: options.hosts.clone(),
            decision_hook: options.hook.map(|rule| PluginHook {
                on_no_answer: rule.into(),
            }),
            field_source: options
                .field_source_timeout
                .zip(options.field_source_max_concurrent)
                .map(|(timeout_ms, max_concurrent)| PluginFieldSource {
                    timeout_ms,
                    max_concurrent,
                }),
        }
    }
}

/// `NAME=VALUE` as a setting's name and value.
fn pair(text: &str) -> Result<(String, String), String> {
    text.split_once('=')
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .ok_or_else(|| format!("\"{text}\" is not NAME=VALUE"))
}

#[derive(Subcommand)]
pub enum ChangeLogVerb {
    /// Show every change, oldest first, or those asked for
    #[command(
        after_help = "Example:\n  iof change-log show --flag dark-mode --sort -id --limit 20"
    )]
    Show(ChangeList),
}

#[derive(Subcommand)]
pub enum ProjectVerb {
    /// List the projects you can act in
    #[command(after_help = "Example:\n  iof project list")]
    List,
    /// Create a project, as a system admin
    #[command(after_help = "Example:\n  iof project create heat-pump")]
    Create { name: String },
    /// Rename a project, as a system admin. Change what the server's configuration
    /// names it first
    #[command(
        after_help = "Example:\n  iof project rename heat-pump heat-pump-2\n\n\
                            Its keys, people's roles, flags and devices go with it. Scripts and\n\
                            IOF_PROJECT that name the old name are refused afterwards."
    )]
    Rename { from: String, to: String },
}

#[derive(Subcommand)]
pub enum SystemAdminVerb {
    /// Make a person a system admin: a project admin in every project, who also manages
    /// projects and plugins
    #[command(after_help = "Example:\n  iof system-admin add 2")]
    Add {
        /// The person's ID
        id: i64,
    },
    /// Stop a person being a system admin. They keep the role given in each project
    #[command(after_help = "Example:\n  iof system-admin remove 2 --yes")]
    Remove {
        /// The person's ID
        id: i64,
        /// Confirm the removal
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Subcommand)]
pub enum InstallLogVerb {
    /// Show every change to the install, oldest first, as a system admin
    #[command(after_help = "Example:\n  iof install-log show")]
    Show,
}

#[derive(Subcommand)]
pub enum ApiVerb {
    /// Show the operator API's OpenAPI document
    #[command(after_help = "Example:\n  iof api show")]
    Show,
}

/// Why a command did not do what was asked.
#[derive(Debug, PartialEq)]
pub enum Error {
    /// The call failed. Exit 1 when the server refused it, otherwise 2.
    Client(iof_client::Error),
    /// The command could not run: a usage mistake or a missing setting. Exit 2.
    CannotRun(String),
    /// `flag check` found a flag the firmware must not declare, or `flag sync` was given no
    /// template where the project requires one. Exit 1.
    Check(String),
    /// `convert` left something out, and the operator did not accept it. Exit 1.
    Gaps(String),
}

impl Error {
    pub fn exit_code(&self) -> u8 {
        match self {
            Error::Client(error) if error.status().is_some() => 1,
            Error::Check(_) | Error::Gaps(_) => 1,
            _ => 2,
        }
    }
}

impl From<iof_client::Error> for Error {
    fn from(error: iof_client::Error) -> Self {
        Error::Client(error)
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Client(error) => error.fmt(formatter),
            Error::CannotRun(message) | Error::Check(message) | Error::Gaps(message) => {
                formatter.write_str(message)
            }
        }
    }
}

/// Refuses a destructive command run without `--yes`, saying what it would destroy.
fn confirmed(yes: bool, what: String) -> Result<(), Error> {
    if yes {
        Ok(())
    } else {
        Err(Error::CannotRun(format!(
            "this {what}; run it again with --yes to do it"
        )))
    }
}

/// The values as given, each field named once.
fn values(given: &[(String, String)]) -> Result<Fields, Error> {
    let mut fields = Fields::new();
    for (name, value) in given {
        if fields.insert(name.clone(), value.clone()).is_some() {
            return Err(Error::CannotRun(format!("give the field \"{name}\" once")));
        }
    }
    Ok(fields)
}

/// `MIN..MAX`, `MIN..` or `..MAX` as a firmware limit. The server checks the versions.
fn range(text: &str) -> Result<FirmwareLimit, Error> {
    let bad = || {
        Error::CannotRun(format!(
            "the firmware range \"{text}\" is not MIN..MAX, MIN.. or ..MAX"
        ))
    };
    let (min, max) = text.split_once("..").ok_or_else(bad)?;
    let end = |end: &str| (!end.is_empty()).then(|| end.to_owned());
    let (min, max) = (end(min), end(max));
    if min.is_none() && max.is_none() {
        return Err(bad());
    }
    Ok(FirmwareLimit::Range { min, max })
}

/// The route's answer as JSON, or `None` for a route that answers with no body.
/// The commands of the rollout schedules plugin, each an action of it.
async fn schedule(client: &Client, verb: &ScheduleVerb) -> Result<Option<Value>, Error> {
    let (action, body) = match verb {
        ScheduleVerb::List => ("list", json!({})),
        ScheduleVerb::Create {
            flag,
            steps,
            confirmed,
            revert_limit,
            group,
            schedule_template,
        } => {
            let mut body = json!({"flag": flag});
            if let Some(schedule_template) = schedule_template {
                body["schedule_template"] = json!(schedule_template);
            } else if !steps.is_empty() || confirmed.is_some() || revert_limit.is_some() {
                body["steps"] = json!(steps_body(steps));
                body["confirmed_percent"] = json!(confirmed_share(*confirmed)?);
                if let Some(limit) = revert_limit {
                    body["revert_limit"] = json!(limit);
                }
            }
            if let Some(group) = group {
                body["group"] = json!(group);
            }
            ("create", body)
        }
        ScheduleVerb::Template(ScheduleTemplateVerb::List) => ("schedule-template-list", json!({})),
        ScheduleVerb::Template(ScheduleTemplateVerb::Create(options)) => {
            ("schedule-template-create", schedule_template_body(options)?)
        }
        ScheduleVerb::Template(ScheduleTemplateVerb::Edit(options)) => {
            ("schedule-template-edit", schedule_template_body(options)?)
        }
        ScheduleVerb::Template(ScheduleTemplateVerb::Delete { name }) => {
            ("schedule-template-delete", json!({"name": name}))
        }
        ScheduleVerb::Template(ScheduleTemplateVerb::For { flag }) => {
            ("schedule-template-for", json!({"flag": flag}))
        }
        ScheduleVerb::Edit {
            flag,
            at,
            wait,
            steps,
            no_later_steps,
            confirmed,
            revert_limit,
            no_revert_limit,
            group,
            schedule_template,
        } => {
            let mut body = match schedule_template {
                Some(name) => json!({"schedule_template": name}),
                None => {
                    let held = held_schedule(client, flag, group.as_deref()).await?;
                    let later = if *no_later_steps {
                        Some(&[][..])
                    } else {
                        (!steps.is_empty()).then_some(steps.as_slice())
                    };
                    let changes = Changes {
                        at: *at,
                        wait: *wait,
                        later,
                        confirmed: *confirmed,
                        revert_limit: if *no_revert_limit {
                            Some(None)
                        } else {
                            revert_limit.map(Some)
                        },
                    };
                    edited_plan(&held, &changes)
                }
            };
            body["flag"] = json!(flag);
            body["group"] = json!(group);
            body["step"] = json!(at);
            ("edit", body)
        }
        ScheduleVerb::Pause { flag, group } => ("pause", of_flag(flag, group)),
        ScheduleVerb::Resume { flag, group } => ("resume", of_flag(flag, group)),
        ScheduleVerb::Stop { flag, group } => ("stop", of_flag(flag, group)),
    };
    printed(
        client
            .plugin_action(iof_client::ROLLOUT_SCHEDULES, action, &body)
            .await?,
    )
}

fn of_flag(flag: &str, group: &Option<String>) -> Value {
    json!({"flag": flag, "group": group})
}

fn printed(answer: impl Serialize) -> Result<Option<Value>, Error> {
    serde_json::to_value(answer)
        .map(Some)
        .map_err(|error| Error::CannotRun(format!("cannot print the answer: {error}")))
}

/// What `--dry-run` prints: what the change reaches and does.
async fn preview(
    client: &Client,
    name: &str,
    change: FlagChange<'_>,
) -> Result<Option<Value>, Error> {
    printed(client.preview_flag(name, &change).await?)
}

/// Closes the flag, or reopens it, once what that does is confirmed.
async fn moved(
    client: &Client,
    name: &str,
    to: FlagState,
    yes: bool,
    dry_run: bool,
) -> Result<Option<Value>, Error> {
    let change = FlagChange::State(to);
    if dry_run {
        return preview(client, name, change).await;
    }
    moves::confirmed(client, name, change, yes).await?;
    client.set_flag_state(name, to).await?;
    Ok(None)
}

/// Runs the command through `client` and returns the text to print, the route's answer, or
/// `None` when it has no body. `Noun::Mcp` serves until its client closes stdin, and
/// answers `None`.
pub async fn run(client: Client, command: &Noun) -> Result<Option<String>, Error> {
    let answer = match command {
        Noun::Mcp => {
            mcp::serve(client).await?;
            None
        }
        // The server's own text, which keeps the order that reads best.
        Noun::Export => return Ok(Some(client.export().await?)),
        Noun::Import {
            file,
            dry_run: true,
        } => return dry_import(&client, &text_of(file)?).await.map(Some),
        Noun::Plugin(PluginVerb::Act {
            help,
            name: Some(name),
            action: Some(action),
            inputs,
        }) => {
            let mut inputs = inputs.clone();
            if *help {
                inputs.push("--help".to_owned());
            }
            // With no options too, the action's input says its defaults.
            let body = match plugin_action_asked(&client, name, action, &inputs).await? {
                act::Asked::Help(help) => return Ok(Some(help)),
                act::Asked::Body(body) => body,
            };
            printed(client.plugin_action(name, action, &body).await?)?
        }
        // With no plugin or no action, `--help` is the command's own.
        Noun::Plugin(PluginVerb::Act { .. }) => return Ok(own_help(command)),
        Noun::Flag(FlagVerb::Attach {
            help,
            name: Some(name),
            plugin: Some(plugin),
            attachment: Some(attachment),
            inputs,
        })
        | Noun::Template(TemplateVerb::Attach {
            help,
            name: Some(name),
            plugin: Some(plugin),
            attachment: Some(attachment),
            inputs,
        }) => {
            let on_flag = matches!(command, Noun::Flag(_));
            let mut inputs = inputs.clone();
            if *help {
                inputs.push("--help".to_owned());
            }
            let called = format!(
                "iof {} attach {name} {plugin} {attachment}",
                if on_flag { "flag" } else { "template" }
            );
            let value =
                match attachment_asked(&client, &called, plugin, attachment, &inputs).await? {
                    act::Asked::Help(help) => return Ok(Some(help)),
                    act::Asked::Body(value) => value,
                };
            if on_flag {
                client
                    .set_flag_attachment(name, plugin, attachment, &value)
                    .await?;
                None
            } else {
                printed(
                    client
                        .set_template_attachment(name, plugin, attachment, &value)
                        .await?,
                )?
            }
        }
        Noun::Flag(FlagVerb::Attach { .. }) | Noun::Template(TemplateVerb::Attach { .. }) => {
            return Ok(own_help(command));
        }
        command => answer(&client, command).await?,
    };
    let Some(answer) = answer else {
        return Ok(None);
    };
    let mut text = serde_json::to_string_pretty(&answer)
        .map_err(|error| Error::CannotRun(format!("cannot print the answer: {error}")))?;
    text.push('\n');
    Ok(Some(text))
}

/// The help of a command that asks for its own and needs no server to print it, as `iof
/// plugin act --help` does, whose help flag is its own so that it can print an action's.
pub fn own_help(command: &Noun) -> Option<String> {
    match command {
        Noun::Plugin(PluginVerb::Act {
            help: true,
            name,
            action,
            ..
        }) if name.is_none() || action.is_none() => {
            let mut cli = Cli::command();
            let act = cli
                .find_subcommand_mut("plugin")?
                .find_subcommand_mut("act")?;
            Some(act.render_long_help().to_string())
        }
        Noun::Flag(FlagVerb::Attach {
            help: true,
            name,
            plugin,
            attachment,
            ..
        })
        | Noun::Template(TemplateVerb::Attach {
            help: true,
            name,
            plugin,
            attachment,
            ..
        }) if name.is_none() || plugin.is_none() || attachment.is_none() => {
            let noun = if matches!(command, Noun::Flag(_)) {
                "flag"
            } else {
                "template"
            };
            let mut cli = Cli::command();
            let attach = cli
                .find_subcommand_mut(noun)?
                .find_subcommand_mut("attach")?;
            Some(attach.render_long_help().to_string())
        }
        _ => None,
    }
}

/// What the inputs of `iof plugin act` ask: a JSON object is the body as it is, and options
/// are read as the action's input describes, which the server lists.
async fn plugin_action_asked(
    client: &Client,
    plugin: &str,
    action: &str,
    inputs: &[String],
) -> Result<act::Asked, Error> {
    if let [only] = inputs
        && only.trim_start().starts_with('{')
    {
        return act::asked(&Value::Null, inputs, &HashMap::new());
    }
    let listed = client.plugin_actions().await?;
    let described = listed["actions"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|described| described["plugin"] == plugin && described["name"] == action)
        .ok_or_else(|| {
            Error::CannotRun(format!(
                "no plugin \"{plugin}\" that is on in this project has the action \"{action}\": \
                 iof plugin actions lists them"
            ))
        })?;
    // Each string's choices, read as the caller reads them. One that can't be read leaves
    // its value to the plugin.
    let mut answers = HashMap::new();
    for listing in act::choice_actions(described) {
        if let Ok(answer) = client.plugin_action(plugin, &listing, &json!({})).await {
            answers.insert(listing, answer);
        }
    }
    act::asked(described, inputs, &answers)
}

/// What the inputs of `iof flag attach` and `iof template attach` ask: a JSON object is the
/// value as it is, and options are read as the attachment's schema describes, which the
/// server lists (IOF-403).
async fn attachment_asked(
    client: &Client,
    called: &str,
    plugin: &str,
    attachment: &str,
    inputs: &[String],
) -> Result<act::Asked, Error> {
    if let [only] = inputs
        && only.trim_start().starts_with('{')
    {
        return act::asked(&Value::Null, inputs, &HashMap::new());
    }
    let listed = client.plugin_attachments().await?;
    let declared = listed["attachments"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|declared| declared["plugin"] == plugin && declared["name"] == attachment)
        .ok_or_else(|| {
            Error::CannotRun(format!(
                "no plugin \"{plugin}\" granted this project has the attachment \
                 \"{attachment}\": iof flag attachments lists them"
            ))
        })?;
    let described = json!({
        "plugin": plugin,
        "name": attachment,
        "description": declared["title"],
        "input": declared["schema"],
        "command": called,
    });
    let mut answers = HashMap::new();
    for listing in act::choice_actions(&described) {
        if let Ok(answer) = client.plugin_action(plugin, &listing, &json!({})).await {
            answers.insert(listing, answer);
        }
    }
    act::asked(&described, inputs, &answers)
}

/// Prints what the file would change at once, and gives the rest of the same JSON object:
/// its `counts`, which take reading the whole fleet. Without them the dry run still says what
/// it was asked, so it does not fail: they are null, and stderr says why.
async fn dry_import(client: &Client, file: &str) -> Result<String, Error> {
    let cannot = |error: &dyn std::fmt::Display| {
        Error::CannotRun(format!("cannot print the answer: {error}"))
    };
    let preview = client.preview_import(file).await?;
    let shown = serde_json::to_string_pretty(&preview).map_err(|error| cannot(&error))?;
    let shown = shown.strip_suffix("\n}").unwrap_or(&shown);
    let mut out = std::io::stdout();
    write!(out, "{shown},\n  \"counts\": ")
        .and_then(|()| out.flush())
        .map_err(|error| cannot(&error))?;

    let counts = if preview.changes.is_empty() {
        Some(Vec::new())
    } else {
        match client.count_import(file, Some(&preview.digest)).await {
            Ok(reach) => Some(reach.flags),
            Err(error) => {
                eprintln!("iof: the devices were not counted: {error}");
                None
            }
        }
    };
    let counts = serde_json::to_string_pretty(&counts).map_err(|error| cannot(&error))?;
    Ok(format!("{}\n}}\n", counts.replace('\n', "\n  ")))
}

fn unreadable(file: &str, error: std::io::Error) -> Error {
    Error::CannotRun(format!("cannot read {file}: {error}"))
}

/// The text of `file`, or of standard input for `-`.
fn text_of(file: &Path) -> Result<String, Error> {
    let read = if file == Path::new("-") {
        std::io::read_to_string(std::io::stdin())
    } else {
        std::fs::read_to_string(file)
    };
    read.map_err(|error| unreadable(&file.display().to_string(), error))
}

async fn answer(client: &Client, command: &Noun) -> Result<Option<Value>, Error> {
    match command {
        Noun::Flag(verb) => match verb {
            FlagVerb::List(list) => {
                let query = FlagQuery {
                    page: Page::from(&list.paging),
                    state: list.state.map(FlagState::from),
                    disabled: list.disabled,
                    frozen: list.frozen,
                    owner: list.owner,
                    group: list.group.clone(),
                    counts: list.counts,
                };
                printed(client.find_flags(&query).await?)
            }
            FlagVerb::Show { name } => printed(client.flag(name).await?),
            FlagVerb::Status { name } => printed(client.flag_status(name).await?),
            FlagVerb::Reverts { name } => printed(client.flag_reverts(name).await?),
            FlagVerb::Create {
                name,
                description,
                template,
                firmware,
                firmware_range,
                hardware,
                fields,
                no_fields,
            } => {
                let limits = limits(firmware, firmware_range, hardware)?;
                let mut fields: std::collections::BTreeMap<_, _> = values(fields)?
                    .into_iter()
                    .map(|(name, value)| (name, Some(value)))
                    .collect();
                for name in no_fields {
                    if fields.insert(name.clone(), None).is_some() {
                        return Err(Error::CannotRun(format!("give the field \"{name}\" once")));
                    }
                }
                if template.is_none() && limits == Limits::default() && fields.is_empty() {
                    let description = description.as_deref().unwrap_or_default();
                    return printed(client.create_flag(name, description).await?);
                }
                let new = NewFlag {
                    description: description.as_deref(),
                    template: template.as_deref(),
                    limits: &limits,
                    fields: &fields,
                };
                printed(client.create_flag_with(name, &new).await?)
            }
            FlagVerb::Delete {
                name,
                force,
                yes,
                dry_run,
            } => {
                let change = FlagChange::Delete { force: *force };
                if *dry_run {
                    return preview(client, name, change).await;
                }
                moves::confirmed(client, name, change, *yes).await?;
                client.delete_flag(name, *force).await?;
                Ok(None)
            }
            FlagVerb::Limit {
                names,
                narrow,
                all,
                matching,
                state,
                template,
                owner,
                field,
                firmware,
                firmware_range,
                hardware,
                dry_run,
            } => {
                let limits = limits(firmware, firmware_range, hardware)?;
                if *narrow {
                    let chosen = FlagSelector {
                        all: *all,
                        names: (!names.is_empty()).then(|| names.clone()),
                        name: matching.clone(),
                        state: state.map(FlagState::from),
                        template: template.clone(),
                        owner: *owner,
                        field: field.clone(),
                    };
                    if *dry_run {
                        return printed(client.preview_narrowing(&chosen, &limits).await?);
                    }
                    return printed(client.narrow_limits(&chosen, &limits).await?);
                }
                let [name] = names.as_slice() else {
                    return Err(Error::CannotRun(
                        "give one flag's name, or --narrow to narrow the limits of many".to_owned(),
                    ));
                };
                if *dry_run {
                    return preview(client, name, FlagChange::Limits(&limits)).await;
                }
                client.set_limits(name, &limits).await?;
                Ok(None)
            }
            FlagVerb::Set {
                given,
                group,
                device,
                all,
                matching,
                state,
                template,
                owner,
                field,
                skip_set,
                dry_run,
            } => {
                let Named { names, value } = given;
                let names = names.as_slice();
                let scope = match (group, device) {
                    (Some(group), _) => Scope::Group(group),
                    (None, Some(device)) => Scope::Device(device),
                    (None, None) => Scope::AllDevices,
                };
                let chosen = FlagSelector {
                    all: *all,
                    names: (!names.is_empty()).then(|| names.to_vec()),
                    name: matching.clone(),
                    state: state.map(FlagState::from),
                    template: template.clone(),
                    owner: *owner,
                    field: field.clone(),
                };
                let one = FlagSelector {
                    names: chosen.names.clone(),
                    ..FlagSelector::default()
                };
                match names {
                    [name] if chosen == one && !*skip_set => {
                        if *dry_run {
                            let setting = *value;
                            return preview(client, name, FlagChange::Set { scope, setting }).await;
                        }
                        client.set_flag(name, scope, *value).await?;
                        Ok(None)
                    }
                    _ => {
                        let many = ManySetting {
                            flags: chosen,
                            scope,
                            setting: *value,
                            skip_set: *skip_set,
                        };
                        if *dry_run {
                            return printed(client.preview_set_flags(&many).await?);
                        }
                        printed(client.set_flags(&many).await?)
                    }
                }
            }
            FlagVerb::Disable { name, dry_run } => {
                if *dry_run {
                    return preview(client, name, FlagChange::Disable).await;
                }
                client.disable_flag(name).await?;
                Ok(None)
            }
            FlagVerb::Freeze { name, dry_run } => {
                if *dry_run {
                    return preview(client, name, FlagChange::Freeze).await;
                }
                printed(client.freeze_flag(name).await?)
            }
            FlagVerb::Unfreeze { name, yes, dry_run } => {
                let change = FlagChange::Unfreeze;
                if *dry_run {
                    return preview(client, name, change).await;
                }
                moves::confirmed(client, name, change, *yes).await?;
                client.unfreeze_flag(name).await?;
                Ok(None)
            }
            FlagVerb::Enable { name, yes, dry_run } => {
                if *dry_run {
                    return preview(client, name, FlagChange::Enable).await;
                }
                confirmed(
                    *yes,
                    format!(
                        "enables flag \"{name}\". By default this clears its settings and ends \
                         its freeze, so it stays off until you choose who gets it; if the server \
                         has restore_on_enable, both stay and the devices they turn on get it \
                         again. A flag closed as kept keeps its settings either way and is on \
                         again for every device that declares it"
                    ),
                )?;
                client.enable_flag(name).await?;
                Ok(None)
            }
            FlagVerb::Close {
                name,
                kept,
                yes,
                dry_run,
                ..
            } => {
                let outcome = if *kept {
                    FlagState::Kept
                } else {
                    FlagState::Dropped
                };
                moved(client, name, outcome, *yes, *dry_run).await
            }
            FlagVerb::Reopen { name, yes, dry_run } => {
                moved(client, name, FlagState::Active, *yes, *dry_run).await
            }
            FlagVerb::Stale {
                active_days,
                kept_days,
                dropped_days,
                on_at_least,
                on_at_most,
                not_declared_from,
            } => {
                let criteria = StaleCriteria {
                    active_days: *active_days,
                    kept_days: *kept_days,
                    dropped_days: *dropped_days,
                    on_at_least: *on_at_least,
                    on_at_most: *on_at_most,
                    not_declared_from: not_declared_from.clone(),
                };
                printed(client.stale_flags(&criteria).await?)
            }
            FlagVerb::Check { folder, strict } => check::flags(client, folder, *strict).await,
            FlagVerb::Sync {
                folder,
                template,
                min_firmware,
                dry_run,
            } => {
                let asked = check::Sync {
                    template: template.as_deref(),
                    min_firmware: min_firmware.as_deref(),
                    dry_run: *dry_run,
                };
                check::sync(client, folder, &asked).await
            }
            FlagVerb::Retry {
                name,
                device,
                dry_run,
            } => {
                let device = device.as_deref();
                if *dry_run {
                    return preview(client, name, FlagChange::Retry { device }).await;
                }
                printed(client.retry_flag(name, device).await?)
            }
            FlagVerb::Own { name, owner, id } => {
                client.add_owner(name, owner.party(*id)).await?;
                Ok(None)
            }
            FlagVerb::Disown { name, owner, id } => {
                client.remove_owner(name, owner.party(*id)).await?;
                Ok(None)
            }
            FlagVerb::Attachments => printed(client.plugin_attachments().await?),
            FlagVerb::Attach { .. } => Ok(None),
            FlagVerb::Detach {
                name,
                plugin,
                attachment,
            } => {
                client
                    .remove_flag_attachment(name, plugin, attachment)
                    .await?;
                Ok(None)
            }
            FlagVerb::Fields { name, fields, yes } => {
                confirmed(
                    *yes || !fields.is_empty(),
                    format!("removes every field value of flag \"{name}\""),
                )?;
                client.set_flag_fields(name, &values(fields)?).await?;
                Ok(None)
            }
        },
        Noun::Template(verb) => match verb {
            TemplateVerb::List => printed(client.templates().await?),
            TemplateVerb::Show { name } => printed(client.template(name).await?),
            TemplateVerb::Create { name, parts } => {
                printed(client.create_template(name, &parts.parts()?).await?)
            }
            TemplateVerb::Edit { name, parts, yes } => {
                let mut parts = parts.parts()?;
                confirmed(
                    *yes || parts != TemplateParts::default(),
                    format!("removes every part of the flag template \"{name}\""),
                )?;
                parts.attachments = client
                    .template(name)
                    .await?
                    .attachments
                    .into_iter()
                    .map(|shown| Attachment {
                        plugin: shown.plugin,
                        name: shown.name,
                        value: shown.value,
                    })
                    .collect();
                printed(client.edit_template(name, &parts).await?)
            }
            TemplateVerb::Delete { name, yes } => {
                confirmed(*yes, format!("removes the flag template \"{name}\""))?;
                client.delete_template(name).await?;
                Ok(None)
            }
            TemplateVerb::Attach { .. } => Ok(None),
            TemplateVerb::Detach {
                name,
                plugin,
                attachment,
            } => printed(
                client
                    .remove_template_attachment(name, plugin, attachment)
                    .await?,
            ),
            TemplateVerb::Requirement => printed(client.template_requirement().await?),
            TemplateVerb::Require => printed(client.require_templates(true).await?),
            TemplateVerb::Unrequire => printed(client.require_templates(false).await?),
        },
        Noun::Group(verb) => match verb {
            GroupVerb::List(paging) => printed(client.find_groups(&paging.into()).await?),
            GroupVerb::Create { name } => printed(client.create_group(name).await?),
            GroupVerb::Set { name, devices } => {
                client.set_group_devices(name, devices).await?;
                Ok(None)
            }
            GroupVerb::Add { name, devices } => {
                printed(client.add_group_devices(name, devices).await?)
            }
            GroupVerb::Remove { name, devices } => {
                printed(client.remove_group_devices(name, devices).await?)
            }
            GroupVerb::Delete { name, yes } => {
                confirmed(
                    *yes,
                    format!("deletes the group \"{name}\" with its devices or conditions"),
                )?;
                client.delete_group(name).await?;
                Ok(None)
            }
            GroupVerb::Devices { name, paging } => {
                printed(client.group_devices(name, &paging.into()).await?)
            }
            GroupVerb::Match {
                name,
                conditions,
                any,
                yes,
            } => {
                confirmed(
                    *yes || !conditions.is_empty(),
                    format!("removes the match of group \"{name}\", which then holds no device"),
                )?;
                let lines: Vec<Condition> =
                    conditions.iter().cloned().map(Condition::Line).collect();
                client.set_group_conditions(name, &lines, *any).await?;
                Ok(None)
            }
        },
        Noun::StandingExclusion(verb) => match verb {
            StandingVerb::List => printed(client.standing_exclusions().await?),
            StandingVerb::Add {
                group,
                why,
                yes,
                dry_run,
            } => {
                let change = StandingChange::Add;
                if *dry_run {
                    return printed(client.preview_standing_exclusion(group, change).await?);
                }
                moves::standing(client, group, change, *yes).await?;
                let why = why.as_deref().unwrap_or_default();
                printed(client.add_standing_exclusion(group, why).await?)
            }
            StandingVerb::Remove {
                group,
                yes,
                dry_run,
            } => {
                let change = StandingChange::Remove;
                if *dry_run {
                    return printed(client.preview_standing_exclusion(group, change).await?);
                }
                moves::standing(client, group, change, *yes).await?;
                client.remove_standing_exclusion(group).await?;
                Ok(None)
            }
        },
        Noun::Device(verb) => match verb {
            DeviceVerb::List(list) => {
                let query = DeviceQuery {
                    page: Page::from(&list.paging),
                    health: list.health.map(Health::from),
                    firmware: list.firmware.clone(),
                    hardware: list.hardware.clone(),
                    conditions: list.conditions.clone(),
                    checked_in_before: list.silent_for.map(before_now),
                    checked_in_after: list.seen_within.map(before_now),
                    group: list.group.clone(),
                    keeps: list.keeps.clone(),
                    flag: list.flag.clone(),
                    state: list.state.map(Reported::from),
                };
                printed(client.find_devices(&query).await?)
            }
            DeviceVerb::Show { id } => printed(client.device(id).await?),
            DeviceVerb::Delete { id, yes } => {
                confirmed(
                    *yes,
                    format!("removes device \"{id}\" with its settings and group membership"),
                )?;
                client.delete_device(id).await?;
                Ok(None)
            }
            DeviceVerb::Report { id } => {
                client.request_report(id).await?;
                Ok(None)
            }
            DeviceVerb::Fields { id, fields, yes } => {
                confirmed(
                    *yes || !fields.is_empty(),
                    format!("removes every field value of device \"{id}\""),
                )?;
                client.set_device_fields(id, &values(fields)?).await?;
                Ok(None)
            }
        },
        Noun::Field(verb) => match verb {
            FieldVerb::List => printed(client.fields().await?),
            // --choice takes no source, so the field is one operators set.
            FieldVerb::Create {
                on,
                name,
                as_version,
                must_be_known,
                choices,
                ..
            } if !choices.is_empty() => printed(
                client
                    .create_field_with_choices(
                        (*on).into(),
                        name,
                        *as_version,
                        *must_be_known,
                        choices,
                    )
                    .await?,
            ),
            FieldVerb::Create {
                on,
                name,
                as_version,
                plugin: true,
                must_be_known,
                may_be_unknown,
                makes_groups,
                max_groups,
                ..
            } => match on {
                FieldOn::Device if *must_be_known || *may_be_unknown => printed(
                    client
                        .create_plugin_field(
                            name,
                            *as_version,
                            *must_be_known,
                            *makes_groups,
                            *max_groups,
                        )
                        .await?,
                ),
                FieldOn::Device => Err(Error::CannotRun(
                    "a field a plugin sets must say whether it must be known: give \
                     --must-be-known or --may-be-unknown"
                        .to_owned(),
                )),
                FieldOn::Flag => Err(Error::CannotRun(
                    "only a device field is set by a plugin".to_owned(),
                )),
            },
            FieldVerb::Create {
                on,
                name,
                as_version,
                connector: true,
                must_be_known,
                may_be_unknown,
                makes_groups,
                max_groups,
                ..
            } => match on {
                FieldOn::Device if (*must_be_known || *may_be_unknown) && *makes_groups => printed(
                    client
                        .create_connector_field_making_groups(
                            name,
                            *as_version,
                            *must_be_known,
                            *max_groups,
                        )
                        .await?,
                ),
                FieldOn::Device if *must_be_known || *may_be_unknown => printed(
                    client
                        .create_connector_field(name, *as_version, *must_be_known)
                        .await?,
                ),
                FieldOn::Device => Err(Error::CannotRun(
                    "a field the connector sets must say whether it must be known: give \
                     --must-be-known or --may-be-unknown"
                        .to_owned(),
                )),
                FieldOn::Flag => Err(Error::CannotRun(
                    "only a device field is set by the connector".to_owned(),
                )),
            },
            FieldVerb::Create {
                on,
                name,
                as_version,
                reported,
                must_be_known: true,
                ..
            } => match on {
                FieldOn::Device => printed(
                    client
                        .create_must_be_known_field(name, *as_version, *reported)
                        .await?,
                ),
                FieldOn::Flag => Err(Error::CannotRun(
                    "only a device field must be known".to_owned(),
                )),
            },
            FieldVerb::Create {
                on,
                name,
                as_version,
                reported,
                ..
            } if *reported => match on {
                FieldOn::Device => printed(client.create_reported_field(name, *as_version).await?),
                FieldOn::Flag => Err(Error::CannotRun(
                    "only a device field is reported by devices".to_owned(),
                )),
            },
            FieldVerb::Create {
                on,
                name,
                as_version,
                ..
            } => match (on, as_version) {
                (FieldOn::Device, true) => printed(client.create_version_field(name).await?),
                (FieldOn::Flag, true) => Err(Error::CannotRun(
                    "only a device field is marked as a version".to_owned(),
                )),
                (_, false) => printed(client.create_field((*on).into(), name).await?),
            },
            FieldVerb::Edit(editing) => {
                let (on, name, edit) = (editing.on.into(), &editing.name, editing.edit());
                if edit == FieldEdit::default() {
                    return Err(Error::CannotRun(
                        "say what to change of the field: see iof field edit --help".to_owned(),
                    ));
                }
                if editing.dry_run {
                    return printed(client.preview_field(on, name, &edit).await?);
                }
                if edit.must_be_known.is_some() {
                    moves::field(client, on, name, &edit, editing.yes).await?;
                }
                client.edit_field(on, name, &edit).await?;
                Ok(None)
            }
            FieldVerb::Delete { on, name, yes } => {
                let target = FieldTarget::from(*on);
                let what = match on {
                    FieldOn::Device => "device",
                    FieldOn::Flag => "flag",
                };
                confirmed(
                    *yes,
                    format!("removes the {what} field \"{name}\" and its value on every {what}"),
                )?;
                client.delete_field(target, name).await?;
                Ok(None)
            }
        },
        Noun::Key(verb) => match verb {
            KeyVerb::Create { name, access } => {
                let (kind, role) = match access {
                    KeyAccess::Connector => (iof_client::KeyKind::Connector, None),
                    KeyAccess::Viewer => (iof_client::KeyKind::Operator, Some(Role::Viewer)),
                    KeyAccess::Editor => (iof_client::KeyKind::Operator, Some(Role::Editor)),
                    KeyAccess::ProjectAdmin => {
                        (iof_client::KeyKind::Operator, Some(Role::ProjectAdmin))
                    }
                };
                printed(client.create_key(name, kind, role).await?)
            }
            KeyVerb::List(list) => {
                let query = KeyQuery {
                    page: Page::from(&list.paging),
                    revoked: list.revoked,
                    id: list.id,
                };
                printed(client.find_keys(&query).await?)
            }
            KeyVerb::Set { id, role } => {
                client.set_key_access(*id, (*role).into()).await?;
                Ok(None)
            }
            KeyVerb::Revoke { id, yes } => {
                confirmed(*yes, format!("revokes key {id}, after which it is refused"))?;
                client.revoke_key(*id).await?;
                Ok(None)
            }
        },
        Noun::Person(verb) => match verb {
            PersonVerb::List(list) => {
                let query = PersonQuery {
                    page: Page::from(&list.paging),
                    id: list.id,
                };
                printed(client.find_people(&query).await?)
            }
            PersonVerb::Set { id, role } => {
                client.set_person_access(*id, (*role).into()).await?;
                Ok(None)
            }
        },
        Noun::Team(verb) => match verb {
            TeamVerb::List => printed(client.teams().await?),
            TeamVerb::Create {
                name,
                provider_group,
            } => printed(client.create_team(name, provider_group.as_deref()).await?),
            TeamVerb::Edit {
                id,
                name,
                provider_group,
                no_provider_group,
            } => {
                let link = match provider_group {
                    Some(group) => TeamLink::To(group),
                    None if *no_provider_group => TeamLink::Unlink,
                    None => TeamLink::Keep,
                };
                client.edit_team(*id, name, link).await?;
                Ok(None)
            }
            TeamVerb::Set { id, keys, people } => {
                let party = |kind| move |id: &i64| Party { kind, id: *id };
                let members: Vec<Party> = keys
                    .iter()
                    .map(party(iof_client::PartyKind::Key))
                    .chain(people.iter().map(party(iof_client::PartyKind::Person)))
                    .collect();
                client.set_team_members(*id, &members).await?;
                Ok(None)
            }
            TeamVerb::Delete { id, yes } => {
                confirmed(
                    *yes,
                    format!("removes team {id} with its members and its ownership of flags"),
                )?;
                client.delete_team(*id).await?;
                Ok(None)
            }
        },
        Noun::Webhook(verb) => match verb {
            WebhookVerb::List => printed(client.webhooks().await?),
            WebhookVerb::Create { url, events } => {
                printed(client.create_webhook(url, events).await?)
            }
            WebhookVerb::Edit { id, url, events } => {
                client.edit_webhook(*id, url, events).await?;
                Ok(None)
            }
            WebhookVerb::Delete { id, yes } => {
                confirmed(
                    *yes,
                    format!("removes webhook {id} with its secret and its deliveries"),
                )?;
                client.delete_webhook(*id).await?;
                Ok(None)
            }
        },
        Noun::Delivery(DeliveryVerb::List { webhook }) => {
            printed(client.webhook_deliveries(*webhook).await?)
        }
        Noun::DecisionHook(verb) => match verb {
            DecisionHookVerb::List => printed(client.decision_hooks().await?),
            DecisionHookVerb::Create {
                url,
                timeout_ms,
                on_no_answer,
            } => printed(
                client
                    .create_decision_hook(url, *timeout_ms, (*on_no_answer).into())
                    .await?,
            ),
            DecisionHookVerb::Edit {
                id,
                url,
                timeout_ms,
                on_no_answer,
            } => {
                client
                    .edit_decision_hook(*id, url, *timeout_ms, (*on_no_answer).into())
                    .await?;
                Ok(None)
            }
            DecisionHookVerb::Delete { id, yes } => {
                confirmed(
                    *yes,
                    format!("removes decision hook {id}, so no change is put to it again"),
                )?;
                client.delete_decision_hook(*id).await?;
                Ok(None)
            }
        },
        Noun::Publisher(verb) => match verb {
            PublisherVerb::List => printed(client.publishers().await?),
            PublisherVerb::Add {
                name,
                key,
                fingerprint,
            } => match fingerprint {
                Some(fingerprint) => printed(client.add_publisher(name, key, fingerprint).await?),
                None => {
                    let fingerprint = publisher_fingerprint(key).ok_or_else(|| {
                        Error::CannotRun(
                            "the key is not a minisign public key: give the second line of the \
                             publisher's minisign.pub"
                                .to_owned(),
                        )
                    })?;
                    Err(Error::CannotRun(format!(
                        "nothing was changed. The key's fingerprint is {fingerprint}. Check it \
                         with the publisher, then run this again with --fingerprint {fingerprint}"
                    )))
                }
            },
            PublisherVerb::Remove { name, yes } => {
                confirmed(
                    *yes,
                    format!("stops trusting the publisher \"{name}\", whose plugins stay"),
                )?;
                printed(client.remove_publisher(name).await?)
            }
        },
        Noun::Plugin(verb) => match verb {
            PluginVerb::List => printed(client.plugins().await?),
            PluginVerb::Show { name } => printed(client.plugin(name).await?),
            PluginVerb::Install {
                name,
                component,
                signature,
                sha256,
                memory,
                call_timeout,
            } => {
                let name = name.as_deref();
                // `http` too, so that the server says why it refuses it.
                if ["https://", "http://", "github:"]
                    .iter()
                    .any(|scheme| component.starts_with(scheme))
                {
                    if signature.is_some() {
                        return Err(Error::CannotRun(
                            "--signature goes with a file: a URL's or release's signature is \
                             the .minisig file beside it"
                                .to_owned(),
                        ));
                    }
                    return printed(
                        client
                            .install_plugin_from(
                                name,
                                component,
                                sha256.as_deref(),
                                *memory,
                                *call_timeout,
                            )
                            .await?,
                    );
                }
                if sha256.is_some() {
                    return Err(Error::CannotRun(
                        "--sha256 goes with a URL or a release".to_owned(),
                    ));
                }
                let bytes =
                    std::fs::read(component).map_err(|error| unreadable(component, error))?;
                match signature {
                    Some(file) => {
                        let signature = std::fs::read_to_string(file)
                            .map_err(|error| unreadable(&file.display().to_string(), error))?;
                        printed(
                            client
                                .install_signed_plugin(
                                    name,
                                    &bytes,
                                    &signature,
                                    *memory,
                                    *call_timeout,
                                )
                                .await?,
                        )
                    }
                    None => printed(
                        client
                            .install_plugin(name, &bytes, *memory, *call_timeout)
                            .await?,
                    ),
                }
            }
            PluginVerb::Upgrade { name, publisher } => {
                printed(client.upgrade_plugin(name, publisher.as_deref()).await?)
            }
            PluginVerb::Delete { name, yes } => {
                confirmed(
                    *yes,
                    format!("removes plugin \"{name}\" with its grant, settings and storage"),
                )?;
                client.delete_plugin(name).await?;
                Ok(None)
            }
            PluginVerb::Enable { name } => {
                client.set_plugin_enabled(name, true).await?;
                Ok(None)
            }
            PluginVerb::Disable { name } => {
                client.set_plugin_enabled(name, false).await?;
                Ok(None)
            }
            PluginVerb::Grant { name, grant } => {
                client.set_plugin_grant(name, &grant.into()).await?;
                Ok(None)
            }
            PluginVerb::Limit {
                name,
                memory,
                call_timeout,
            } => {
                client
                    .set_plugin_limits(name, *memory, *call_timeout)
                    .await?;
                Ok(None)
            }
            PluginVerb::Set { name, settings } => {
                let settings = settings.iter().cloned().collect();
                client.set_plugin_settings(name, &settings).await?;
                Ok(None)
            }
            PluginVerb::Actions => printed(client.plugin_actions().await?),
            // `run` answers it.
            PluginVerb::Act { .. } => Ok(None),
        },
        Noun::Schedule(verb) => schedule(client, verb).await,
        Noun::ChangeLog(ChangeLogVerb::Show(list)) => {
            let query = ChangeLogQuery {
                page: Page::from(&list.paging),
                flag: list.flag.clone(),
                by: list.by.clone(),
                by_holder: list.by_kind.clone().zip(list.by_id),
                action: list.action.clone(),
            };
            printed(client.find_change_log(&query).await?)
        }
        Noun::Project(verb) => match verb {
            ProjectVerb::List => printed(client.projects().await?),
            ProjectVerb::Create { name } => printed(client.create_project(name).await?),
            ProjectVerb::Rename { from, to } => printed(client.rename_project(from, to).await?),
        },
        Noun::SystemAdmin(verb) => match verb {
            SystemAdminVerb::Add { id } => {
                client.set_system_admin(*id, true).await?;
                Ok(None)
            }
            SystemAdminVerb::Remove { id, yes } => {
                confirmed(*yes, format!("stops person {id} being a system admin"))?;
                client.set_system_admin(*id, false).await?;
                Ok(None)
            }
        },
        Noun::InstallLog(InstallLogVerb::Show) => printed(client.install_change_log().await?),
        Noun::Api(ApiVerb::Show) => printed(client.openapi().await?),
        Noun::Import {
            file,
            dry_run: false,
        } => printed(client.import(&text_of(file)?).await?),
        // `run` has answered these.
        Noun::Import { dry_run: true, .. } | Noun::Export | Noun::Mcp => Ok(None),
        // It needs no server: `convert::run` runs it, with no client and a runtime of its own.
        Noun::Convert(_) => Err(Error::CannotRun(
            "iof convert calls no server: run it with convert::run".to_owned(),
        )),
        // It needs no server for IoF's guides: `docs::run` runs it.
        Noun::Docs(_) => Err(Error::CannotRun(
            "iof docs needs no server: run it with docs::run".to_owned(),
        )),
    }
}
