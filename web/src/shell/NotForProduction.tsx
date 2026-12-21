import { notForProduction } from "./notForProduction.ts";

const said = document.querySelector<HTMLMetaElement>('meta[name="iof-not-for-production"]')?.content;

/** The banner above every page of an install that is only for trying IoF. */
export function NotForProduction() {
  if (!notForProduction(said)) return null;
  return (
    <div role="note" className="not-for-production sticky top-0 z-50 bg-warn-soft px-4 py-1.5 text-center text-[13px] font-medium text-warn">
      Not for production: this install is for trying IoF. Its keys and data are made new at each start and are not kept.
    </div>
  );
}
