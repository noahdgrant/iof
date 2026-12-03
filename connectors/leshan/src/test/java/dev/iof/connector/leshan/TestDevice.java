package dev.iof.connector.leshan;

import java.security.cert.Certificate;
import java.time.Instant;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.concurrent.BlockingQueue;
import java.util.concurrent.LinkedBlockingQueue;
import java.util.concurrent.ScheduledExecutorService;
import java.util.concurrent.TimeUnit;
import org.eclipse.leshan.client.LeshanClient;
import org.eclipse.leshan.client.LeshanClientBuilder;
import org.eclipse.leshan.client.bootstrap.BootstrapConsistencyChecker;
import org.eclipse.leshan.client.engine.ClientEndpointNameProvider;
import org.eclipse.leshan.client.endpoint.LwM2mClientEndpointsProvider;
import org.eclipse.leshan.client.engine.RegistrationEngineFactory;
import org.eclipse.leshan.client.object.Device;
import org.eclipse.leshan.client.object.Security;
import org.eclipse.leshan.client.object.Server;
import org.eclipse.leshan.client.observer.LwM2mClientObserverAdapter;
import org.eclipse.leshan.client.request.UplinkRequestSender;
import org.eclipse.leshan.client.resource.BaseInstanceEnabler;
import org.eclipse.leshan.client.resource.LwM2mObjectEnabler;
import org.eclipse.leshan.client.resource.ObjectsInitializer;
import org.eclipse.leshan.client.send.DataSender;
import org.eclipse.leshan.client.send.DataSenderManager;
import org.eclipse.leshan.client.servers.LwM2mServer;
import org.eclipse.leshan.client.servers.ServersInfoExtractor;
import org.eclipse.leshan.client.util.LinkFormatHelper;
import org.eclipse.leshan.core.LwM2mId;
import org.eclipse.leshan.core.link.LinkSerializer;
import org.eclipse.leshan.core.link.lwm2m.attributes.LwM2mAttributeParser;
import org.eclipse.leshan.core.model.ObjectLoader;
import org.eclipse.leshan.core.model.ObjectModel;
import org.eclipse.leshan.core.model.StaticModel;
import org.eclipse.leshan.core.node.LwM2mPath;
import org.eclipse.leshan.core.node.LwM2mSingleResource;
import org.eclipse.leshan.core.node.LwM2mResource;
import org.eclipse.leshan.core.node.codec.LwM2mDecoder;
import org.eclipse.leshan.core.node.TimestampedLwM2mNodes;
import org.eclipse.leshan.core.node.codec.LwM2mEncoder;
import org.eclipse.leshan.core.request.ContentFormat;
import org.eclipse.leshan.core.request.RegisterRequest;
import org.eclipse.leshan.core.request.UpdateRequest;
import org.eclipse.leshan.core.request.UplinkRequest;
import org.eclipse.leshan.core.response.ErrorCallback;
import org.eclipse.leshan.core.response.LwM2mResponse;
import org.eclipse.leshan.core.response.ObserveResponse;
import org.eclipse.leshan.core.response.ReadResponse;
import org.eclipse.leshan.core.response.ResponseCallback;
import org.eclipse.leshan.core.response.SendResponse;
import org.eclipse.leshan.core.response.WriteResponse;
import org.eclipse.leshan.core.endpoint.EndPointUriHandler;
import org.eclipse.leshan.transport.californium.client.endpoint.CaliforniumClientEndpoint;
import org.eclipse.leshan.transport.californium.client.endpoint.CaliforniumClientEndpointsProvider;
import org.eclipse.californium.core.coap.option.BlockOption;
import org.eclipse.californium.core.coap.Request;
import org.eclipse.californium.core.network.interceptors.MessageInterceptor;

/**
 * A device as the connector meets it: a Leshan client with the IoF object, registered on
 * LwM2M 1.0 or 1.1. It records each flag set written to it and sends its report by Send
 * (1.1) or Notify (1.0), as the agent's LwM2M transport does. It also records the Size1 of
 * the first block of each block-wise write to its Flag Set resource, as it arrives on the wire.
 */
final class TestDevice implements AutoCloseable {

    enum Version {
        V1_0, V1_1
    }

    private final LeshanClient client;
    private final IofObject object = new IofObject();
    private final BlockingQueue<String> clientEvents = new LinkedBlockingQueue<>();
    private final BlockingQueue<Integer> firstBlockSize1 = new LinkedBlockingQueue<>();
    private final Sender sender = new Sender();
    private final int objectId;

