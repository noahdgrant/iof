/* Runs the IoF tests on NuttX one after another as the system's first program, prints
 * each one's result, and powers the simulator off (scripts/test-nuttx.sh reads the
 * output). The tests are builtin programs of the same image. */
#include <stdio.h>
#include <sys/boardctl.h>

extern int iof_verify_test_main(int argc, char *argv[]);
extern int iof_restart_test_main(int argc, char *argv[]);
extern int iof_mqtt_test_main(int argc, char *argv[]);

int iof_nuttx_tests_main(int argc, char *argv[])
{
    static const struct {
        const char *name;
        int (*run)(int, char *[]);
    } tests[] = {
        {"iof_verify_test", iof_verify_test_main},
        {"iof_restart_test", iof_restart_test_main},
        {"iof_mqtt_test", iof_mqtt_test_main},
    };
    int failed = 0;
    for (unsigned i = 0; i < sizeof tests / sizeof tests[0]; i++) {
        int rc = tests[i].run(argc, argv);
        printf("%s: %s\n", tests[i].name, rc == 0 ? "PASS" : "FAIL");
        failed += rc != 0;
    }
    printf("iof tests: %s\n", failed == 0 ? "ALL PASSED" : "FAILED");
    fflush(stdout);
    boardctl(BOARDIOC_POWEROFF, failed == 0 ? 0 : 1);
    return failed;
}
