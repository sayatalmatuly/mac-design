#[test]
fn unpackaged_diagnostic_exits_without_starting_the_shell() {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_glasshell"))
        .arg("--check-notifications")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        String::from_utf8(output.stdout).unwrap().trim(),
        "Notifications unavailable: APPMODEL_ERROR_NO_PACKAGE (15700)"
    );
}
