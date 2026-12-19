# Over a poor link

<!-- group: Add to firmware -->

A device may sleep for long spans, on a link that delays, reorders, repeats and loses messages. This is what IoF guarantees there and what it does not. The rules behind it are in [Over a poor link](../design/protocol.md#over-a-poor-link) in the protocol design.

## What your transport must do

Tell the agent a report arrived (`iof_core_report_delivered()`) only once the report is where it can't be lost: with your device server and its connector, which [keeps it until IoF answers](connector.md#3-act-on-the-answer). Until then, take it again and send it again.

## What is guaranteed

Each line names the tests that show it, in [`tests/poor-link`](../tests/poor-link/device/tests/link.rs).

| Guarantee | Shown by |
|---|---|
| Once check-ins get through again, the device ends on the set IoF last issued, however many sets were lost and changes made while it slept | `a_device_ends_on_the_last_set_after_long_sleeps_and_losses`, `every_fault_at_once_ends_on_the_last_set_with_a_clean_log` |
| An old set that arrives late does not take the device back | `old_and_repeated_sets_do_not_take_the_device_back` |
| A report that arrives after a newer one, or a second time, does not change what IoF shows | `late_and_repeated_reports_change_nothing_and_ask_for_nothing`, `a_late_full_report_changes_nothing_and_asks_for_nothing`, `a_report_from_before_a_crash_does_not_undo_a_revert`, `a_late_copy_of_a_signature_refusal_marks_no_later_set` |
| Of two takes of one report, the older one changes nothing when it arrives last, a restart between them or not | `an_older_take_arriving_after_a_newer_one_changes_nothing`, `an_older_take_from_before_a_restart_changes_nothing` |
| A repeated report does not cancel your request for a full report | `a_repeated_full_report_does_not_cancel_a_request` |
| IoF asks for a full report when a report is missing, and not for one that is late or repeated, apart from the first report | `a_lost_report_is_a_gap_that_brings_a_full_report`, `late_and_repeated_reports_change_nothing_and_ask_for_nothing`, `a_late_first_report_changes_nothing_and_is_asked_after_once` |
| A factory-reset device is heard again | `a_factory_reset_device_is_heard_again` |
| A check-in with no change sends nothing, and no check-in or report writes to the change log | `check_ins_with_no_change_write_nothing`, `every_fault_at_once_ends_on_the_last_set_with_a_clean_log` |

## What is not

- **How soon.** Nothing reaches a device before a check-in that gets through, disabling a flag included.
- **A delayed full report and your request.** A full report that was still on its way when you asked for one answers your request when it arrives, although the device took it before you asked. This does not apply to a repeat of a report IoF already has. [Ask again](#ask-for-a-full-report) if you need a newer one.
- **A late copy of a device's first report** looks like a device that was reset, so IoF asks for one full report. It changes no version or state, but any key IDs it lists are added to those on record.
- **Older agents.** An agent from before this release sends no take number, so of two takes of one report IoF can't tell which is the older. If the older arrives last after the device restarted between them, IoF shows the older state until the flag changes again or you [ask for a full report](#ask-for-a-full-report). IoF still leaves a reverted flag off, but a late full report can show it in its earlier state.
- **A reset device that refuses its next set** has its key IDs recorded, so IoF signs with a key it holds, and the refusal too, unless it is for a signature and the device holds the key that set is signed with. Nothing else it says is heard until it accepts a set. A set it refuses for any reason but its signature is not offered again.
- **A late signature refusal from before a change of keys**, arriving while a full report is asked for, puts the old key IDs on record, and can show a set as refused that the device never received, until the device's next report that lists its keys.
- **A report your transport called delivered and then lost** leaves IoF out of date until the device's next report shows the gap.
- **Old sets after a factory reset.** A reset device accepts any validly signed set for its ID, so an old one could be replayed to it.

## Ask for a full report

```sh
iof device report <device-id>
```
