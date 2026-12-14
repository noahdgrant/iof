# Web UI: the palette offers what the page's own controls offer

| | |
|---|---|
| Status | Accepted |
| Date | 2026-12-14 |
| Author | Noah Grant |
| Design | [web UI design](../../ui.md) |
| Requirements | IOF-318, IOF-320, IOF-321, IOF-322 |

## Decision

A control that asks for a change also offers it to the command palette, for as long as the control is on the page and can be pressed. Choosing it in the palette moves the focus to the control and presses it. So the palette offers what the person may do here and no more, opens the same confirmation, and gives the focus back to the control when that closes.

A change that a page has once for each of many things, such as a row's, shows in the palette once a word of what it does is typed. The name alone finds the thing itself.

The palette asks the server for the first five flags, devices and groups whose names hold what is typed, once typing rests, and links to the list of all that match. It asks nothing while closed, and nothing again while open.

`J` and `K` move the browser's own focus from row to row. `Escape` on the page of one thing goes back to the page before it, or to the thing's list where the person came from outside the application.

A setting kept in the browser turns off every shortcut that is one key alone, `Escape` among them. `Ctrl K` stays. `Escape` still closes a dialog or a menu, which is the browser's own.

## Context

The design asked for a palette that offers the changes of the page, and left open how it knows them. Areas of the application are built apart from each other, and each hides the changes a person may not make.

## Alternatives

**A list of changes for each page, beside its buttons.** Each change and who may make it would be said twice, and the two can come to disagree.

**A change to any flag from any page, as the Linear-style mockup has.** The palette would need each flag's state and the person's reach to it before it could offer anything. Going to the flag first is one step, and shows its state.

**A row marked as current apart from the focus.** A screen reader would not hear it, and `Enter` would need code of its own.
