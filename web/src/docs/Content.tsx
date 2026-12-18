/** A guide as the server gives it, a tree of parts, shown with the application's own
 * elements: nothing in it is HTML that the page renders, loads or runs (design/ui.md,
 * "Security"). A link to another guide opens it here, in the same project. */
import { Link } from "@tanstack/react-router";
import { createElement, type ReactNode } from "react";

import type { components } from "../api/schema";
import { useProject } from "../lib/project.ts";

type Part = components["schemas"]["GuidePart"];
type Node = components["schemas"]["GuideNode"];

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
    case "h2":
    case "h3":
    case "h4":
    case "h5":
    case "h6":
      return createElement(part.tag, { id: part.id }, children);
    default:
      // Each other tag the server sends is an element of that name with no attribute.
      return createElement(part.tag, null, children);
  }
}

export function Content({ parts }: { parts: Part[] }) {
  return (
    <>
      {parts.map((part, at) => (
        <Shown key={at} part={part} />
      ))}
    </>
  );
}
