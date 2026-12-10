//! Signs a release's plugin component with IoF's publisher key (IOF-314), which
//! `scripts/release-plugins.sh` runs.
//!
//! Usage: sign-plugin <component> <name> <version> <public key file>, with the text of the
//! minisign secret key file in IOF_PUBLISHER_SECRET_KEY and, when it is encrypted, its
//! password in IOF_PUBLISHER_PASSWORD. It writes <component>.minisig, once the server's own
//! check passes it with the public key file, which is the one built into the server.

use std::io::Cursor;
use std::process::ExitCode;

use iof_server::plugins::source::{key_in, verify};
use minisign::SecretKeyBox;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match sign(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("sign-plugin: {why}");
            ExitCode::FAILURE
        }
    }
}

fn sign(args: &[String]) -> Result<(), String> {
    let [component, name, version, public] = args else {
        return Err("usage: sign-plugin <component> <name> <version> <public key file>".to_owned());
    };
    let secret = std::env::var("IOF_PUBLISHER_SECRET_KEY")
        .map_err(|_| "IOF_PUBLISHER_SECRET_KEY is not set".to_owned())?;
    let password = std::env::var("IOF_PUBLISHER_PASSWORD").unwrap_or_default();
    let key = std::fs::read_to_string(public)
        .map_err(|error| format!("cannot read {public}: {error}"))?;
    let key = key_in(&key)
        .ok_or_else(|| format!("{public} holds no key, so no server would trust the signature"))?;
    let secret = SecretKeyBox::from_string(&secret)
        .and_then(|boxed| {
            // Never asks for a password, which a release job could not answer.
            if password.is_empty() {
                boxed.into_unencrypted_secret_key()
            } else {
                boxed.into_secret_key(Some(password))
            }
        })
        .map_err(|error| format!("cannot read the secret key: {error}"))?;
    let bytes =
        std::fs::read(component).map_err(|error| format!("cannot read {component}: {error}"))?;
    let comment = format!("iof-plugin name:{name} version:{version}");
    let signature = minisign::sign(None, &secret, Cursor::new(&bytes), Some(&comment), None)
        .map_err(|error| format!("cannot sign: {error}"))?
        .into_string();
    verify(&bytes, &signature, &[key])
        .map_err(|why| format!("the signature does not pass with {public}: {why}"))?;
    std::fs::write(format!("{component}.minisig"), signature)
        .map_err(|error| format!("cannot write the signature: {error}"))
}
