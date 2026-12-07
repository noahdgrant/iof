package dev.iof.connector.phone;

import java.io.ByteArrayOutputStream;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;

/** The chunks of the GATT service, as "Chunks" in design/ble/v1.1.md defines them. */
final class Frames {

    private static final int FIRST = 1;
    private static final int LAST = 2;

    private Frames() {}

    /** Cuts {@code message} into chunks of at most {@code payload} bytes of message each. */
    static List<byte[]> chunks(byte[] message, int payload) {
        List<byte[]> chunks = new ArrayList<>();
        int sent = 0;
        do {
            int piece = Math.min(payload, message.length - sent);
            byte[] chunk = new byte[piece + 1];
            chunk[0] = (byte) ((sent == 0 ? FIRST : 0) | (sent + piece == message.length ? LAST : 0));
            System.arraycopy(message, sent, chunk, 1, piece);
            chunks.add(chunk);
            sent += piece;
        } while (sent < message.length);
        return chunks;
    }

    /** Puts chunks back into messages, dropping a bad chunk with the message it belongs to. */
    static final class Reassembler {
        private final int limit;
        private ByteArrayOutputStream partial;

        Reassembler(int limit) {
            this.limit = limit;
        }

        /** The message {@code chunk} ended, or {@code null}. */
        byte[] push(byte[] chunk) {
            if (chunk.length == 0 || (chunk[0] & ~(FIRST | LAST)) != 0) {
                partial = null;
                return null;
            }
            if ((chunk[0] & FIRST) != 0) {
                partial = new ByteArrayOutputStream();
            }
            if (partial == null || chunk.length - 1 > limit - partial.size()) {
                partial = null;
                return null;
            }
            partial.write(chunk, 1, chunk.length - 1);
            if ((chunk[0] & LAST) == 0) {
                return null;
            }
            byte[] message = Arrays.copyOf(partial.toByteArray(), partial.size());
            partial = null;
            return message;
        }
    }
}
