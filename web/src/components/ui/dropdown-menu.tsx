// From shadcn/ui (MIT), cut to what the application uses.
import * as Menu from "@radix-ui/react-dropdown-menu";
import type { ComponentProps } from "react";

import { cn } from "../../lib/cn.ts";

export const DropdownMenu = Menu.Root;
export const DropdownMenuTrigger = Menu.Trigger;
export const DropdownMenuRadioGroup = Menu.RadioGroup;

export function DropdownMenuLabel(props: ComponentProps<typeof Menu.Label>) {
  return <Menu.Label className="px-2 py-1 text-xs text-ink-muted" {...props} />;
}

export function DropdownMenuSeparator() {
  return <Menu.Separator className="my-1 h-px bg-line" />;
}

export function DropdownMenuItem({ className, ...props }: ComponentProps<typeof Menu.Item>) {
  return (
    <Menu.Item className={cn("flex min-h-7 cursor-pointer items-center rounded px-2 no-underline data-highlighted:bg-surface-muted", className)} {...props} />
  );
}

export function DropdownMenuCheckboxItem({ children, ...props }: ComponentProps<typeof Menu.CheckboxItem>) {
  return (
    <Menu.CheckboxItem
      className="relative flex min-h-7 cursor-pointer items-center rounded pr-2 pl-6 data-highlighted:bg-surface-muted"
      {...props}
    >
      <Menu.ItemIndicator className="absolute left-1.5" aria-hidden="true">
        ✓
      </Menu.ItemIndicator>
      {children}
    </Menu.CheckboxItem>
  );
}

export function DropdownMenuContent(props: ComponentProps<typeof Menu.Content>) {
  return (
    <Menu.Portal>
      <Menu.Content align="end" sideOffset={4} className="min-w-32 rounded-md border border-line bg-surface-raised p-1 text-ink shadow-lg" {...props} />
    </Menu.Portal>
  );
}

export function DropdownMenuRadioItem({ children, ...props }: ComponentProps<typeof Menu.RadioItem>) {
  return (
    <Menu.RadioItem
      className="relative flex min-h-7 cursor-pointer items-center rounded pr-2 pl-6 data-highlighted:bg-surface-muted"
      {...props}
    >
      <Menu.ItemIndicator className="absolute left-2" aria-hidden="true">
        •
      </Menu.ItemIndicator>
      {children}
    </Menu.RadioItem>
  );
}
