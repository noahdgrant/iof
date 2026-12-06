//! The crate carries its own copy of zcbor, because a published crate holds only its own
//! directory. The CMake builds fetch the release `agent/zcbor.cmake` pins, and the two
//! must be the same release.

#[test]
fn the_copy_of_zcbor_is_the_release_the_cmake_builds_pin() {
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let pin = std::fs::read_to_string(manifest.join("../../zcbor.cmake")).unwrap();
    let header = std::fs::read_to_string(manifest.join("zcbor/include/zcbor_common.h")).unwrap();
    let number = |name: &str| -> String {
        let line = header
            .lines()
            .find(|line| line.starts_with(&format!("#define {name} ")))
            .unwrap();
        line.split_whitespace().last().unwrap().to_string()
    };
    let copy = format!(
        "{}.{}.{}",
        number("ZCBOR_VERSION_MAJOR"),
        number("ZCBOR_VERSION_MINOR"),
        number("ZCBOR_VERSION_BUGFIX")
    );
    assert!(
        pin.contains(&format!("/refs/tags/{copy}.tar.gz")),
        "zcbor/ is release {copy}, which agent/zcbor.cmake does not pin"
    );
}
