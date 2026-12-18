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
}

/** The project's fields, those of devices first. */
export const definitions = ({
  device,
  flag,
  versions = [],
  reported = [],
  connector = [],
  plugin = [],
  must_be_known = [],
  makes_groups = {},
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
    }),
  ),
  ...flag.map((name): Field => ({ on: "flag", name, version: false, reported: false, connector: false, plugin: false, mustBeKnown: false, makesGroups: false })),
];

/** Who sets the field's values, in words. */
export const setBy = ({ reported, connector, plugin }: Field): string => (reported ? "The device" : connector ? "The connector" : plugin ? "A plugin" : "Operators");

/** What groups the field makes, in words. */
export const groupsMade = ({ makesGroups, maxGroups }: Field): string =>
  !makesGroups ? "No" : maxGroups === undefined ? "One for each value" : `One for each value, up to ${maxGroups}`;
