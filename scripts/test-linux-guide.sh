#!/usr/bin/env bash
# Builds a program as docs/linux.md tells its reader to, from the guide's own ```cmake
# blocks in order, with the MQTT and serial transports added. It must link with a call of
# iof_mqtt_init and of iof_posix_serial_start, so a file a transport needs and the guide
# leaves out fails here.
# Arguments are passed to cmake, such as where zcbor already is.
set -euo pipefail
cd "$(dirname "$0")/.."
root=$PWD
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
# The guide's checkout of IoF is iof/, and the program's flags are the sample's.
ln -s "$root" "$work/iof"
cp -r samples/linux/serial/flags "$work/flags"
cat >"$work/main.c" <<'C'
#include "iof/iof.h"
#include "iof/mqtt.h"
#include "iof/posix_serial.h"

/* The calls the agent makes, which the firmware defines (docs/firmware.md). */
void iof_app_flag_changed(enum iof_flag flag, enum iof_reason reason)
{
    (void)flag;
    (void)reason;
}

void iof_app_report_ready(void) {}

int main(void) { return iof_mqtt_init(0) == 0 && iof_posix_serial_start(0) == 0; }
C
{
  echo 'cmake_minimum_required(VERSION 3.16)'
  echo 'project(guide C)'
  echo 'add_executable(program main.c)'
  # The settings the guide's step 2 leaves to the product.
  echo 'target_compile_definitions(program PRIVATE IOF_CONTACT_LIMIT_S=3600'
  echo '  IOF_CONTACT_SAVE_S=600 IOF_SET_SLOT_SIZE=1024 IOF_SET_PIECE_SIZE=256'
  echo '  IOF_RECEIVE_BUFFER_SIZE=1024)'
  sed -n '/^```cmake$/,/^```$/{/^```/!p}' docs/linux.md
} >"$work/CMakeLists.txt"
cmake -S "$work" -B "$work/build" "$@"
cmake --build "$work/build"
