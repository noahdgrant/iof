package dev.iof.connector.phone;

import static org.junit.jupiter.api.Assertions.assertEquals;

import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Path;
import java.nio.file.Paths;
import org.junit.jupiter.api.Test;
import org.junit.jupiter.api.io.TempDir;

/**
 * The phone's gateway passes the conformance suite against an unchanged {@code iof-server} (IOF-82),
 * with emulated devices in place of a radio. The server is the one built from server/, or the one
 * IOF_CONFORMANCE_SERVER_PROGRAM names.
 */
class ConformanceTest {

    /** Builds a binary of another Cargo workspace, in that workspace's own target directory. */
    private static String build(String workspace, String binary) throws Exception {
        Path directory = Paths.get(workspace).toAbsolutePath().normalize();
        Path target = directory.resolve("target");
        // From the workspace, so rustup takes the toolchain it pins.
        Process cargo = new ProcessBuilder(
                        "cargo", "build", "--locked", "--bin", binary, "--target-dir", target.toString())
                .directory(directory.toFile())
                .inheritIO()
                .start();
        assertEquals(0, cargo.waitFor(), "cannot build " + binary);
        return target.resolve("debug").resolve(binary).toString();
    }

    @Test
    void passesTheConformanceSuite(@TempDir Path logs, @TempDir Path stores) throws Exception {
        String server = System.getenv("IOF_CONFORMANCE_SERVER_PROGRAM");
        if (server == null) {
            server = build("../../server", "iof-server");
        }
        Process suite = new ProcessBuilder(
                        build("../../tests/conformance", "iof-conformance"),
                        "connector",
                        "check",
                        server,
                        "--time-limit-ms",
                        // Long enough for the retries, and for a JVM to start on a slow machine.
                        "15000",
                        "--",
                        Paths.get(System.getProperty("java.home"), "bin", "java").toString(),
                        // The suite reads the replies from stdout, where HotSpot logs its warnings
                        // by default, so they go to stderr. Without the perf-data file there is
                        // also no warning that another JVM has it locked.
                        "-XX:-UsePerfData",
                        "-Xlog:disable",
                        "-Xlog:all=warning:stderr",
                        // Makes the JVM warn as it starts, so the suite fails if a warning can
                        // reach the stream it reads the replies from. Each JVM gets its own file:
                        // the suite starts several at once, and one fails to start when another
                        // rotates the file it is opening.
                        "-Xloggc:" + logs.resolve("gc-%p.log"),
                        "-cp",
                        System.getProperty("java.class.path"),
                        Adapter.class.getName(),
                        stores.toString())
                .redirectError(ProcessBuilder.Redirect.INHERIT)
                .start();

        String output = read(suite);

        assertEquals(
                "pass bytes-unchanged\npass device-id\npass key-only-on-check-in\n"
                        + "pass refusal-not-retried\npass unavailable-retried\n",
                output);
        assertEquals(0, suite.waitFor());
    }

    private static String read(Process process) throws IOException {
        return new String(process.getInputStream().readAllBytes(), StandardCharsets.UTF_8);
    }
}
