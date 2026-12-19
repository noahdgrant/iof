import type { components } from "../api/schema";

export interface Field {
  on: components["schemas"]["FieldTarget"];
  name: string;
  /** Whether it holds a version, which conditions may compare. */
  version: boolean;
  /** Whether the device reports its value, and no operator sets it. */
  reported: boolean;
  /** Whether the connector sets its value at the device's check-in, and no operator does. */
  connector: boolean;
  /** Whether the project's field source, a plugin, sets its value at the device's check-in, and no operator does. */
  plugin: boolean;
  /** Whether a device with no value for it is kept off what a group of it turns off for some. */
  mustBeKnown: boolean;
  /** Whether a check-in that brings a value of it with no group makes the group `name=value`. */
  makesGroups: boolean;
  /** How many groups it may make, when it is held to some. */
  maxGroups?: number;
  /** The values it may take, in the order they are offered, when it lists them. */
  choices?: string[];
}

/** Whether operators set the field's values, so it can take choices. */
export const operatorsSet = ({ reported, connector, plugin }: Field): boolean => !reported && !connector && !plugin;

/** The project's fields, those of devices first, or only those `on` devices or flags. */
export const definitions = (defined: components["schemas"]["FieldDefinitions"], on?: Field["on"]): Field[] =>
  all(defined).filter((field) => on === undefined || field.on === on);

const all = ({
  device,
  flag,
  versions = [],
  reported = [],
  connector = [],
  plugin = [],
  must_be_known = [],
  makes_groups = {},
  choices = {},
}: components["schemas"]["FieldDefinitions"]): Field[] => [
  ...device.map(
    (name): Field => ({
      on: "device",
      name,
      version: versions.includes(name),
      reported: reported.includes(name),
      connector: connector.includes(name),
      plugin: plugin.includes(name),
      mustBeKnown: must_be_known.includes(name),
      makesGroups: name in makes_groups,
      maxGroups: makes_groups[name]?.max_groups,
      choices: choices.device?.[name],
    }),
  ),
  ...flag.map(
    (name): Field => ({
      on: "flag",
      name,
      version: false,
      reported: false,
      connector: false,
      plugin: false,
      mustBeKnown: false,
      makesGroups: false,
      choices: choices.flag?.[name],
    }),
  ),
];

/** The choices of each field on `on` that lists them, by name. */
export const choicesOn = (defined: components["schemas"]["FieldDefinitions"] | undefined, on: Field["on"]): Record<string, string[]> =>
  defined?.choices?.[on] ?? {};

/** Why a field takes no choices, in words, or nothing for one operators set. */
export const noChoices = (field: Field): string | undefined =>
  field.reported
    ? "None: devices report its values"
    : field.connector
      ? "None: the connector sets its values"
      : field.plugin
        ? "None: a plugin sets its values"
        : undefined;

/** The choices with the typed one added at the end, trimmed; as they were when it is empty or
 * one of them already. */
export const withChoice = (choices: string[], typed: string): string[] => {
  const choice = typed.trim();
  return choice === "" || choices.includes(choice) ? choices : [...choices, choice];
};

/** Who sets the field's values, in words. */
export const setBy = ({ reported, connector, plugin }: Field): string => (reported ? "The device" : connector ? "The connector" : plugin ? "A plugin" : "Operators");

/** What groups the field makes, in words. */
export const groupsMade = ({ makesGroups, maxGroups }: Field): string =>
  !makesGroups ? "No" : maxGroups === undefined ? "One for each value" : `One for each value, up to ${maxGroups}`;

/** What sets the field apart from one that holds text and may be unknown, in words. */
export const marks = ({ version, mustBeKnown }: Field): string[] => [...(version ? ["Version"] : []), ...(mustBeKnown ? ["Must be known"] : [])];
