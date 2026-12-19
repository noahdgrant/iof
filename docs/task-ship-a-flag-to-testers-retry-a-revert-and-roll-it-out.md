# Ship a flag to testers, retry a revert and roll it out

<!-- group: Operate a fleet -->

Turn a new flag on for a group of testers, retry it where it reverted, then roll it out to every device. This guide does it in the web UI, from the Flags page to the flag's page and nothing else.

You need a role in the project that may create flags and set them for a group and for all devices, the group of testers, and devices that run the firmware that declares the flag. Where the flag may run only on some firmware versions or hardware revisions, choose a template that sets those limits, or give them in the dialog.

## 1. Make the flag

Sign in. The web UI opens on the Flags page. Press **Create**, type the flag's **Name**, the one its firmware declares, and choose a template under **Template** where one sets its limits, or give them in the dialog. The dialog shows what the template gives the flag, its limits among it. Press **Create**, then choose the flag's name in the list to open its page.

## 2. Turn it on for the testers

In the flag's reach, press **Turn on for a group**, and choose the testers' group under **Group**. The dialog says how many devices it turns the flag on for. Press **Add group**.

The reach's heading says "On for 1 group". Each tester's device gets the flag on trial at its next check-in.

## 3. Retry it where it reverted

A device that tries the flag and finds it breaks something reverts it, and stays off. The flag's page lists such devices under "Devices that reverted it stay off", with why each reverted. Once the fix is in, press the device's retry, such as **Retry on tester-1**: the dialog says it turns the flag on trial again for 1 device at its next check-in. Press **Retry**, and the dialog says it retried; press **Close**.

At its next check-in the device tries the flag again, and confirms it once it works.

## 4. Roll it out

In the flag's reach, press **Turn on for a percentage**, choose **100%** among the common shares, and press **Set to 100%**.

The reach's heading says "On for every device". Its limits leave out each device they do not allow, such as one on another hardware revision. Once every device it can run on has confirmed it, the flag's page shows it as Rolled out, and its reach says it works everywhere it can.
