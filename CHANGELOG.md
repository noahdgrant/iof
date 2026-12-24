# Changelog

## [0.5.0](https://github.com/noahdgrant/iof/compare/v0.4.0...v0.5.0) (2026-12-24)


### ⚠ BREAKING CHANGES

* **server:** filter the device list by several versions and by conditions (IOF-419) ([#780](https://github.com/noahdgrant/iof/issues/780))

### Features

* **server:** a health check a load balancer can use to skip a copy that cannot serve (IOF-414, IOF-415) ([#767](https://github.com/noahdgrant/iof/issues/767)) ([c583f61](https://github.com/noahdgrant/iof/commit/c583f615431c0b33b43744bc7651bc3e134813e7))
* **server:** a server told to stop finishes the requests it has (IOF-416, IOF-417) ([#771](https://github.com/noahdgrant/iof/issues/771)) ([7ba96a0](https://github.com/noahdgrant/iof/commit/7ba96a072e28430f87d760bb6401b2d5aff68012))
* **server:** each copy gives its metrics to Prometheus (IOF-411) ([8ef9785](https://github.com/noahdgrant/iof/commit/8ef97857d0a9f6e45a50d12d276cb9028257e1c5))
* **server:** filter the device list by last check-in time (IOF-418) ([#779](https://github.com/noahdgrant/iof/issues/779)) ([d607de3](https://github.com/noahdgrant/iof/commit/d607de3c86273fb912b398ef9bad6e0c172335b7))
* **server:** filter the device list by several versions and by conditions (IOF-419) ([#780](https://github.com/noahdgrant/iof/issues/780)) ([5bafb9f](https://github.com/noahdgrant/iof/commit/5bafb9f89fb7abbc8077d1e388d3e605b167efc4))
* **ui:** filter the device list by several versions and by conditions (IOF-419) ([#781](https://github.com/noahdgrant/iof/issues/781)) ([921909f](https://github.com/noahdgrant/iof/commit/921909f0178de6cb2947176002978f41184343b0))


### Bug Fixes

* **release:** the capacity gate measures the copies on GitHub's runner, and fails one copy that collapses (IOF-408) ([#772](https://github.com/noahdgrant/iof/issues/772)) ([634428e](https://github.com/noahdgrant/iof/commit/634428e073b4d4c543575d74c7cf1f76897e5401))
* **server:** past capacity a server refuses early what it could not finish, so it answers what it can (IOF-409) ([#769](https://github.com/noahdgrant/iof/issues/769)) ([a3ec50a](https://github.com/noahdgrant/iof/commit/a3ec50a1af8ae8aee4f68885c1a11c33ffae4cd2))
* **server:** the server raises its limit on open files, so it serves an operator past 1,000 connections (IOF-409) ([#763](https://github.com/noahdgrant/iof/issues/763)) ([e6705b6](https://github.com/noahdgrant/iof/commit/e6705b6f0cbe50591c782114d567ef8935b7e4bf))
* **server:** up to 1,024 new connections wait to be accepted, and connectors reuse theirs ([#778](https://github.com/noahdgrant/iof/issues/778)) ([3a05349](https://github.com/noahdgrant/iof/commit/3a05349b169fea78d2acdfa4a9ee549f39f8dea6))


### Performance Improvements

* **server:** a check-in with nothing changed costs one query (IOF-243) ([#773](https://github.com/noahdgrant/iof/issues/773)) ([9d7bdfc](https://github.com/noahdgrant/iof/commit/9d7bdfc57bf9d745358f90ffb95950b0536a1078))
* **server:** a copy writes last check-in times in batches (IOF-243) ([#766](https://github.com/noahdgrant/iof/issues/766)) ([6c6bf88](https://github.com/noahdgrant/iof/commit/6c6bf88a22f1293483218a122972c6d05fea5bb2))
* **server:** each copy remembers a project's settings and asks only whether they changed (IOF-53, IOF-73, IOF-243) ([#768](https://github.com/noahdgrant/iof/issues/768)) ([4ba0e9a](https://github.com/noahdgrant/iof/commit/4ba0e9a9f9cc3c6a69af3f33781a5a20cca8a2a4))

## [0.4.0](https://github.com/noahdgrant/iof/compare/v0.3.1...v0.4.0) (2026-12-23)


### Features

* **ci:** the GitLab flag sync example updates one merge request note instead of adding one each run ([#619](https://github.com/noahdgrant/iof/issues/619)) ([bb721a0](https://github.com/noahdgrant/iof/commit/bb721a05138fc3526650ea12e5130060c7044684)), closes [#549](https://github.com/noahdgrant/iof/issues/549)
* **cli:** convert from AWS IoT Device Shadow ([#581](https://github.com/noahdgrant/iof/issues/581)) ([eb3c37a](https://github.com/noahdgrant/iof/commit/eb3c37a3a83117ced2e395a98e0dde914d70e6f9))
* **cli:** convert from Azure IoT Hub device twins ([#584](https://github.com/noahdgrant/iof/issues/584)) ([61f8cbc](https://github.com/noahdgrant/iof/commit/61f8cbc9dda101c2481d24a5a945ec09c1745c9a))
* **cli:** convert from balena ([#582](https://github.com/noahdgrant/iof/issues/582)) ([35be6b4](https://github.com/noahdgrant/iof/commit/35be6b458f92232c6d35cb411d65918dcae94881))
* **cli:** convert from ConfigCat ([#594](https://github.com/noahdgrant/iof/issues/594)) ([3fb9850](https://github.com/noahdgrant/iof/commit/3fb98502e03930b5afdf38060ff95d6a6894da3a))
* **cli:** convert from Firebase Remote Config ([#592](https://github.com/noahdgrant/iof/issues/592)) ([789abf5](https://github.com/noahdgrant/iof/commit/789abf545f697b03b4784f815b9beb81eb2967fd))
* **cli:** convert from Flagsmith ([#593](https://github.com/noahdgrant/iof/issues/593)) ([31bf139](https://github.com/noahdgrant/iof/commit/31bf139c7b6d5c9fe1d8b04ac769b429303755d6))
* **cli:** convert from Golioth ([#596](https://github.com/noahdgrant/iof/issues/596)) ([5ee7b1e](https://github.com/noahdgrant/iof/commit/5ee7b1e9fed30736f0f4d49ab2d7998f284313e2))
* **cli:** convert from GrowthBook ([#598](https://github.com/noahdgrant/iof/issues/598)) ([6fa00aa](https://github.com/noahdgrant/iof/commit/6fa00aac9858877064c704b606f31bc7aec4b71d))
* **cli:** convert from LaunchDarkly ([#597](https://github.com/noahdgrant/iof/issues/597)) ([07e2299](https://github.com/noahdgrant/iof/commit/07e2299ebc3f037b390332a5c06822066b524d7c))
* **cli:** convert from OpenFeature flagd ([#580](https://github.com/noahdgrant/iof/issues/580)) ([2826f94](https://github.com/noahdgrant/iof/commit/2826f948f8d06e85cffc7e6d51db5906a66d65fe))
* **cli:** convert from Particle ([#595](https://github.com/noahdgrant/iof/issues/595)) ([8cc5d1e](https://github.com/noahdgrant/iof/commit/8cc5d1e7f3f44eb134d94ab70fc91dc4d7f369b5))
* **cli:** convert from Unleash ([#583](https://github.com/noahdgrant/iof/issues/583)) ([cea11b7](https://github.com/noahdgrant/iof/commit/cea11b73c2f99137cd0d6de9d4e69ee7f643d286))
* **cli:** iof convert, its report, and a converter from a generic CSV and JSON format ([#579](https://github.com/noahdgrant/iof/issues/579)) ([3f1cae7](https://github.com/noahdgrant/iof/commit/3f1cae7dd2a1281cbad022dfbffe634b91ccd4cb))
* **cli:** set a flag's setting on many flags at once, chosen as narrowing chooses them ([#606](https://github.com/noahdgrant/iof/issues/606)) ([aab7f90](https://github.com/noahdgrant/iof/commit/aab7f9074543d1ce851d7705fb8e8ddbf73b7755)), closes [#604](https://github.com/noahdgrant/iof/issues/604)
* **connector:** an AWS IoT Device Shadow connector and a shadow mode for the Zephyr MQTT transport (IOF-139, IOF-62, IOF-82, IOF-83, IOF-137, IOF-138) ([#692](https://github.com/noahdgrant/iof/issues/692)) ([1c717ab](https://github.com/noahdgrant/iof/commit/1c717ab78a630ad0a67ad2cede7008a22612c248))
* **connector:** an Azure IoT Hub device twin connector and a twin mode for the Zephyr MQTT transport (IOF-140, IOF-141, IOF-62, IOF-82, IOF-83, IOF-137, IOF-138) ([#698](https://github.com/noahdgrant/iof/issues/698)) ([1b987b9](https://github.com/noahdgrant/iof/commit/1b987b9c285aab219f8b9d4d9c823cde5b6a16b2))
* **connectors:** wait as long as a 503's Retry-After says before sending a check-in again ([#743](https://github.com/noahdgrant/iof/issues/743)) ([25c0eb6](https://github.com/noahdgrant/iof/commit/25c0eb649c9a728c6eefc314e97f195a1352946e)), closes [#718](https://github.com/noahdgrant/iof/issues/718)
* **demo:** a flag for each thing IoF does, and people at each access level (IOF-163, IOF-166) ([#707](https://github.com/noahdgrant/iof/issues/707)) ([8fbee86](https://github.com/noahdgrant/iof/commit/8fbee86404c7bda912f2d7e31a7bb8e415e6c182))
* **demo:** a fleet of 24 simulated devices, listed once and started side by side (IOF-163, IOF-166) ([#687](https://github.com/noahdgrant/iof/issues/687)) ([199878c](https://github.com/noahdgrant/iof/commit/199878c4cb6dc32f0a3edeca33c3bbb3524425bc))
* **demo:** rename iof-try to iof-demo, with eight devices, a flag in each state, a device field, a flag field and the rollout schedules plugin (IOF-163, IOF-166) ([#682](https://github.com/noahdgrant/iof/issues/682)) ([be31612](https://github.com/noahdgrant/iof/commit/be31612c9434b769c5398431ee7853e60cd41038))
* **docs:** a Docs page that says where to start, with seven guide groups and one guide for each thing IoF has (IOF-396 to IOF-398) ([#690](https://github.com/noahdgrant/iof/issues/690)) ([c1a3063](https://github.com/noahdgrant/iof/commit/c1a3063312dbc54dd06f59fcbe017fb630d1e586))
* **docs:** read IoF's guides in the web UI, with iof docs and through the MCP server ([#628](https://github.com/noahdgrant/iof/issues/628)) ([ab79d71](https://github.com/noahdgrant/iof/commit/ab79d71e84a0ebd8b5fc66e069bca12e6b060b76))
* **fields:** edit any part of a device or flag field (IOF-407, IOF-343, IOF-363, IOF-401, IOF-402) ([#708](https://github.com/noahdgrant/iof/issues/708)) ([64d6263](https://github.com/noahdgrant/iof/commit/64d6263af5c910eb49748f7769293d375536b6b9))
* **plugins:** a lookup plugin that asks the consumer's service about each device (IOF-339, IOF-341, IOF-342, IOF-344, IOF-352) ([#693](https://github.com/noahdgrant/iof/issues/693)) ([9015a9b](https://github.com/noahdgrant/iof/commit/9015a9bf936966c53f928aa8aeebb202e68fa51a))
* **plugins:** an action's input can take its choices from one of the plugin's reading actions (IOF-393, IOF-161) ([#651](https://github.com/noahdgrant/iof/issues/651)) ([9324e58](https://github.com/noahdgrant/iof/commit/9324e58b4e5aa61787e23a72138b7a7eff880436))
* **plugins:** edit a running or paused rollout schedule (IOF-410) ([#725](https://github.com/noahdgrant/iof/issues/725)) ([f297249](https://github.com/noahdgrant/iof/commit/f29724911fc63df800c018cef2397edba3575964))
* **plugins:** named rollout schedule presets, picked by a flag field ([#610](https://github.com/noahdgrant/iof/issues/610)) ([0fcc58b](https://github.com/noahdgrant/iof/commit/0fcc58bb74206e0d97431c9a2f329f1ccf280622)), closes [#602](https://github.com/noahdgrant/iof/issues/602)
* **plugins:** plugin actions describe their input, placement and result, so iof, the web UI and the MCP server offer them ([#626](https://github.com/noahdgrant/iof/issues/626)) ([89b3065](https://github.com/noahdgrant/iof/commit/89b30651c0a7a4bb073350da50a75e3c52e58946)), closes [#616](https://github.com/noahdgrant/iof/issues/616)
* **plugins:** plugins attach typed data to flags and flag templates, a flag's rollout the first (IOF-403, IOF-388) ([#665](https://github.com/noahdgrant/iof/issues/665)) ([8e62a22](https://github.com/noahdgrant/iof/commit/8e62a22504b67fb495c3ff2c06d8df1da2ef70cd))
* **plugins:** preset-for, and a presets page under Rollout schedules ([#627](https://github.com/noahdgrant/iof/issues/627)) ([68dc002](https://github.com/noahdgrant/iof/commit/68dc002a7bce2c137deb009132ffe13396765b1f)), closes [#615](https://github.com/noahdgrant/iof/issues/615)
* **plugins:** tell the lookup plugin that devices changed, and try it on one device (IOF-340, IOF-345, IOF-346, IOF-347) ([#697](https://github.com/noahdgrant/iof/issues/697)) ([a44734c](https://github.com/noahdgrant/iof/commit/a44734cc51ff423c3158a85b40c0a257263adbcc))
* **protocol:** firmware limits of any number of dotted numbers ([#586](https://github.com/noahdgrant/iof/issues/586)) ([bd3c61f](https://github.com/noahdgrant/iof/commit/bd3c61fb0125e2fb1713e5c202167fd60562bd5e))
* **server:** a group condition that a value starts with one of a list of prefixes ([#590](https://github.com/noahdgrant/iof/issues/590)) ([630175d](https://github.com/noahdgrant/iof/commit/630175dc99b557938be65936aae3d9e067899ac2)), closes [#574](https://github.com/noahdgrant/iof/issues/574)
* **server:** a move's preview says what keeps each device it turns on off now ([#609](https://github.com/noahdgrant/iof/issues/609)) ([6b8bf8f](https://github.com/noahdgrant/iof/commit/6b8bf8f7a3e2e225d28494d56229c33d9390aadf)), closes [#600](https://github.com/noahdgrant/iof/issues/600)
* **server:** choices for a field's values (IOF-400, IOF-401) ([#655](https://github.com/noahdgrant/iof/issues/655)) ([b0cc820](https://github.com/noahdgrant/iof/commit/b0cc820fc9fcbddee1401ab61e3e9256376a69de))
* **server:** choices for a field's values (IOF-401, IOF-402) ([b0cc820](https://github.com/noahdgrant/iof/commit/b0cc820fc9fcbddee1401ab61e3e9256376a69de))
* **server:** compare versions of any number of dotted numbers in group conditions ([#587](https://github.com/noahdgrant/iof/issues/587)) ([40bbdac](https://github.com/noahdgrant/iof/commit/40bbdacc2384b1c56e71c90d4dcdd5fce3459049))
* **server:** let a plugin supply a device's field values during its check-in ([#630](https://github.com/noahdgrant/iof/issues/630)) ([c9a8776](https://github.com/noahdgrant/iof/commit/c9a877637aeb11ed832a42589751636162e9a10a))
* **server:** rename a project ([#608](https://github.com/noahdgrant/iof/issues/608)) ([4a204a3](https://github.com/noahdgrant/iof/commit/4a204a35b9a8a9704ca53a853ff29d8a3f6d1aa8)), closes [#601](https://github.com/noahdgrant/iof/issues/601)
* **server:** send device.first_check_in when a check-in first records a device ([#629](https://github.com/noahdgrant/iof/issues/629)) ([dc6ea6d](https://github.com/noahdgrant/iof/commit/dc6ea6d2661de76dde766711a3687b6cbb18c6fb))
* **server:** standing exclusions keep a group's devices off every flag (IOF-9, IOF-265, IOF-400) ([#654](https://github.com/noahdgrant/iof/issues/654)) ([4e4ce71](https://github.com/noahdgrant/iof/commit/4e4ce71078787b4af61679f284c8a232b95dc7d9))
* **ui:** a bar on a flag's page that shows how far it reaches and offers the next step (IOF-59, IOF-319, IOF-230) ([#666](https://github.com/noahdgrant/iof/issues/666)) ([5522ef2](https://github.com/noahdgrant/iof/commit/5522ef28e78bce9627d18bd2de4983d5dd50bcec))
* **ui:** a Standards page for each project (IOF-404, IOF-400, IOF-206, IOF-388) ([#668](https://github.com/noahdgrant/iof/issues/668)) ([7d3fb5e](https://github.com/noahdgrant/iof/commit/7d3fb5e64ab1951bfba88aaa528b227e95cf850e))
* **ui:** a wider, centred Docs page, and release notes under Help (IOF-59, IOF-396) ([#683](https://github.com/noahdgrant/iof/issues/683)) ([eb2a67f](https://github.com/noahdgrant/iof/commit/eb2a67f18217144392d1e1b3e80c1b3558930d14))
* **ui:** apply a template change that only turns flags off to the open flags made from it ([#607](https://github.com/noahdgrant/iof/issues/607)) ([ff667f0](https://github.com/noahdgrant/iof/commit/ff667f08343af10a463adc659f1b0e4246196de2)), closes [#605](https://github.com/noahdgrant/iof/issues/605)
* **ui:** flag fields set as a flag is created, choices in group conditions, and no flicker while scrolling (IOF-225, IOF-230, IOF-59) ([#706](https://github.com/noahdgrant/iof/issues/706)) ([35d92c5](https://github.com/noahdgrant/iof/commit/35d92c5019e03a5996621d481e864223dcc0f0be))
* **ui:** group the guides on the Docs page, in iof docs and over MCP (IOF-396 to IOF-398) ([#652](https://github.com/noahdgrant/iof/issues/652)) ([a1a79a1](https://github.com/noahdgrant/iof/commit/a1a79a17dc8980b1b0e2e7f34b1c57350d904e53))
* **ui:** render guides as polished documentation (IOF-396, IOF-399) ([#663](https://github.com/noahdgrant/iof/issues/663)) ([bc02000](https://github.com/noahdgrant/iof/commit/bc02000f5524654be6f650179d79cf56a7f0ae2f)), closes [#637](https://github.com/noahdgrant/iof/issues/637)
* **ui:** teams, people, keys and decision hooks get pages of their own, opened from their rows ([#729](https://github.com/noahdgrant/iof/issues/729)) ([4b21437](https://github.com/noahdgrant/iof/commit/4b214373c7843b6300fc1b998ea301bd8a358a99))


### Bug Fixes

* **ci:** main's Connectors and Web UI parts pass again ([#748](https://github.com/noahdgrant/iof/issues/748)) ([4c3343f](https://github.com/noahdgrant/iof/commit/4c3343fbfabfdf59d4d12b986795634c4687ec60))
* **ci:** the docs check holds a decision's links to what they were when it was written ([#686](https://github.com/noahdgrant/iof/issues/686)) ([9ad5451](https://github.com/noahdgrant/iof/commit/9ad545150d2872e4c0ca1556d77fec94f84ba44c))
* **ci:** ui-reach counts an action only where a call gives it as a string, and fails on actions it cannot read ([ff28195](https://github.com/noahdgrant/iof/commit/ff28195cd14071845865797d9a47be1394dd93a0))
* **ci:** ui-reach counts an action only where a call gives it, and fails on actions it cannot read ([#625](https://github.com/noahdgrant/iof/issues/625)) ([ff28195](https://github.com/noahdgrant/iof/commit/ff28195cd14071845865797d9a47be1394dd93a0))
* **cli:** give balena's converter the devices field, so main compiles ([#589](https://github.com/noahdgrant/iof/issues/589)) ([f82c593](https://github.com/noahdgrant/iof/commit/f82c5931d818e03931a3a519a56cbc1ba43aff8f)), closes [#588](https://github.com/noahdgrant/iof/issues/588)
* **fields:** a stale edit is refused, the API says when must_be_known is asked, and an import makes one group per value (IOF-407, IOF-366) ([#711](https://github.com/noahdgrant/iof/issues/711)) ([e92c51a](https://github.com/noahdgrant/iof/commit/e92c51af71db66a2b1cb8d7c5d1bb25f2ee0e894))
* **server:** a group's percentage leaves a device it does not take in to its other groups ([#585](https://github.com/noahdgrant/iof/issues/585)) ([17d7315](https://github.com/noahdgrant/iof/commit/17d73152091f685a92623d929303abca2c76ff7f))
* **server:** a request waits for the database within one budget, and is refused 503 or answered with no set when it runs out (IOF-409, IOF-15, IOF-53) ([#737](https://github.com/noahdgrant/iof/issues/737)) ([65c28dc](https://github.com/noahdgrant/iof/commit/65c28dcd6464d0b5c9061fc27215f2b78cddc551))
* **server:** an import asks decision hooks about a flag its group members or field values turn on ([#599](https://github.com/noahdgrant/iof/issues/599)) ([5ac0c1d](https://github.com/noahdgrant/iof/commit/5ac0c1d5f6e8c233d5cc1aec77b4c0b83f4fda1d))
* **server:** check-ins of a project share its turn on PostgreSQL, take row locks in one order and number sets from a sequence (IOF-243, IOF-408) ([#726](https://github.com/noahdgrant/iof/issues/726)) ([9533706](https://github.com/noahdgrant/iof/commit/9533706ea0da7510a7eeb797acdffedc95978525))
* **server:** copies open their connections at start, serve operator changes first and the release checks that three copies serve more than one ([#745](https://github.com/noahdgrant/iof/issues/745)) ([ea8951b](https://github.com/noahdgrant/iof/commit/ea8951ba1310c06cfd9f84dc2edf338d0432cc56))
* **server:** keep a connection for changes, bound timed work and finish the capacity run (IOF-408, IOF-409) ([#746](https://github.com/noahdgrant/iof/issues/746)) ([893e2a7](https://github.com/noahdgrant/iof/commit/893e2a78f6e49a9e9201f19cd79cc8a5da5205c3))
* **server:** keep a connection for changes, read sessions beside requests, bound timed work and unlock plugin turns before they go back (IOF-408, IOF-409) ([893e2a7](https://github.com/noahdgrant/iof/commit/893e2a78f6e49a9e9201f19cd79cc8a5da5205c3)), closes [#553](https://github.com/noahdgrant/iof/issues/553)
* **server:** main builds again, and its migrations each have a number of their own ([#733](https://github.com/noahdgrant/iof/issues/733)) ([c5af319](https://github.com/noahdgrant/iof/commit/c5af319b26a9e937ce04f6962ac7f8ab6e5bff3e))
* **server:** renaming a project a plugin is granted needs nothing from the plugin, and loses nothing ([#621](https://github.com/noahdgrant/iof/issues/621)) ([ba49fd3](https://github.com/noahdgrant/iof/commit/ba49fd3edf7c42a588b85a26c80426a4894c5284)), closes [#618](https://github.com/noahdgrant/iof/issues/618)
* **ui:** a flag's limits read as its supported devices, and the rail's foot is one account button (IOF-76, IOF-77, IOF-78) ([#754](https://github.com/noahdgrant/iof/issues/754)) ([0cebfef](https://github.com/noahdgrant/iof/commit/0cebfefb8eda8995c9550fda62abaca5ef807133))
* **ui:** a flag's page offers no plugin action its own controls already do, and the schedule actions say plainly what they do ([#717](https://github.com/noahdgrant/iof/issues/717)) ([baff329](https://github.com/noahdgrant/iof/commit/baff329c497aef14226c733ddaa076cc02cb5266))
* **ui:** History for the change log, and clearer wording on Groups, Standards, templates, flag fields and every limits form (IOF-59, IOF-386, IOF-76, IOF-13) ([#681](https://github.com/noahdgrant/iof/issues/681)) ([cd7ddf5](https://github.com/noahdgrant/iof/commit/cd7ddf594639c897dda5ed59f0af3020930ecd86))
* **ui:** open a template by its name, and show more of a flag's devices ([#603](https://github.com/noahdgrant/iof/issues/603)) ([10d2e15](https://github.com/noahdgrant/iof/commit/10d2e15c140f7d924b8adab54c343c23b66539fc))
* **ui:** the browser tests set hardware revisions as rows ([#659](https://github.com/noahdgrant/iof/issues/659)) ([39fa24a](https://github.com/noahdgrant/iof/commit/39fa24a8d81a9b239b028613f48c4f218206f8f7))
* **ui:** the palette's choice is the first shown until a person moves it ([#752](https://github.com/noahdgrant/iof/issues/752)) ([fa7440f](https://github.com/noahdgrant/iof/commit/fa7440f4570682a27a68fae927f57d4fb7a2b0ce)), closes [#747](https://github.com/noahdgrant/iof/issues/747)
* **ui:** the reach bar tells someone offered no step who takes them, not what to do next ([#674](https://github.com/noahdgrant/iof/issues/674)) ([b15e64b](https://github.com/noahdgrant/iof/commit/b15e64b9c67738a169157d1443ab7d24d50c5865))


### Performance Improvements

* **server:** an unchanged field source answer makes no second commit, and what a plugin call reads waits for no check-in (IOF-339, IOF-341, IOF-342) ([#709](https://github.com/noahdgrant/iof/issues/709)) ([c9b0041](https://github.com/noahdgrant/iof/commit/c9b0041f4c977ddb3da83b23a95acc04c2d6d2cd))


### Code Refactoring

* **access:** call the access levels roles, rename Member to Editor, and give each role a badge ([#727](https://github.com/noahdgrant/iof/issues/727)) ([87ce3df](https://github.com/noahdgrant/iof/commit/87ce3df1183c8e0eb4e4182614d1c1a8c22776a0))
* **plugins:** one crate owns a plugin action's description, used by the server, MCP, iof and plugins (IOF-393, IOF-403) ([#667](https://github.com/noahdgrant/iof/issues/667)) ([01cc32b](https://github.com/noahdgrant/iof/commit/01cc32bde960f651fbff7889d9853c2b90208366))
* **plugins:** rollout schedules say schedule template, create and edit (IOF-387, IOF-388) ([#660](https://github.com/noahdgrant/iof/issues/660)) ([1b0c622](https://github.com/noahdgrant/iof/commit/1b0c622008b9352d50208ba91a22f1a7c48e4fd6))
* **server:** a route takes its transactions from the request, which picks the turn ([#734](https://github.com/noahdgrant/iof/issues/734)) ([c074a15](https://github.com/noahdgrant/iof/commit/c074a15f25c09a92007fde53928446af30e77d5d))
* **server:** four access levels (viewer, member, project admin, system admin) in place of custom roles and limits (IOF-233, IOF-158 to IOF-162, IOF-171 to IOF-175, IOF-239) ([#672](https://github.com/noahdgrant/iof/issues/672)) ([774c159](https://github.com/noahdgrant/iof/commit/774c15996b069dcfbaa3e8c80ec3cbd70cf2b60a))
* **ui:** device fields under Fleet, and flag fields as a Details section (IOF-59, IOF-225, IOF-230) ([#664](https://github.com/noahdgrant/iof/issues/664)) ([57c6023](https://github.com/noahdgrant/iof/commit/57c60230902f0992280ee047642675ef98816464))
* **ui:** hardware revisions as a row each with Add, like firmware versions ([#657](https://github.com/noahdgrant/iof/issues/657)) ([a355a92](https://github.com/noahdgrant/iof/commit/a355a92617cbd3f60eb14bbc72dde6ef7d72acd4))
* **ui:** offer a plugin's project actions where the plugin is, and remove the Plugin actions page (IOF-230, IOF-393) ([#662](https://github.com/noahdgrant/iof/issues/662)) ([99b3e07](https://github.com/noahdgrant/iof/commit/99b3e073488d9fc0de69de78934dc168999d8289))
* **ui:** one set of verbs for every action, held by a check (IOF-406, IOF-43, IOF-44, IOF-59, IOF-227, IOF-230) ([1761304](https://github.com/noahdgrant/iof/commit/17613043ed897cd36b7771ba5648ea33cc90c3c1))
* **ui:** one set of verbs for every action, held by a check (IOF-406) ([#669](https://github.com/noahdgrant/iof/issues/669)) ([1761304](https://github.com/noahdgrant/iof/commit/17613043ed897cd36b7771ba5648ea33cc90c3c1))


### Documentation

* a guide for each task test, in Get started (IOF-59, IOF-230, IOF-396) ([#671](https://github.com/noahdgrant/iof/issues/671)) ([c3331b8](https://github.com/noahdgrant/iof/commit/c3331b846d6dd766edc44b7d7aa928692915c547))
* a shorter README and AGENTS.md, a quickstart recording held to its commands, and checks in place of two rules ([#680](https://github.com/noahdgrant/iof/issues/680)) ([524f45c](https://github.com/noahdgrant/iof/commit/524f45c6d3460e2388ee1f649dcf8899cb48feba))
* **design:** an unchanged answer is written only when an earlier call is out, and a plugin call's reads wait for no check-in (IOF-339, IOF-341, IOF-342) ([#715](https://github.com/noahdgrant/iof/issues/715)) ([33868d1](https://github.com/noahdgrant/iof/commit/33868d1fa49cc062f8c866a54441531f960d38e0))
* **design:** check-ins share their project's turn on PostgreSQL, and overload is refused with 503 (IOF-243, IOF-250, IOF-408, IOF-409) ([#720](https://github.com/noahdgrant/iof/issues/720)) ([eeb21cb](https://github.com/noahdgrant/iof/commit/eeb21cb22b5e42b383edc22da0d88a65b3dd2bb9))
* **design:** the AWS and Azure connector designs hold their own choices, with no ADRs ([#702](https://github.com/noahdgrant/iof/issues/702)) ([812c443](https://github.com/noahdgrant/iof/commit/812c443dfd47caa7f3f31597db5515230d2e6960)), closes [#701](https://github.com/noahdgrant/iof/issues/701)
* **design:** the database budget counts only waits on the database, and a request that committed a step is never refused 503 (IOF-409) ([#739](https://github.com/noahdgrant/iof/issues/739)) ([ec2c549](https://github.com/noahdgrant/iof/commit/ec2c5496255086865b21b3feb5bbca6d6c0f38cb))
* **design:** the lookup plugin's actions, how a mark is kept and what try answers (IOF-340, IOF-345, IOF-346, IOF-347) ([#700](https://github.com/noahdgrant/iof/issues/700)) ([e4f7faf](https://github.com/noahdgrant/iof/commit/e4f7fafdee950f9d5f8f3cf5bd0fa0adb6e13792))
* **design:** the lookup plugin's decisions, what a plugin's call time counts, and the designs say what was built (IOF-339, IOF-341, IOF-342, IOF-344, IOF-352) ([#696](https://github.com/noahdgrant/iof/issues/696)) ([1cded21](https://github.com/noahdgrant/iof/commit/1cded210e2b3e48f47a99c601a947c75447bcb82))
* **design:** the turns-by-project decision says what part 1 built (IOF-243, IOF-408) ([#731](https://github.com/noahdgrant/iof/issues/731)) ([a320c61](https://github.com/noahdgrant/iof/commit/a320c6123939f112b4ab38d21f4e25b058fc957f)), closes [#730](https://github.com/noahdgrant/iof/issues/730)
* **lifecycle:** the GitLab flag sync file changes its earlier note ([#622](https://github.com/noahdgrant/iof/issues/622)) ([dd57a35](https://github.com/noahdgrant/iof/commit/dd57a35b2258a96e84df77e88838cf2df78f985a)), closes [#623](https://github.com/noahdgrant/iof/issues/623)
* **load:** the capacity gate's heading has an anchor the release guide's link finds ([#749](https://github.com/noahdgrant/iof/issues/749)) ([6330708](https://github.com/noahdgrant/iof/commit/63307080fe58e3b2ccac0f2a88a6837cfe4bc20f)), closes [#747](https://github.com/noahdgrant/iof/issues/747)
* prefix conditions, dotted versions, and group percentages that leave a device to its other groups ([#578](https://github.com/noahdgrant/iof/issues/578)) ([71f2704](https://github.com/noahdgrant/iof/commit/71f2704853f9da8cea574223e02e845f5883b201)), closes [#573](https://github.com/noahdgrant/iof/issues/573)
* **quickstart:** go on to a revert, a retry and a rollout schedule ([#661](https://github.com/noahdgrant/iof/issues/661)) ([19e4830](https://github.com/noahdgrant/iof/commit/19e48302025613d742d5480643cf5f001eea9ae2))
* **requirements:** converters from other flag tools, in the iof tool ([#569](https://github.com/noahdgrant/iof/issues/569)) ([e457be8](https://github.com/noahdgrant/iof/commit/e457be8251ff5fd290510403d23f28205b4631e3))

## [0.3.1](https://github.com/noahdgrant/iof/compare/v0.3.0...v0.3.1) (2026-12-16)


### Bug Fixes

* **skills:** keep release tags between the release markers ([#555](https://github.com/noahdgrant/iof/issues/555)) ([30526b3](https://github.com/noahdgrant/iof/commit/30526b39416a7ae20b61b27107c4b41a1476d405)), closes [#554](https://github.com/noahdgrant/iof/issues/554)
* **skills:** pin skill links in reference definitions, and check the release change request ([#551](https://github.com/noahdgrant/iof/issues/551)) ([3140856](https://github.com/noahdgrant/iof/commit/3140856dd38d1c5cf584a831043863c604fd2814))

## [0.3.0](https://github.com/noahdgrant/iof/compare/v0.2.0...v0.3.0) (2026-12-16)


### ⚠ BREAKING CHANGES

* iof_freertos_transport_start is now iof_freertos_task_start. It, iof_freertos_deliver and iof_freertos_report_send are declared in iof/freertos_task.h, not iof/freertos.h, and a FreeRTOS firmware builds freertos_task.c and the serial link from agent/ports/freertos-common, whose include folder it adds. On ESP-IDF, CONFIG_IOF_TRANSPORT_TASK_STACK is now CONFIG_IOF_TASK_STACK and CONFIG_IOF_TRANSPORT_TICK_S is CONFIG_IOF_TICK_S. The chip struct's STM32L476 example is in agent/ports/chip/examples/stm32l476, and iof/nuttx.h in agent/ports/nuttx.
* the states made_default, deprecated and retired are gone. The migration makes the first two active and the last dropped. iof flag mark, retire and remove become iof flag close, reopen and delete, and the stale report takes kept_days and dropped_days.
* the API, iof, webhook events, permission, configuration key and agent names for killing a flag are renamed, and plugins must be built and installed again.

### Features

* a try-it image that runs IoF with its web UI, sample flags and simulated devices ([#520](https://github.com/noahdgrant/iof/issues/520)) ([92d695f](https://github.com/noahdgrant/iof/commit/92d695fa82770c5f7811db8c69c02534f8e8e37d))
* **agent:** confirm a flag on the firmware developer's own condition ([#365](https://github.com/noahdgrant/iof/issues/365)) ([af02151](https://github.com/noahdgrant/iof/commit/af021519ddc08f1c7b1f14db21e815bd223b82ec))
* **baremetal:** a ready-made MQTT transport for bare metal ([#511](https://github.com/noahdgrant/iof/issues/511)) ([f0e5216](https://github.com/noahdgrant/iof/commit/f0e52164c0ad5f80589d0536df88c0382f7b98c9))
* **cli:** iof flag sync, a GitHub Action and a CI guide, to create a firmware's new flags from CI ([#548](https://github.com/noahdgrant/iof/issues/548)) ([0d2ee87](https://github.com/noahdgrant/iof/commit/0d2ee87cdfadaf09c2bd063e6e1e6ee03fe89e9b))
* close a flag as kept or dropped, reopen it, and delete only by mistake ([#470](https://github.com/noahdgrant/iof/issues/470)) ([7030049](https://github.com/noahdgrant/iof/commit/7030049138ce18a97f063ba4996ad2f6ad94f3b7))
* **connector:** a place in each ready-made connector to give a device's fields ([#523](https://github.com/noahdgrant/iof/issues/523)) ([695fd29](https://github.com/noahdgrant/iof/commit/695fd298ba63f1aa2b8331fa3579487284acfcdb))
* **esp-idf:** a ready-made BLE transport for ESP-IDF ([#472](https://github.com/noahdgrant/iof/issues/472)) ([f2aeee1](https://github.com/noahdgrant/iof/commit/f2aeee1a38511881e01f301e5235990daf1a6ac9))
* **esp-idf:** a ready-made MQTT transport for ESP-IDF ([#467](https://github.com/noahdgrant/iof/issues/467)) ([e9fd28c](https://github.com/noahdgrant/iof/commit/e9fd28c695baed814fddc9fb53766315ace2a9d0))
* **freertos:** a ready-made MQTT transport for FreeRTOS ([#480](https://github.com/noahdgrant/iof/issues/480)) ([0e8e1c2](https://github.com/noahdgrant/iof/commit/0e8e1c204ffc6c84e9bdb52b56de6de6a5724bca))
* freeze a flag, so no new device gets it while those that have it keep it ([#479](https://github.com/noahdgrant/iof/issues/479)) ([c51cad7](https://github.com/noahdgrant/iof/commit/c51cad7b592042b5952c73dd360b5af6343cf1f7))
* **posix:** a ready-made serial transport for Linux and NuttX ([#455](https://github.com/noahdgrant/iof/issues/455)) ([bf01670](https://github.com/noahdgrant/iof/commit/bf0167080f5522e96ee58e25eb915c21d2035d37))
* **protocol:** carry flags as a stable hash of their name, and publish a set's size ([#313](https://github.com/noahdgrant/iof/issues/313)) ([8cf3e1d](https://github.com/noahdgrant/iof/commit/8cf3e1d1974d011a1167eaa33a928cd44a26a950))
* **release:** publish the agent's footprint and costs on every platform ([#360](https://github.com/noahdgrant/iof/issues/360)) ([eb0c227](https://github.com/noahdgrant/iof/commit/eb0c22786c28cdcbd84e6f273c0923e7d5110cae))
* **rust:** a ready-made BLE transport for Rust on Embassy ([#514](https://github.com/noahdgrant/iof/issues/514)) ([b6e1878](https://github.com/noahdgrant/iof/commit/b6e187804d127e99be745abd076340a524bfad18))
* **rust:** a ready-made MQTT transport for Rust on Embassy ([#512](https://github.com/noahdgrant/iof/issues/512)) ([64477c5](https://github.com/noahdgrant/iof/commit/64477c5900eb5759000aa3055ebb6d9e9f8f339a))
* **server:** carry templates and the fields that make groups in an export ([#531](https://github.com/noahdgrant/iof/issues/531)) ([ebd4cc4](https://github.com/noahdgrant/iof/commit/ebd4cc4a1ff4c43b7000a23b8cdb3de0398fc792))
* **server:** count the devices an import turns each flag on and off for ([#490](https://github.com/noahdgrant/iof/issues/490)) ([5be6ac5](https://github.com/noahdgrant/iof/commit/5be6ac5fc35a68cb06a06abebf566059612b4d45))
* **server:** fields a device reports, trusted when they come through a connector ([#317](https://github.com/noahdgrant/iof/issues/317)) ([18d1f49](https://github.com/noahdgrant/iof/commit/18d1f496c23d97d5d81931e5318e155e57435839))
* **server:** flag lifecycle: deprecated, made default and retired, with stale-flag reports ([#359](https://github.com/noahdgrant/iof/issues/359)) ([6b8dd1c](https://github.com/noahdgrant/iof/commit/6b8dd1cbd02bde50acf84e7d0fdb41cd43209277))
* **server:** flag templates, and creating a flag from one ([#513](https://github.com/noahdgrant/iof/issues/513)) ([11f746b](https://github.com/noahdgrant/iof/commit/11f746bf3af7d631c8dde785d887ba80e0e53bc5))
* **server:** give a flag its limits when it is created ([#546](https://github.com/noahdgrant/iof/issues/546)) ([b279548](https://github.com/noahdgrant/iof/commit/b27954892418b2bbefce9cebc5aac58a0ff452bd)), closes [#541](https://github.com/noahdgrant/iof/issues/541)
* **server:** import and export a project's state as one file ([#444](https://github.com/noahdgrant/iof/issues/444)) ([5667ae8](https://github.com/noahdgrant/iof/commit/5667ae896dea70046e4e6109bc2a8228380daf2e))
* **server:** install a plugin from a URL, with its checksum and publisher signature checked ([#316](https://github.com/noahdgrant/iof/issues/316)) ([228d5b6](https://github.com/noahdgrant/iof/commit/228d5b626d0b090f26e8b78e33b050827bd859ee))
* **server:** install and update a plugin from a repository's releases ([#318](https://github.com/noahdgrant/iof/issues/318)) ([585a523](https://github.com/noahdgrant/iof/commit/585a5236b74d1057ba5be865f53164a7a84bcbc1))
* **server:** let a project require that every new flag comes from a template, an import included ([#525](https://github.com/noahdgrant/iof/issues/525)) ([387e1c1](https://github.com/noahdgrant/iof/commit/387e1c15fe8707171567c6a1e6406193b2c74c4a))
* **server:** let a signed-in person's browser call the operator API ([#415](https://github.com/noahdgrant/iof/issues/415)) ([338f9b8](https://github.com/noahdgrant/iof/commit/338f9b8b31da13e6d6ff646e1d12320d975f5f14))
* **server:** make and fill groups from the field values a connector gives ([#526](https://github.com/noahdgrant/iof/issues/526)) ([290ded2](https://github.com/noahdgrant/iof/commit/290ded2d93268d2ff1639af6d5c4b20ff107a636))
* **server:** mark a field as one that must be known, and keep a device with no value for it off ([#515](https://github.com/noahdgrant/iof/issues/515)) ([954c1cc](https://github.com/noahdgrant/iof/commit/954c1cca59b541c371f31b6634aaa0d2d7e418ea))
* **server:** match a field with not-equal, not-in-list and any-of, and compare versions ([#315](https://github.com/noahdgrant/iof/issues/315)) ([f52fa42](https://github.com/noahdgrant/iof/commit/f52fa421b57d0e548140c827de23d095e797674b))
* **server:** narrow the limits of many flags at once ([#547](https://github.com/noahdgrant/iof/issues/547)) ([18b802f](https://github.com/noahdgrant/iof/commit/18b802ffbc3fcf4fbffa3ec7910d2963b41d6058)), closes [#543](https://github.com/noahdgrant/iof/issues/543)
* **server:** read one flag and its state across devices ([#421](https://github.com/noahdgrant/iof/issues/421)) ([204f4da](https://github.com/noahdgrant/iof/commit/204f4da1ef6dad384aec9b2212a19f359bff2b32))
* **server:** run several server copies on PostgreSQL, with no single point of failure ([#321](https://github.com/noahdgrant/iof/issues/321)) ([959b6f3](https://github.com/noahdgrant/iof/commit/959b6f345db44447cb025ea15927654fbf18b9e9))
* **server:** say how many devices a flag change reaches, without making it ([#422](https://github.com/noahdgrant/iof/issues/422)) ([c7b6ce1](https://github.com/noahdgrant/iof/commit/c7b6ce119836455b97e20efd11ee3f5a77498a71))
* **server:** search, filter, sort and page every list ([#418](https://github.com/noahdgrant/iof/issues/418)) ([d87a483](https://github.com/noahdgrant/iof/commit/d87a4839de3f1bed00c59307a40b8d643a6e7a65))
* **server:** take a device's field values from a connector's check-in ([#522](https://github.com/noahdgrant/iof/issues/522)) ([f73055d](https://github.com/noahdgrant/iof/commit/f73055d4450e97e8fd542c03dc27456a39cff2b9))
* **server:** write the configuration and signing key for a new install ([#518](https://github.com/noahdgrant/iof/issues/518)) ([f32ff0a](https://github.com/noahdgrant/iof/commit/f32ff0a7280166989f461d9ee9286c2d8643353d))
* show each flag's device counts and last change in the flag list ([#457](https://github.com/noahdgrant/iof/issues/457)) ([ecd5d36](https://github.com/noahdgrant/iof/commit/ecd5d363849675060d3af562fde4a1c8cd3f1e08))
* **threadx:** a ready-made MQTT transport for ThreadX ([#497](https://github.com/noahdgrant/iof/issues/497)) ([d549f05](https://github.com/noahdgrant/iof/commit/d549f0544dab68cc8a83ab86ef292de4c9a16e27))
* **threadx:** a ready-made serial transport for ThreadX ([#486](https://github.com/noahdgrant/iof/issues/486)) ([cd2c335](https://github.com/noahdgrant/iof/commit/cd2c33503bd0f9a6bec413d0402f57192e2c0817))
* **ui:** a flag's reverted devices at any scale, by cause, with the full list on the Devices page ([#504](https://github.com/noahdgrant/iof/issues/504)) ([6faa398](https://github.com/noahdgrant/iof/commit/6faa398ef28b276ffeb143be8e51ec6ef6cb29d2))
* **ui:** a project settings page ([#530](https://github.com/noahdgrant/iof/issues/530)) ([12c91c1](https://github.com/noahdgrant/iof/commit/12c91c17193d6b255a860c6c2128db710667c8b5)), closes [#527](https://github.com/noahdgrant/iof/issues/527)
* **ui:** add access, teams, roles and projects to the web application ([#448](https://github.com/noahdgrant/iof/issues/448)) ([6876241](https://github.com/noahdgrant/iof/commit/6876241c4a97f2b3b7c8cb53f9f89e3dd9635761))
* **ui:** add devices and groups to the web application ([#443](https://github.com/noahdgrant/iof/issues/443)) ([ddac6e3](https://github.com/noahdgrant/iof/commit/ddac6e3154ec4ee9bdb7b8d2add84d023d4f5349))
* **ui:** add plugins, webhooks and decision hooks to the web application ([#449](https://github.com/noahdgrant/iof/issues/449)) ([14bf60c](https://github.com/noahdgrant/iof/commit/14bf60cc77c4d9490706f42f0f8efd307a4a99fc))
* **ui:** add the change log, stale flags, fields and rollout schedules to the web application ([#452](https://github.com/noahdgrant/iof/issues/452)) ([acc5d70](https://github.com/noahdgrant/iof/commit/acc5d7016504c568d4e396fa3f8fc17833e9673f))
* **ui:** add the command palette and keyboard shortcuts ([#458](https://github.com/noahdgrant/iof/issues/458)) ([fe4dfb3](https://github.com/noahdgrant/iof/commit/fe4dfb307625b17239c88078ebf9bf5006cb1bb1))
* **ui:** finish a flag's page and prove each change on it ([#450](https://github.com/noahdgrant/iof/issues/450)) ([7342749](https://github.com/noahdgrant/iof/commit/73427492a6981f1dac4d805fcac394d7e39bd97c))
* **ui:** import and export a project in the web application ([#453](https://github.com/noahdgrant/iof/issues/453)) ([ab788a8](https://github.com/noahdgrant/iof/commit/ab788a83746ca7e984115613ee2dc33ec5d1d73d))
* **ui:** manage flag templates, and pick one when creating a flag ([#524](https://github.com/noahdgrant/iof/issues/524)) ([f8e66bf](https://github.com/noahdgrant/iof/commit/f8e66bfd43ef2d7f6a8c9bc715e222b4cb10fcc6))


### Bug Fixes

* **agent:** build with CMake before 3.24, and sample steps for the rig's Raspberry Pi ([#540](https://github.com/noahdgrant/iof/issues/540)) ([babfb56](https://github.com/noahdgrant/iof/commit/babfb567ae3fe3fa82ec0c7aa45f0a61ab03e78d))
* **checks:** make the docs and sample tests match the living designs and fail-fast selection ([#342](https://github.com/noahdgrant/iof/issues/342)) ([e60e051](https://github.com/noahdgrant/iof/commit/e60e0512ced2fdfb102eccf50e1d392e725b5bfe)), closes [#341](https://github.com/noahdgrant/iof/issues/341)
* **checks:** remove the postgres part's volume along with its container ([#439](https://github.com/noahdgrant/iof/issues/439)) ([c9aac6f](https://github.com/noahdgrant/iof/commit/c9aac6f44dd157c66ec7289fc99876cdea2671bb)), closes [#438](https://github.com/noahdgrant/iof/issues/438)
* **checks:** sort the files --unlisted names, and run docs for the MQTT transport it links ([#335](https://github.com/noahdgrant/iof/issues/335)) ([040023d](https://github.com/noahdgrant/iof/commit/040023dcb492d9f42396d5bd386d72a49917626e))
* **ci:** keep Maven Central's limits and lost caches from failing jobs ([#469](https://github.com/noahdgrant/iof/issues/469)) ([c86c37b](https://github.com/noahdgrant/iof/commit/c86c37bd64c90e8d91b0c93a1a313c0d89390ae9))
* **conformance:** format the suite's tests after the connector rename ([#344](https://github.com/noahdgrant/iof/issues/344)) ([c80e3c7](https://github.com/noahdgrant/iof/commit/c80e3c7a71fa71f414121c4e71d1c2f6745c8483)), closes [#343](https://github.com/noahdgrant/iof/issues/343)
* **release:** check every file that signs and publishes the Leshan connector ([#488](https://github.com/noahdgrant/iof/issues/488)) ([5cbfeaf](https://github.com/noahdgrant/iof/commit/5cbfeaf3893c55d1fa77a55ae7bbb72be7853034))
* **rust:** take nrf-mpsl with the fixed flash lock in the Embassy BLE sample ([#539](https://github.com/noahdgrant/iof/issues/539)) ([cf55542](https://github.com/noahdgrant/iof/commit/cf55542f04c9ae2097ab0359daae75b8727205a5)), closes [#538](https://github.com/noahdgrant/iof/issues/538)
* **server:** count a copy's ownership of the timed work when it says so before it serves ([#351](https://github.com/noahdgrant/iof/issues/351)) ([#354](https://github.com/noahdgrant/iof/issues/354)) ([32e1b6c](https://github.com/noahdgrant/iof/commit/32e1b6c6a14713a3023b87e6244253ff43af6867))
* **server:** ignore late and repeated reports, and prove the protocol on a poor link ([#366](https://github.com/noahdgrant/iof/issues/366)) ([4a681dc](https://github.com/noahdgrant/iof/commit/4a681dceb53f28937589000db272a85ce53128c9))
* **server:** refuse an OIDC endpoint over plain HTTP and redirects in the OIDC client ([#529](https://github.com/noahdgrant/iof/issues/529)) ([f2458fd](https://github.com/noahdgrant/iof/commit/f2458fdbc316b59aa9d5ff4c53e969125388d91a)), closes [#521](https://github.com/noahdgrant/iof/issues/521)
* **tests:** remove the temporary directories the MQTT port test and the phone adapter leave behind ([#326](https://github.com/noahdgrant/iof/issues/326)) ([3c33619](https://github.com/noahdgrant/iof/commit/3c3361905d698e1cf07aea1b78324c9cea27ed4e))
* **ui:** a group's devices in one list, added from a file, and a stale page of stale flags ([#505](https://github.com/noahdgrant/iof/issues/505)) ([91bec38](https://github.com/noahdgrant/iof/commit/91bec3889d3c53c58357e5718751fd275a4a9145))
* **ui:** keep the search when a session ends, and name buttons by the words they show ([#442](https://github.com/noahdgrant/iof/issues/442)) ([b5c74bd](https://github.com/noahdgrant/iof/commit/b5c74bd23ccbb2d7df28c7c2b59c5fece4e87ce1))
* **ui:** make browser test certificates pass strict X.509 checking ([#414](https://github.com/noahdgrant/iof/issues/414)) ([56446bc](https://github.com/noahdgrant/iof/commit/56446bcef3ce2282037a934c336a93952cce0c12))
* **ui:** say what a change does to devices, and pick from lists of IoF's own ([#500](https://github.com/noahdgrant/iof/issues/500)) ([06491e4](https://github.com/noahdgrant/iof/commit/06491e495401d88e6e9a3990fc37b762b77e7034))


### Performance Improvements

* **server:** compare versions quickly on PostgreSQL ([#489](https://github.com/noahdgrant/iof/issues/489)) ([24b5270](https://github.com/noahdgrant/iof/commit/24b527065ff2c15219c4348ac88bfd8b1e7bc129))
* **server:** count a flag's devices without making check-ins wait ([#446](https://github.com/noahdgrant/iof/issues/446)) ([8489f98](https://github.com/noahdgrant/iof/commit/8489f9861e8590961ceda7464f516247248b0021))


### Code Refactoring

* **agent:** fold the serial transport into each port, and its framing into the core ([#346](https://github.com/noahdgrant/iof/issues/346)) ([#353](https://github.com/noahdgrant/iof/issues/353)) ([6b76b69](https://github.com/noahdgrant/iof/commit/6b76b69e17e415abd9fe1b750de8b29222eeed7d))
* **agent:** move agent/zephyr and the serial transport under agent/ports ([#329](https://github.com/noahdgrant/iof/issues/329)) ([4434f95](https://github.com/noahdgrant/iof/commit/4434f955df6309e17e2d5a427b7fcebd0e4f8256))
* **agent:** move the BLE framing and contact rules into the core folder ([#441](https://github.com/noahdgrant/iof/issues/441)) ([0c29710](https://github.com/noahdgrant/iof/commit/0c297109cefcf96948c098d7c029ef60de006092))
* **agent:** share one client-agnostic MQTT transport between ports ([#447](https://github.com/noahdgrant/iof/issues/447)) ([f7812ae](https://github.com/noahdgrant/iof/commit/f7812ae65042d9a3ac8a2a6b784a7764476567c0))
* call turning a flag off everywhere disabling it ([#468](https://github.com/noahdgrant/iof/issues/468)) ([226d293](https://github.com/noahdgrant/iof/commit/226d2931e1e24ba82f9c012693182dcf927b9ffc))
* **connectors:** name each connector protocol-implementation and drop the -example suffix ([#337](https://github.com/noahdgrant/iof/issues/337)) ([1c82514](https://github.com/noahdgrant/iof/commit/1c825149056d5bf6b8ff9e2127743285161b96dd))
* **connectors:** name the BLE gateway an example, put its Zephyr radio beside it, and move the conformance suite to tests/ ([#331](https://github.com/noahdgrant/iof/issues/331)) ([e9ac8f4](https://github.com/noahdgrant/iof/commit/e9ac8f437a10c067549a61603d210f6963593f44))
* **samples:** move the Embassy sample under samples/, and check every platform has one ([#327](https://github.com/noahdgrant/iof/issues/327)) ([dcbd975](https://github.com/noahdgrant/iof/commit/dcbd9756404fba9703487d621e17ce6000228680))
* **tests:** move the agent's fuzz target from agent/fuzz to tests/fuzz ([#345](https://github.com/noahdgrant/iof/issues/345)) ([#349](https://github.com/noahdgrant/iof/issues/349)) ([7bf6964](https://github.com/noahdgrant/iof/commit/7bf6964b47c6e291229f5354ce106cff367fe00e))
* **tests:** share test code through a package of its own, not another package's tests ([#369](https://github.com/noahdgrant/iof/issues/369)) ([f388387](https://github.com/noahdgrant/iof/commit/f3883879a70fa5c1ca896b2b4fb0267630ac0c76))
* **ui:** remove the pages the server rendered ([#456](https://github.com/noahdgrant/iof/issues/456)) ([8e2552e](https://github.com/noahdgrant/iof/commit/8e2552ece4aa1c4be825ff439d7b29b72a4575cd))


### Documentation

* accept the outstanding ADRs ([#532](https://github.com/noahdgrant/iof/issues/532)) ([dbe559c](https://github.com/noahdgrant/iof/commit/dbe559c530f58390cef131fa91972e7fafefc397))
* **agent:** give the chip layer a README, saying it is the layer shared by FreeRTOS, ThreadX and bare metal ([#363](https://github.com/noahdgrant/iof/issues/363)) ([#364](https://github.com/noahdgrant/iof/issues/364)) ([53acc16](https://github.com/noahdgrant/iof/commit/53acc16b3c2b612f9424bb300cff49a8f97a1b8e))
* **agents:** say that a library compiles in no path, since sccache shares library builds across workspaces ([#361](https://github.com/noahdgrant/iof/issues/361)) ([#362](https://github.com/noahdgrant/iof/issues/362)) ([b153051](https://github.com/noahdgrant/iof/commit/b153051016057a58a9dfb5b5450553afa1553507))
* **design:** look up a device's field values from the consumer's service ([#482](https://github.com/noahdgrant/iof/issues/482)) ([5ac5dba](https://github.com/noahdgrant/iof/commit/5ac5dba457756d19b773c76029807fbb80343114))
* **design:** one living design per area, with decisions as dated ADRs ([#332](https://github.com/noahdgrant/iof/issues/332)) ([f6a3e7e](https://github.com/noahdgrant/iof/commit/f6a3e7e575ccdda4329712a4248ef70fcd0f1b92)), closes [#319](https://github.com/noahdgrant/iof/issues/319)
* **esp-idf:** record the MQTT and BLE samples' runs on an ESP32 ([#537](https://github.com/noahdgrant/iof/issues/537)) ([7ce07c0](https://github.com/noahdgrant/iof/commit/7ce07c01fcd6fe556bd8087a933401221a9135df)), closes [#535](https://github.com/noahdgrant/iof/issues/535)
* **lifecycle:** close a flag as kept or dropped, and delete only by mistake ([#429](https://github.com/noahdgrant/iof/issues/429)) ([19645dd](https://github.com/noahdgrant/iof/commit/19645dd2e456505c7add72d5ac147b754300d1e8))
* limits at creation, narrowing many flags, and flags from a firmware's CI ([#545](https://github.com/noahdgrant/iof/issues/545)) ([b4df87f](https://github.com/noahdgrant/iof/commit/b4df87f9b5211597620fe089d599874e549d6d46))
* **readme:** link to design/ instead of listing each design ([#348](https://github.com/noahdgrant/iof/issues/348)) ([#350](https://github.com/noahdgrant/iof/issues/350)) ([f2bab45](https://github.com/noahdgrant/iof/commit/f2bab4543f7b3e6ff17989fb107c1fd63bf6054a))
* **requirements:** fleet scale, what a large fleet needs to run IoF in production ([#302](https://github.com/noahdgrant/iof/issues/302)) ([2f4fc36](https://github.com/noahdgrant/iof/commit/2f4fc3676a3beb1083bde43f5b81f77b5d3dbe11))
* **requirements:** plugin sources, installing signed plugins from a URL, a repository or an index ([#304](https://github.com/noahdgrant/iof/issues/304)) ([ed9e22a](https://github.com/noahdgrant/iof/commit/ed9e22a090e4fb2c971e5b3c9d950d0bf8b9dc54))
* **samples:** give every sample a README, and check that each has one ([#347](https://github.com/noahdgrant/iof/issues/347)) ([#352](https://github.com/noahdgrant/iof/issues/352)) ([972725c](https://github.com/noahdgrant/iof/commit/972725ce31ee82cfbc29d6a7e005819e5f861c04))
* **skills:** make the iof-firmware skill work on every platform ([#413](https://github.com/noahdgrant/iof/issues/413)) ([15c5863](https://github.com/noahdgrant/iof/commit/15c5863aeec216fdfdc182f98fb6374d283ac9e4))
* **skills:** make the operator and integrator skills' links work once copied ([#516](https://github.com/noahdgrant/iof/issues/516)) ([d231d2f](https://github.com/noahdgrant/iof/commit/d231d2fd01df56d3a461840adc4f3ceae2f435f5))
* start a new flag from a template a project's admins set ([#507](https://github.com/noahdgrant/iof/issues/507)) ([cb53c04](https://github.com/noahdgrant/iof/commit/cb53c04aba7ba8a1f4340cf6865d89e808b85934)), closes [#506](https://github.com/noahdgrant/iof/issues/506)
* take field values at a check-in from the connector or a plugin ([#499](https://github.com/noahdgrant/iof/issues/499)) ([11d5a4a](https://github.com/noahdgrant/iof/commit/11d5a4a483856a7ddb7fb7d8b87cc7a3b3cf091c)), closes [#492](https://github.com/noahdgrant/iof/issues/492)
* **transports:** require ready-made transports for the common cases, and design them ([#424](https://github.com/noahdgrant/iof/issues/424)) ([8757eef](https://github.com/noahdgrant/iof/commit/8757eef48e49b5b1d3cd6f206ece5c9e85febd54))
* **ui:** decide on a React web application and design it ([#412](https://github.com/noahdgrant/iof/issues/412)) ([f02b645](https://github.com/noahdgrant/iof/commit/f02b6452d7c23f9a20821d4f2d5906191bfc8fed))


### Continuous Integration

* give each platform its own checks, and what platforms share its own folders ([#491](https://github.com/noahdgrant/iof/issues/491)) ([bed2bcb](https://github.com/noahdgrant/iof/commit/bed2bcbb5c3df0da1c981cbb4db995ef7b1fa153))

## [0.2.0](https://github.com/noahdgrant/iof/compare/v0.1.0...v0.2.0) (2026-12-09)


### Features

* **agent:** add a POSIX platform layer for Linux and NuttX ([#150](https://github.com/noahdgrant/iof/issues/150)) ([7d54a46](https://github.com/noahdgrant/iof/commit/7d54a4657313124599df61d7e443bb33ace294f2))
* **agent:** add an MQTT transport to the Zephyr package ([#170](https://github.com/noahdgrant/iof/issues/170)) ([a3037f0](https://github.com/noahdgrant/iof/commit/a3037f0bd0fa59dace6ddd3f8fb69e1ad300b5b1))
* **agent:** declare each flag in a file of its own, named once, so adding flags never conflicts ([#278](https://github.com/noahdgrant/iof/issues/278)) ([533e304](https://github.com/noahdgrant/iof/commit/533e304125c09269a574a4e3a9b9ce5bd94b599e))
* **agent:** run the agent on FreeRTOS from one struct per chip ([#154](https://github.com/noahdgrant/iof/issues/154)) ([51dc1bc](https://github.com/noahdgrant/iof/commit/51dc1bc8f44c93b83c12991c886d39ba89ce7f82))
* **agent:** run the agent on ThreadX from the same struct per chip ([#156](https://github.com/noahdgrant/iof/issues/156)) ([ed991b7](https://github.com/noahdgrant/iof/commit/ed991b7830e8bb6ee2b6dadc5495194af0f95675))
* **agent:** run the agent under ESP-IDF as a component on NVS and the reset reason ([#160](https://github.com/noahdgrant/iof/issues/160)) ([13a24a2](https://github.com/noahdgrant/iof/commit/13a24a25c64f9e33afcd3a6e59f5aa57771910a0))
* **agent:** run the agent with no operating system from a main loop ([#158](https://github.com/noahdgrant/iof/issues/158)) ([6466d49](https://github.com/noahdgrant/iof/commit/6466d494cf555beb633ca15e579daf424cb9c310))
* **agent:** run the POSIX platform layer on NuttX, with mbedTLS, a boot marker and board tests ([#155](https://github.com/noahdgrant/iof/issues/155)) ([947ee9c](https://github.com/noahdgrant/iof/commit/947ee9cf6c41e0ab3c2394ebd76db959da9a6b49))
* **agent:** Rust bindings to the C agent core, with an Embassy example ([#151](https://github.com/noahdgrant/iof/issues/151)) ([5e8a3bb](https://github.com/noahdgrant/iof/commit/5e8a3bb89014768866fe542d836591fbb4ee0e7e))
* **ble:** add a phone gateway library for Android apps ([#169](https://github.com/noahdgrant/iof/issues/169)) ([b973519](https://github.com/noahdgrant/iof/commit/b973519e998ee04ea68b0b962a7393a2a5f2c2f1))
* **ble:** carry flag sets and reports over BLE through a gateway ([#146](https://github.com/noahdgrant/iof/issues/146)) ([09a3ea9](https://github.com/noahdgrant/iof/commit/09a3ea9a655e957099d3f784d2689a0239e2f234))
* **examples:** add a FreeRTOS sample that lights an LED from an IoF flag ([#179](https://github.com/noahdgrant/iof/issues/179)) ([0062f69](https://github.com/noahdgrant/iof/commit/0062f69f79a3cd6473722d8fad29d4f966067954))
* **examples:** carry IoF over a serial link, with a guide for protocols of your own ([#159](https://github.com/noahdgrant/iof/issues/159)) ([6088ddb](https://github.com/noahdgrant/iof/commit/6088ddbdd624d118337c4c437a44b65240aee592))
* **examples:** run a ThreadX sample that lights an LED from a flag over the serial link ([#178](https://github.com/noahdgrant/iof/issues/178)) ([0f84692](https://github.com/noahdgrant/iof/commit/0f84692ab0ad15dae1c3cfb5df249a2a2e1fb45a))
* **leshan:** publish the connector to Maven Central with each release ([#144](https://github.com/noahdgrant/iof/issues/144)) ([9450331](https://github.com/noahdgrant/iof/commit/9450331cbfa94b0a7999c42b2acefa75c91ddab3))
* **plugins:** a plugin declares its name and the memory and time it needs, so installing one takes neither ([#294](https://github.com/noahdgrant/iof/issues/294)) ([1d0bde3](https://github.com/noahdgrant/iof/commit/1d0bde3ee97514bd5f62dfdd4aa792cc2cd6ce7f))
* **plugins:** rollout schedules, a plugin shipped with the server ([#269](https://github.com/noahdgrant/iof/issues/269)) ([bcdd238](https://github.com/noahdgrant/iof/commit/bcdd23801c9a13b12c01e174a266a12e9a58f940))
* **roles:** make roles sets of permissions, with flag owners and teams ([#181](https://github.com/noahdgrant/iof/issues/181)) ([3d42b4a](https://github.com/noahdgrant/iof/commit/3d42b4ae58297f85455959a17b0ef8af9d0d55f6))
* **rust:** give the Embassy example a serial link to IoF ([#184](https://github.com/noahdgrant/iof/issues/184)) ([8017c1c](https://github.com/noahdgrant/iof/commit/8017c1c13e845123f0750e4c56b37405fe8b5d53))
* **samples:** change a Linux program's greeting from a flag over the serial link ([#183](https://github.com/noahdgrant/iof/issues/183)) ([2059c12](https://github.com/noahdgrant/iof/commit/2059c1277289422d874c6185b7d009b7522d2e0b))
* **samples:** light an LED from an IoF flag on ESP-IDF ([#195](https://github.com/noahdgrant/iof/issues/195)) ([50fe5b8](https://github.com/noahdgrant/iof/commit/50fe5b8b282f4e3e8f79191a515f6ec5debc108d))
* **samples:** turn an LED on from a flag on bare metal over the serial link ([#176](https://github.com/noahdgrant/iof/issues/176)) ([48c2bfd](https://github.com/noahdgrant/iof/commit/48c2bfdd863283319e7378afd6cfbf158680b9e8))
* **samples:** turn an LED on from a flag on NuttX over the serial link ([#193](https://github.com/noahdgrant/iof/issues/193)) ([a4575df](https://github.com/noahdgrant/iof/commit/a4575df4cf34647571fc35be6b75ddf9002f9607))
* **server:** an MCP server so AI agents can read and operate IoF ([#262](https://github.com/noahdgrant/iof/issues/262)) ([c279b47](https://github.com/noahdgrant/iof/commit/c279b475ebe649fd773ecbc80a3c829f532af7eb))
* **server:** custom fields on devices and flags, and targeting by them ([#258](https://github.com/noahdgrant/iof/issues/258)) ([f718ca2](https://github.com/noahdgrant/iof/commit/f718ca256f4fc894aaeee15d7498fa2faf813016))
* **server:** decision hooks that allow or deny a change before it takes effect ([#261](https://github.com/noahdgrant/iof/issues/261)) ([7e8ec57](https://github.com/noahdgrant/iof/commit/7e8ec5799c84955ee0139811807252e8d68d4778))
* **server:** give keys a role and limit them to device groups ([#136](https://github.com/noahdgrant/iof/issues/136)) ([581f70d](https://github.com/noahdgrant/iof/commit/581f70db56dcfe151e98d5b0053b4bd31445c514))
* **server:** projects, so one install serves independent products ([#245](https://github.com/noahdgrant/iof/issues/245)) ([142e145](https://github.com/noahdgrant/iof/commit/142e145f24bb17754427b0f20e2d471d66a0495b))
* **server:** run plugins in a WebAssembly sandbox ([#265](https://github.com/noahdgrant/iof/issues/265)) ([ce2d072](https://github.com/noahdgrant/iof/commit/ce2d0727fd718c0ee15cc94d85e06c7cd965cc10))
* **server:** serve a web UI with OIDC sign-in and confirmed flag changes ([#141](https://github.com/noahdgrant/iof/issues/141)) ([79f1508](https://github.com/noahdgrant/iof/commit/79f15088c5ce96c8d8191c296aa4a2e1e4fb0d88))
* **server:** turn a flag on for a percentage of a target ([#249](https://github.com/noahdgrant/iof/issues/249)) ([49783dc](https://github.com/noahdgrant/iof/commit/49783dc1c0986a043116fc0b0b4e01453f3eebab))
* **server:** webhooks that tell other systems what IoF did ([#252](https://github.com/noahdgrant/iof/issues/252)) ([178a9fa](https://github.com/noahdgrant/iof/commit/178a9fa28d723fcfa1f6a3daa4f58003623eb65d))
* **skills:** add agent skills for operators, firmware developers and integrators ([#142](https://github.com/noahdgrant/iof/issues/142)) ([b73cd1a](https://github.com/noahdgrant/iof/commit/b73cd1a661a183ab4eb9f43b04969363c826742d))
* **ui:** let people do every API action through the web UI ([#234](https://github.com/noahdgrant/iof/issues/234)) ([738c9cb](https://github.com/noahdgrant/iof/commit/738c9cba2b9db511cf029bec794d83eb92728584))
* **ui:** restyle the web UI with a navigation shell, colour tokens, dark mode and status badges ([#292](https://github.com/noahdgrant/iof/issues/292)) ([79304b2](https://github.com/noahdgrant/iof/commit/79304b210c713410e0c21d89501f3832c3d41059))
* **ui:** use the IoF logo and its colours in the web UI ([#295](https://github.com/noahdgrant/iof/issues/295)) ([21312d8](https://github.com/noahdgrant/iof/commit/21312d824e003c3861d3491ca592536e7c2c7be7))


### Bug Fixes

* **connectors:** keep JVM warnings off stdout that carries a protocol ([#207](https://github.com/noahdgrant/iof/issues/207)) ([2999a66](https://github.com/noahdgrant/iof/commit/2999a66545635595d34a8fb14b393e6d327ad8cb))
* **connectors:** stop a serial test's reader before its descriptors are reused ([#214](https://github.com/noahdgrant/iof/issues/214)) ([617f21f](https://github.com/noahdgrant/iof/commit/617f21fe6fc31cf1f122c6ff82aab39038e54d4b))
* **server:** build the publish dry run from current source, not an earlier run's unpacked copy ([#149](https://github.com/noahdgrant/iof/issues/149)) ([1732d0f](https://github.com/noahdgrant/iof/commit/1732d0ff79e72fb83c6cb0a9e95b235893c8a333))
* **zephyr:** tick the agent core so lost contact reverts flags ([#171](https://github.com/noahdgrant/iof/issues/171)) ([aac7c0a](https://github.com/noahdgrant/iof/commit/aac7c0a1d9a8110e100603139a2ce596ce721c31))


### Documentation

* add a project website on GitHub Pages with the guides and a blog ([#213](https://github.com/noahdgrant/iof/issues/213)) ([4705dac](https://github.com/noahdgrant/iof/commit/4705dacb46e2cfd8b2b323457c387dcbf6785354))
* add a quickstart that changes a simulated device with a flag ([#194](https://github.com/noahdgrant/iof/issues/194)) ([0f85023](https://github.com/noahdgrant/iof/commit/0f85023cf75beaf25c856814f9bdfdedaea1a69e))
* add a README table of the protocols a device can use to reach IoF ([#239](https://github.com/noahdgrant/iof/issues/239)) ([fcda96d](https://github.com/noahdgrant/iof/commit/fcda96db6be30b53aacf589c1c23c97532dba62c))
* add SECURITY.md, CONTRIBUTING.md and issue forms ([#196](https://github.com/noahdgrant/iof/issues/196)) ([5cc8385](https://github.com/noahdgrant/iof/commit/5cc8385dd5774f46cc230e0d64652fbd5c1b5b91))
* **blog:** add a draft post on feature flags in an ESP-IDF application ([#217](https://github.com/noahdgrant/iof/issues/217)) ([a8ed77c](https://github.com/noahdgrant/iof/commit/a8ed77cf765194eab5f6f50e42840bf7779a60ae))
* **blog:** draft a post on carrying IoF over your own device server ([#218](https://github.com/noahdgrant/iof/issues/218)) ([594585a](https://github.com/noahdgrant/iof/commit/594585a8a68871539f865ecc80bf8178370a39d8))
* **blog:** draft a post on feature flags in a Zephyr application ([#228](https://github.com/noahdgrant/iof/issues/228)) ([41cad04](https://github.com/noahdgrant/iof/commit/41cad0415d4a8194268f01a660843491e8df4de5))
* **blog:** draft a post on feature flags in Rust firmware on Embassy ([#240](https://github.com/noahdgrant/iof/issues/240)) ([91f0c72](https://github.com/noahdgrant/iof/commit/91f0c72a82609007e4e8abc02ec7a435144ebb99))
* **blog:** draft a post on how a device turns a bad flag off ([#215](https://github.com/noahdgrant/iof/issues/215)) ([c94c60d](https://github.com/noahdgrant/iof/commit/c94c60d99292eb13d82df2b573486d42980b2c2e))
* **blog:** draft a post on signed flag sets and who holds the key ([#216](https://github.com/noahdgrant/iof/issues/216)) ([09773a2](https://github.com/noahdgrant/iof/commit/09773a2384580749e12847b7bce7e94feddedc57))
* **blog:** draft a post on what reading a flag costs in a hot path ([#232](https://github.com/noahdgrant/iof/issues/232)) ([bcfd5da](https://github.com/noahdgrant/iof/commit/bcfd5dae76199d594524b64dfcbf037d93d03f36))
* **checks:** say how to run every part, and fail a part that has no instructions ([#263](https://github.com/noahdgrant/iof/issues/263)) ([d40291b](https://github.com/noahdgrant/iof/commit/d40291b452de08ece32597d53f0aea93e40ca7c5))
* **requirements:** approve v2.2, percentage rollout, projects and extension points ([#235](https://github.com/noahdgrant/iof/issues/235)) ([7d4398e](https://github.com/noahdgrant/iof/commit/7d4398ee19ebf986a4fa341df40b76cbf9358fa9))
* rewrite the README for people who have never heard of IoF ([#197](https://github.com/noahdgrant/iof/issues/197)) ([31cd58f](https://github.com/noahdgrant/iof/commit/31cd58f56e14a79deb9900ae9400696e8f04e728))
* show a recording of the quickstart in the README ([#198](https://github.com/noahdgrant/iof/issues/198)) ([3abbcef](https://github.com/noahdgrant/iof/commit/3abbcef9a6bb419b044abdfbfdfcc6a4c33e5bdb))
* tidy the README, mark the research historical, and approve the designs awaiting approval ([#297](https://github.com/noahdgrant/iof/issues/297)) ([d21ce90](https://github.com/noahdgrant/iof/commit/d21ce904bfd79f41b8928fe0f15f27d5ba789839))

## [0.1.0](https://github.com/noahdgrant/iof/compare/v0.1.0...v0.1.0) (2026-12-06)


### Features

* **agent:** add the core skeleton, Linux port and a no-Zephyr check ([#43](https://github.com/noahdgrant/iof/issues/43)) ([c497dcc](https://github.com/noahdgrant/iof/commit/c497dccf52b58aceeb09f5e9448ff16c8d694e63))
* **agent:** add the flag list, iof_init, read, confirm and fail ([#54](https://github.com/noahdgrant/iof/issues/54)) ([01a2c27](https://github.com/noahdgrant/iof/commit/01a2c27317c9fc9a8824c428102931a776a3320c))
* **agent:** build reports, keep changes pending until delivery and signal when one is ready ([#76](https://github.com/noahdgrant/iof/issues/76)) ([08ea467](https://github.com/noahdgrant/iof/commit/08ea467dea30fd73aa2ba3fb8c2205daa69af532))
* **agent:** decode and verify a signed flag set ([#61](https://github.com/noahdgrant/iof/issues/61)) ([b4367de](https://github.com/noahdgrant/iof/commit/b4367de42d39c4daaf191f7e252057837f17085f))
* **agent:** keep read marks in flash for chips that clear memory on a watchdog reset ([#88](https://github.com/noahdgrant/iof/issues/88)) ([292ff32](https://github.com/noahdgrant/iof/commit/292ff32c5a9d5368264240dd338453610ab3258f))
* **agent:** measure the agent's flash and RAM and publish them with each release ([#83](https://github.com/noahdgrant/iof/issues/83)) ([6bee9a6](https://github.com/noahdgrant/iof/commit/6bee9a68b590556dc98330bceff8a7ba07081961))
* **agent:** revert read trial flags after lost contact, counting powered-on time ([#73](https://github.com/noahdgrant/iof/issues/73)) ([5c8cd9a](https://github.com/noahdgrant/iof/commit/5c8cd9a63b96a283febf13b7238e61a431478333))
* **agent:** revert trial flags after a crash, with read marks and the startup sequence ([#74](https://github.com/noahdgrant/iof/issues/74)) ([8ddb351](https://github.com/noahdgrant/iof/commit/8ddb3512070f7e8373ffd77f96f2e7759b228914))
* **agent:** run the end-to-end device on the STM32L476 Discovery kit ([#125](https://github.com/noahdgrant/iof/issues/125)) ([b991004](https://github.com/noahdgrant/iof/commit/b991004479796fb7852d69e7b8cfa4fccfccc019))
* **agent:** run the flag state machine with confirm, revert, retry, limits and restart flags ([#71](https://github.com/noahdgrant/iof/issues/71)) ([ce902cc](https://github.com/noahdgrant/iof/commit/ce902cc78ead665a4cf1bc190c9a136498dd3040))
* **agent:** store the held set in two slots and reconcile flag records ([#69](https://github.com/noahdgrant/iof/issues/69)) ([affb3a0](https://github.com/noahdgrant/iof/commit/affb3a00fc553d01cb6e5e400957b18399a6d2ae))
* **client:** add iof-client, a Rust client crate for the operator API ([#126](https://github.com/noahdgrant/iof/issues/126)) ([e3f401a](https://github.com/noahdgrant/iof/commit/e3f401a3752a77e42885dae2657e984173667c53))
* **connector:** add a Python example connector over a TCP line protocol ([#80](https://github.com/noahdgrant/iof/issues/80)) ([9e587c1](https://github.com/noahdgrant/iof/commit/9e587c1a2807ecfd5621d3f9819f47c6c65ac6e9))
* **connector:** add an MQTT example connector in Rust that passes the conformance suite ([#82](https://github.com/noahdgrant/iof/issues/82)) ([200468d](https://github.com/noahdgrant/iof/commit/200468d25fd508d85f208c9660649305c31d17e2))
* **connector:** add the reference connector for Eclipse Leshan ([#70](https://github.com/noahdgrant/iof/issues/70)) ([f14786c](https://github.com/noahdgrant/iof/commit/f14786c0f9eddd169335d8f78f83ee75a8f787ea))
* **iof:** add one command for each operator API route ([#65](https://github.com/noahdgrant/iof/issues/65)) ([aa70e55](https://github.com/noahdgrant/iof/commit/aa70e556bf1755839c76855a8415626aaeb819a5))
* **protocol:** define the flag set and report in CDDL ([#42](https://github.com/noahdgrant/iof/issues/42)) ([9a821e7](https://github.com/noahdgrant/iof/commit/9a821e74818f73af85167ae524f34891fb7284cf))
* **server:** add operator and connector keys and `iof-server init` ([#50](https://github.com/noahdgrant/iof/issues/50)) ([62c1654](https://github.com/noahdgrant/iof/commit/62c1654139bc6043f4dee4a4a00a36501257b797))
* **server:** add the file and service signers and the key choice ([f6a3bd8](https://github.com/noahdgrant/iof/commit/f6a3bd888cc49738f3420a2a4409c8797f18e39b))
* **server:** add the Rust workspace, configuration and SQLite schema ([#44](https://github.com/noahdgrant/iof/issues/44)) ([5990cc8](https://github.com/noahdgrant/iof/commit/5990cc829f4dd93fe74a34c134305901be7d99b7))
* **server:** add the signer interface with a key file and a signing service ([#52](https://github.com/noahdgrant/iof/issues/52)) ([f6a3bd8](https://github.com/noahdgrant/iof/commit/f6a3bd888cc49738f3420a2a4409c8797f18e39b))
* **server:** apply reports: sequence rules, full reports, refusals, reverts and retries ([#62](https://github.com/noahdgrant/iof/issues/62)) ([5b4e1c6](https://github.com/noahdgrant/iof/commit/5b4e1c6c78e448bc8774a2bccd3d2804419cbac5))
* **server:** operator API, OpenAPI document and change log ([#64](https://github.com/noahdgrant/iof/issues/64)) ([b91432a](https://github.com/noahdgrant/iof/commit/b91432a6175320d360bf7edc8013bb2094223779))
* **server:** package iof-server and iof as static binaries and a container image ([#68](https://github.com/noahdgrant/iof/issues/68)) ([d23f59d](https://github.com/noahdgrant/iof/commit/d23f59d540e595c5011afc7a14ccb1d747b3dd4d))
* **server:** resolve one flag on one device ([#55](https://github.com/noahdgrant/iof/issues/55)) ([da5e4e1](https://github.com/noahdgrant/iof/commit/da5e4e1aeb7d93f26bc9ba96b95a331d9a0b5e01))
* **server:** serve over HTTPS or explicit plain HTTP, lock the data, add backup and restore ([#59](https://github.com/noahdgrant/iof/issues/59)) ([8174b3b](https://github.com/noahdgrant/iof/commit/8174b3bd8ff0c0c485e819a7ca82949b0a280c2a))
* **server:** serve the connector check-in call and build signed flag sets ([#63](https://github.com/noahdgrant/iof/issues/63)) ([0aabf4f](https://github.com/noahdgrant/iof/commit/0aabf4f1b49c1e9236275feaef5a775c145230e1))
* **zephyr:** add IoF to a Zephyr application from its west manifest ([#134](https://github.com/noahdgrant/iof/issues/134)) ([12907d7](https://github.com/noahdgrant/iof/commit/12907d75ee7e22f8003583411ed36b54cd92fc7b))
* **zephyr:** add the LwM2M transport for LwM2M 1.0 and 1.1 ([#78](https://github.com/noahdgrant/iof/issues/78)) ([f77b24f](https://github.com/noahdgrant/iof/commit/f77b24f9682242824b89b323c7b79e66ed750c74))
* **zephyr:** add the Zephyr module and platform layer ([#56](https://github.com/noahdgrant/iof/issues/56)) ([7962cc3](https://github.com/noahdgrant/iof/commit/7962cc39e6859772a85ca70b19b13d630a555594))


### Documentation

* add the install guide and the connector guide ([#77](https://github.com/noahdgrant/iof/issues/77)) ([31e0baf](https://github.com/noahdgrant/iof/commit/31e0bafabe3d21cfa28affe6667294ea1b83b0b7))
* **agents:** say how to set up the Zephyr workspace ([66c4850](https://github.com/noahdgrant/iof/commit/66c4850f80c26875fd1325b9822cb7eeafb2671c))
* describe the stack, labels and review for ns ([884c598](https://github.com/noahdgrant/iof/commit/884c5983671a761129e6d07367a429a1b33a4036))
* **design:** approve agent 1.3, protocol 1.2 and server 1.1 ([#87](https://github.com/noahdgrant/iof/issues/87)) ([c980065](https://github.com/noahdgrant/iof/commit/c980065e7f24a684aa92a0c3eddc296111ef7611))
* **logo:** add the IoF logo, banner and social preview ([#49](https://github.com/noahdgrant/iof/issues/49)) ([ec9fc0f](https://github.com/noahdgrant/iof/commit/ec9fc0fbf2dbabccae6b41363f40566c16ea704e))
* **requirements:** approve requirements v2, what IoF does after the MVP ([#122](https://github.com/noahdgrant/iof/issues/122)) ([42b77ab](https://github.com/noahdgrant/iof/commit/42b77abb28c9b7efeade1e0862f9ab5b3a57eaba))
* **research:** measure signing cost and set size on the STM32L476 board ([#128](https://github.com/noahdgrant/iof/issues/128)) ([97a0813](https://github.com/noahdgrant/iof/commit/97a081352ef975ec692fe00968968505bcce1615))
* **research:** spike a private LwM2M object through Leshan in Queue Mode ([#60](https://github.com/noahdgrant/iof/issues/60)) ([02e376f](https://github.com/noahdgrant/iof/commit/02e376fec95603a037667c28e49f1df826bed664))
* say that epics carry status:waiting-for-human ([8110702](https://github.com/noahdgrant/iof/commit/81107025744065e116301fe1e6a67d66f5cce8c0))
* take the build status out of the README ([#48](https://github.com/noahdgrant/iof/issues/48)) ([1519135](https://github.com/noahdgrant/iof/commit/1519135a7758f10d7584c614bd96d9adbabd3ffc))


### Continuous Integration

* **check:** run only the checks a change request's files can affect ([#97](https://github.com/noahdgrant/iof/issues/97)) ([92d71a0](https://github.com/noahdgrant/iof/commit/92d71a046f18fa748906bd7e5c4fc2d638f71c47))
