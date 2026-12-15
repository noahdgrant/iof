import type { components } from "../api/schema";

export interface Field {
  on: components["schemas"]["FieldTarget"];
  name: string;
  /** Whether it holds a semantic version, which conditions may compare. */
  version: boolean;
  /** Whether the device reports its value, and no operator sets it. */
  reported: boolean;
  /** Whether the connector sets its value at the device's check-in, and no operator does. */
  connector: boolean;
  /** Whether a device with no value for it is kept off what a group of it turns off for some. */
  mustBeKnown: boolean;
}

/** The project's fields, those of devices first. */
export const definitions = ({ device, flag, versions = [], reported = [], connector = [], must_be_known = [] }: components["schemas"]["FieldDefinitions"]): Field[] => [
  ...device.map(
    (name): Field => ({
      on: "device",
      name,
      version: versions.includes(name),
      reported: reported.includes(name),
      connector: connector.includes(name),
      mustBeKnown: must_be_known.includes(name),
    }),
  ),
  ...flag.map((name): Field => ({ on: "flag", name, version: false, reported: false, connector: false, mustBeKnown: false })),
];