    /**
     * @param objectId the IoF object the device lists, or a negative number for a device
     *        that lists none
     */
    TestDevice(String endpoint, String serverUri, Version version, int objectId) {
        this.objectId = objectId;
        List<ObjectModel> models = new ArrayList<>(ObjectLoader.loadDefault());
        if (objectId >= 0) {
            models.add(IofConnector.objectModel(objectId));
        }
        ObjectsInitializer objects = new ObjectsInitializer(new StaticModel(models));
        objects.setInstancesForObject(LwM2mId.SECURITY, Security.noSec(serverUri, 1));
        objects.setInstancesForObject(LwM2mId.SERVER, new Server(1, 300));
        objects.setInstancesForObject(LwM2mId.DEVICE, new Device("IoF", "test", endpoint));
        List<LwM2mObjectEnabler> enablers = new ArrayList<>(
                objects.create(LwM2mId.SECURITY, LwM2mId.SERVER, LwM2mId.DEVICE));
        if (objectId >= 0) {
            objects.setInstancesForObject(objectId, object);
            enablers.add(objects.create(objectId));
        }
        LeshanClientBuilder builder = version == Version.V1_0 ? new Lwm2m10Builder(endpoint)
                : new LeshanClientBuilder(endpoint);
        client = builder.setObjects(enablers)
                .setDataSenders(sender)
                .setEndpointsProviders(new CaliforniumClientEndpointsProvider())
                .build();
        client.addObserver(new LwM2mClientObserverAdapter() {
            @Override
            public void onRegistrationSuccess(LwM2mServer server, RegisterRequest request, String registrationId) {
                clientEvents.add("registered");
            }

            @Override
            public void onUpdateSuccess(LwM2mServer server, UpdateRequest request) {
                clientEvents.add("updated");
            }
        });
    }

    /** Starts the device and waits until it knows it is registered. */
    void start() throws InterruptedException {
        client.start();
        awaitClient("registered");
        // Added once the endpoint exists. A test that looks at a write makes it after start.
        LwM2mServer server = client.getRegisteredServers().values().iterator().next();
        ((CaliforniumClientEndpoint) client.getEndpoint(server)).getCoapEndpoint()
                .addInterceptor(new MessageInterceptor() {
                    @Override
                    public void receiveRequest(Request request) {
                        BlockOption block1 = request.getOptions().getBlock1();
                        if (block1 != null && block1.getNum() == 0
                                && request.getOptions().getUriPathString().equals(flagSetPath())) {
                            Integer size1 = request.getOptions().getSize1();
                            firstBlockSize1.add(size1 == null ? -1 : size1);
                        }
                    }
                });
    }

    private String flagSetPath() {
        return objectId + "/0/" + IofConnector.FLAG_SET;
    }

    /**
     * Waits for the first block of the next block-wise write to the Flag Set resource, and
     * returns its Size1, or -1 when it has none.
     */
    int nextFirstBlockSize1() throws InterruptedException {
        Integer size1 = firstBlockSize1.poll(10, TimeUnit.SECONDS);
        if (size1 == null) {
            throw new AssertionError("no block-wise flag set write reached the device");
        }
        return size1;
    }

    /** Deregisters the device and stops it; {@link #start} registers it again. */
    void stop() {
        client.stop(true);
    }

    /** Sends a registration update, a check-in, and waits until the server has answered it. */
    void update() throws InterruptedException {
        client.triggerRegistrationUpdate();
        awaitClient("updated");
    }

    private void awaitClient(String event) throws InterruptedException {
        String next = clientEvents.poll(10, TimeUnit.SECONDS);
        if (!event.equals(next)) {
            throw new AssertionError("expected the device to be " + event + ", got " + next);
        }
    }

    /** Waits for the next flag set written to the device. */
    byte[] nextFlagSet() throws InterruptedException {
        byte[] set = object.written.poll(10, TimeUnit.SECONDS);
        if (set == null) {
            throw new AssertionError("no flag set reached the device");
        }
        return set;
    }

    /** True when no flag set has been written that was not yet read. */
    boolean noFlagSetWaiting() {
        return object.written.isEmpty();
    }

    /** Makes a report pending, and notifies any observer of the Report resource (LwM2M 1.0). */
    void notifyReport(byte[] report) {
        object.report = report;
        object.fireResourceChange(IofConnector.REPORT);
    }

    /** Makes a report pending and sends it with LwM2M Send (1.1). */
    void sendReport(byte[] report) throws InterruptedException {
        object.report = report;
        LwM2mServer server = client.getRegisteredServers().values().iterator().next();
        SendResponse response = client.getSendService().sendData(server, ContentFormat.SENML_CBOR,
                List.of(object.reportPath()), 10_000);
        if (response == null || !response.isSuccess()) {
            throw new AssertionError("Send failed: " + response);
        }
    }

    /** Sends several reports in one Send (1.1), each with its own timestamp. */
    void sendReports(Instant first, byte[] firstReport, Instant second, byte[] secondReport)
            throws InterruptedException {
        LwM2mPath path = new LwM2mPath(objectId, 0, IofConnector.REPORT);
        TimestampedLwM2mNodes nodes = new TimestampedLwM2mNodes.Builder()
                .addNodes(first, Map.of(path, LwM2mSingleResource.newBinaryResource(IofConnector.REPORT, firstReport)))
                .addNodes(second,
                        Map.of(path, LwM2mSingleResource.newBinaryResource(IofConnector.REPORT, secondReport)))
                .build();
        LwM2mServer server = client.getRegisteredServers().values().iterator().next();
        SendResponse response = sender.manager.sendData(server, ContentFormat.SENML_JSON, nodes, 10_000);
        if (response == null || !response.isSuccess()) {
            throw new AssertionError("Send failed: " + response);
        }
    }

