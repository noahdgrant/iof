use crate::convert::testing;

#[test]
fn the_samples_convert_to_their_golden_files_and_a_dry_run_accepts_them() {
    testing::check_samples(super::SOURCE, &testing::samples("generic"));
}

#[test]
fn a_mistake_in_the_file_is_refused_naming_where() {
    let refused = |text: &str| super::from_csv(text).err().unwrap().to_string();
    assert_eq!(
        refused("flag,state,percentage\na,off,20\n"),
        "the file, line 2: a percentage needs the state on, for the share of devices it is on for"
    );
    assert_eq!(
        refused("flag,state,colour\n"),
        "the file has a column \"colour\": the columns are flag, state, percentage, device, \
         description"
    );
    assert_eq!(
        refused("flag,state\na,on\na,off\n"),
        "the file, line 3: \"a\" has a row with no device already"
    );
    assert_eq!(
        refused("flag,state,percentage\na,on,120\n"),
        "the file, line 2: the percentage 120 is not a whole number from 0 to 100"
    );
    let refused = |text: &str| super::from_json(text).err().unwrap().to_string();
    assert_eq!(
        refused(r#"{"flags": [{"flag": "a", "state": "on"}, {"flag": "a", "state": "off"}]}"#),
        "the flag \"a\" is given twice"
    );
    assert!(refused(r#"{"flags": [{"flag": "a", "colour": "red"}]}"#).contains("colour"));
}
