/** A guide as the server gives it, a tree of parts, shown with the application's own
 * elements: nothing in it is HTML that the page renders, loads or runs (design/ui.md,
 * "Security"). A link to another guide opens it here, in the same project. Each heading
 * links to itself, a paragraph of the guide's own that opens with a whole sentence in bold
 * is a callout, and
 * each code block can be copied, in the colours of its language, or drawn when it is a
 * Mermaid diagram (design/ui.md, "Guides"). */
import { Link } from "@tanstack/react-router";
import { TriangleAlert } from "lucide-react";
import { createElement, type ReactNode } from "react";

import { useProject } from "../lib/project.ts";
import { CodeBlock } from "./Code.tsx";
import { isCallout, type Node, type Part, textOf } from "./parts.ts";

function GuideLink({ node, children }: { node: Node; children: ReactNode }) {
  const project = useProject();
  const href = node.href;
  if (href?.startsWith("/docs/")) {
    const [to, hash] = href.split("#");
    return (
      <Link to={to!} hash={hash} search={{ project }}>
        {children}
      </Link>
    );
  }
  if (href?.startsWith("#")) return <a href={href}>{children}</a>;
  // A link out of the application leaves no trace of where it came from.
  return (
    <a href={href} rel="noreferrer">
      {children}
    </a>
  );
}

/** A heading below the guide's title, with a link to itself beside it, which is not part of
 * the heading's name. */
function Heading({ node, children }: { node: Node; children: ReactNode }) {
  return (
    <div className={`heading ${node.tag}`}>
      {createElement(node.tag, { id: node.id }, children)}
      <a className="anchor" href={`#${node.id}`} aria-label={`Link to ${textOf(node).trim()}`}>
        #
      </a>
    </div>
  );
}

/** A paragraph of the guide's own, not in a list or a quote, that is a warning. */
function Callout({ children }: { children: ReactNode }) {
  return (
    <div className="callout" role="note">
      <TriangleAlert aria-hidden="true" />
      <p>{children}</p>
    </div>
  );
}

function Shown({ part }: { part: Part }) {
  if (typeof part === "string") return part;
  const children = part.children.map((child, at) => <Shown key={at} part={child} />);
  switch (part.tag) {
    case "a":
      return <GuideLink node={part}>{children}</GuideLink>;
    case "ol":
      return <ol start={part.start}>{children}</ol>;
    case "br":
    case "hr":
      return createElement(part.tag);
    case "h1":
      return <h1 id={part.id}>{children}</h1>;
    case "h2":
    case "h3":
    case "h4":
    case "h5":
    case "h6":
      return <Heading node={part}>{children}</Heading>;
    case "pre":
      return <CodeBlock node={part} />;
    case "table":
      // A wide table scrolls by itself, not the page.
      return (
        <div className="table-frame">
          <table>{children}</table>
        </div>
      );
    default:
      // Each other tag the server sends is an element of that name with no attribute.
      return createElement(part.tag, null, children);
  }
}

export function Content({ parts }: { parts: Part[] }) {
  return (
    <>
      {parts.map((part, at) =>
        typeof part === "object" && isCallout(part) ? (
          <Callout key={at}>
            {part.children.map((child, each) => (
              <Shown key={each} part={child} />
            ))}
          </Callout>
        ) : (
          <Shown key={at} part={part} />
        ),
      )}
    </>
  );
}