    /** Makes the device refuse, or again accept, observation of its Report resource. */
    void refuseObservation(boolean refuse) {
        object.refuseObservation = refuse;
    }

    @Override
    public void close() {
        client.destroy(false);
    }

    /** The IoF object, instance 0: Flag Set (write) and Report (read, observable). */
    public static final class IofObject extends BaseInstanceEnabler {
        final BlockingQueue<byte[]> written = new LinkedBlockingQueue<>();
        volatile byte[] report = new byte[0];
        volatile boolean refuseObservation;

        public IofObject() {
            super(0);
        }

        String reportPath() {
            return "/" + getModel().id + "/0/" + IofConnector.REPORT;
        }

        @Override
        public ReadResponse read(LwM2mServer server, int resourceId) {
            if (resourceId == IofConnector.REPORT) {
                return ReadResponse.success(resourceId, report);
            }
            return super.read(server, resourceId);
        }

        @Override
        public ObserveResponse observe(LwM2mServer server, int resourceId) {
            if (resourceId == IofConnector.REPORT && refuseObservation) {
                return ObserveResponse.methodNotAllowed();
            }
            return super.observe(server, resourceId);
        }

        @Override
        public WriteResponse write(LwM2mServer server, boolean replace, int resourceId, LwM2mResource value) {
            if (resourceId == IofConnector.FLAG_SET) {
                written.add((byte[]) value.getValue());
                return WriteResponse.success();
            }
            return super.write(server, replace, resourceId, value);
        }

        @Override
        public List<Integer> getAvailableResourceIds(ObjectModel model) {
            return List.of(IofConnector.FLAG_SET, IofConnector.REPORT);
        }
    }

    /** Hands the test the client's Send, to send values it timestamps itself. */
    private static final class Sender implements DataSender {
        volatile DataSenderManager manager;

        @Override
        public void setDataSenderManager(DataSenderManager manager) {
            this.manager = manager;
        }

        @Override
        public String getName() {
            return "test";
        }
    }

    /**
     * Leshan's client always registers as the newest LwM2M version it supports, 1.1. This
     * one rewrites its registration to say 1.0, the version a Zephyr client uses by default.
     */
    private static final class Lwm2m10Builder extends LeshanClientBuilder {
        Lwm2m10Builder(String endpoint) {
            super(endpoint);
        }

        @Override
        protected LeshanClient createLeshanClient(ClientEndpointNameProvider endpointNameProvider,
                List<? extends LwM2mObjectEnabler> objectEnablers, List<DataSender> dataSenders,
                List<Certificate> trustStore, RegistrationEngineFactory engineFactory,
                BootstrapConsistencyChecker checker, Map<String, String> additionalAttributes,
                Map<String, String> bsAdditionalAttributes, LwM2mEncoder encoder, LwM2mDecoder decoder,
                ScheduledExecutorService sharedExecutor, LinkSerializer linkSerializer,
                LinkFormatHelper linkFormatHelper, ServersInfoExtractor serversInfoExtractor,
                LwM2mAttributeParser attributeParser, EndPointUriHandler uriHandler,
                LwM2mClientEndpointsProvider endpointsProvider) {
            return new LeshanClient(endpointNameProvider, objectEnablers, dataSenders, trustStore, engineFactory,
                    checker, additionalAttributes, bsAdditionalAttributes, encoder, decoder, sharedExecutor,
                    linkSerializer, linkFormatHelper, serversInfoExtractor, attributeParser, uriHandler,
                    endpointsProvider) {
                @Override
                protected UplinkRequestSender createRequestSender(LwM2mClientEndpointsProvider provider) {
                    return new As10(super.createRequestSender(provider));
                }
            };
        }
    }

    private static final class As10 implements UplinkRequestSender {
        private final UplinkRequestSender sender;

        As10(UplinkRequestSender sender) {
            this.sender = sender;
        }

        @Override
        public <T extends LwM2mResponse> T send(LwM2mServer server, UplinkRequest<T> request, long timeoutInMs)
                throws InterruptedException {
            return sender.send(server, rewrite(request), timeoutInMs);
        }

        @Override
        public <T extends LwM2mResponse> void send(LwM2mServer server, UplinkRequest<T> request, long timeoutInMs,
                ResponseCallback<T> responseCallback, ErrorCallback errorCallback) {
            sender.send(server, rewrite(request), timeoutInMs, responseCallback, errorCallback);
        }

        @SuppressWarnings("unchecked")
        private static <T extends LwM2mResponse> UplinkRequest<T> rewrite(UplinkRequest<T> request) {
            if (!(request instanceof RegisterRequest)) {
                return request;
            }
            RegisterRequest r = (RegisterRequest) request;
            return (UplinkRequest<T>) (UplinkRequest<?>) new RegisterRequest(r.getEndpointName(), r.getLifetime(),
                    "1.0", r.getBindingMode(), null, r.getSmsNumber(), r.getObjectLinks(),
                    r.getAdditionalAttributes());
        }
    }
}
