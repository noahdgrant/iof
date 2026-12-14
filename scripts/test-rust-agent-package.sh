#!/usr/bin/env bash
# Tests the Rust agent crates as crates.io serves them: it packages them, unpacks the
# .crate files outside the repository and builds a firmware against them there, so a file
# the build needs that the package lacks fails here. The firmware runs on this machine;
# with arm-none-eabi-gcc the crates also build for a bare-metal target, which compiles
# the C that only such a target has. Then the documentation builds with no flags or
# settings, as docs.rs builds it. Last, the firmware builds from a checkout made without
# symlinks, where the crate's link to the core is a plain file.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
# shellcheck source=scripts/checks/lib.sh
. scripts/checks/lib.sh
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

# The toolchain agent/rust pins, which cargo would not find from outside it.
RUSTUP_TOOLCHAIN="$(sed -n 's/^channel = "\(.*\)"$/\1/p' agent/rust/rust-toolchain.toml)"
export RUSTUP_TOOLCHAIN

(cd agent/rust && cargo package --locked --allow-dirty --no-verify \
  --target-dir "$work/packaged" -p iof-agent-sys -p iof-agent)
mkdir "$work/crates"
for crate in "$work"/packaged/package/*.crate; do
  tar -xzf "$crate" -C "$work/crates"
done

firmware="$work/firmware"
mkdir -p "$firmware/.cargo" "$firmware/src"
cat >"$firmware/Cargo.toml" <<TOML
[package]
name = "packaged-firmware"
version = "0.0.0"
edition = "2024"

[dependencies]
iof-agent = "$(sed -n 's/.*"\.": *"\(.*\)".*/\1/p' .release-please-manifest.json)"

[patch.crates-io]
iof-agent = { path = "$(echo "$work"/crates/iof-agent-[0-9]*)" }
iof-agent-sys = { path = "$(echo "$work"/crates/iof-agent-sys-*)" }

[workspace]
TOML
cat >"$firmware/.cargo/config.toml" <<'TOML'
[env]
IOF_FLAGS = "new-filter:live,new-modem:restart"
IOF_CONTACT_LIMIT_S = "604800"
IOF_CONTACT_SAVE_S = "3600"
IOF_SET_SLOT_SIZE = "1024"
IOF_SET_PIECE_SIZE = "128"
IOF_RECEIVE_BUFFER_SIZE = "1024"
TOML
cat >"$firmware/src/main.rs" <<'RUST'
use iof_agent::{App, Flag, Reason, flags};

struct Firmware;
impl App for Firmware {
    fn flag_changed(_: Flag, _: Reason) {}
    fn report_ready() {}
    fn restart_pending(_: Flag, _: Reason) {}
}
iof_agent::app!(Firmware);

fn main() {
    println!("new-filter on: {}", iof_agent::is_on(flags::NEW_FILTER));
}
RUST
# Git without symlinks writes a link as a file that holds the link's target.
checkout="$work/checkout"
mkdir "$checkout"
git ls-files -z agent/core agent/rust | xargs -0 cp -P --parents -t "$checkout"
rm "$checkout/agent/rust/iof-agent-sys/core"
printf '../../core' >"$checkout/agent/rust/iof-agent-sys/core"
# The versions of the crates' dependencies that agent/rust has locked.
cp agent/rust/Cargo.lock "$firmware/Cargo.lock"

cd "$firmware"
output="$(cargo run --quiet)"
if [ "$output" != "new-filter on: false" ]; then
  echo "rust-agent-package: the firmware built from the packages printed '$output'" >&2
  exit 1
fi
if command -v arm-none-eabi-gcc >/dev/null; then
  rustup target add thumbv7em-none-eabihf
  cargo build --quiet -p iof-agent --target thumbv7em-none-eabihf
else
  pass_not_kept "Rust agent package not built for a bare-metal target: arm-none-eabi-gcc is not installed"
fi
# docs.rs sets DOCS_RS and none of a firmware's variables.
mv .cargo/config.toml config.toml.aside
DOCS_RS=1 cargo doc --quiet -p iof-agent-sys -p iof-agent
mv config.toml.aside .cargo/config.toml
sed -i "s|$work/crates/\(iof-agent\(-sys\)\?\)-[^\"]*|$checkout/agent/rust/\1|" Cargo.toml
output="$(cargo run --quiet)"
if [ "$output" != "new-filter on: false" ]; then
  echo "rust-agent-package: the firmware built without symlinks printed '$output'" >&2
  exit 1
fi
echo "rust agent package: a firmware builds from the packaged crates, their docs build," \
  "and a firmware builds from a checkout without symlinks"
