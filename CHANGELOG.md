# Changelog

## [0.3.0](https://github.com/noahdgrant/iof/compare/v0.2.0...v0.3.0) (2026-12-12)


### Features

* **agent:** confirm a flag on the firmware developer's own condition ([#365](https://github.com/noahdgrant/iof/issues/365)) ([af02151](https://github.com/noahdgrant/iof/commit/af021519ddc08f1c7b1f14db21e815bd223b82ec))
* **protocol:** carry flags as a stable hash of their name, and publish a set's size ([#313](https://github.com/noahdgrant/iof/issues/313)) ([8cf3e1d](https://github.com/noahdgrant/iof/commit/8cf3e1d1974d011a1167eaa33a928cd44a26a950))
* **release:** publish the agent's footprint and costs on every platform ([#360](https://github.com/noahdgrant/iof/issues/360)) ([eb0c227](https://github.com/noahdgrant/iof/commit/eb0c22786c28cdcbd84e6f273c0923e7d5110cae))
* **server:** fields a device reports, trusted when they come through a connector ([#317](https://github.com/noahdgrant/iof/issues/317)) ([18d1f49](https://github.com/noahdgrant/iof/commit/18d1f496c23d97d5d81931e5318e155e57435839))
* **server:** flag lifecycle: deprecated, made default and retired, with stale-flag reports ([#359](https://github.com/noahdgrant/iof/issues/359)) ([6b8dd1c](https://github.com/noahdgrant/iof/commit/6b8dd1cbd02bde50acf84e7d0fdb41cd43209277))
* **server:** install a plugin from a URL, with its checksum and publisher signature checked ([#316](https://github.com/noahdgrant/iof/issues/316)) ([228d5b6](https://github.com/noahdgrant/iof/commit/228d5b626d0b090f26e8b78e33b050827bd859ee))
* **server:** install and update a plugin from a repository's releases ([#318](https://github.com/noahdgrant/iof/issues/318)) ([585a523](https://github.com/noahdgrant/iof/commit/585a5236b74d1057ba5be865f53164a7a84bcbc1))
* **server:** match a field with not-equal, not-in-list and any-of, and compare versions ([#315](https://github.com/noahdgrant/iof/issues/315)) ([f52fa42](https://github.com/noahdgrant/iof/commit/f52fa421b57d0e548140c827de23d095e797674b))
* **server:** run several server copies on PostgreSQL, with no single point of failure ([#321](https://github.com/noahdgrant/iof/issues/321)) ([959b6f3](https://github.com/noahdgrant/iof/commit/959b6f345db44447cb025ea15927654fbf18b9e9))


### Bug Fixes

* **checks:** make the docs and sample tests match the living designs and fail-fast selection ([#342](https://github.com/noahdgrant/iof/issues/342)) ([e60e051](https://github.com/noahdgrant/iof/commit/e60e0512ced2fdfb102eccf50e1d392e725b5bfe)), closes [#341](https://github.com/noahdgrant/iof/issues/341)
* **checks:** sort the files --unlisted names, and run docs for the MQTT transport it links ([#335](https://github.com/noahdgrant/iof/issues/335)) ([040023d](https://github.com/noahdgrant/iof/commit/040023dcb492d9f42396d5bd386d72a49917626e))
* **conformance:** format the suite's tests after the connector rename ([#344](https://github.com/noahdgrant/iof/issues/344)) ([c80e3c7](https://github.com/noahdgrant/iof/commit/c80e3c7a71fa71f414121c4e71d1c2f6745c8483)), closes [#343](https://github.com/noahdgrant/iof/issues/343)
* **server:** count a copy's ownership of the timed work when it says so before it serves ([#351](https://github.com/noahdgrant/iof/issues/351)) ([#354](https://github.com/noahdgrant/iof/issues/354)) ([32e1b6c](https://github.com/noahdgrant/iof/commit/32e1b6c6a14713a3023b87e6244253ff43af6867))
* **server:** ignore late and repeated reports, and prove the protocol on a poor link ([#366](https://github.com/noahdgrant/iof/issues/366)) ([4a681dc](https://github.com/noahdgrant/iof/commit/4a681dceb53f28937589000db272a85ce53128c9))
* **tests:** remove the temporary directories the MQTT port test and the phone adapter leave behind ([#326](https://github.com/noahdgrant/iof/issues/326)) ([3c33619](https://github.com/noahdgrant/iof/commit/3c3361905d698e1cf07aea1b78324c9cea27ed4e))
* **ui:** make browser test certificates pass strict X.509 checking ([#414](https://github.com/noahdgrant/iof/issues/414)) ([56446bc](https://github.com/noahdgrant/iof/commit/56446bcef3ce2282037a934c336a93952cce0c12))


### Code Refactoring

* **agent:** fold the serial transport into each port, and its framing into the core ([#346](https://github.com/noahdgrant/iof/issues/346)) ([#353](https://github.com/noahdgrant/iof/issues/353)) ([6b76b69](https://github.com/noahdgrant/iof/commit/6b76b69e17e415abd9fe1b750de8b29222eeed7d))
* **agent:** move agent/zephyr and the serial transport under agent/ports ([#329](https://github.com/noahdgrant/iof/issues/329)) ([4434f95](https://github.com/noahdgrant/iof/commit/4434f955df6309e17e2d5a427b7fcebd0e4f8256))
* **connectors:** name each connector protocol-implementation and drop the -example suffix ([#337](https://github.com/noahdgrant/iof/issues/337)) ([1c82514](https://github.com/noahdgrant/iof/commit/1c825149056d5bf6b8ff9e2127743285161b96dd))
* **connectors:** name the BLE gateway an example, put its Zephyr radio beside it, and move the conformance suite to tests/ ([#331](https://github.com/noahdgrant/iof/issues/331)) ([e9ac8f4](https://github.com/noahdgrant/iof/commit/e9ac8f437a10c067549a61603d210f6963593f44))
* **samples:** move the Embassy sample under samples/, and check every platform has one ([#327](https://github.com/noahdgrant/iof/issues/327)) ([dcbd975](https://github.com/noahdgrant/iof/commit/dcbd9756404fba9703487d621e17ce6000228680))
* **tests:** move the agent's fuzz target from agent/fuzz to tests/fuzz ([#345](https://github.com/noahdgrant/iof/issues/345)) ([#349](https://github.com/noahdgrant/iof/issues/349)) ([7bf6964](https://github.com/noahdgrant/iof/commit/7bf6964b47c6e291229f5354ce106cff367fe00e))
* **tests:** share test code through a package of its own, not another package's tests ([#369](https://github.com/noahdgrant/iof/issues/369)) ([f388387](https://github.com/noahdgrant/iof/commit/f3883879a70fa5c1ca896b2b4fb0267630ac0c76))


### Documentation

* **agent:** give the chip layer a README, saying it is the layer shared by FreeRTOS, ThreadX and bare metal ([#363](https://github.com/noahdgrant/iof/issues/363)) ([#364](https://github.com/noahdgrant/iof/issues/364)) ([53acc16](https://github.com/noahdgrant/iof/commit/53acc16b3c2b612f9424bb300cff49a8f97a1b8e))
* **agents:** say that a library compiles in no path, since sccache shares library builds across workspaces ([#361](https://github.com/noahdgrant/iof/issues/361)) ([#362](https://github.com/noahdgrant/iof/issues/362)) ([b153051](https://github.com/noahdgrant/iof/commit/b153051016057a58a9dfb5b5450553afa1553507))
* **design:** one living design per area, with decisions as dated ADRs ([#332](https://github.com/noahdgrant/iof/issues/332)) ([f6a3e7e](https://github.com/noahdgrant/iof/commit/f6a3e7e575ccdda4329712a4248ef70fcd0f1b92)), closes [#319](https://github.com/noahdgrant/iof/issues/319)
* **readme:** link to design/ instead of listing each design ([#348](https://github.com/noahdgrant/iof/issues/348)) ([#350](https://github.com/noahdgrant/iof/issues/350)) ([f2bab45](https://github.com/noahdgrant/iof/commit/f2bab4543f7b3e6ff17989fb107c1fd63bf6054a))
* **requirements:** fleet scale, what a large fleet needs to run IoF in production ([#302](https://github.com/noahdgrant/iof/issues/302)) ([2f4fc36](https://github.com/noahdgrant/iof/commit/2f4fc3676a3beb1083bde43f5b81f77b5d3dbe11))
* **requirements:** plugin sources, installing signed plugins from a URL, a repository or an index ([#304](https://github.com/noahdgrant/iof/issues/304)) ([ed9e22a](https://github.com/noahdgrant/iof/commit/ed9e22a090e4fb2c971e5b3c9d950d0bf8b9dc54))
* **samples:** give every sample a README, and check that each has one ([#347](https://github.com/noahdgrant/iof/issues/347)) ([#352](https://github.com/noahdgrant/iof/issues/352)) ([972725c](https://github.com/noahdgrant/iof/commit/972725ce31ee82cfbc29d6a7e005819e5f861c04))
* **skills:** make the iof-firmware skill work on every platform ([#413](https://github.com/noahdgrant/iof/issues/413)) ([15c5863](https://github.com/noahdgrant/iof/commit/15c5863aeec216fdfdc182f98fb6374d283ac9e4))
* **ui:** decide on a React web application and design it ([#412](https://github.com/noahdgrant/iof/issues/412)) ([f02b645](https://github.com/noahdgrant/iof/commit/f02b6452d7c23f9a20821d4f2d5906191bfc8fed))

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
