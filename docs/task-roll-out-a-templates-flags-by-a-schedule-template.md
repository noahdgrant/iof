# Roll out a template's flags by a schedule template

<!-- group: Operate a fleet -->

Make a flag template whose flags roll out step by step, make a flag from it, and start its rollout. A schedule template is a rollout's steps, such as half the devices for a day and then all of them; given to a flag template, each flag made from that template rolls out by it. This guide makes the flag template, makes a flag from it and creates the flag's schedule, in the web UI, from the Flags page to the Flag templates page and the flag's page. The [rollout schedules design](../design/rollout-schedules.md#schedule-templates) says how a schedule runs.

You need the [rollout schedules](../design/rollout-schedules.md) plugin on and granted the project, a schedule template, and a role in the project that may manage templates, create flags and set any flag for all devices. The project needs a schedule template. Make one under Rollout schedules › Schedule templates, or from Standards.

## 1. Make the flag template

Sign in. The web UI opens on the Flags page. Choose Flag templates in the rail, and press **Create**. Type the template's **Name** and a **Description** for the flags made from it. Under **Schedule template**, choose the schedule template, and press **Create**.

The template's row lists its attachments, Rollout among them.

## 2. Make a flag from it

Choose Flags in the rail, and press **Create**. Type the flag's **Name**, the one its firmware declares, and choose the template under **Template**. The dialog shows what the template gives the flag, its description among it. Press **Create**, then choose the flag's name in the list to open its page.

The flag's Rollout names the schedule template its template gave it.

## 3. Create its schedule

In the flag's reach, press **Create a schedule**. The dialog has the flag and the schedule template already chosen, says the flag's rollout picks that schedule template, and lists its steps, such as "Steps: 50% for 1 day, then 100%." Press **Create**.

The flag's reach says which step the schedule is at. It moves on by itself, and holds where the schedule template's revert limit says to.
