# Connect your devices

<!-- group: Connect devices -->

Choose how IoF reaches your devices: where a connector sits between your device server and IoF, and which ready-made one fits.

## Where a connector sits

Your devices already talk to a device server, such as a gateway, an MQTT broker or an LwM2M server. IoF does not replace it. A connector joins that device server to IoF:

```
device  <-- your device protocol -->  device server + connector  <-- HTTPS -->  IoF
```

At each check-in, when a device makes contact with its device server, the connector makes one call to IoF for that device. It carries up the report the device sent, if it sent one, and carries down the flag set IoF answers with. Both are opaque bytes to the connector: the device's agent checks each flag set's signature, and IoF checks each report. So a connector holds no key but its connector key, and changes nothing in either message. "How it works" in [Write a connector](connector.md#how-it-works) says more.

On the device, the IoF agent's transport carries the same two messages over your device protocol. Your platform's guide, from [What every firmware does](firmware.md), says which transports it has.

## The ready-made connectors

| Connector | What it connects | When to use it |
|---|---|---|
| [MQTT](../connectors/mqtt/README.md) | An MQTT broker. Devices publish their check-ins to it, and the connector, in Rust, takes them and publishes IoF's answer back | Your devices speak MQTT. It is an example: it reaches the broker with no TLS or password, and leaves device authentication to the broker |
| [AWS IoT Device Shadow](../connectors/aws-shadow/README.md) | AWS IoT, through each thing's device shadow. The connector, in Rust, takes each report from the shadow and writes IoF's answer into its desired state | Your devices keep a shadow on AWS IoT. It connects with mutual TLS, and AWS IoT's policies decide who may write each shadow |
| [Azure IoT Hub device twins](../connectors/azure-twin/README.md) | Azure IoT Hub, through each device's twin. The connector, in Rust, takes each report from the hub's twin change events and writes IoF's answer into the twin's desired properties | Your devices connect to IoT Hub. It signs with a shared access policy of the hub, and IoT Hub lets each device write only its own twin |
| [LwM2M (Leshan)](../connectors/lwm2m-leshan/README.md) | An Eclipse Leshan server, as a Java library you attach to it. It carries the flag set and the report through an LwM2M object the firmware developer chooses | Your devices speak LwM2M to a Leshan server. Each release publishes it to Maven Central |
| [TCP](../connectors/tcp/README.md) | A device server for a plain TCP line protocol, with the connector in it, in Python with only the standard library | You want a small device protocol to start from or copy. It is an example, with no device authentication and no encryption |
| [Serial](../connectors/serial/README.md) | Devices on serial ports, in Python with only the standard library. It reads framed messages from each port | Your devices are on a serial link to a computer. It is the worked example of [Carry IoF over a protocol of your own](custom-protocol.md), with no device authentication or encryption |
| [BLE gateway](../connectors/ble-gateway/README.md) | Devices over Bluetooth Low Energy, through this computer's adapter or a Zephyr board as the radio. The gateway, in Rust, is the device server and the connector in one | Your devices have no IP and a computer stays in range of them |
| [BLE Android](../connectors/ble-android/README.md) | Devices over Bluetooth Low Energy, through an Android app built with this Java library. The app is the connector | A phone goes to the devices, often where it has no network. It holds reports and flag sets until it can deliver them, across restarts of the app |

Each README says how to run the connector, every option it needs, and where you add the device fields your device server knows and the device does not.

## Give it a connector key

Each connector calls IoF with a connector key of its own, which works only for the check-in call. An operator creates one in step 8 of [Install IoF](install.md#8-create-a-connector-key). The command-line connectors read it from the `IOF_CONNECTOR_KEY` environment variable, so it is not in the process list; the Leshan and Android libraries take it as a setting. Keep it where your device server keeps its secrets.

## When none fits

- Your device server is not one of these: [write a connector](connector.md) for it. It makes one HTTPS call, needs no change to IoF, and the conformance suite proves it.
- Your devices speak a protocol of your own, which IoF has no transport for: [carry IoF over a protocol of your own](custom-protocol.md), with a transport on the device and a connector at the device server.
