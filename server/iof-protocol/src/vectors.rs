//! Reading the shared test vectors in `protocol/vectors`, for the tests of every crate
//! that checks itself against them. Built only with the `test-support` feature.

use std::path::PathBuf;

use minicbor::Decoder;

/// The path of `name` under `protocol/vectors`, in the checkout the test runs in: Cargo
/// runs a test in its package's directory. The path is not compiled in, since a build
/// cache may hand one checkout the library that another one built.
pub fn path(name: &str) -> PathBuf {
    let package = std::env::current_dir()
        .unwrap_or_else(|error| panic!("cannot tell where the test runs: {error}"));
    package
        .ancestors()
        .map(|directory| directory.join("protocol/vectors"))
        .find(|vectors| vectors.is_dir())
        .unwrap_or_else(|| panic!("no protocol/vectors above {}", package.display()))
        .join(name)
}

/// The bytes of the vector file `name`: hex digits, with `#` starting a comment that runs
/// to the end of the line. Panics on a file that cannot be read or is not hex.
pub fn read(name: &str) -> Vec<u8> {
    let path = path(name);
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
    let digits: String = text
        .lines()
        .map(|line| line.split('#').next().unwrap_or(""))
        .flat_map(|line| line.chars().filter(|c| !c.is_whitespace()))
        .collect();
    assert!(
        digits.len().is_multiple_of(2),
        "{} has an odd number of hex digits",
        path.display()
    );
    (0..digits.len())
        .step_by(2)
        .map(|at| {
            u8::from_str_radix(&digits[at..at + 2], 16)
                .unwrap_or_else(|_| panic!("{} is not hex", path.display()))
        })
        .collect()
}

/// The protected header, payload and signature of a COSE_Sign1 message with an empty
/// unprotected header. Panics on any other message.
pub fn open_sign1(message: &[u8]) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    let mut d = Decoder::new(message);
    assert_eq!(d.tag().unwrap().as_u64(), 18, "not a COSE_Sign1 tag");
    assert_eq!(d.array().unwrap(), Some(4));
    let protected = d.bytes().unwrap().to_vec();
    assert_eq!(d.map().unwrap(), Some(0));
    let payload = d.bytes().unwrap().to_vec();
    let signature = d.bytes().unwrap().to_vec();
    assert_eq!(d.position(), message.len(), "bytes after the message");
    (protected, payload, signature)
}
