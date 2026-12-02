//! Which key IoF signs a device's flag set with (IOF-135).

use iof_server::signer::choose_key;

#[test]
fn a_device_holding_only_the_older_key_gets_the_older_key() {
    assert_eq!(choose_key(&[1, 2], Some(&[1])), Some(1));
}

#[test]
fn a_device_holding_both_keys_gets_the_newer_key() {
    assert_eq!(choose_key(&[1, 2], Some(&[2, 1])), Some(2));
}

#[test]
fn a_device_that_has_not_reported_its_keys_gets_the_newest_offered() {
    assert_eq!(choose_key(&[3, 1, 2], None), Some(3));
}

#[test]
fn no_key_when_the_device_holds_none_the_signer_offers() {
    assert_eq!(choose_key(&[1, 2], Some(&[3])), None);
    assert_eq!(choose_key(&[1, 2], Some(&[])), None);
}

#[test]
fn no_key_when_the_signer_offers_none() {
    assert_eq!(choose_key(&[], None), None);
}
