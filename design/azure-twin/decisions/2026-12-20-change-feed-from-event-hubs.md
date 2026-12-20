# Azure IoT Hub device twins: the change feed is the hub's twin change events, read from Event Hubs

| | |
|---|---|
| Status | Proposed |
| Date | 2026-12-20 |
| Author | Noah Grant |
| Design | [Azure IoT Hub device twin design](../../azure-twin.md#the-connector) |
| Requirements | IOF-140, IOF-141 |

## Decision

The connector learns of reports from IoT Hub's twin change events. The operator adds a route with the data source *Device Twin Change Events* to the built-in endpoint or an Event Hubs of their own. The connector reads every partition with `azure_messaging_eventhubs`, in a consumer group the operator names, and records the last event handled in each partition in a checkpoint file the operator names, written after each event is handed to the connector. Without a checkpoint it starts at the newest event. The feed is the `ChangeFeed` trait; tests use the stand-in's, and only `connectors/azure-twin/scripts/try-against-azure.sh`, run by a person, uses the real client.

## Context

A service can read twins only through REST and the hub's events. The events arrive at once and cost one route; a checkpoint keeps a restart from reading the whole retention again, and a consumer group of its own keeps the connector from competing with the fleet's other readers.

## Alternatives

- **Polling every twin by query.** It costs the query quota and delays each report by the interval.
- **Event Hubs' blob checkpoint store.** It needs a storage account; a file needs nothing, and one connector reads the feed.
- **Starting at the oldest event without a checkpoint.** A first start would replay the endpoint's whole retention as check-ins.
