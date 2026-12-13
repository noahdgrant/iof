import { useEffect } from "react";

/** A page's heading, which is also what its title says (WCAG 2.4.2). */
export function PageHeading({ title }: { title: string }) {
  useEffect(() => {
    document.title = `${title} · IoF`;
  }, [title]);
  return <h1>{title}</h1>;
}
