use std::process::Command;

#[test]
fn cli_list_drivers_json_succeeds() {
    // Arrange
    let bin = env!("CARGO_BIN_EXE_SigmaOS-mint-drivers");

    // Act
    let out = Command::new(bin)
        .args(["list-drivers", "--json"])
        .output()
        .expect("run cli");

    // Assert
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("\"iwlwifi\""));
    assert!(stdout.contains("\"linux-firmware\""));
}

#[test]
fn cli_plan_for_net_device_includes_firmware() {
    // Arrange
    let bin = env!("CARGO_BIN_EXE_SigmaOS-mint-drivers");

    // Act
    let out = Command::new(bin)
        .args(["plan", "--class", "net", "--json"])
        .output()
        .expect("run cli");

    // Assert
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("linux-firmware"));
    assert!(stdout.contains("linux-firmware-firmware"));
}

#[test]
fn cli_rejects_invalid_pci_and_missing_class() {
    // Arrange
    let bin = env!("CARGO_BIN_EXE_SigmaOS-mint-drivers");

    // Act
    let bad_pci = Command::new(bin)
        .args(["match", "--class", "display", "--pci", "zzzz:1234"])
        .output()
        .expect("run cli");
    let missing_cls = Command::new(bin).args(["plan"]).output().expect("run cli");

    // Assert
    assert!(!bad_pci.status.success());
    assert!(!missing_cls.status.success());
}

#[test]
fn cli_plan_for_audio_includes_sof_firmware() {
    // Arrange
    let bin = env!("CARGO_BIN_EXE_SigmaOS-mint-drivers");

    // Act
    let out = Command::new(bin)
        .args(["plan", "--class", "audio", "--json"])
        .output()
        .expect("run cli");

    // Assert
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("firmware-sof-signed"));
}
