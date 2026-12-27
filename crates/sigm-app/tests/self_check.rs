use std::process::Command;

#[test]
fn self_check_exits_zero_and_writes_report() {
    let dir = std::env::temp_dir().join(format!(
        "sigm-self-check-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let exe = env!("CARGO_BIN_EXE_sigm-desktop");
    let output = Command::new(exe)
        .arg("--self-check")
        .env("SIGM_DATA_DIR", &dir)
        .output()
        .expect("ejecutar self-check");
    assert!(
        output.status.success(),
        "status={:?} stdout={} stderr={}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let report = std::fs::read_to_string(dir.join("self-check.txt")).expect("reporte");
    assert!(report.contains("status=ok"), "{report}");
    assert!(report.contains("version=0.6.0"), "{report}");
    assert!(report.contains("schema=2"), "{report}");
    assert!(report.contains("legal_notice=ok"), "{report}");
    let _ = std::fs::remove_dir_all(&dir);
}
