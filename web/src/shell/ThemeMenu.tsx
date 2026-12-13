import { useState } from "react";

import { Button } from "../components/ui/button.tsx";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuTrigger,
} from "../components/ui/dropdown-menu.tsx";
import { choose, chosen, named, THEMES, type Theme } from "../theme.ts";

const LABELS: Record<Theme, string> = { auto: "Auto", light: "Light", dark: "Dark" };

export function ThemeMenu() {
  const [theme, setTheme] = useState(chosen);
  const pick = (value: string) => {
    choose(named(value));
    setTheme(named(value));
  };
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button variant="rail">Theme: {LABELS[theme]}</Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent>
        <DropdownMenuRadioGroup value={theme} onValueChange={pick}>
          {THEMES.map((value) => (
            <DropdownMenuRadioItem key={value} value={value}>
              {LABELS[value]}
            </DropdownMenuRadioItem>
          ))}
        </DropdownMenuRadioGroup>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
