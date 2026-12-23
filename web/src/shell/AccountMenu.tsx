/** Who is signed in, at the foot of the rail: a button that opens what they set or do for themselves. */
import { ChevronsUpDown } from "lucide-react";
import { useRef, useState } from "react";

import type { Session } from "../api/client.ts";
import {
  DropdownMenu,
  DropdownMenuCheckboxItem,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "../components/ui/dropdown-menu.tsx";
import { roleWords } from "../lib/person.ts";
import { setSingleKeys, singleKeys } from "./shortcuts.ts";
import { choose, chosen, named, THEMES, type Theme } from "../theme.ts";

const LABELS: Record<Theme, string> = { auto: "Auto", light: "Light", dark: "Dark" };

export function AccountMenu({ session, onShortcuts }: { session: Session; onShortcuts: () => void }) {
  const [single, setSingle] = useState(singleKeys);
  const button = useRef<HTMLButtonElement>(null);
  const asksShortcuts = useRef(false);
  const [theme, setTheme] = useState(chosen);
  const leave = useRef<HTMLFormElement>(null);
  const pick = (value: string) => {
    choose(named(value));
    setTheme(named(value));
  };
  return (
    <>
      <DropdownMenu>
        <DropdownMenuTrigger
          ref={button}
          className="flex w-full cursor-pointer items-center gap-2 rounded-md px-2 py-1.5 text-left hover:bg-nav-hover data-[state=open]:bg-nav-hover"
        >
          <span className="min-w-0 flex-1">
            <span className="block font-medium break-words text-nav-ink">{session.name}</span>
            {/* A pause, so that a screen reader tells the name from the role. */}
            <span className="sr-only">, </span>
            <span className="block text-xs text-nav-ink-muted">{session.system_admin ? "System admin" : roleWords(session.role)}</span>
          </span>
          <ChevronsUpDown size={14} aria-hidden="true" className="shrink-0 text-nav-ink-muted" />
        </DropdownMenuTrigger>
        <DropdownMenuContent
          side="top"
          align="start"
          onCloseAutoFocus={(event) => {
            if (!asksShortcuts.current) return;
            // The button has the focus before the dialog opens, so that closing it returns there.
            asksShortcuts.current = false;
            event.preventDefault();
            button.current?.focus();
            onShortcuts();
          }}
        >
          <DropdownMenuLabel>Theme</DropdownMenuLabel>
          <DropdownMenuRadioGroup value={theme} onValueChange={pick}>
            {THEMES.map((value) => (
              <DropdownMenuRadioItem key={value} value={value}>
                {LABELS[value]}
              </DropdownMenuRadioItem>
            ))}
          </DropdownMenuRadioGroup>
          <DropdownMenuSeparator />
          <DropdownMenuLabel>Keyboard</DropdownMenuLabel>
          <DropdownMenuCheckboxItem
            checked={single}
            onCheckedChange={(on) => {
              setSingleKeys(on);
              setSingle(on);
            }}
          >
            Single-key shortcuts
          </DropdownMenuCheckboxItem>
          <DropdownMenuItem className="pl-6" onSelect={() => (asksShortcuts.current = true)}>
            Show shortcuts
          </DropdownMenuItem>
          <DropdownMenuSeparator />
          {/* The notices of what the application bundles, which their licences ask to go with it. */}
          <DropdownMenuItem asChild>
            <a href="/THIRD-PARTY-LICENSES.txt" className="text-ink">
              Licences
            </a>
          </DropdownMenuItem>
          <DropdownMenuItem onSelect={() => leave.current?.requestSubmit()}>Sign out</DropdownMenuItem>
        </DropdownMenuContent>
      </DropdownMenu>
      {/* A form, so that leaving loads a new page and nothing read stays in memory. Outside
          the menu, which is gone by the time the form is sent. */}
      <form ref={leave} method="post" action="/sign-out" hidden>
        <input type="hidden" name="csrf" value={session.csrf} />
      </form>
    </>
  );
}
