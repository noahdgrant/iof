# IoF connector for Eclipse Leshan

The reference connector: it carries flag sets from IoF to devices on an [Eclipse Leshan](https://github.com/eclipse-leshan/leshan) 2.0.0-M18 server, and their reports back to IoF. The [protocol design](../../design/protocol/v1.1.md) defines what it does, in "Connector interface" and "LwM2M transport and reference connector".

## Use it

Add the IoF object's model to your server's model provider, then attach the connector:

```java
List<ObjectModel> models = new ArrayList<>(ObjectLoader.loadDefault());
models.add(IofConnector.objectModel(objectId));
LeshanServer server = new LeshanServerBuilder()
        .setObjectModelProvider(new VersionedModelProvider(models))
        // ... your endpoints and security
        .build();

IofClient iof = new IofClient(URI.create("https://iof.example"), connectorKey, timeout, attempts, firstWait);
IofConnector connector = IofConnector.attach(server, objectId, iof, Executors.newCachedThreadPool());
server.start();
```

You choose every value:

- `objectId` is the LwM2M object ID the firmware developer chose for IoF.
- `connectorKey` is a connector key IoF issued.
- `timeout` is how long one call to IoF may take, and `attempts` and `firstWait` set how often a call that can pass (no answer, 429, 5xx) is tried again before the report waits for the device's next check-in.
- The executor runs the calls to IoF. Each can block for the timeout and its retries, so give it its own threads.

The device ID sent to IoF is the device's LwM2M endpoint name, so the firmware must give the agent its endpoint name as its device ID. When the two differ, every report names another device: IoF answers 400 and the connector drops the report, so nothing reaches IoF. A device whose endpoint name is empty, `.` or `..` is not served, because a proxy or router would read that path as another route.

The connector logs through SLF4J. When IoF refuses the connector key, it logs an error, stops calling IoF and keeps the reports it holds. Call `resume` on the connector `attach` returned, with a client that holds a key IoF accepts, to send them and carry on:

```java
connector.resume(new IofClient(URI.create("https://iof.example"), newKey, timeout, attempts, firstWait));
```

## Build and test

```sh
./mvnw verify
```

It needs the JDK release `.java-version` names, from any vendor; `scripts/check.sh` refuses another. The tests run a Leshan server between Leshan clients on LwM2M 1.0 and 1.1 and a fake IoF over HTTP.
