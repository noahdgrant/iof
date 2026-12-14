/** A button that asks for a change, which the command palette offers too while the button is
 * on the page and can be pressed. */
import { useRef, type ComponentProps } from "react";

import { useOffers, type Offer } from "../palette/offers.ts";
import { Button } from "./ui/button.tsx";

export function ChangeButton({
  offer,
  of,
  plain = false,
  variant,
  ...props
}: ComponentProps<"button"> & {
  /** What the palette calls the change, where the button's own words do without the page
   * around them: "Create flag" for Create. */
  offer: Offer["label"];
  of?: Offer["of"];
  /** Draws no button's box: `className` says all of how it looks. */
  plain?: boolean;
  variant?: ComponentProps<typeof Button>["variant"];
}) {
  const at = useRef<HTMLButtonElement>(null);
  useOffers(at, [{ label: offer, of }]);
  return plain ? <button ref={at} type="button" {...props} /> : <Button ref={at} variant={variant} {...props} />;
}
