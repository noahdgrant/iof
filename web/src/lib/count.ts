const format = new Intl.NumberFormat("en-US");

/** A number as the pages write it, `12,480`. */
export const count = (number: number) => format.format(number);

export const devicesWord = (devices: number) => (devices === 1 ? "device" : "devices");
