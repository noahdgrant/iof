// From shadcn/ui (MIT), cut to what the application uses.
import * as Menu from "@radix-ui/react-dropdown-menu";
import type { ComponentProps } from "react";

export const DropdownMenu = Menu.Root;
export const DropdownMenuTrigger = Menu.Trigger;
export const DropdownMenuRadioGroup = Menu.RadioGroup;

export function DropdownMenuItem(props: ComponentProps<typeof Menu.Item>) {
  return <Menu.Item className="flex min-h-7 cursor-pointer items-center rounded px-2 no-underline data-highlighted:bg-surface-muted" {...props} />;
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
