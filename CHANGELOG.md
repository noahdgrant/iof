# Changelog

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
