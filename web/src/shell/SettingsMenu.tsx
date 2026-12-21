/** What a person sets or does for themselves, behind one button at the foot of the rail. */
import { useRef, useState } from "react";

import { Button } from "../components/ui/button.tsx";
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
import { setSingleKeys, singleKeys } from "./shortcuts.ts";
import { choose, chosen, named, THEMES, type Theme } from "../theme.ts";

const LABELS: Record<Theme, string> = { auto: "Auto", light: "Light", dark: "Dark" };

export function SettingsMenu({ csrf, onShortcuts }: { csrf: string; onShortcuts: () => void }) {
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
        <DropdownMenuTrigger asChild>
          <Button ref={button} variant="rail">
            Preferences
          </Button>
        </DropdownMenuTrigger>
        <DropdownMenuContent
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
        <input type="hidden" name="csrf" value={csrf} />
      </form>
    </>
  );
}
