package dev.iof.connector.leshan;

import java.io.IOException;
import java.net.DatagramPacket;
import java.net.DatagramSocket;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.net.SocketAddress;
import java.net.URI;
import java.time.Duration;
import java.util.ArrayList;
import java.util.Collection;
import java.util.List;
import java.util.concurrent.Executors;
import org.eclipse.leshan.core.model.ObjectLoader;
import org.eclipse.leshan.core.model.ObjectModel;
import org.eclipse.leshan.core.observation.Observation;
import org.eclipse.leshan.server.LeshanServer;
import org.eclipse.leshan.server.LeshanServerBuilder;
import org.eclipse.leshan.server.model.VersionedModelProvider;
import org.eclipse.leshan.server.registration.Registration;
import org.eclipse.leshan.server.registration.RegistrationListener;
import org.eclipse.leshan.server.registration.RegistrationUpdate;
import org.eclipse.leshan.transport.californium.server.endpoint.CaliforniumServerEndpointsProvider;

/**
 * The device server of the end-to-end test (scripts/test-end-to-end.sh): a Leshan server
 * with the reference connector attached, calling a real IoF server, behind a UDP relay that
 * the device reaches it through.
 *
 * <p>The relay numbers every datagram it carries, in both directions, from 1, and drops the
 * one numbered {@code DROP} the first time it passes; 0 drops none. It prints one line for
 * each datagram, so a run with nothing dropped tells how many there are to drop in turn, and
 * one line for each registration, with the device's LwM2M version and whether it uses Queue
 * Mode, and {@code updated} for each registration update.
 *
 * <p>Usage: {@code EndToEnd RELAY_PORT OBJECT_ID IOF_URL CONNECTOR_KEY DROP}. It prints
 * {@code listening} once the relay and Leshan are up, and runs until it is stopped.
 */
public final class EndToEnd {

    private EndToEnd() {
    }

    public static void main(String[] args) throws Exception {
        int relayPort = Integer.parseInt(args[0]);
        int objectId = Integer.parseInt(args[1]);
        URI iofUrl = URI.create(args[2]);
        String connectorKey = args[3];
        int drop = Integer.parseInt(args[4]);

        List<ObjectModel> models = new ArrayList<>(ObjectLoader.loadDefault());
        models.add(IofConnector.objectModel(objectId));
        LeshanServer server = new LeshanServerBuilder()
                .setObjectModelProvider(new VersionedModelProvider(models))
                .setEndpointsProviders(new CaliforniumServerEndpointsProvider.Builder()
                        .addEndpoint("coap://127.0.0.1:0").build())
                .build();
        IofClient iof = new IofClient(iofUrl, connectorKey, Duration.ofSeconds(5), 3, Duration.ofMillis(200));
        IofConnector.attach(server, objectId, iof, Executors.newCachedThreadPool());
        server.getRegistrationService().addListener(new RegistrationListener() {
            @Override
            public void registered(Registration registration, Registration previous,
                    Collection<Observation> previousObservations) {
                System.out.println("registered lwm2m=" + registration.getLwM2mVersion() + " queue-mode="
                        + registration.usesQueueMode());
                System.out.flush();
            }

            @Override
            public void updated(RegistrationUpdate update, Registration registration, Registration previous) {
                System.out.println("updated");
                System.out.flush();
            }

            @Override
            public void unregistered(Registration registration, Collection<Observation> observations,
                    boolean expired, Registration newRegistration) {
            }
        });
        server.start();
        int leshanPort = server.getEndpoints().get(0).getURI().getPort();

        InetAddress loopback = InetAddress.getLoopbackAddress();
        DatagramSocket deviceSide = new DatagramSocket(new InetSocketAddress(loopback, relayPort));
        DatagramSocket serverSide = new DatagramSocket(new InetSocketAddress(loopback, 0));
        Relay relay = new Relay(drop);
        SocketAddress leshan = new InetSocketAddress(loopback, leshanPort);
        Thread toServer = new Thread(() -> relay.carry(deviceSide, serverSide, "device->server", leshan));
        Thread toDevice = new Thread(() -> relay.carry(serverSide, deviceSide, "server->device", null));
        toServer.start();
        toDevice.start();
        System.out.println("listening");
        System.out.flush();
        toServer.join();
    }

    /** Carries datagrams both ways, numbering them in the order they arrive. */
    private static final class Relay {
        private final int drop;
        private int count;
        /** Where the device last sent from, which answers and requests go back to. */
        private volatile SocketAddress device;

        Relay(int drop) {
            this.drop = drop;
        }

        void carry(DatagramSocket from, DatagramSocket to, String direction, SocketAddress fixedTarget) {
            byte[] buffer = new byte[2048];
            while (true) {
                DatagramPacket packet = new DatagramPacket(buffer, buffer.length);
                try {
                    from.receive(packet);
                } catch (IOException e) {
                    System.out.println("relay: " + e);
                    return;
                }
                if (fixedTarget != null) {
                    device = packet.getSocketAddress();
                }
                SocketAddress target = fixedTarget != null ? fixedTarget : device;
                int number;
                synchronized (this) {
                    number = ++count;
                }
                boolean dropped = number == drop;
                System.out.println("relay: #" + number + " " + direction + " "
                        + describe(packet.getData(), packet.getLength()) + (dropped ? " DROPPED" : ""));
                System.out.flush();
                if (dropped || target == null) {
                    continue;
                }
                try {
                    to.send(new DatagramPacket(packet.getData(), packet.getLength(), target));
                } catch (IOException e) {
                    System.out.println("relay: " + e);
                }
            }
        }
    }

    /** The CoAP header of a datagram: type, code and message ID. */
    static String describe(byte[] data, int length) {
        if (length < 4) {
            return "short datagram of " + length + " bytes";
        }
        String[] types = {"CON", "NON", "ACK", "RST"};
        int type = (data[0] >> 4) & 0x3;
        int code = data[1] & 0xff;
        int messageId = ((data[2] & 0xff) << 8) | (data[3] & 0xff);
        return types[type] + " " + (code >> 5) + "." + String.format("%02d", code & 0x1f) + " mid=" + messageId
                + " bytes=" + length;
    }
}
