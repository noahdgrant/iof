/** A box to type in with a list of choices under it, as the ARIA combobox pattern has it:
 * typed text filters the choices, the arrow keys move through them, Enter picks one and
 * Escape closes them. It replaces the browser's own `<datalist>`, whose list can't be styled
 * or placed. The list is drawn in the dialog the box is in, or the page, so no label reads
 * it out with the box's name and no dialog's edge cuts it off. */
import { useEffect, useId, useLayoutEffect, useRef, useState, type ComponentProps, type KeyboardEvent } from "react";
import { createPortal } from "react-dom";

/** The choices that hold what is typed, those that start with it first. */
export function filtered(choices: string[], typed: string): string[] {
  const text = typed.trim().toLowerCase();
  const holding = choices.filter((choice) => choice.toLowerCase().includes(text));
  const starts = (choice: string) => choice.toLowerCase().startsWith(text);
  return [...holding.filter(starts), ...holding.filter((choice) => !starts(choice))];
}

type Input = Omit<ComponentProps<"input">, "value" | "onChange" | "list" | "role">;

export function Combobox(
  props: Input & {
    value: string;
    /** Hears each change of the text, a choice picked included. */
    onChange: (typed: string) => void;
    choices: string[];
    /** Hears a choice picked, after `onChange`. */
    onPick?: (choice: string) => void;
  },
) {
  const { value, onChange, choices, onPick, onKeyDown, onBlur, className, ...input } = props;
  const box = useRef<HTMLInputElement>(null);
  const id = useId();
  const [open, setOpen] = useState(false);
  const [active, setActive] = useState(-1);
  const [place, setPlace] = useState<{ left: number; top: number; width: number; home: Element }>();
  const shown = filtered(choices, value);
  // Nothing is left to choose once what is typed is the one choice.
  const expanded = open && shown.length > 0 && !(shown.length === 1 && shown[0] === value);
  const at = active < shown.length ? active : -1;

  // Under the box, where it is now: a dialog may have moved since the list opened.
  useLayoutEffect(() => {
    if (!expanded) return;
    const follow = () => {
      if (!box.current) return;
      const rect = box.current.getBoundingClientRect();
      const home = box.current.closest("dialog") ?? document.body;
      setPlace({ left: rect.left, top: rect.bottom + 4, width: rect.width, home });
    };
    follow();
    addEventListener("resize", follow);
    addEventListener("scroll", follow, true);
    return () => {
      removeEventListener("resize", follow);
      removeEventListener("scroll", follow, true);
    };
  }, [expanded]);
  useEffect(() => {
    if (at >= 0) document.getElementById(`${id}-${at}`)?.scrollIntoView({ block: "nearest" });
  }, [at, id]);

  const pick = (choice: string) => {
    onChange(choice);
    onPick?.(choice);
    setOpen(false);
    setActive(-1);
  };
  const keys = (event: KeyboardEvent<HTMLInputElement>) => {
    const move = (by: number) => {
      event.preventDefault();
      if (!expanded) {
        setOpen(true);
        setActive(by > 0 ? 0 : shown.length - 1);
        return;
      }
      // From the last choice to the first, and back.
      setActive(at < 0 ? (by > 0 ? 0 : shown.length - 1) : (at + by + shown.length) % shown.length);
    };
    if (event.key === "ArrowDown") move(1);
    else if (event.key === "ArrowUp") move(-1);
    else if (event.key === "Enter" && expanded && at >= 0) {
      // The choice is what Enter takes, not the form, which may send it on to Cancel.
      event.preventDefault();
      event.stopPropagation();
      pick(shown[at]!);
      return;
    } else if (event.key === "Escape" && expanded) {
      // Escape closes the list, and not the dialog it is in.
      event.preventDefault();
      event.stopPropagation();
      setOpen(false);
      setActive(-1);
      return;
    } else if (event.key === "Tab") setOpen(false);
    onKeyDown?.(event);
  };

  return (
    <>
      <input
        {...input}
        ref={box}
        role="combobox"
        aria-autocomplete="list"
        aria-expanded={expanded}
        aria-controls={expanded ? `${id}-list` : undefined}
        aria-activedescendant={expanded && at >= 0 ? `${id}-${at}` : undefined}
        autoComplete="off"
        className={className}
        value={value}
        onChange={(event) => {
          onChange(event.target.value);
          setOpen(true);
          setActive(-1);
        }}
        onClick={() => setOpen(true)}
        onKeyDown={keys}
        onBlur={(event) => {
          setOpen(false);
          setActive(-1);
          onBlur?.(event);
        }}
      />
      {expanded &&
        place &&
        createPortal(
          <ul
            id={`${id}-list`}
            role="listbox"
            aria-label="Suggestions"
            style={{ position: "fixed", left: place.left, top: place.top, width: Math.max(place.width, 160) }}
            className="z-50 m-0 max-h-60 list-none overflow-y-auto rounded-md border border-line bg-surface-raised p-1 text-[13.5px] text-ink shadow-lg"
          >
            {shown.map((choice, index) => (
              <li
                key={choice}
                id={`${id}-${index}`}
                role="option"
                aria-selected={index === at}
                // The box keeps the focus.
                onMouseDown={(event) => event.preventDefault()}
                onClick={() => pick(choice)}
                onMouseMove={() => index !== at && setActive(index)}
                className="flex min-h-7 cursor-pointer items-center truncate rounded px-2 aria-selected:bg-surface-muted"
              >
                {choice}
              </li>
            ))}
          </ul>,
          place.home,
        )}
    </>
  );
}
