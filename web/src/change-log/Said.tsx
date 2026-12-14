import { Link } from "@tanstack/react-router";

import { said, type Entry, type Thing } from "./words.ts";

const NAMED = "font-semibold break-words";

function Named({ thing: { kind, name, gone }, project }: { thing: Thing; project: string | undefined }) {
  const link = `${NAMED} no-underline hover:underline`;
  if (gone || kind === "other") return <b className={NAMED}>{name}</b>;
  if (kind === "device") {
    return (
      <Link to="/devices/$id" params={{ id: name }} search={{ project }} className={link}>
        {name}
      </Link>
    );
  }
  return (
    <Link to={kind === "flag" ? "/flags/$name" : "/groups/$name"} params={{ name }} search={{ project }} className={link}>
      {name}
    </Link>
  );
}

/** What an entry did, in words, with each flag, group and device it names a way to its
 * page. On the page of the flag `within`, that flag is "the flag". */
export const Said = ({ entry, project, within }: { entry: Entry; project: string | undefined; within?: string }) => (
  <>
    {said(entry).map((part, at) => {
      if (typeof part === "string") return part;
      if (part.kind === "flag" && part.name === within) return "the flag";
      return (
        <span key={at}>
          {part.noun && `the ${part.kind} `}
          <Named thing={part} project={project} />
        </span>
      );
    })}
  </>
);
